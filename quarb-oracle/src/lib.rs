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
//! Names: a table or a column the dictionary stores with no
//! lowercase letter is listed in lower case (`ALBUMS` is `albums`),
//! one stored with a lowercase letter as it is stored, and where a
//! schema holds a name both ways the one in capitals keeps its
//! capitals and the mount says so. Every statement names what is
//! stored, in quotes; a pushed plan writes a listed name bare, and is
//! not made over a name that only quotes can write.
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

use quarb::{ArborAdapter, NodeId, Value};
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
    // (the login as every adapter reads one: a password runs to the
    // last `@` before the path. It was cut at its first `@`, and the
    // driver's refusal quoted its tail as a host's name.) A login is
    // no option of this scheme, so what the shared reading leaves as
    // a host and its port (a password of digits that holds a `/`) is
    // a login too, to the last `@`: the engine's function for such a
    // scheme, which the switch that keeps a run on this machine asks
    // as well.
    let (user, pass, hostpart) = quarb::target::required_userinfo_of(rest)
        .and_then(|(auth, host)| auth.split_once(':').map(|(u, p)| (u, p, host)))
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
    /// The connection and the catalog the adapter was made of, and
    /// how its session compares texts once that was asked, for the
    /// door a session's cell asks over them
    /// ([`OracleAdapter::door`]).
    conn: Rc<RefCell<oracle::Connection>>,
    catalog: Rc<Catalog>,
    binary: Rc<std::cell::OnceCell<bool>>,
}

/// The schema's catalog as one reading of it holds it
/// ([`introspect`]): the tables' specs and their columns' decode
/// kinds.
type Catalog = (Vec<TableSpec>, Vec<Vec<(Decode, bool)>>);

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
        let catalog = introspect(&conn)?;
        Ok(Self::over(
            Rc::new(RefCell::new(conn)),
            Rc::new(catalog),
            Rc::new(std::cell::OnceCell::new()),
            filter,
        ))
    }

    /// The adapter over the connection a plan's door holds, with the
    /// catalog the door read where it read one
    /// (`SQL-OPTIMIZATION.md`, section 7, item 2): a run that ended
    /// in the adapter connected a second time and read the catalog
    /// again.
    pub fn from_door(
        door: PlanDoor,
        filter: Option<(String, String)>,
    ) -> Result<Self, OracleError> {
        let PlanDoor {
            conn,
            catalog,
            binary,
            ..
        } = door;
        let catalog = match catalog.into_inner() {
            Some(held) => held,
            None => {
                let read = introspect(&conn.borrow())?;
                Rc::new(read)
            }
        };
        Ok(Self::over(conn, catalog, binary, filter))
    }

    /// The door of a session's cell, over the adapter that stands:
    /// its connection, and the catalog it read at the mount, so a
    /// plan's questions of the catalog are lookups and its statement
    /// goes over the session's own connection
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6). What a door asks
    /// of the rows (whether a column holds a nan) it asks anew.
    pub fn door(&self) -> PlanDoor {
        PlanDoor {
            conn: self.conn.clone(),
            binary: self.binary.clone(),
            catalog: std::cell::OnceCell::from(self.catalog.clone()),
            nans: Default::default(),
        }
    }

    /// [`door`](Self::door) with no catalog held: its first question
    /// reads the database's catalog as it stands now, where a
    /// session asks whether the one it holds is stale.
    pub fn door_anew(&self) -> PlanDoor {
        PlanDoor {
            conn: self.conn.clone(),
            binary: self.binary.clone(),
            catalog: std::cell::OnceCell::new(),
            nans: Default::default(),
        }
    }

    /// The relational model behind the adapter, on which a session
    /// sets a cell's prefilter (`RelationalModel::filter_listing`).
    pub fn model(&self) -> &RelationalModel {
        &self.model
    }

    /// The adapter over an open connection and its catalog.
    fn over(
        conn: Rc<RefCell<oracle::Connection>>,
        catalog: Rc<Catalog>,
        binary: Rc<std::cell::OnceCell<bool>>,
        filter: Option<(String, String)>,
    ) -> Self {
        let (door_conn, door_catalog) = (conn.clone(), catalog.clone());
        let specs = catalog.0.clone();
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let conn2 = conn.clone();
        let conn3 = conn.clone();
        let conn4 = conn.clone();
        let decodes = catalog.clone();
        let streamed_decodes = catalog;
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    let conn = conn.borrow_mut();
                    fetch_rows(&conn, spec, &decodes.1[t], w, k).map_err(|e| e.to_string())
                },
            ),
            filter,
            quote,
        )
        // A whole read hands its rows over as the statement yields
        // them: no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |t, spec, sink| {
            let conn = conn4.borrow_mut();
            stream_rows(&conn, spec, &streamed_decodes.1[t], None, None, sink)
                .map_err(|e| e.to_string())
        }))
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_counter(Box::new(move |_, spec| {
            let conn = conn3.borrow_mut();
            let n: i64 = conn
                .query_row_as::<i64>(
                    &format!("SELECT count(*) FROM {}", quote(spec.sql_name())),
                    &[],
                )
                .map_err(|e| e.to_string())?;
            Ok(n.max(0) as usize)
        }))
        // The optimizer's estimate: `EXPLAIN PLAN` fills PLAN_TABLE
        // with the rows and bytes it expects for the statement.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let conn = conn2.borrow_mut();
            let sql = format!(
                "EXPLAIN PLAN FOR SELECT * FROM {}{}",
                quote(spec.sql_name()),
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
        OracleAdapter {
            model,
            conn: door_conn,
            catalog: door_catalog,
            binary,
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

/// The words under which Oracle makes no table and no column
/// without quotes, so a name stored as one of them was written in
/// quotes. The first eighty-one are the server's own reserved words
/// (`V$RESERVED_WORDS`, asked of release 23.26 on 2026-12-19: a view
/// an ordinary login cannot read, so the list is held here). The
/// twenty-eight after them it lists as not reserved and refuses as a
/// table's and as a column's name all the same (each tried there on
/// that day).
const RESERVED: &[&str] = &[
    "ALL",
    "ALTER",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BETWEEN",
    "BY",
    "CHAR",
    "CHECK",
    "CLUSTER",
    "COMPRESS",
    "CONNECT",
    "CREATE",
    "DATE",
    "DECIMAL",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DROP",
    "ELSE",
    "EXCEPT",
    "EXCLUSIVE",
    "EXISTS",
    "FLOAT",
    "FOR",
    "FROM",
    "GRANT",
    "GROUP",
    "HAVING",
    "IDENTIFIED",
    "IN",
    "INDEX",
    "INSERT",
    "INTEGER",
    "INTERSECT",
    "INTO",
    "IS",
    "LIKE",
    "LOCK",
    "LONG",
    "MINUS",
    "MODE",
    "NOCOMPRESS",
    "NOT",
    "NOWAIT",
    "NULL",
    "NUMBER",
    "OF",
    "ON",
    "OPTION",
    "OR",
    "ORDER",
    "PCTFREE",
    "PRIOR",
    "PUBLIC",
    "RAW",
    "RENAME",
    "RESOURCE",
    "REVOKE",
    "SELECT",
    "SET",
    "SHARE",
    "SIZE",
    "SMALLINT",
    "START",
    "SYNONYM",
    "TABLE",
    "THEN",
    "TO",
    "TRIGGER",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "VALUES",
    "VARCHAR",
    "VARCHAR2",
    "VIEW",
    "WHERE",
    "WITH",
    // refused as a name all the same
    "ACCESS",
    "ADD",
    "AUDIT",
    "COLUMN",
    "COMMENT",
    "CURRENT",
    "FILE",
    "IMMEDIATE",
    "INCREMENT",
    "INITIAL",
    "LEVEL",
    "MAXEXTENTS",
    "MLSLABEL",
    "MODIFY",
    "NOAUDIT",
    "OFFLINE",
    "ONLINE",
    "ROW",
    "ROWID",
    "ROWNUM",
    "ROWS",
    "SESSION",
    "SUCCESSFUL",
    "SYSDATE",
    "UID",
    "USER",
    "VALIDATE",
    "WHENEVER",
];

/// Whether a statement may write the name without quotes and find
/// it: the server folded it, so a bare writing in either case is
/// read back as the stored name. Such a name opens with a letter,
/// holds letters, digits, `_`, `$` and `#`, has no small letter, and
/// is no word the server refuses without quotes ([`RESERVED`]).
/// Every other name was written in quotes, and only quotes name it.
/// (What a statement may write: the listing asks the stored name's
/// case alone, [`in_capitals`].)
fn folded(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(char::is_alphabetic)
        && name
            .chars()
            .all(|c| (c.is_alphanumeric() || matches!(c, '_' | '$' | '#')) && !c.is_lowercase())
        && !RESERVED.contains(&name)
}

/// Whether the name is stored with no lowercase letter: the case
/// its author never chose, or one that only quotes could have
/// written. Either way it is listed in lower case.
fn in_capitals(name: &str) -> bool {
    !name.chars().any(char::is_lowercase)
}

/// The names a schema's tables, or a table's columns, are listed
/// under (spec: Names Across Domains; the user's rulings of
/// 2026-12-19, L45, "agreed, lowercase", and L46, "agreed, (b)"): "a
/// name stored with no lowercase letter is listed in lower case
/// (ALBUMS is albums), so that one query reads a schema on every
/// database. The stored name alone decides: a name in capitals that
/// only quotes could have written, a word the database reserves or a
/// name with a space, is listed in lower case with the rest. A name
/// stored with a lowercase letter was written in quotes and is
/// listed as it is stored." Where a name in capitals stands beside
/// the same name stored in lower case, the one in lower case keeps
/// its spelling and the other is listed in capitals: `kept` answers
/// the places of those, for the mount's word.
fn listed(stored: &[String]) -> (Vec<String>, Vec<usize>) {
    let mut kept = Vec::new();
    let mut names: Vec<String> = Vec::with_capacity(stored.len());
    for (i, name) in stored.iter().enumerate() {
        let lower = name.to_lowercase();
        // (a name with no letter that has a case is its own lower
        // case, and stands as it is)
        if !in_capitals(name) || lower == *name {
            names.push(name.clone());
        } else if stored.contains(&lower) || names.contains(&lower) {
            kept.push(i);
            names.push(name.clone());
        } else {
            names.push(lower);
        }
    }
    (names, kept)
}

/// The mount's word for a folded name that keeps its capitals.
fn told_kept(what: &str, name: &str, within: Option<&str>) {
    let place = match within {
        Some(table) => format!(" of the table {table}"),
        None => String::new(),
    };
    let holder = if within.is_some() { "table" } else { "schema" };
    raise_once(quarb::Diagnostic::warning(
        quarb::diagnostic::NAME_IN_CAPITALS,
        "mount",
        format!(
            "the {what} {name}{place} is listed in capitals: the {holder} holds \"{}\" too, \
             a name written in quotes, which keeps the spelling",
            name.to_lowercase()
        ),
    ));
}

/// Raise what the mount has to tell, unless the same waits untold.
/// The dictionary is read where the schema is mounted and again by a
/// plan's door ([`raw_query_on`]), and a query whose statement ran
/// and which scanned after it read it twice: one report tells a name
/// once. What waits is taken and raised again in its order.
fn raise_once(told: quarb::Diagnostic) {
    let mut waiting = quarb::take_at_mount();
    if !waiting.contains(&told) {
        waiting.push(told);
    }
    for d in waiting {
        quarb::raise_at_mount(d);
    }
}

/// The rows of one statement over the dictionary, fetched a thousand
/// at a round trip. The driver's defaults are two rows with the
/// statement and a hundred a fetch after it: the columns of a schema
/// of 200 tables are some 1,200 rows, thirteen round trips where two
/// serve.
fn catalog_rows(conn: &oracle::Connection, sql: &str) -> Result<Vec<oracle::Row>, OracleError> {
    let mut statement = conn
        .statement(sql)
        .fetch_array_size(1000)
        .prefetch_rows(1001)
        .build()?;
    let mut rows = Vec::new();
    for r in statement.query(&[])? {
        rows.push(r?);
    }
    Ok(rows)
}

/// The catalog: every table the connected user owns, plus each
/// column's decode kind (DATE tracked apart from TIMESTAMP so
/// its TO_CHAR omits fractional seconds). The names are the listed
/// ones ([`listed`]), with the stored ones beside them where they
/// differ, for the statements.
///
/// Read set-based: four statements for the whole schema, whatever
/// the number of its tables. It was one statement for the tables'
/// names and then three for every table (`SQL-OPTIMIZATION.md`,
/// section 5.1, read there in source and measured on PostgreSQL:
/// 1 + 3T statements, each awaited before the next). The statements
/// read the views the loop read, with the table's name selected in
/// place of the test on it, so the tables listed, their columns and
/// their keys are the same.
#[allow(clippy::type_complexity)]
fn introspect(
    conn: &oracle::Connection,
) -> Result<(Vec<TableSpec>, Vec<Vec<(Decode, bool)>>), OracleError> {
    let mut names = Vec::new();
    for r in catalog_rows(
        conn,
        "SELECT table_name FROM user_tables ORDER BY table_name",
    )? {
        names.push(r.get::<usize, String>(0)?);
    }

    // (the tables as listed, by the same places)
    let (listed_tables, kept) = listed(&names);
    for at in kept {
        told_kept("table", &names[at], None);
    }
    // the tables' places by their stored names
    let at: std::collections::HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    // Every column of the schema, in each table's own order. (The
    // view lists a view's columns too: a table that is no base table
    // is left out.)
    let mut cols_of: Vec<Vec<(String, String, Option<i32>)>> = vec![Vec::new(); names.len()];
    for r in catalog_rows(
        conn,
        "SELECT table_name, column_name, data_type, data_scale \
         FROM user_tab_columns ORDER BY table_name, column_id",
    )? {
        let table: String = r.get(0)?;
        if let Some(&t) = at.get(table.as_str()) {
            cols_of[t].push((r.get(1)?, r.get(2)?, r.get(3)?));
        }
    }
    // The primary keys, a key's columns by their position in it.
    let mut pk_of: Vec<Vec<String>> = vec![Vec::new(); names.len()];
    for r in catalog_rows(
        conn,
        "SELECT cons.table_name, cols.column_name \
         FROM user_constraints cons \
         JOIN user_cons_columns cols \
           ON cons.constraint_name = cols.constraint_name \
         WHERE cons.constraint_type = 'P' \
         ORDER BY cons.table_name, cols.position",
    )? {
        let table: String = r.get(0)?;
        if let Some(&t) = at.get(table.as_str()) {
            pk_of[t].push(r.get(1)?);
        }
    }
    // The declared foreign keys: a row a column of a key, with
    // the key's name beside it. A key of several columns declares
    // no reference (`quarb_relational::one_column_keys`; the
    // user's ruling of 2026-11-29, "R1 now", which this adapter
    // had not taken: each column of such a key was a reference of
    // its own and answered a row of the target by a part of its
    // key, a wrong row, in silence; lang's reading of 2026-12-05).
    let mut fk_of: Vec<Vec<(String, (String, String, String))>> = vec![Vec::new(); names.len()];
    for r in catalog_rows(
        conn,
        "SELECT c.table_name, a.column_name, c_pk.table_name, b.column_name, \
                c.constraint_name \
         FROM user_constraints c \
         JOIN user_cons_columns a \
           ON c.constraint_name = a.constraint_name \
         JOIN user_constraints c_pk \
           ON c.r_constraint_name = c_pk.constraint_name \
         JOIN user_cons_columns b \
           ON c_pk.constraint_name = b.constraint_name \
          AND b.position = a.position \
         WHERE c.constraint_type = 'R' \
         ORDER BY c.table_name, c.constraint_name, a.position",
    )? {
        let table: String = r.get(0)?;
        if let Some(&t) = at.get(table.as_str()) {
            let from: String = r.get(1)?;
            let target: String = r.get(2)?;
            let to: String = r.get(3)?;
            let key: String = r.get(4)?;
            fk_of[t].push((key, (from, target, to)));
        }
    }

    let mut specs = Vec::new();
    let mut all_decodes = Vec::new();
    // each table's references by their stored names: (table's place,
    // column's place, target table, target column), listed when every
    // table's columns are known
    let mut references: Vec<(usize, usize, String, String)> = Vec::new();
    for (place, name) in names.iter().enumerate() {
        let mut columns = Vec::new();
        let mut decodes = Vec::new();
        let mut column_types = Vec::new();
        for (col, dt, scale) in std::mem::take(&mut cols_of[place]) {
            columns.push(col);
            decodes.push((decode_of(&dt, scale), dt == "DATE"));
            // the declared type (`VARCHAR2`, `NUMBER`, `DATE`), the
            // cells' type trait
            column_types.push(dt);
        }

        let pk_cols = std::mem::take(&mut pk_of[place]);
        let pk = (pk_cols.len() == 1)
            .then(|| columns.iter().position(|c| *c == pk_cols[0]))
            .flatten();
        // (the declared primary key's columns, in the key's order:
        // the rows come by their position in the key)
        let key: Vec<usize> = pk_cols
            .iter()
            .filter_map(|col| columns.iter().position(|c| c == col))
            .collect();

        let key_rows = std::mem::take(&mut fk_of[place]);
        for (from, target, to) in quarb_relational::one_column_keys(key_rows) {
            if let Some(idx) = columns.iter().position(|c| *c == from) {
                references.push((place, idx, target, to));
            }
        }

        // A column of the JSON type declares its cells' notation
        // (spec: Grafting), as PostgreSQL's json and MySQL's do. None
        // was declared here, so a step into such a column found
        // nothing without `<json>` on it: `/events/*/payload/user`
        // answered the users on PostgreSQL, MySQL and SQLite and no
        // node on Oracle. (Found on 2026-12-18 by the recipes'
        // fixtures on the four test databases.)
        let json_columns: Vec<usize> = column_types
            .iter()
            .enumerate()
            .filter(|(_, t)| t.eq_ignore_ascii_case("json"))
            .map(|(i, _)| i)
            .collect();
        let (listed_columns, kept) = listed(&columns);
        for at in kept {
            told_kept("column", &columns[at], Some(&listed_tables[place]));
        }
        let differs = listed_tables[place] != *name || listed_columns != columns;
        specs.push(TableSpec {
            name: listed_tables[place].clone(),
            columns: listed_columns,
            pk,
            key,
            fks: Vec::new(),
            json_columns,
            column_types,
            stored: differs.then(|| (name.clone(), columns)),
        });
        all_decodes.push(decodes);
    }
    // The references name their targets as the arbor lists them.
    for (place, column, target, to) in references {
        let Some(at) = names.iter().position(|n| *n == target) else {
            continue;
        };
        let to = match &specs[at].stored {
            Some((_, stored)) => stored
                .iter()
                .position(|c| *c == to)
                .map_or(to, |i| specs[at].columns[i].clone()),
            None => to,
        };
        let target = specs[at].name.clone();
        specs[place].fks.push((column, target, to));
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
    let mut out = Vec::new();
    stream_rows(conn, spec, decodes, where_sql, limit, &mut |r| out.push(r))?;
    Ok(out)
}

/// The same rows handed over one at a time, in the same order, as
/// the statement yields them.
fn stream_rows(
    conn: &oracle::Connection,
    spec: &TableSpec,
    decodes: &[(Decode, bool)],
    where_sql: Option<&str>,
    limit: Option<usize>,
    sink: &mut dyn FnMut(RowSpec),
) -> Result<(), OracleError> {
    // a prefix: the first rows in the order the whole read uses
    let cut = limit
        .map(|k| format!(" FETCH FIRST {k} ROWS ONLY"))
        .unwrap_or_default();
    // (a statement names a table and a column as the server stores
    // them: `TableSpec::stored`)
    let stored = |i: usize| spec.sql_column(i).unwrap_or_default();
    let select: Vec<String> = decodes
        .iter()
        .enumerate()
        .take(spec.columns.len())
        .map(|(i, (d, is_date))| match (d, is_date) {
            (Decode::DateIso, true) => date_expr(stored(i)),
            _ => select_expr(stored(i), *d),
        })
        .collect();
    let order = match spec.pk {
        Some(i) => format!(" ORDER BY {}", quote(stored(i))),
        None => String::new(),
    };
    let filter = match where_sql {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    };
    let sql = format!(
        "SELECT {} FROM {}{filter}{order}{cut}",
        select.join(", "),
        quote(spec.sql_name())
    );
    for (i, r) in conn.query(&sql, &[])?.enumerate() {
        let r = r?;
        sink(RowSpec {
            rowid: Some(i as i64 + 1),
            values: (0..spec.columns.len())
                .map(|c| cell(&r, c, decodes[c].0))
                .collect(),
        });
    }
    Ok(())
}

/// A NUMBER a pushed statement answers, from its text: an integer
/// where it is whole and fits one, else a float; the text itself
/// where it reads as neither.
fn number_of(text: String) -> Value {
    let t = text.trim();
    if let Ok(n) = t.parse::<i64>() {
        return Value::Int(n);
    }
    match t.parse::<f64>() {
        Ok(x) => Value::Float(x),
        Err(_) => Value::Str(text),
    }
}

/// The catalog for a pushed plan's column-type assumptions
/// (`quarb_sql::ColumnTypes::hold`): every column of `tables`, with
/// whether its type is numeric, whether it is declared JSON, and
/// whether the server compares its text exactly. A plan was run here
/// with nothing asked first: a number compared with a text column
/// was converted the server's way, and a reducer was left to the
/// scan for want of the column's type.
///
/// The names are the arbor's ([`listed`]), and only those a
/// statement finds when it writes them bare, as a plan does: a name
/// the server folded, listed in lower case (or in capitals beside a
/// quoted twin), which the server reads back in capitals. A name
/// that was written in quotes is another name bare, or none: it is
/// left out, and a plan over it is not run. A text compares exactly
/// in a `VARCHAR2` or an `NVARCHAR2` column while the session
/// compares by the characters (`NLS_COMP` is `BINARY`): a `CHAR`
/// column is compared with its padding left out, and a `CLOB` is
/// not compared.
pub fn column_catalog(
    target: &str,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, OracleError> {
    PlanDoor::connect(target)?.column_catalog(tables)
}

/// What a plan may take a column of this declared type for: whether
/// it is numeric, whether it is JSON, and whether its text compares
/// exactly (`binary`: the session compares by the characters).
fn column_facts(data_type: &str, binary: bool) -> (bool, bool, bool) {
    let numeric = matches!(
        data_type,
        "NUMBER" | "FLOAT" | "BINARY_FLOAT" | "BINARY_DOUBLE"
    );
    let json = data_type == "JSON";
    let exact = binary && matches!(data_type, "VARCHAR2" | "NVARCHAR2");
    (numeric, json, exact)
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given.
pub fn raw_query(
    target: &str,
    sql: &str,
    order_table: Option<&str>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), OracleError> {
    // (what the door declines, it declines before a connection)
    declined(join_left)?;
    PlanDoor::connect(target)?.raw_query(sql, order_table, join_left)
}

/// What this driver declines of a plan before asking the server.
fn declined(join_left: Option<(&str, &[String])>) -> Result<(), OracleError> {
    if join_left.is_some() {
        return Err(OracleError::Plan(
            "witness-JOIN uniqueness not verified by this driver".into(),
        ));
    }
    Ok(())
}

/// [`raw_query`], over a connection that is open. `specs` are the
/// tables' specs as the door holds them, where the plan names a
/// table for its order.
fn raw_query_on(
    conn: &oracle::Connection,
    specs: Option<&[TableSpec]>,
    sql: &str,
    order_table: Option<&str>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), OracleError> {
    // (the FROM table as the arbor lists it and as the server stores
    // it, where the plan names one)
    let from = match (order_table, specs) {
        (Some(t), Some(specs)) => specs.iter().find(|s| s.name == t),
        _ => None,
    };
    let sql = {
        let key = from.as_ref().and_then(|s| {
            let k = s.sql_column(s.pk?)?;
            Some((s.sql_name().to_string(), k.to_string()))
        });
        match key {
            Some((table, k)) => format!("{sql} ORDER BY {}.{}", quote(&table), quote(&k)),
            None => sql.to_string(),
        }
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let rows = conn.query(&sql, &[])?;
    // A column comes back under the name the server stores, and the
    // arbor lists another where that name has no lowercase letter
    // ([`listed`]): every column of the table (`SELECT *`) answers
    // under the listed names. (A column the plan names itself is
    // named by the plan, whatever the label.)
    let cols: Vec<String> = rows
        .column_info()
        .iter()
        .map(|c| {
            let label = c.name();
            from.as_ref()
                .and_then(|s| {
                    let (_, stored) = s.stored.as_ref()?;
                    let at = stored.iter().position(|n| n == label)?;
                    s.columns.get(at).cloned()
                })
                .unwrap_or_else(|| label.to_string())
        })
        .collect();
    // Each column is read by the type the statement gives it. Every
    // cell was asked as an integer first, and the driver answers a
    // number that has a fraction as the integer before its point: a
    // pushed `SELECT TRACKS.PRICE` read 1.29 as 1 and 0.99 as 0, and
    // the pushed sum of the seven prices was 8 where the scan
    // answers 8.13. (Found on 2026-12-18 by the first run of the
    // SQLite fixture on the four test databases.) A NUMBER is read by
    // its text, whole or not, so neither a fraction nor a digit past
    // a double's is lost on the way.
    use oracle::sql_type::OracleType;
    let kinds: Vec<OracleType> = rows
        .column_info()
        .iter()
        .map(|c| c.oracle_type().clone())
        .collect();
    let n = cols.len();
    let mut out = Vec::new();
    for r in rows {
        let r = r?;
        let mut vals = Vec::with_capacity(n);
        for (i, kind) in kinds.iter().enumerate() {
            let v = match kind {
                OracleType::BinaryFloat | OracleType::BinaryDouble | OracleType::Float(_) => r
                    .get::<usize, Option<f64>>(i)
                    .map_err(|_| OracleError::Plan("undecodable column".into()))?
                    .map_or(Value::Null, Value::Float),
                OracleType::Number(..) | OracleType::Int64 | OracleType::UInt64 => {
                    match r
                        .get::<usize, Option<String>>(i)
                        .map_err(|_| OracleError::Plan("undecodable column".into()))?
                    {
                        None => Value::Null,
                        Some(text) => number_of(text),
                    }
                }
                _ => match r.get::<usize, Option<String>>(i) {
                    Ok(x) => x.map_or(Value::Null, Value::Str),
                    Err(_) => return Err(OracleError::Plan("undecodable column".into())),
                },
            };
            vals.push(v);
        }
        out.push(vals);
    }
    Ok((cols, out))
}

/// One connection for the length of a plan: the catalog its column
/// types are held against and the statement itself are asked over
/// it, as the other servers' doors have it. ([`column_catalog`] and
/// [`raw_query`] are this door opened for one question.)
pub struct PlanDoor {
    conn: Rc<RefCell<oracle::Connection>>,
    /// Whether the session compares two texts by their characters,
    /// asked once, where a catalog is first read.
    binary: Rc<std::cell::OnceCell<bool>>,
    /// The schema's catalog, once a question needed it whole
    /// ([`introspect`]): the tables' specs and their columns' decode
    /// kinds. The door's questions are lookups in it from then on,
    /// and the adapter is made of it ([`OracleAdapter::from_door`]).
    catalog: std::cell::OnceCell<Rc<Catalog>>,
    /// Whether a column holds a nan, by table and column, as it was
    /// answered ([`PlanDoor::column_catalog_asked`]).
    nans: std::cell::RefCell<std::collections::HashMap<(String, String), bool>>,
}

impl PlanDoor {
    /// Connect. `target` is as [`OracleAdapter::connect`] takes it.
    pub fn connect(target: &str) -> Result<Self, OracleError> {
        let (user, pass, connect) = parse_target(target)?;
        Ok(PlanDoor {
            conn: Rc::new(RefCell::new(oracle::Connection::connect(
                &user, &pass, &connect,
            )?)),
            binary: Rc::new(std::cell::OnceCell::new()),
            catalog: std::cell::OnceCell::new(),
            nans: Default::default(),
        })
    }

    /// The tables' specs, read at the first question that needs the
    /// whole catalog and kept. (A plan in a table's key order read it
    /// at every statement.)
    fn specs(&self) -> Result<&[TableSpec], OracleError> {
        if self.catalog.get().is_none() {
            let read = introspect(&self.conn.borrow())?;
            let _ = self.catalog.set(Rc::new(read));
        }
        Ok(self
            .catalog
            .get()
            .expect("the catalog was just read")
            .0
            .as_slice())
    }

    /// The columns of `table` as the door's catalog lists them, in
    /// the catalog's order; none where it lists no such table. Read
    /// as the adapter reads its own, so that a session holds the two
    /// lists against each other.
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, OracleError> {
        Ok(self
            .specs()?
            .iter()
            .find(|s| s.name == table)
            .map(|s| s.columns.clone())
            .unwrap_or_default())
    }

    /// Read the catalog now, where the run will need it whole: a
    /// plan in a table's key order, and every run that ends in the
    /// adapter. The door's later questions are then lookups in it.
    pub fn hold_catalog(&self) -> Result<(), OracleError> {
        self.specs().map(|_| ())
    }

    /// Whether the session compares texts by their characters: the
    /// server's default, which a database or a login may set
    /// otherwise (`NLS_COMP = LINGUISTIC`, a comparison by the
    /// language's order). A setting that cannot be read counts as
    /// set otherwise.
    fn compares_binary(&self) -> bool {
        *self.binary.get_or_init(|| {
            self.conn
                .borrow()
                .query_row_as::<String>(
                    "SELECT value FROM nls_session_parameters WHERE parameter = 'NLS_COMP'",
                    &[],
                )
                .is_ok_and(|value| value.eq_ignore_ascii_case("BINARY"))
        })
    }

    /// For the prefilter of a `top` or `bottom` that answers rows
    /// (`quarb_sql::top_rows_where`): the key column of `table` as
    /// the door's statements write it, quoted, where a single column
    /// is its key and the scan reads `column` as a number, with the
    /// database's test that such a number is nan where the column
    /// may hold one (`{}` for the column). The database's order of
    /// the column is then the engine's. A NUMBER
    /// with a scale, or with none declared, is read as its text,
    /// which the command orders as a text: no key is answered for
    /// one. The key is the stored name, in quotes.
    /// With no column, for a cut of the first or the last rows
    /// (`quarb_sql::head_rows_where`): the key alone, whose order is
    /// the table's whatever its type.
    pub fn top_rows_key(
        &self,
        table: &str,
        column: Option<&str>,
    ) -> Result<Option<(String, Option<&'static str>)>, OracleError> {
        self.specs()?;
        let (specs, facts) = &**self.catalog.get().expect("the catalog was just read");
        let Some(t) = specs.iter().position(|s| s.name == table) else {
            return Ok(None);
        };
        let spec = &specs[t];
        let is_nan = match column.map(|column| spec.columns.iter().position(|c| c == column)) {
            None => None,
            Some(Some(i)) => match facts[t][i].0 {
                Decode::Int => None,
                Decode::Float => Some("{} IS NAN"),
                _ => return Ok(None),
            },
            Some(None) => return Ok(None),
        };
        let key = spec.pk.and_then(|pk| spec.sql_column(pk)).map(quote);
        Ok(key.map(|key| (key, is_nan)))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// By the schema's catalog, which the door reads whole at its
    /// first question: every question here needs the tables' stored
    /// names, and the statements that asked them of the plan's tables
    /// alone cost more round trips than the one reading (measured
    /// through a round trip of 100 ms on a schema of 200 tables: a
    /// count took 2.09 s where a mount with a row read took 1.35 s).
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, OracleError> {
        let binary = self.compares_binary();
        let specs = self.specs()?;
        let mut catalog = Vec::new();
        for table in tables {
            let Some(spec) = specs.iter().find(|s| s.name == *table) else {
                continue;
            };
            if !folded(spec.sql_name()) {
                continue;
            }
            for (i, name) in spec.columns.iter().enumerate() {
                if !spec.sql_column(i).is_some_and(folded) {
                    continue;
                }
                let (numeric, json, exact) = column_facts(&spec.column_types[i], binary);
                catalog.push((name.clone(), numeric, json, exact));
            }
        }
        Ok(catalog)
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, OracleError> {
        Ok(quarb_relational::reference_target(
            self.specs()?,
            table,
            column,
        ))
    }

    /// [`column_catalog`](Self::column_catalog) for a plan that takes
    /// the columns `numeric` for numbers. A float is no number where
    /// it is nan, and the database orders one above every number:
    /// its `>` holds of it, its descending order begins with it, its
    /// MAX answers it, where the engine's comparison is false, its
    /// order ends with it and its reducers pass over it. A column of
    /// a type that keeps one is numeric here only where the table
    /// holds none in it, asked of each such column once, as SQLite's
    /// door asks whether a numeric column holds a text. (The type
    /// was taken at its word: on a column holding a nan
    /// `/t/*[::f > 1] | ::f` answered the nan, `@| top(4; ::f) |
    /// ::f` began with it, and `| ::f @| max` answered it.)
    /// Oracle keeps a nan in `BINARY_FLOAT` and `BINARY_DOUBLE`.
    pub fn column_catalog_asked(
        &self,
        tables: &[&str],
        numeric: &[String],
    ) -> Result<Vec<(String, bool, bool, bool)>, OracleError> {
        let mut out = Vec::new();
        for table in tables {
            let spec = self.specs()?.iter().find(|s| s.name == *table);
            for mut fact in self.column_catalog(&[*table])? {
                let stored = spec.and_then(|s| {
                    let i = s.columns.iter().position(|c| *c == fact.0)?;
                    let keeps_nan =
                        matches!(s.column_types[i].as_str(), "BINARY_FLOAT" | "BINARY_DOUBLE");
                    keeps_nan.then(|| (s.sql_name(), s.sql_column(i)))
                });
                if let Some((stored_table, Some(stored_column))) = stored
                    && fact.1
                    && numeric.contains(&fact.0)
                {
                    fact.1 = !self.holds_nan(stored_table, stored_column)?;
                }
                out.push(fact);
            }
        }
        Ok(out)
    }

    /// Whether a column holds a nan, by the stored names: one
    /// statement, a pass over the table's rows that ends at the
    /// first one found.
    fn holds_nan(&self, table: &str, column: &str) -> Result<bool, OracleError> {
        let asked = (table.to_string(), column.to_string());
        if let Some(known) = self.nans.borrow().get(&asked) {
            return Ok(*known);
        }
        let sql = format!(
            "SELECT 1 FROM {} WHERE {} IS NAN FETCH FIRST 1 ROWS ONLY",
            quote(table),
            quote(column)
        );
        let found = self
            .conn
            .borrow()
            .query(&sql, &[])?
            .next()
            .transpose()?
            .is_some();
        self.nans.borrow_mut().insert(asked, found);
        Ok(found)
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order_table: Option<&str>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), OracleError> {
        declined(join_left)?;
        let specs = match order_table {
            Some(_) => Some(self.specs()?),
            None => None,
        };
        raw_query_on(&self.conn.borrow(), specs, sql, order_table)
    }

    /// The names among a plan's that the arbor lists and no statement
    /// can write bare, each with what it names, "table name" or
    /// "column name", and with the word as stored where the server
    /// refuses that word without quotes (a column `"COMMENT"`, listed
    /// as comment); none for a name stored with a lowercase letter,
    /// which the server reads in capitals, as another name or as none,
    /// where a plan writes it bare. (Such a name is not in the plan's
    /// catalog either; this says why, in the words of the name
    /// itself, where the catalog's refusal would say the arbor does
    /// not list a name it lists.)
    #[allow(clippy::type_complexity)]
    pub fn not_written_bare(
        &self,
        tables: &[&str],
        columns: &[String],
    ) -> Result<Vec<(&'static str, String, Option<String>)>, OracleError> {
        // (the word the server refuses bare, where that is the reason)
        let refused = |stored: &str| RESERVED.contains(&stored).then(|| stored.to_string());
        let specs = self.specs()?;
        let mut out: Vec<(&'static str, String, Option<String>)> = Vec::new();
        for table in tables {
            let Some(spec) = specs.iter().find(|s| s.name == *table) else {
                continue;
            };
            if !folded(spec.sql_name()) {
                out.push(("table name", table.to_string(), refused(spec.sql_name())));
            }
            for column in columns {
                let Some(i) = spec.columns.iter().position(|n| n == column) else {
                    continue;
                };
                let stored = spec.sql_column(i).unwrap_or_default();
                if !folded(stored) && !out.iter().any(|(_, n, _)| n == column) {
                    out.push(("column name", column.clone(), refused(stored)));
                }
            }
        }
        Ok(out)
    }
}

impl ArborAdapter for OracleAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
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

    /// A password is read whole, to the `@` before the host. (It was
    /// cut at its first `@`: the tail went to the driver as a host's
    /// name, and the driver's refusal printed it, `Could not resolve
    /// hostname Zk@127.0.0.1`. Found 2026-12-17, in the fix round.)
    #[test]
    fn a_password_is_read_whole() {
        for (target, pass, connect) in [
            (
                "oracle://u:Zq@Zk@127.0.0.1:1521/db",
                "Zq@Zk",
                "//127.0.0.1:1521/db",
            ),
            (
                "oracle://u:Zq/Zk@127.0.0.1:1521/db",
                "Zq/Zk",
                "//127.0.0.1:1521/db",
            ),
            (
                "oracle://u:Zq?Zk#x@127.0.0.1:1521/db",
                "Zq?Zk#x",
                "//127.0.0.1:1521/db",
            ),
            (
                "oracle://u:Zq:Zk@127.0.0.1:1521/db",
                "Zq:Zk",
                "//127.0.0.1:1521/db",
            ),
            (
                "oracle://u:123/45@127.0.0.1:1521/db",
                "123/45",
                "//127.0.0.1:1521/db",
            ),
            (
                "oracle://u:pw@//127.0.0.1:1521/db",
                "pw",
                "//127.0.0.1:1521/db",
            ),
            ("oracle://u:Zq@Zk@TNSALIAS", "Zq@Zk", "TNSALIAS"),
        ] {
            let (u, p, c) = parse_target(target).unwrap_or_else(|e| panic!("{target}: {e}"));
            assert_eq!(
                (u.as_str(), p.as_str(), c.as_str()),
                ("u", pass, connect),
                "{target}"
            );
        }
        for no_login in ["oracle://u@127.0.0.1/db", "oracle://127.0.0.1:1521/db"] {
            assert!(parse_target(no_login).is_err(), "{no_login}");
        }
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

    /// A float that is nan is no number, and Oracle orders one above
    /// every number: a column that holds one is not numeric to a
    /// plan that takes it for a number, where the type alone was
    /// taken at its word. And the key the rows of a `top` are
    /// fetched by: the table's one key column under its stored name,
    /// where the scan reads the command's column as a number (a
    /// NUMBER of no scale, a binary float), with the test that keeps
    /// a nan out of the order. The test makes its own table in the
    /// schema `QUARB_ORACLE_CAPS` names and drops it.
    #[test]
    #[ignore = "needs QUARB_ORACLE_CAPS pointing at a schema the test may make a table in"]
    fn a_column_holding_a_nan_is_no_number_to_a_plan() {
        let target = std::env::var("QUARB_ORACLE_CAPS").expect("QUARB_ORACLE_CAPS");
        let run = |statements: &[&str]| {
            let (user, pass, connect) = parse_target(&target).unwrap();
            let conn = oracle::Connection::connect(&user, &pass, &connect).unwrap();
            for statement in statements {
                conn.execute(statement, &[]).unwrap();
            }
            conn.commit().unwrap();
        };
        let drop = "BEGIN EXECUTE IMMEDIATE 'DROP TABLE quarb_nans'; \
                    EXCEPTION WHEN OTHERS THEN NULL; END;";
        run(&[
            drop,
            "CREATE TABLE quarb_nans (id NUMBER(10,0) PRIMARY KEY, f BINARY_DOUBLE, \
             g BINARY_DOUBLE, r BINARY_FLOAT, d NUMBER(8,2), n NUMBER(10,0), t VARCHAR2(8))",
            "INSERT INTO quarb_nans VALUES (1, 1.5, 1.5, 1.5, 1.50, 1, 'a')",
            "INSERT INTO quarb_nans VALUES \
             (2, BINARY_DOUBLE_NAN, 2.5, BINARY_FLOAT_NAN, 2.25, 2, 'b')",
            "INSERT INTO quarb_nans VALUES (3, BINARY_DOUBLE_INFINITY, NULL, 0.5, 9.99, NULL, 'c')",
        ]);
        let ran = std::panic::catch_unwind(|| {
            let door = PlanDoor::connect(&target).unwrap();
            let columns = ["f", "g", "r", "d", "n"];
            let numeric = |facts: &[(String, bool, bool, bool)]| {
                columns.map(|c| facts.iter().find(|f| f.0 == c).unwrap().1)
            };
            // the type's word
            assert_eq!(
                numeric(&door.column_catalog(&["quarb_nans"]).unwrap()),
                [true; 5]
            );
            // asked of the columns a plan takes for numbers
            let asked: Vec<String> = columns.iter().map(|c| c.to_string()).collect();
            assert_eq!(
                numeric(&door.column_catalog_asked(&["quarb_nans"], &asked).unwrap()),
                [false, true, false, true, true]
            );
            assert_eq!(
                numeric(
                    &door
                        .column_catalog_asked(&["quarb_nans"], &["g".to_string()])
                        .unwrap()
                ),
                [true; 5]
            );
            let key = |column: &str| door.top_rows_key("quarb_nans", Some(column)).unwrap();
            let id = || "\"ID\"".to_string();
            assert_eq!(key("n"), Some((id(), None)));
            assert_eq!(key("f"), Some((id(), Some("{} IS NAN"))));
            assert_eq!(key("r"), Some((id(), Some("{} IS NAN"))));
            // a NUMBER with a scale is read as its text, which the
            // command orders as a text
            assert_eq!(key("d"), None);
            assert_eq!(key("t"), None);
            assert_eq!(key("nosuch"), None);
            assert_eq!(door.top_rows_key("nosuch", Some("n")).unwrap(), None);
            // for a cut of the first rows: the key alone
            assert_eq!(
                door.top_rows_key("quarb_nans", None).unwrap(),
                Some((id(), None))
            );
            assert_eq!(door.top_rows_key("nosuch", None).unwrap(), None);
        });
        run(&[drop]);
        if let Err(e) = ran {
            std::panic::resume_unwind(e);
        }
    }
}

#[cfg(test)]
mod name_tests {
    use super::{folded, listed, told_kept};

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    /// A name Oracle folded was written without quotes: capitals, a
    /// letter first, and no word the server refuses bare.
    #[test]
    fn a_folded_name_is_one_written_without_quotes() {
        for name in ["ALBUMS", "ALBUM_ID", "T1", "ALBUM$1", "ALBUM#1", "TITLE"] {
            assert!(folded(name), "{name}");
        }
        for name in [
            // a small letter: written in quotes
            "albums", "Albums", "album_id",
            // no letter first, or a character a bare name does not hold
            "1T", "_T", "ODD NAME", "A-B", "",
            // words the server makes no table or column under, bare
            "ORDER", "SELECT", "LEVEL", "ROWID", "USER", "COMMENT",
        ] {
            assert!(!folded(name), "{name}");
        }
    }

    /// A name stored with no lowercase letter is listed in lower
    /// case: a folded one, and one that only quotes could have
    /// written, a refused word or a name with a space. A name stored
    /// with a lowercase letter is listed as stored. Beside the same
    /// name stored in lower case the one in capitals keeps its
    /// capitals, and its place is answered for the mount to tell.
    /// The dictionary is read at the mount and by a plan's door: a
    /// name that keeps its capitals is told once in one report, and
    /// again in the next.
    #[test]
    fn a_name_in_capitals_is_told_once_a_report() {
        quarb::take_at_mount();
        told_kept("table", "NOTES", None);
        told_kept("column", "TITLE", Some("scratch"));
        told_kept("table", "NOTES", None);
        let told: Vec<String> = quarb::take_at_mount()
            .iter()
            .map(|d| d.to_string())
            .collect();
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told[0].contains("the table NOTES is listed in capitals"));
        assert!(told[1].contains("the column TITLE of the table scratch is listed in capitals"));
        told_kept("table", "NOTES", None);
        assert_eq!(quarb::take_at_mount().len(), 1);
    }

    #[test]
    fn a_name_stored_in_capitals_is_listed_in_lower_case() {
        let (listed_as, kept) = listed(&names(&[
            "ALBUMS", "ARTISTS", "Tracks", "ORDER", "ALBUM$1", "READ ON", "1T", "_", "42",
        ]));
        assert_eq!(
            listed_as,
            [
                "albums", "artists", "Tracks", "order", "album$1", "read on", "1t", "_", "42"
            ]
        );
        assert!(kept.is_empty());
        // the twin stored in lower case, before the other and after it
        let (listed_as, kept) = listed(&names(&["ALBUMS", "albums", "COMMENT", "comment", "YEAR"]));
        assert_eq!(
            listed_as,
            ["ALBUMS", "albums", "COMMENT", "comment", "year"]
        );
        assert_eq!(kept, [0, 2]);
        // a name stored in another case is no twin
        let (listed_as, kept) = listed(&names(&["ALBUMS", "Albums"]));
        assert_eq!(listed_as, ["albums", "Albums"]);
        assert!(kept.is_empty());
        // what a statement may write is another question: a folded
        // name alone, of the ones listed in lower case
        assert!(folded("ALBUMS") && !folded("ORDER") && !folded("READ ON") && !folded("1T"));
    }
}
