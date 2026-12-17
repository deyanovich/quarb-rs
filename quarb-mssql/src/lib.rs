//! Microsoft SQL Server adapter for the Quarb query engine.
//!
//! A catalog driver over the shared relational model
//! (`quarb-relational`): it connects with `tiberius` (on an
//! internal current-thread runtime, so the public surface stays
//! synchronous), introspects the `dbo` schema —
//! `INFORMATION_SCHEMA` for tables, columns, and the primary
//! key; `sys.foreign_key_columns` for foreign keys, whose
//! parallel column ids keep composite keys paired — and supplies
//! rows lazily, per table on first touch.
//!
//! Type mapping: `bit` arrives as boolean, the integer family as
//! integers, `real`/`float` as floats, the character family as
//! text, `binary`/`varbinary`/`image` as bytes; every other type
//! (decimal, dates, uniqueidentifier, xml, …) is selected with a
//! `CAST(... AS NVARCHAR(MAX))`,
//! where Quarb's numeric reading and comparisons take over — the
//! same posture as the other relational drivers. SQL `NULL` is
//! null.
//!
//! The arbor mapping and the foreign-key reference machinery
//! (`-->` chains, `->`/`<-` crosslinks, `<--` reverse resolution)
//! are documented on the shared model. Read-only: the adapter
//! only ever issues SELECTs.
//!
//! **Target**: `mssql://USER:PASS@HOST[:PORT]/DATABASE` (port
//! defaults to 1433), or an ADO connection string (anything
//! containing `=`). The TLS certificate is trusted as presented
//! — the posture of a development/analysis connection, not a
//! hardened deployment.

use quarb::{AstAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use std::cell::RefCell;
use std::rc::Rc;
use tiberius::{AuthMethod, Client, Config, Row};
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type Conn = Client<Compat<tokio::net::TcpStream>>;

/// An error connecting to or loading a database.
#[derive(Debug, thiserror::Error)]
pub enum MssqlError {
    #[error("mssql: {0}")]
    Mssql(#[from] tiberius::error::Error),
    #[error("mssql target: {0} (expected mssql://USER:PASS@HOST[:PORT]/DATABASE[?schema=NAME])")]
    Target(quarb::target::Quoted),
    #[error("{0}")]
    Plan(String),
    #[error("mssql: {0}")]
    Schema(String),
    #[error("mssql runtime: {0}")]
    Runtime(#[from] std::io::Error),
}

/// How a column decodes, from its `INFORMATION_SCHEMA` type.
#[derive(Clone, Copy, PartialEq)]
enum Decode {
    Bool,
    TinyInt,
    SmallInt,
    Int,
    BigInt,
    Real,
    Float,
    /// A binary column: its bytes as they are (spec: Bytes; the
    /// user's ruling of 2026-12-05, AS102: bytes on every driver,
    /// where a `varbinary` arrived as whatever text its cast made).
    Bytes,
    /// Native character data, and every cast column.
    Text,
}

fn native_decode(data_type: &str) -> Option<Decode> {
    Some(match data_type {
        "bit" => Decode::Bool,
        "tinyint" => Decode::TinyInt,
        "smallint" => Decode::SmallInt,
        "int" => Decode::Int,
        "bigint" => Decode::BigInt,
        "real" => Decode::Real,
        "float" => Decode::Float,
        "char" | "varchar" | "text" | "nchar" | "nvarchar" | "ntext" => Decode::Text,
        "binary" | "varbinary" | "image" => Decode::Bytes,
        _ => return None,
    })
}

/// Quote an identifier T-SQL style: `[name]`, `]` doubled.
fn quote(ident: &str) -> String {
    format!("[{}]", ident.replace(']', "]]"))
}

fn cell(row: &Row, i: usize, d: Decode) -> Value {
    match d {
        Decode::Bool => row.get::<bool, _>(i).map_or(Value::Null, Value::Bool),
        Decode::TinyInt => row
            .get::<u8, _>(i)
            .map_or(Value::Null, |n| Value::Int(n as i64)),
        Decode::SmallInt => row
            .get::<i16, _>(i)
            .map_or(Value::Null, |n| Value::Int(n as i64)),
        Decode::Int => row
            .get::<i32, _>(i)
            .map_or(Value::Null, |n| Value::Int(n as i64)),
        Decode::BigInt => row.get::<i64, _>(i).map_or(Value::Null, Value::Int),
        Decode::Real => row
            .get::<f32, _>(i)
            .map_or(Value::Null, |f| Value::Float(f as f64)),
        Decode::Float => row.get::<f64, _>(i).map_or(Value::Null, Value::Float),
        Decode::Bytes => row
            .get::<&[u8], _>(i)
            .map_or(Value::Null, |b| Value::bin(b.to_vec())),
        Decode::Text => row
            .get::<&str, _>(i)
            .map_or(Value::Null, |s| Value::Str(s.to_string())),
    }
}

/// A raw (pushdown) cell: try each native shape, then text; an
/// undecodable type errors so the caller falls back to the scan.
fn raw_cell(row: &Row, i: usize) -> Result<Value, MssqlError> {
    if let Ok(Some(b)) = row.try_get::<bool, _>(i) {
        return Ok(Value::Bool(b));
    }
    if let Ok(v) = row.try_get::<u8, _>(i) {
        return Ok(v.map_or(Value::Null, |n| Value::Int(n as i64)));
    }
    if let Ok(v) = row.try_get::<i16, _>(i) {
        return Ok(v.map_or(Value::Null, |n| Value::Int(n as i64)));
    }
    if let Ok(v) = row.try_get::<i32, _>(i) {
        return Ok(v.map_or(Value::Null, |n| Value::Int(n as i64)));
    }
    if let Ok(v) = row.try_get::<i64, _>(i) {
        return Ok(v.map_or(Value::Null, Value::Int));
    }
    if let Ok(v) = row.try_get::<f32, _>(i) {
        return Ok(v.map_or(Value::Null, |f| Value::Float(f as f64)));
    }
    if let Ok(v) = row.try_get::<f64, _>(i) {
        return Ok(v.map_or(Value::Null, Value::Float));
    }
    match row.try_get::<&str, _>(i) {
        Ok(v) => Ok(v.map_or(Value::Null, |s| Value::Str(s.to_string()))),
        Err(e) => Err(MssqlError::Plan(format!("undecodable column: {e}"))),
    }
}

/// The schema a mount reads where it names none.
const DBO: &str = "dbo";

/// Parse the target into a tiberius `Config` and the schema it reads:
/// `dbo`, or the one the URL names (`?schema=archive`; the user's
/// ruling AS140 (iii) of 2026-12-16).
fn parse_target(target: &str) -> Result<(Config, String), MssqlError> {
    if let Some(rest) = target.strip_prefix("mssql://") {
        let (rest, query) = match rest.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (rest, None),
        };
        // an option the scheme does not take is refused, naming the
        // one it takes (it was read into the database's name)
        if let Some(why) = quarb::target::unknown_option(query, &["schema"]) {
            return Err(MssqlError::Target(quarb::target::Quoted::of(&why)));
        }
        let schema = query
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("schema=")))
            .filter(|name| !name.is_empty())
            .unwrap_or(DBO)
            .to_string();
        let (auth, hostpart) = rest
            .split_once('@')
            .ok_or_else(|| MssqlError::Target(quarb::target::Quoted::of(target)))?;
        let (user, pass) = auth
            .split_once(':')
            .ok_or_else(|| MssqlError::Target(quarb::target::Quoted::of(target)))?;
        let (host, db) = hostpart
            .split_once('/')
            .ok_or_else(|| MssqlError::Target(quarb::target::Quoted::of(target)))?;
        let (host, port) = match host.split_once(':') {
            Some((h, p)) => (
                h,
                p.parse::<u16>()
                    .map_err(|_| MssqlError::Target(quarb::target::Quoted::of(target)))?,
            ),
            None => (host, 1433),
        };
        let mut config = Config::new();
        config.host(host);
        config.port(port);
        config.database(db);
        config.authentication(AuthMethod::sql_server(user, pass));
        config.trust_cert();
        Ok((config, schema))
    } else if target.contains('=') {
        let mut config = Config::from_ado_string(target).map_err(MssqlError::Mssql)?;
        config.trust_cert();
        Ok((config, DBO.to_string()))
    } else {
        Err(MssqlError::Target(quarb::target::Quoted::of(target)))
    }
}

/// The schema as a text literal of a statement.
fn literal(schema: &str) -> String {
    format!("N'{}'", schema.replace('\'', "''"))
}

/// A schema the mount names is one the database has tables in, else
/// it is refused, naming the ones it has: its tables would be none,
/// and the arbor empty without a word.
async fn schema_is_there(conn: &mut Conn, schema: &str) -> Result<(), MssqlError> {
    if schema == DBO {
        return Ok(());
    }
    let there: Vec<String> = conn
        .query(
            "SELECT DISTINCT table_schema FROM INFORMATION_SCHEMA.TABLES \
             WHERE table_type = 'BASE TABLE' ORDER BY table_schema",
            &[],
        )
        .await?
        .into_first_result()
        .await?
        .iter()
        .filter_map(|r| r.get::<&str, _>(0).map(str::to_string))
        .collect();
    match there.iter().any(|s| s == schema) {
        true => Ok(()),
        false => Err(MssqlError::Schema(format!(
            "schema={schema}: the database has no table in such a schema (its schemas: {})",
            there.join(", ")
        ))),
    }
}

async fn open(config: Config) -> Result<Conn, MssqlError> {
    let tcp = tokio::net::TcpStream::connect(config.get_addr()).await?;
    tcp.set_nodelay(true)?;
    Ok(Client::connect(config, tcp.compat_write()).await?)
}

/// A SQL Server database, exposed as an arbor.
pub struct MssqlAdapter {
    model: RelationalModel,
}

impl MssqlAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `crosslinks=order,customer`, written in the URL's query
    /// string): see [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Connect and introspect the `dbo` schema. Rows load
    /// lazily, per table on first touch.
    pub fn connect(target: &str) -> Result<Self, MssqlError> {
        Self::connect_impl(target, None)
    }

    /// [`connect`], with one table's fetch filtered by a WHERE
    /// clause (partial pushdown; the engine re-applies the
    /// predicates).
    pub fn connect_filtered(
        target: &str,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, MssqlError> {
        Self::connect_impl(target, Some((table.to_string(), where_sql.to_string())))
    }

    fn connect_impl(target: &str, filter: Option<(String, String)>) -> Result<Self, MssqlError> {
        let (config, schema) = parse_target(target)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (conn, specs, decodes) = rt.block_on(async {
            let mut conn = open(config).await?;
            schema_is_there(&mut conn, &schema).await?;
            let (specs, decodes) = introspect(&mut conn, &schema).await?;
            Ok::<_, MssqlError>((conn, specs, decodes))
        })?;
        // (the tables of the mount's schema, by name in each statement)
        let from = Rc::new(quote(&schema));
        let from2 = from.clone();
        let conn = Rc::new(RefCell::new(conn));
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let rt = Rc::new(rt);
        let (rt2, conn2) = (rt.clone(), conn.clone());
        let (rt3, conn3) = (rt.clone(), conn.clone());
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    let mut conn = conn.borrow_mut();
                    rt.block_on(fetch_rows(&mut conn, &from, spec, &decodes[t], w, k))
                        .map_err(|e| e.to_string())
                },
            ),
            filter,
            quote,
        )
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_counter(Box::new(move |_, spec| {
            let sql = format!("SELECT COUNT_BIG(*) FROM {from2}.{}", quote(&spec.name));
            let mut conn = conn3.borrow_mut();
            let rows = rt3
                .block_on(async {
                    conn.simple_query(sql.as_str())
                        .await?
                        .into_first_result()
                        .await
                })
                .map_err(|e| e.to_string())?;
            let n: i64 = rows
                .first()
                .and_then(|r| r.get::<i64, _>(0))
                .ok_or("no row count")?;
            Ok(n.max(0) as usize)
        }))
        // The catalog's row count (`sys.partitions`), exact for the
        // whole table and an upper bound under an equality.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let sql = format!(
                "SELECT SUM(p.rows) FROM sys.partitions p JOIN sys.tables t \
                 ON p.object_id = t.object_id WHERE t.name = N'{}' AND p.index_id IN (0, 1)",
                spec.name.replace('\'', "''")
            );
            let mut conn = conn2.borrow_mut();
            let rows = rt2
                .block_on(async {
                    conn.simple_query(sql.as_str())
                        .await?
                        .into_first_result()
                        .await
                })
                .map_err(|e| e.to_string())?;
            let n: i64 = rows
                .first()
                .and_then(|r| r.get::<i64, _>(0))
                .ok_or("no row count")?;
            Ok(quarb_relational::planner_estimate(
                n.max(0) as u64,
                None,
                equals.is_empty(),
            ))
        }));
        Ok(MssqlAdapter { model })
    }

    /// A human-readable locator: `/table/key` for rows.
    /// Surface a filtered fetch's error now (see
    /// `RelationalModel::prefetch`): the partial-pushdown caller
    /// falls back to the scan instead of answering empty.
    pub fn prefetch(&self, table: &str) -> Result<(), String> {
        self.model.prefetch(table)
    }

    /// Whether the filter set for `table` is declined, the table
    /// being read whole (see `RelationalModel::declines_filter`).
    pub fn declines_filter(&self, table: &str) -> Option<usize> {
        self.model.declines_filter(table)
    }

    pub fn locator(&self, node: NodeId) -> String {
        self.model.locator(node)
    }
}

/// The catalog: the spec of every table of the mount's schema, plus
/// each column's decode kind.
async fn introspect(
    conn: &mut Conn,
    schema: &str,
) -> Result<(Vec<TableSpec>, Vec<Vec<Decode>>), MssqlError> {
    let schema = literal(schema);
    let names: Vec<String> = conn
        .query(
            format!(
                "SELECT table_name FROM INFORMATION_SCHEMA.TABLES \
             WHERE table_schema = {schema} AND table_type = 'BASE TABLE' \
             ORDER BY table_name"
            ),
            &[],
        )
        .await?
        .into_first_result()
        .await?
        .iter()
        .filter_map(|r| r.get::<&str, _>(0).map(str::to_string))
        .collect();

    let mut specs = Vec::new();
    let mut all_decodes = Vec::new();
    for name in names {
        let cols = conn
            .query(
                format!(
                    "SELECT column_name, data_type \
                 FROM INFORMATION_SCHEMA.COLUMNS \
                 WHERE table_schema = {schema} AND table_name = @P1 \
                 ORDER BY ordinal_position"
                ),
                &[&name.as_str()],
            )
            .await?
            .into_first_result()
            .await?;
        let columns: Vec<String> = cols
            .iter()
            .filter_map(|r| r.get::<&str, _>(0).map(str::to_string))
            .collect();
        let decodes: Vec<Decode> = cols
            .iter()
            .map(|r| {
                r.get::<&str, _>(1)
                    .and_then(native_decode)
                    .unwrap_or(Decode::Text)
            })
            .collect();
        // the declared type (`nvarchar`, `int`, `bit`), the cells'
        // type trait
        let column_types: Vec<String> = cols
            .iter()
            .map(|r| r.get::<&str, _>(1).unwrap_or_default().to_string())
            .collect();

        // The primary key (single-column keys name the rows).
        let pk_rows = conn
            .query(
                format!(
                    "SELECT kcu.column_name \
                 FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
                 JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE kcu \
                   ON tc.constraint_name = kcu.constraint_name \
                  AND tc.table_schema = kcu.table_schema \
                  AND tc.table_name = kcu.table_name \
                 WHERE tc.table_schema = {schema} AND tc.table_name = @P1 \
                   AND tc.constraint_type = 'PRIMARY KEY' \
                 ORDER BY kcu.ordinal_position"
                ),
                &[&name.as_str()],
            )
            .await?
            .into_first_result()
            .await?;
        let pk = (pk_rows.len() == 1)
            .then(|| {
                let col = pk_rows[0].get::<&str, _>(0)?;
                columns.iter().position(|c| c == col)
            })
            .flatten();
        // (the declared primary key's columns, in the key's order:
        // the rows come by ordinal position)
        let key: Vec<usize> = pk_rows
            .iter()
            .filter_map(|r| {
                let col = r.get::<&str, _>(0)?;
                columns.iter().position(|c| c == col)
            })
            .collect();

        // Declared foreign keys from sys.foreign_key_columns, a row
        // a column of a key. A key of several columns declares no
        // reference (`quarb_relational::one_column_keys`, said here
        // in the query: the key's rows counted by its object id).
        let fk_rows = conn
            .query(
                format!(
                    "SELECT cp.name, tr.name, cr.name \
                 FROM sys.foreign_key_columns fkc \
                 JOIN sys.tables tp ON tp.object_id = fkc.parent_object_id \
                 JOIN sys.columns cp ON cp.object_id = fkc.parent_object_id \
                  AND cp.column_id = fkc.parent_column_id \
                 JOIN sys.tables tr ON tr.object_id = fkc.referenced_object_id \
                 JOIN sys.columns cr ON cr.object_id = fkc.referenced_object_id \
                  AND cr.column_id = fkc.referenced_column_id \
                 WHERE tp.name = @P1 AND schema_name(tp.schema_id) = {schema} \
                   AND (SELECT COUNT(*) FROM sys.foreign_key_columns k2 \
                        WHERE k2.constraint_object_id = fkc.constraint_object_id) = 1 \
                 ORDER BY fkc.constraint_object_id, fkc.constraint_column_id"
                ),
                &[&name.as_str()],
            )
            .await?
            .into_first_result()
            .await?;
        let mut fks = Vec::new();
        for r in &fk_rows {
            let (Some(from), Some(target), Some(to)) = (
                r.get::<&str, _>(0),
                r.get::<&str, _>(1),
                r.get::<&str, _>(2),
            ) else {
                continue;
            };
            if let Some(idx) = columns.iter().position(|c| c == from) {
                fks.push((idx, target.to_string(), to.to_string()));
            }
        }

        specs.push(TableSpec {
            name,
            columns,
            pk,
            key,
            fks,
            json_columns: Vec::new(),
            column_types,
        });
        all_decodes.push(decodes);
    }
    Ok((specs, all_decodes))
}

/// Stream one table's rows: native columns bare, the rest cast
/// to NVARCHAR; row order follows the key when one names rows.
async fn fetch_rows(
    conn: &mut Conn,
    from: &str,
    spec: &TableSpec,
    decodes: &[Decode],
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, MssqlError> {
    // a prefix: the first rows in the order the whole read uses
    let top = limit.map(|k| format!("TOP ({k}) ")).unwrap_or_default();
    let select: Vec<String> = spec
        .columns
        .iter()
        .zip(decodes)
        .map(|(c, d)| {
            let q = quote(c);
            match d {
                Decode::Text => format!("CAST({q} AS NVARCHAR(MAX)) AS {q}"),
                _ => q,
            }
        })
        .collect();
    let order = match spec.pk {
        Some(i) => format!(" ORDER BY {}", quote(&spec.columns[i])),
        None => String::new(),
    };
    let filter = match where_sql {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    };
    let rows = conn
        .query(
            format!(
                "SELECT {top}{} FROM {from}.{}{filter}{order}",
                select.join(", "),
                quote(&spec.name)
            ),
            &[],
        )
        .await?
        .into_first_result()
        .await?;
    Ok(rows
        .iter()
        .enumerate()
        .map(|(i, r)| RowSpec {
            rowid: Some(i as i64 + 1),
            values: (0..spec.columns.len())
                .map(|c| cell(r, c, decodes[c]))
                .collect(),
        })
        .collect())
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given (the
/// pushdown contract: row order must match document order).
pub fn raw_query(
    target: &str,
    sql: &str,
    order_table: Option<&str>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), MssqlError> {
    // Witness-JOIN plans carry a uniqueness obligation this
    // driver does not verify against its catalog; decline so the
    // caller falls back to the (sound) scan.
    if join_left.is_some() {
        return Err(MssqlError::Plan(
            "witness-JOIN uniqueness not verified by this driver".into(),
        ));
    }
    let (config, schema) = parse_target(target)?;
    // A plan names its tables bare, and the server finds a bare name
    // in the login's default schema: under another schema the
    // statement would read other tables, so the scan answers.
    if schema != DBO {
        return Err(MssqlError::Plan(format!(
            "the statement names its tables bare, and the mount reads the schema {schema}"
        )));
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut conn = open(config).await?;
        let sql = match order_table {
            Some(t) => {
                let (specs, _) = introspect(&mut conn, &schema).await?;
                let key = specs
                    .into_iter()
                    .find(|s| s.name == t)
                    .and_then(|s| s.pk.map(|i| s.columns[i].clone()));
                match key {
                    Some(k) => {
                        format!("{sql} ORDER BY {}.{}", quote(t), quote(&k))
                    }
                    None => sql.to_string(),
                }
            }
            None => sql.to_string(),
        };
        // --explain prints what ran: the ORDER BY key is a
        // catalog lookup made here, so the final statement
        // exists nowhere earlier.
        quarb_relational::record_executed(&sql);
        let rows = conn.query(sql, &[]).await?.into_first_result().await?;
        let cols: Vec<String> = rows
            .first()
            .map(|r| r.columns().iter().map(|c| c.name().to_string()).collect())
            .unwrap_or_default();
        let out = rows
            .iter()
            .map(|r| {
                (0..r.columns().len())
                    .map(|i| raw_cell(r, i))
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((cols, out))
    })
}

impl AstAdapter for MssqlAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_ast_adapter!(model);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_parse() {
        assert!(parse_target("mssql://sa:Passw0rd@localhost/music").is_ok());
        // the schema the mount reads: `dbo`, or the one it names
        let schema = |target: &str| parse_target(target).map(|(_, schema)| schema).ok();
        assert_eq!(
            schema("mssql://sa:Passw0rd@localhost/music").as_deref(),
            Some("dbo")
        );
        assert_eq!(
            schema("mssql://sa:Passw0rd@localhost/music?schema=archive").as_deref(),
            Some("archive")
        );
        assert_eq!(
            schema("Server=tcp:h,1433;User Id=sa;Password=x;Database=d").as_deref(),
            Some("dbo")
        );
        // an option the scheme does not take was read into the
        // database's name
        let refused = match parse_target("mssql://sa:Passw0rd@localhost/music?shema=archive") {
            Err(e) => e.to_string(),
            Ok(_) => panic!("taken"),
        };
        assert!(
            refused.contains("unknown option 'shema=': the target takes schema="),
            "{refused}"
        );
        assert_eq!(literal("o'brien"), "N'o''brien'");
        assert!(parse_target("mssql://sa:Passw0rd@db:14330/music").is_ok());
        assert!(parse_target("Server=tcp:h,1433;User Id=sa;Password=x;Database=d").is_ok());
        assert!(matches!(
            parse_target("mysql://x"),
            Err(MssqlError::Target(_))
        ));
        assert!(matches!(
            parse_target("mssql://nopass-host/db"),
            Err(MssqlError::Target(_))
        ));
    }

    #[test]
    fn identifiers_quote() {
        assert_eq!(quote("tracks"), "[tracks]");
        assert_eq!(quote("we]ird"), "[we]]ird]");
    }

    #[test]
    fn native_types_map() {
        assert!(matches!(native_decode("bit"), Some(Decode::Bool)));
        assert!(matches!(native_decode("bigint"), Some(Decode::BigInt)));
        assert!(matches!(native_decode("nvarchar"), Some(Decode::Text)));
        assert!(matches!(native_decode("varbinary"), Some(Decode::Bytes)));
        assert!(matches!(native_decode("image"), Some(Decode::Bytes)));
        assert!(native_decode("decimal").is_none());
        assert!(native_decode("datetime2").is_none());
    }
}
