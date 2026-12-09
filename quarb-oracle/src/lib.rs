//! Oracle Database adapter for the Quarb query engine.
//!
//! A catalog driver over the shared relational model
//! (`quarb-relational`): it connects with the `oracle` crate
//! (ODPI-C underneath — synchronous, so no internal runtime; the
//! Oracle client library loads dynamically at connect),
//! introspects the connected user's schema through the `USER_*`
//! data-dictionary views — tables, columns with types and
//! scales, primary keys, and foreign keys of one column
//! (`user_cons_columns` joined position-to-position; a key of
//! several columns declares no reference) — and supplies rows
//! lazily, per table on first touch.
//!
//! Type mapping: `NUMBER(p,0)` arrives as integers,
//! `BINARY_FLOAT`/`BINARY_DOUBLE` as floats, the character
//! family (`VARCHAR2`, `NVARCHAR2`, `CHAR`, `NCHAR`, `CLOB`) as
//! text; `DATE` and `TIMESTAMP` columns are selected with an
//! ISO-8601 `TO_CHAR`, where Quarb's temporal reading takes
//! over; unscaled `NUMBER` and everything else go through a
//! plain `TO_CHAR`, the numeric-reading posture of the other
//! drivers. `BLOB` and `RAW` arrive as bytes. `LONG`, `LONG RAW`
//! and `BFILE` select as SQL `NULL` rather than break the table.
//! SQL `NULL` is null.
//!
//! The arbor mapping and the foreign-key reference machinery
//! (`-->` chains, `->`/`<-` crosslinks, `<--` reverse resolution)
//! are documented on the shared model. The adapter sends queries,
//! with one exception: where a plan or a budget is asked for
//! (`--plan`, `--budget`), it asks the optimizer for an estimate
//! with `EXPLAIN PLAN FOR`, a statement that fills `PLAN_TABLE`.
//!
//! **Target**: `oracle://USER:PASS@HOST[:PORT]/SERVICE` (port
//! defaults to 1521), or any Easy Connect / TNS string via
//! `USER:PASS@CONNECT_STRING`.

use quarb::{AstAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use std::cell::RefCell;
use std::rc::Rc;

/// An error connecting to or loading a database.
#[derive(Debug, thiserror::Error)]
pub enum OracleError {
    #[error("oracle: {0}")]
    Oracle(#[from] oracle::Error),
    #[error("oracle target: {0} (expected oracle://USER:PASS@HOST[:PORT]/SERVICE)")]
    Target(quarb::target::Quoted),
    #[error("{0}")]
    Plan(String),
}

/// How a column decodes, from its dictionary type and scale.
#[derive(Clone, Copy, PartialEq)]
enum Decode {
    Int,
    Float,
    Text,
    /// DATE / TIMESTAMP, selected with an ISO-8601 TO_CHAR.
    DateIso,
    /// TIMESTAMP WITH TIME ZONE, ISO with offset.
    DateIsoTz,
    /// `BLOB` and `RAW`: the bytes as they are (spec: Bytes; the
    /// user's ruling of 2026-12-05, AS102: bytes on every driver,
    /// where a `BLOB` read as null and a `RAW` as its hex text).
    Bytes,
    /// Unrepresentable (LONG, LONG RAW, BFILE): selected as NULL.
    Skip,
}

fn decode_of(data_type: &str, scale: Option<i32>) -> Decode {
    match data_type {
        "NUMBER" | "FLOAT" => match scale {
            Some(0) => Decode::Int,
            // Unspecified or fractional scale: TO_CHAR, and
            // Quarb's numeric reading takes over.
            _ => Decode::Text,
        },
        "BINARY_FLOAT" | "BINARY_DOUBLE" => Decode::Float,
        "VARCHAR2" | "NVARCHAR2" | "CHAR" | "NCHAR" | "CLOB" | "NCLOB" => Decode::Text,
        "DATE" => Decode::DateIso,
        t if t.starts_with("TIMESTAMP") && t.contains("TIME ZONE") => Decode::DateIsoTz,
        t if t.starts_with("TIMESTAMP") => Decode::DateIso,
        "INTERVAL" => Decode::Text,
        t if t.starts_with("INTERVAL") => Decode::Text,
        "BLOB" | "RAW" => Decode::Bytes,
        "LONG" | "LONG RAW" | "BFILE" => Decode::Skip,
        _ => Decode::Text,
    }
}

/// Quote an identifier: double quotes, `"` doubled. Dictionary
/// names come back uppercase and quoting preserves them exactly.
fn quote(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// The select expression for a column under its decode.
fn select_expr(col: &str, d: Decode) -> String {
    let q = quote(col);
    match d {
        Decode::Int | Decode::Float | Decode::Bytes => q.clone(),
        Decode::Text => format!("TO_CHAR({q}) AS {q}"),
        Decode::DateIso => {
            format!("TO_CHAR({q}, 'YYYY-MM-DD\"T\"HH24:MI:SS.FF3') AS {q}")
        }
        Decode::DateIsoTz => {
            format!("TO_CHAR({q}, 'YYYY-MM-DD\"T\"HH24:MI:SS.FF3TZH:TZM') AS {q}")
        }
        Decode::Skip => format!("NULL AS {q}"),
    }
}

fn cell(row: &oracle::Row, i: usize, d: Decode) -> Value {
    match d {
        Decode::Int => row
            .get::<usize, Option<i64>>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Int),
        Decode::Float => row
            .get::<usize, Option<f64>>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Float),
        Decode::Skip => Value::Null,
        Decode::Bytes => row
            .get::<usize, Option<Vec<u8>>>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::bin),
        _ => row
            .get::<usize, Option<String>>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Str),
    }
}

/// A `DATE` TO_CHAR without fractional seconds (plain DATE has
/// none; asking for `.FF3` on DATE errors).
fn date_expr(col: &str) -> String {
    let q = quote(col);
    format!("TO_CHAR({q}, 'YYYY-MM-DD\"T\"HH24:MI:SS') AS {q}")
}

/// Parse the target into (user, pass, connect string).
fn parse_target(target: &str) -> Result<(String, String, String), OracleError> {
    let rest = target
        .strip_prefix("oracle://")
        .ok_or_else(|| OracleError::Target(quarb::target::Quoted::of(target)))?;
    let (auth, hostpart) = rest
        .split_once('@')
        .ok_or_else(|| OracleError::Target(quarb::target::Quoted::of(target)))?;
    let (user, pass) = auth
        .split_once(':')
        .ok_or_else(|| OracleError::Target(quarb::target::Quoted::of(target)))?;
    // A host/service pair becomes an Easy Connect string; any
    // other shape (already //…, or a TNS alias) passes through.
    let connect = if let Some((host, service)) = hostpart.split_once('/') {
        if hostpart.starts_with("//") {
            hostpart.to_string()
        } else {
            format!("//{host}/{service}")
        }
    } else {
        hostpart.to_string()
    };
    Ok((user.to_string(), pass.to_string(), connect))
}

/// An Oracle schema, exposed as an arbor.
pub struct OracleAdapter {
    model: RelationalModel,
}

impl OracleAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `crosslinks=order,customer`, written in the URL's query
    /// string): see [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Connect and introspect the connected user's tables. Rows
    /// load lazily, per table on first touch.
    pub fn connect(target: &str) -> Result<Self, OracleError> {
        Self::connect_impl(target, None)
    }

    /// [`connect`], with one table's fetch filtered by a WHERE
    /// clause (partial pushdown; the engine re-applies the
    /// predicates).
    pub fn connect_filtered(
        target: &str,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, OracleError> {
        Self::connect_impl(target, Some((table.to_string(), where_sql.to_string())))
    }

    fn connect_impl(target: &str, filter: Option<(String, String)>) -> Result<Self, OracleError> {
        let (user, pass, connect) = parse_target(target)?;
        let conn = oracle::Connection::connect(&user, &pass, &connect)?;
        let (specs, decodes) = introspect(&conn)?;
        let conn = Rc::new(RefCell::new(conn));
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let conn2 = conn.clone();
        let conn3 = conn.clone();
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    let conn = conn.borrow_mut();
                    fetch_rows(&conn, spec, &decodes[t], w, k).map_err(|e| e.to_string())
                },
            ),
            filter,
            quote,
        )
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_counter(Box::new(move |_, spec| {
            let conn = conn3.borrow_mut();
            let n: i64 = conn
                .query_row_as::<i64>(&format!("SELECT count(*) FROM {}", quote(&spec.name)), &[])
                .map_err(|e| e.to_string())?;
            Ok(n.max(0) as usize)
        }))
        // The optimizer's estimate: `EXPLAIN PLAN` fills PLAN_TABLE
        // with the rows and bytes it expects for the statement.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let conn = conn2.borrow_mut();
            let sql = format!(
                "EXPLAIN PLAN FOR SELECT * FROM {}{}",
                quote(&spec.name),
                quarb_relational::where_suffix(spec, equals, quote)
            );
            conn.execute(&sql, &[]).map_err(|e| e.to_string())?;
            let row = conn
                .query_row(
                    "SELECT CARDINALITY, BYTES FROM PLAN_TABLE WHERE ID = 0",
                    &[],
                )
                .map_err(|e| e.to_string())?;
            let rows: i64 = row.get(0).map_err(|e| e.to_string())?;
            let bytes: i64 = row.get(1).map_err(|e| e.to_string())?;
            Ok(quarb::Estimate {
                nodes: (0, rows.max(0) as u64),
                bytes: Some((0, bytes.max(0) as u64)),
                requests: Some(1),
                latency: quarb::Latency::Remote,
                confidence: quarb::Confidence::Guess,
            })
        }));
        Ok(OracleAdapter { model })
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

/// The catalog: every table the connected user owns, plus each
/// column's decode kind (DATE tracked apart from TIMESTAMP so
/// its TO_CHAR omits fractional seconds).
#[allow(clippy::type_complexity)]
fn introspect(
    conn: &oracle::Connection,
) -> Result<(Vec<TableSpec>, Vec<Vec<(Decode, bool)>>), OracleError> {
    let mut names = Vec::new();
    for r in conn.query(
        "SELECT table_name FROM user_tables ORDER BY table_name",
        &[],
    )? {
        names.push(r?.get::<usize, String>(0)?);
    }

    let mut specs = Vec::new();
    let mut all_decodes = Vec::new();
    for name in names {
        let mut columns = Vec::new();
        let mut decodes = Vec::new();
        let mut column_types = Vec::new();
        for r in conn.query(
            "SELECT column_name, data_type, data_scale \
             FROM user_tab_columns WHERE table_name = :1 \
             ORDER BY column_id",
            &[&name],
        )? {
            let r = r?;
            let col: String = r.get(0)?;
            let dt: String = r.get(1)?;
            let scale: Option<i32> = r.get(2)?;
            columns.push(col);
            decodes.push((decode_of(&dt, scale), dt == "DATE"));
            // the declared type (`VARCHAR2`, `NUMBER`, `DATE`), the
            // cells' type trait
            column_types.push(dt);
        }

        let mut pk_cols = Vec::new();
        for r in conn.query(
            "SELECT cols.column_name \
             FROM user_constraints cons \
             JOIN user_cons_columns cols \
               ON cons.constraint_name = cols.constraint_name \
             WHERE cons.constraint_type = 'P' AND cons.table_name = :1 \
             ORDER BY cols.position",
            &[&name],
        )? {
            pk_cols.push(r?.get::<usize, String>(0)?);
        }
        let pk = (pk_cols.len() == 1)
            .then(|| columns.iter().position(|c| *c == pk_cols[0]))
            .flatten();
        // (the declared primary key's columns, in the key's order:
        // the rows come by their position in the key)
        let key: Vec<usize> = pk_cols
            .iter()
            .filter_map(|col| columns.iter().position(|c| c == col))
            .collect();

        // The declared foreign keys: a row a column of a key, with
        // the key's name beside it. A key of several columns declares
        // no reference (`quarb_relational::one_column_keys`; the
        // user's ruling of 2026-11-29, "R1 now", which this adapter
        // had not taken: each column of such a key was a reference of
        // its own and answered a row of the target by a part of its
        // key, a wrong row, in silence; lang's reading of 2026-12-05).
        let mut key_rows: Vec<(String, (String, String, String))> = Vec::new();
        for r in conn.query(
            "SELECT a.column_name, c_pk.table_name, b.column_name, c.constraint_name \
             FROM user_constraints c \
             JOIN user_cons_columns a \
               ON c.constraint_name = a.constraint_name \
             JOIN user_constraints c_pk \
               ON c.r_constraint_name = c_pk.constraint_name \
             JOIN user_cons_columns b \
               ON c_pk.constraint_name = b.constraint_name \
              AND b.position = a.position \
             WHERE c.constraint_type = 'R' AND c.table_name = :1 \
             ORDER BY c.constraint_name, a.position",
            &[&name],
        )? {
            let r = r?;
            let from: String = r.get(0)?;
            let target: String = r.get(1)?;
            let to: String = r.get(2)?;
            let key: String = r.get(3)?;
            key_rows.push((key, (from, target, to)));
        }
        let mut fks = Vec::new();
        for (from, target, to) in quarb_relational::one_column_keys(key_rows) {
            if let Some(idx) = columns.iter().position(|c| *c == from) {
                fks.push((idx, target, to));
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

/// Stream one table's rows; row order follows the key when one
/// names rows.
fn fetch_rows(
    conn: &oracle::Connection,
    spec: &TableSpec,
    decodes: &[(Decode, bool)],
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, OracleError> {
    // a prefix: the first rows in the order the whole read uses
    let cut = limit
        .map(|k| format!(" FETCH FIRST {k} ROWS ONLY"))
        .unwrap_or_default();
    let select: Vec<String> = spec
        .columns
        .iter()
        .zip(decodes)
        .map(|(c, (d, is_date))| match (d, is_date) {
            (Decode::DateIso, true) => date_expr(c),
            _ => select_expr(c, *d),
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
    let sql = format!(
        "SELECT {} FROM {}{filter}{order}{cut}",
        select.join(", "),
        quote(&spec.name)
    );
    let mut out = Vec::new();
    for (i, r) in conn.query(&sql, &[])?.enumerate() {
        let r = r?;
        out.push(RowSpec {
            rowid: Some(i as i64 + 1),
            values: (0..spec.columns.len())
                .map(|c| cell(&r, c, decodes[c].0))
                .collect(),
        });
    }
    Ok(out)
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given.
pub fn raw_query(
    target: &str,
    sql: &str,
    order_table: Option<&str>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), OracleError> {
    if join_left.is_some() {
        return Err(OracleError::Plan(
            "witness-JOIN uniqueness not verified by this driver".into(),
        ));
    }
    let (user, pass, connect) = parse_target(target)?;
    let conn = oracle::Connection::connect(&user, &pass, &connect)?;
    let sql = match order_table {
        Some(t) => {
            let (specs, _) = introspect(&conn)?;
            let key = specs
                .into_iter()
                .find(|s| s.name == t)
                .and_then(|s| s.pk.map(|i| s.columns[i].clone()));
            match key {
                Some(k) => format!("{sql} ORDER BY {}.{}", quote(t), quote(&k)),
                None => sql.to_string(),
            }
        }
        None => sql.to_string(),
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let rows = conn.query(&sql, &[])?;
    let cols: Vec<String> = rows
        .column_info()
        .iter()
        .map(|c| c.name().to_string())
        .collect();
    let n = cols.len();
    let mut out = Vec::new();
    for r in rows {
        let r = r?;
        let mut vals = Vec::with_capacity(n);
        for i in 0..n {
            let v = if let Ok(Some(x)) = r.get::<usize, Option<i64>>(i) {
                Value::Int(x)
            } else if let Ok(Some(x)) = r.get::<usize, Option<f64>>(i) {
                Value::Float(x)
            } else if let Ok(x) = r.get::<usize, Option<String>>(i) {
                x.map_or(Value::Null, Value::Str)
            } else {
                return Err(OracleError::Plan("undecodable column".into()));
            };
            vals.push(v);
        }
        out.push(vals);
    }
    Ok((cols, out))
}

impl AstAdapter for OracleAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_ast_adapter!(model);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_parse() {
        let (u, p, c) = parse_target("oracle://music:pw@localhost:1521/FREEPDB1").unwrap();
        assert_eq!((u.as_str(), p.as_str()), ("music", "pw"));
        assert_eq!(c, "//localhost:1521/FREEPDB1");
        let (_, _, c) = parse_target("oracle://u:p@TNSALIAS").unwrap();
        assert_eq!(c, "TNSALIAS");
        assert!(parse_target("mssql://x").is_err());
    }

    #[test]
    fn number_scale_decides() {
        assert!(matches!(decode_of("NUMBER", Some(0)), Decode::Int));
        assert!(matches!(decode_of("NUMBER", Some(2)), Decode::Text));
        assert!(matches!(decode_of("NUMBER", None), Decode::Text));
        assert!(matches!(decode_of("BINARY_DOUBLE", None), Decode::Float));
        assert!(matches!(decode_of("DATE", None), Decode::DateIso));
        assert!(matches!(
            decode_of("TIMESTAMP(6) WITH TIME ZONE", None),
            Decode::DateIsoTz
        ));
        assert!(matches!(decode_of("BLOB", None), Decode::Bytes));
        assert!(matches!(decode_of("RAW", None), Decode::Bytes));
        assert!(matches!(decode_of("LONG RAW", None), Decode::Skip));
        assert_eq!(select_expr("BODY", Decode::Bytes), "\"BODY\"");
    }
}
