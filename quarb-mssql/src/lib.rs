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

use quarb::{ArborAdapter, NodeId, Value};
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
        // The user and the password first, as every adapter parts a
        // login (`quarb::target::required_userinfo_of`): a password
        // may hold `@`, `?`, `/` or `:` of its own, and an `@` after
        // the host is an option's. (The options were cut off at the
        // first `?` of the whole target and the userinfo at the
        // first `@`: a password that held a `?` was refused as an
        // unknown option, its tail in the refusal's words, and one
        // that held an `@` did not connect. Then the userinfo was cut
        // at the LAST `@` of the whole target, the options with it:
        // `?schema=a@b` read the host and the database into the
        // password. The cloud review of 2026-12-18.)
        let (auth, rest) = quarb::target::required_userinfo_of(rest)
            .ok_or_else(|| MssqlError::Target(quarb::target::Quoted::of(target)))?;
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
        let hostpart = rest;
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
    /// The connection, the schema and the catalog the adapter was
    /// made of, for the door a session's cell asks over them
    /// ([`MssqlAdapter::door`]).
    rt: Rc<tokio::runtime::Runtime>,
    conn: Rc<RefCell<Conn>>,
    schema: String,
    catalog: Rc<Catalog>,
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
        let (conn, catalog) = rt.block_on(async {
            let mut conn = open(config).await?;
            schema_is_there(&mut conn, &schema).await?;
            let catalog = introspect(&mut conn, &schema).await?;
            Ok::<_, MssqlError>((conn, catalog))
        })?;
        Ok(Self::over(
            Rc::new(rt),
            Rc::new(RefCell::new(conn)),
            &schema,
            Rc::new(catalog),
            filter,
        ))
    }

    /// The adapter over the connection a plan's door holds, with the
    /// catalog the door read where it read one
    /// (`SQL-OPTIMIZATION.md`, section 7, item 2): a run that ended
    /// in the adapter connected a second time and read the catalog
    /// again.
    pub fn from_door(door: PlanDoor, filter: Option<(String, String)>) -> Result<Self, MssqlError> {
        let PlanDoor {
            rt,
            conn,
            schema,
            catalog,
        } = door;
        // (asked where the adapter connects itself, and here)
        rt.block_on(schema_is_there(&mut conn.borrow_mut(), &schema))?;
        let catalog = match catalog.into_inner() {
            Some(held) => held,
            None => {
                let read = rt.block_on(introspect(&mut conn.borrow_mut(), &schema))?;
                Rc::new(read)
            }
        };
        Ok(Self::over(rt, conn, &schema, catalog, filter))
    }

    /// The door of a session's cell, over the adapter that stands:
    /// its connection, and the catalog it read at the mount, so a
    /// plan's questions of the catalog are lookups and its statement
    /// goes over the session's own connection
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6).
    pub fn door(&self) -> PlanDoor {
        PlanDoor {
            rt: self.rt.clone(),
            conn: self.conn.clone(),
            schema: self.schema.clone(),
            catalog: std::cell::OnceCell::from(self.catalog.clone()),
        }
    }

    /// [`door`](Self::door) with no catalog held: its first question
    /// reads the database's catalog as it stands now, where a
    /// session asks whether the one it holds is stale.
    pub fn door_anew(&self) -> PlanDoor {
        PlanDoor {
            rt: self.rt.clone(),
            conn: self.conn.clone(),
            schema: self.schema.clone(),
            catalog: std::cell::OnceCell::new(),
        }
    }

    /// The relational model behind the adapter, on which a session
    /// sets a cell's prefilter (`RelationalModel::filter_listing`).
    pub fn model(&self) -> &RelationalModel {
        &self.model
    }

    /// The adapter over an open connection and its catalog.
    fn over(
        rt: Rc<tokio::runtime::Runtime>,
        conn: Rc<RefCell<Conn>>,
        schema: &str,
        catalog: Rc<Catalog>,
        filter: Option<(String, String)>,
    ) -> Self {
        let (door_rt, door_conn, door_catalog) = (rt.clone(), conn.clone(), catalog.clone());
        let specs = catalog.specs.clone();
        // (the tables of the mount's schema, by name in each statement)
        let from = Rc::new(quote(schema));
        let from2 = from.clone();
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let (rt2, conn2) = (rt.clone(), conn.clone());
        let (rt3, conn3) = (rt.clone(), conn.clone());
        let (rt4, conn4) = (rt.clone(), conn.clone());
        let decodes = catalog.clone();
        let streamed_decodes = catalog;
        let streamed_from = from.clone();
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    let mut conn = conn.borrow_mut();
                    rt.block_on(fetch_rows(
                        &mut conn,
                        &from,
                        spec,
                        &decodes.decodes[t],
                        w,
                        k,
                    ))
                    .map_err(|e| e.to_string())
                },
            ),
            filter,
            quote,
        )
        // A whole read hands its rows over as the server sends them:
        // no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |t, spec, sink| {
            let mut conn = conn4.borrow_mut();
            rt4.block_on(stream_rows(
                &mut conn,
                &streamed_from,
                spec,
                &streamed_decodes.decodes[t],
                None,
                None,
                sink,
            ))
            .map_err(|e| e.to_string())
        }))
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
        MssqlAdapter {
            model,
            rt: door_rt,
            conn: door_conn,
            schema: schema.to_string(),
            catalog: door_catalog,
        }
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
///
/// Read set-based: four statements for the whole schema in one
/// batch, whatever the number of its tables. It was one statement
/// for the tables' names and then three for every table
/// (`SQL-OPTIMIZATION.md`, section 5.1, read there in source and
/// measured on PostgreSQL: 1 + 3T statements, each awaited before the
/// next). The statements read the views the loop read, with the
/// table's name selected in place of the test on it, so the tables
/// listed, their columns and their keys are the same.
async fn introspect(conn: &mut Conn, schema: &str) -> Result<Catalog, MssqlError> {
    let schema = literal(schema);
    // Four result sets of one batch: the base tables; every column
    // with its type (the view lists a view's columns too: a table
    // that is no base table is left out below); the primary keys (a
    // key of one column names the rows); and the declared foreign
    // keys from sys.foreign_key_columns, a row a column of a key. A
    // key of several columns declares no reference
    // (`quarb_relational::one_column_keys`, said here in the query:
    // the key's rows counted by its object id).
    let batch = format!(
        "SELECT table_name FROM INFORMATION_SCHEMA.TABLES \
         WHERE table_schema = {schema} AND table_type = 'BASE TABLE' \
         ORDER BY table_name; \
         SELECT table_name, column_name, data_type \
         FROM INFORMATION_SCHEMA.COLUMNS \
         WHERE table_schema = {schema} \
         ORDER BY table_name, ordinal_position; \
         SELECT tc.table_name, kcu.column_name \
         FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
         JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE kcu \
           ON tc.constraint_name = kcu.constraint_name \
          AND tc.table_schema = kcu.table_schema \
          AND tc.table_name = kcu.table_name \
         WHERE tc.table_schema = {schema} \
           AND tc.constraint_type = 'PRIMARY KEY' \
         ORDER BY tc.table_name, kcu.ordinal_position; \
         SELECT tp.name, cp.name, tr.name, cr.name \
         FROM sys.foreign_key_columns fkc \
         JOIN sys.tables tp ON tp.object_id = fkc.parent_object_id \
         JOIN sys.columns cp ON cp.object_id = fkc.parent_object_id \
          AND cp.column_id = fkc.parent_column_id \
         JOIN sys.tables tr ON tr.object_id = fkc.referenced_object_id \
         JOIN sys.columns cr ON cr.object_id = fkc.referenced_object_id \
          AND cr.column_id = fkc.referenced_column_id \
         WHERE schema_name(tp.schema_id) = {schema} \
           AND (SELECT COUNT(*) FROM sys.foreign_key_columns k2 \
                WHERE k2.constraint_object_id = fkc.constraint_object_id) = 1 \
         ORDER BY tp.name, fkc.constraint_object_id, fkc.constraint_column_id"
    );
    let mut sets = conn.query(batch, &[]).await?.into_results().await?;
    // (a batch answers a set a statement, in their order; one that
    // is missing reads as empty)
    sets.resize_with(4, Vec::new);
    let text = |r: &tiberius::Row, i: usize| r.get::<&str, _>(i).map(str::to_string);
    let names: Vec<String> = sets[0].iter().filter_map(|r| text(r, 0)).collect();
    let at: std::collections::HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    let place = |r: &tiberius::Row| r.get::<&str, _>(0).and_then(|t| at.get(t).copied());
    // each table's rows of the three answers, in the answers' order
    let mut cols_of: Vec<Vec<(String, String)>> = vec![Vec::new(); names.len()];
    for r in &sets[1] {
        if let (Some(t), Some(column)) = (place(r), text(r, 1)) {
            cols_of[t].push((column, text(r, 2).unwrap_or_default()));
        }
    }
    let mut pk_of: Vec<Vec<String>> = vec![Vec::new(); names.len()];
    for r in &sets[2] {
        if let (Some(t), Some(column)) = (place(r), text(r, 1)) {
            pk_of[t].push(column);
        }
    }
    let mut fk_of: Vec<Vec<(String, String, String)>> = vec![Vec::new(); names.len()];
    for r in &sets[3] {
        if let (Some(t), Some(from), Some(target), Some(to)) =
            (place(r), text(r, 1), text(r, 2), text(r, 3))
        {
            fk_of[t].push((from, target, to));
        }
    }

    let mut specs = Vec::with_capacity(names.len());
    let mut all_decodes = Vec::with_capacity(names.len());
    for (t, name) in names.iter().enumerate() {
        let cols = &cols_of[t];
        let columns: Vec<String> = cols.iter().map(|(c, _)| c.clone()).collect();
        let decodes: Vec<Decode> = cols
            .iter()
            .map(|(_, data_type)| native_decode(data_type).unwrap_or(Decode::Text))
            .collect();
        // the declared type (`nvarchar`, `int`, `bit`), the cells'
        // type trait
        let column_types: Vec<String> = cols.iter().map(|(_, t)| t.clone()).collect();

        // The primary key (single-column keys name the rows).
        let pk_cols = &pk_of[t];
        let pk = (pk_cols.len() == 1)
            .then(|| columns.iter().position(|c| *c == pk_cols[0]))
            .flatten();
        // (the declared primary key's columns, in the key's order:
        // the rows come by ordinal position)
        let key: Vec<usize> = pk_cols
            .iter()
            .filter_map(|col| columns.iter().position(|c| c == col))
            .collect();

        let mut fks = Vec::new();
        for (from, target, to) in &fk_of[t] {
            if let Some(idx) = columns.iter().position(|c| c == from) {
                fks.push((idx, target.clone(), to.clone()));
            }
        }

        specs.push(TableSpec {
            name: name.clone(),
            columns,
            pk,
            key,
            fks,
            json_columns: Vec::new(),
            column_types,
            stored: None,
        });
        all_decodes.push(decodes);
    }
    Ok(Catalog {
        specs,
        decodes: all_decodes,
    })
}

/// The catalog of the mount's schema as one reading of it holds it
/// ([`introspect`]): the tables' specs, whose column types are the
/// declared ones, and beside each column how its cells decode. The
/// adapter is made of it, and a plan's door answers its questions
/// from it once it is held.
pub struct Catalog {
    specs: Vec<TableSpec>,
    decodes: Vec<Vec<Decode>>,
}

/// Whether a plan may take a column of this declared type for
/// numeric.
fn numeric_type(data_type: &str) -> bool {
    matches!(
        data_type,
        "tinyint"
            | "smallint"
            | "int"
            | "bigint"
            | "real"
            | "float"
            | "decimal"
            | "numeric"
            | "money"
            | "smallmoney"
    )
}

impl Catalog {
    /// The facts of every column of `tables`, each a table the arbor
    /// lists under that very spelling: what the door's statement
    /// over the same views answers ([`column_catalog_on`]). No column
    /// is declared JSON here, and no text compares as the engine
    /// reads it (the database's collation decides).
    fn facts_of(&self, tables: &[&str]) -> Vec<(String, bool, bool, bool)> {
        let mut out = Vec::new();
        for table in tables {
            let Some(spec) = self.specs.iter().find(|s| s.name == *table) else {
                continue;
            };
            for (name, data_type) in spec.columns.iter().zip(&spec.column_types) {
                out.push((name.clone(), numeric_type(data_type), false, false));
            }
        }
        out
    }
}

/// One table's rows as a vector: native columns bare, the rest cast
/// to NVARCHAR; row order follows the key when one names rows.
async fn fetch_rows(
    conn: &mut Conn,
    from: &str,
    spec: &TableSpec,
    decodes: &[Decode],
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, MssqlError> {
    let mut out = Vec::new();
    stream_rows(conn, from, spec, decodes, where_sql, limit, &mut |r| {
        out.push(r)
    })
    .await?;
    Ok(out)
}

/// The same rows handed over one at a time, in the same order, as
/// the server sends them. (The whole result was gathered in the
/// driver's rows first, and a vector of the model's made of it.)
async fn stream_rows(
    conn: &mut Conn,
    from: &str,
    spec: &TableSpec,
    decodes: &[Decode],
    where_sql: Option<&str>,
    limit: Option<usize>,
    sink: &mut dyn FnMut(RowSpec),
) -> Result<(), MssqlError> {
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
    let mut stream = conn
        .query(
            format!(
                "SELECT {top}{} FROM {from}.{}{filter}{order}",
                select.join(", "),
                quote(&spec.name)
            ),
            &[],
        )
        .await?;
    let mut i = 0i64;
    // (the statement is one SELECT: its one result's rows)
    while let Some(item) = futures_util::TryStreamExt::try_next(&mut stream).await? {
        let tiberius::QueryItem::Row(r) = item else {
            continue;
        };
        i += 1;
        sink(RowSpec {
            rowid: Some(i),
            values: (0..spec.columns.len())
                .map(|c| cell(&r, c, decodes[c]))
                .collect(),
        });
    }
    Ok(())
}

/// The catalog for a pushed plan's column-type assumptions
/// (`quarb_sql::ColumnTypes::hold`): every column of `tables`, with
/// whether its type is numeric. A plan was run here with nothing
/// asked first: a column the query spells in another case was found
/// by the server, which resolves a name by its collation, where the
/// scan finds no such property, and a number compared with a text
/// column was converted the server's way.
///
/// No column is declared json (SQL Server 2022 has no such type),
/// and none compares its text exactly: the server compares by the
/// column's collation, case, accents and trailing spaces its own
/// way, so a plan that leans on a text's identity (a group, a join
/// on a text key) is not the scan's.
pub fn column_catalog(
    target: &str,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, MssqlError> {
    PlanDoor::connect(target)?.column_catalog(tables)
}

/// [`column_catalog`], over a connection that is open.
async fn column_catalog_on(
    conn: &mut Conn,
    schema: &str,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, MssqlError> {
    let schema = literal(schema);
    let mut catalog = Vec::new();
    for table in tables {
        // The table as the arbor lists it: a base table of the
        // mount's schema, under this very spelling (the catalog
        // compares a name by the database's collation, without
        // regard to case by default, and lists a view's columns
        // too; the scan lists base tables and finds a name exactly).
        let cols = conn
            .query(
                format!(
                    "SELECT c.column_name, c.data_type, c.table_name \
                     FROM INFORMATION_SCHEMA.COLUMNS c \
                     JOIN INFORMATION_SCHEMA.TABLES t \
                       ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
                     WHERE c.table_schema = {schema} AND c.table_name = @P1 \
                       AND t.table_type = 'BASE TABLE' \
                     ORDER BY c.ordinal_position"
                ),
                &[table],
            )
            .await?
            .into_first_result()
            .await?;
        for r in &cols {
            if r.get::<&str, _>(2) != Some(*table) {
                continue;
            }
            let Some(name) = r.get::<&str, _>(0) else {
                continue;
            };
            let numeric = numeric_type(r.get::<&str, _>(1).unwrap_or_default());
            catalog.push((name.to_string(), numeric, false, false));
        }
    }
    Ok(catalog)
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
    // (what the door declines, it declines before a connection)
    declined(&parse_target(target)?.1, join_left)?;
    PlanDoor::connect(target)?.raw_query(sql, order_table, join_left)
}

/// What this driver declines of a plan before asking the server.
fn declined(schema: &str, join_left: Option<(&str, &[String])>) -> Result<(), MssqlError> {
    // Witness-JOIN plans carry a uniqueness obligation this
    // driver does not verify against its catalog; decline so the
    // caller falls back to the (sound) scan.
    if join_left.is_some() {
        return Err(MssqlError::Plan(
            "witness-JOIN uniqueness not verified by this driver".into(),
        ));
    }
    // A plan names its tables bare, and the server finds a bare name
    // in the login's default schema: under another schema the
    // statement would read other tables, so the scan answers.
    if schema != DBO {
        return Err(MssqlError::Plan(format!(
            "the statement names its tables bare, and the mount reads the schema {schema}"
        )));
    }
    Ok(())
}

/// [`raw_query`], over a connection that is open. `specs` are the
/// tables' specs as the door holds them, where the plan's order asks
/// for a key.
async fn raw_query_on(
    conn: &mut Conn,
    specs: Option<&[TableSpec]>,
    sql: &str,
    order_table: Option<&str>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), MssqlError> {
    let sql = match (order_table, specs) {
        (Some(t), Some(specs)) => {
            let key = specs
                .iter()
                .find(|s| s.name == t)
                .and_then(|s| s.pk.map(|i| s.columns[i].clone()));
            match key {
                Some(k) => {
                    format!("{sql} ORDER BY {}.{}", quote(t), quote(&k))
                }
                None => sql.to_string(),
            }
        }
        _ => sql.to_string(),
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
}

/// One connection for the length of a plan: the catalog its column
/// types are held against and the statement itself are asked over
/// it, as the other servers' doors have it. ([`column_catalog`] and
/// [`raw_query`] are this door opened for one question.)
pub struct PlanDoor {
    rt: Rc<tokio::runtime::Runtime>,
    conn: Rc<RefCell<Conn>>,
    schema: String,
    catalog: std::cell::OnceCell<Rc<Catalog>>,
}

impl PlanDoor {
    /// Connect. `target` is as [`MssqlAdapter::connect`] takes it.
    pub fn connect(target: &str) -> Result<Self, MssqlError> {
        let (config, schema) = parse_target(target)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let conn = rt.block_on(open(config))?;
        Ok(PlanDoor {
            rt: Rc::new(rt),
            conn: Rc::new(RefCell::new(conn)),
            schema,
            catalog: std::cell::OnceCell::new(),
        })
    }

    /// The schema's catalog, read at the first question that needs
    /// it and kept ([`introspect`]). (A plan in a table's key order
    /// read it at every statement.)
    fn catalog(&self) -> Result<&Catalog, MssqlError> {
        if self.catalog.get().is_none() {
            let read = self
                .rt
                .block_on(introspect(&mut self.conn.borrow_mut(), &self.schema))?;
            let _ = self.catalog.set(Rc::new(read));
        }
        Ok(self
            .catalog
            .get()
            .expect("the catalog was just read")
            .as_ref())
    }

    /// The columns of `table` as the door's catalog lists them, in
    /// the catalog's order; none where it lists no such table. Read
    /// as the adapter reads its own, so that a session holds the two
    /// lists against each other.
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, MssqlError> {
        let specs = &self.catalog()?.specs;
        Ok(specs
            .iter()
            .find(|s| s.name == table)
            .map(|s| s.columns.clone())
            .unwrap_or_default())
    }

    /// Read the catalog now, where the run will need it whole: a
    /// plan in a table's key order, and every run that ends in the
    /// adapter ([`MssqlAdapter::from_door`]). The door's later
    /// questions are then lookups in it.
    pub fn hold_catalog(&self) -> Result<(), MssqlError> {
        self.catalog().map(|_| ())
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    /// None under a schema other than the login's default: the
    /// statement names the far table bare, and the server finds a
    /// bare name in the default schema.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, MssqlError> {
        if self.schema != DBO {
            return Ok(None);
        }
        let specs = &self.catalog()?.specs;
        Ok(quarb_relational::reference_target(specs, table, column))
    }

    /// For the prefilter of a `top` or `bottom` that answers rows
    /// (`quarb_sql::top_rows_where`): the key column of `table` as
    /// the door's statements write it, quoted, where a single column
    /// is its key and the scan reads `column` as a number, with the
    /// database's test that such a number is nan where the column
    /// may hold one (`{}` for the column). The database's order of
    /// the column is then the engine's. A decimal is read as its
    /// text, which the command orders as a text: no key is answered
    /// for one.
    /// SQL Server keeps no nan. None under a schema other than the
    /// login's default: such a condition names the table bare in a
    /// subquery, and the server finds a bare name in the default
    /// schema.
    /// With no column, for a cut of the first or the last rows
    /// (`quarb_sql::head_rows_where`): the key alone, whose order is
    /// the table's whatever its type.
    pub fn top_rows_key(
        &self,
        table: &str,
        column: Option<&str>,
    ) -> Result<Option<(String, Option<&'static str>)>, MssqlError> {
        if self.schema != DBO {
            return Ok(None);
        }
        let catalog = self.catalog()?;
        let Some(t) = catalog.specs.iter().position(|s| s.name == table) else {
            return Ok(None);
        };
        let spec = &catalog.specs[t];
        let number = column.is_none_or(|column| {
            spec.columns
                .iter()
                .position(|c| c == column)
                .is_some_and(|i| {
                    matches!(
                        catalog.decodes[t][i],
                        Decode::TinyInt
                            | Decode::SmallInt
                            | Decode::Int
                            | Decode::BigInt
                            | Decode::Real
                            | Decode::Float
                    )
                })
        });
        let key = spec
            .pk
            .filter(|_| number)
            .map(|pk| quote(&spec.columns[pk]));
        Ok(key.map(|key| (key, None)))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// From the catalog the door holds, where it holds one; else one
    /// statement a table of the plan, which is all an unordered
    /// aggregate of a one-shot run asks of the catalog.
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, MssqlError> {
        match self.catalog.get() {
            Some(held) => Ok(held.facts_of(tables)),
            None => self.rt.block_on(column_catalog_on(
                &mut self.conn.borrow_mut(),
                &self.schema,
                tables,
            )),
        }
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order_table: Option<&str>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), MssqlError> {
        declined(&self.schema, join_left)?;
        let specs = match order_table {
            Some(_) => Some(self.catalog()?.specs.as_slice()),
            None => None,
        };
        self.rt.block_on(raw_query_on(
            &mut self.conn.borrow_mut(),
            specs,
            sql,
            order_table,
        ))
    }
}

impl ArborAdapter for MssqlAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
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
        // an `@` in an option is the option's
        let (config, schema) = parse_target("mssql://sa:pw@h/db?schema=a@b").unwrap();
        assert_eq!(
            (config.get_addr().as_str(), schema.as_str()),
            ("h:1433", "a@b")
        );
        // a password that holds `@`, `?` or `/`
        for held in ["p@w", "p?w", "p/w", "123/45"] {
            let (config, _) = parse_target(&format!("mssql://sa:{held}@h:14330/db")).unwrap();
            assert_eq!(config.get_addr(), "h:14330", "{held}");
        }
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

    /// A password holds what it holds: `?`, `@`, `/`, `:`. It ends
    /// at the last `@`, the options open after it, and no refusal of
    /// the target prints a letter of it. (`mssql://sa:top?tail@h/db`
    /// was refused as "unknown option 'tail@h/db='" in 0.79.0, and a
    /// password with an `@` did not connect.)
    #[test]
    fn a_password_holds_what_it_holds() {
        let schema = |target: &str| parse_target(target).map(|(_, schema)| schema).ok();
        for target in [
            "mssql://sa:Made?Up7@127.0.0.1:1/db",
            "mssql://sa:Made@Up7@127.0.0.1:1/db",
            "mssql://sa:Made/Up7@127.0.0.1:1/db",
            "mssql://sa:Made:Up7@127.0.0.1:1/db",
        ] {
            assert_eq!(schema(target).as_deref(), Some("dbo"), "{target}");
        }
        assert_eq!(
            schema("mssql://sa:Made?Up7@127.0.0.1:1/db?schema=archive").as_deref(),
            Some("archive")
        );
        // refused for an option it does not take, or for its shape:
        // the words hold nothing of the password
        for target in [
            "mssql://sa:Made?Up7@127.0.0.1:1/db?shema=archive",
            "mssql://sa:Made?Up7@127.0.0.1:port/db",
        ] {
            let refused = match parse_target(target) {
                Err(e) => e.to_string(),
                Ok(_) => panic!("taken: {target}"),
            };
            assert!(
                !refused.contains("Made") && !refused.contains("Up7"),
                "{refused}"
            );
        }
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
