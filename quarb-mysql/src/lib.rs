//! MySQL/MariaDB adapter for the Quarb query engine.
//!
//! The third catalog driver over the shared relational model
//! (`quarb-relational`): it connects with `sqlx` (on an internal
//! current-thread runtime, so the public surface stays
//! synchronous), introspects the connected database through
//! `information_schema` — tables, columns with their types, primary
//! keys, and foreign keys (`key_column_usage`'s `referenced_*`
//! columns carry them directly) — and supplies rows lazily, per
//! table on first touch.
//!
//! Type mapping: the integer family arrives as integers, floats
//! and doubles as floats, the character family as text, a blob or
//! a binary string as bytes; every other type (decimal, dates,
//! times, json, …) is selected with a `CAST(... AS CHAR)`, where
//! Quarb's numeric reading and comparisons take over — the same
//! posture as the PostgreSQL and CSV adapters. SQL `NULL` is null.
//!
//! The arbor mapping, the loading model (catalog eager, rows
//! lazy), and the foreign-key reference machinery are documented
//! on the shared model. The adapter only ever issues SELECTs.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlRow};
use sqlx::{ConnectOptions, Row};
use std::cell::RefCell;
use std::rc::Rc;
use std::str::FromStr;

/// An error connecting to or loading a database.
#[derive(Debug, thiserror::Error)]
pub enum MysqlError {
    #[error("mysql: {0}")]
    Mysql(#[from] sqlx::Error),
    #[error("{0}")]
    Plan(String),
    #[error("mysql runtime: {0}")]
    Runtime(#[from] std::io::Error),
}

/// How a column decodes, decided from its catalog type at
/// introspection (cast columns arrive as text).
#[derive(Clone, Copy)]
enum Decode {
    Int,
    Float,
    Text,
    /// A blob or a binary string: bytes as they are (spec: Bytes).
    Bytes,
}

/// The decode kind for an `information_schema` `data_type`; `None`
/// means the column is selected with a `CAST(... AS CHAR)`.
fn native_decode(data_type: &str) -> Option<Decode> {
    match data_type {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" => Some(Decode::Int),
        "float" | "double" => Some(Decode::Float),
        "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext" => Some(Decode::Text),
        // (cast to CHAR a blob arrived as whatever text its bytes
        // made, or as nothing)
        "tinyblob" | "blob" | "mediumblob" | "longblob" | "binary" | "varbinary" => {
            Some(Decode::Bytes)
        }
        _ => None,
    }
}

fn cell(row: &MySqlRow, i: usize, decode: Decode) -> Value {
    match decode {
        Decode::Int => row
            .try_get::<Option<i64>, _>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Int),
        Decode::Float => row
            .try_get::<Option<f64>, _>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Float),
        Decode::Text => row
            .try_get::<Option<String>, _>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::Str),
        Decode::Bytes => row
            .try_get::<Option<Vec<u8>>, _>(i)
            .ok()
            .flatten()
            .map_or(Value::Null, Value::bin),
    }
}

/// Decode one result cell of a pushed-down query, whose columns
/// carry no catalog-driven [`Decode`]: probe int, then float, then
/// text. A NULL decodes as `Ok(None)` at the first probe (the null
/// short-circuits sqlx's type-compat check) and lands as
/// [`Value::Null`]. A DECIMAL that is a whole number is the integer
/// it writes (an integer column's SUM). A non-null value whose type
/// none of these accept — a DECIMAL with a point, a
/// DATE/DATETIME/TIME column on a full pushdown,
/// where no `CAST(... AS CHAR)` was applied — makes every probe
/// `Err`; surface that error rather than silently nulling real data,
/// so the caller falls back to the scan path (which casts such
/// columns to CHAR).
fn raw_cell(row: &MySqlRow, i: usize) -> Result<Value, sqlx::Error> {
    match row.try_get::<Option<i64>, _>(i) {
        Ok(Some(n)) => return Ok(Value::Int(n)),
        Ok(None) => return Ok(Value::Null),
        Err(_) => {}
    }
    match row.try_get::<Option<f64>, _>(i) {
        Ok(Some(f)) => return Ok(Value::Float(f)),
        Ok(None) => return Ok(Value::Null),
        Err(_) => {}
    }
    // SUM over an integer column comes back DECIMAL: a whole number
    // written with no point, which is the integer the scan answers.
    // (None of the probes took it, so `/tracks/*::secs @| sum` was
    // planned and then scanned.) A DECIMAL written with a point, a
    // mean's or a decimal column's, keeps the refusal below, and so
    // does a sum past the integer's range: the scan's to answer.
    {
        use sqlx::{Column as _, TypeInfo as _};
        if row.column(i).type_info().name() == "DECIMAL"
            && let Ok(Some(text)) = row.try_get_unchecked::<Option<String>, _>(i)
            && !text.contains('.')
            && let Ok(n) = text.parse::<i64>()
        {
            return Ok(Value::Int(n));
        }
    }
    // a blob or a binary string of a pushed statement: bytes
    {
        use sqlx::{Column as _, TypeInfo as _};
        let name = row.column(i).type_info().name();
        if name.ends_with("BLOB") || name == "BINARY" || name == "VARBINARY" {
            return Ok(row
                .try_get::<Option<Vec<u8>>, _>(i)?
                .map_or(Value::Null, Value::bin));
        }
    }
    Ok(row
        .try_get::<Option<String>, _>(i)?
        .map_or(Value::Null, Value::Str))
}

/// A MySQL/MariaDB database, exposed as an arbor.
pub struct MysqlAdapter {
    model: RelationalModel,
    /// The connection and the catalog the adapter was made of, for
    /// the door a session's cell asks over them
    /// ([`MysqlAdapter::door`]).
    rt: Rc<tokio::runtime::Runtime>,
    conn: Rc<RefCell<MySqlConnection>>,
    catalog: Rc<Catalog>,
}

impl MysqlAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `crosslinks=order,customer`, written in the URL's query
    /// string): see [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Connect and introspect. `config` is a `mysql://` URL
    /// (`mysql://user@host:3306/db`, or over a socket:
    /// `mysql://user@localhost/db?socket=/run/mysqld/mysqld.sock`).
    /// Rows load lazily, per table on first touch.
    pub fn connect(config: &str) -> Result<Self, MysqlError> {
        Self::connect_impl(config, None)
    }

    /// [`connect`], with one table's fetch filtered by a WHERE
    /// clause (partial pushdown; the engine re-applies the
    /// predicates).
    pub fn connect_filtered(
        config: &str,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, MysqlError> {
        Self::connect_impl(config, Some((table.to_string(), where_sql.to_string())))
    }

    fn connect_impl(config: &str, filter: Option<(String, String)>) -> Result<Self, MysqlError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // (the client parses the address itself: it is handed the
        // login as it reads one, percent-encoded)
        let opts = MySqlConnectOptions::from_str(&quarb::target::for_client(config))?;
        let (conn, catalog) = rt.block_on(async {
            let mut conn = opts.connect().await?;
            let catalog = introspect(&mut conn).await?;
            Ok::<_, sqlx::Error>((conn, catalog))
        })?;
        Ok(Self::over(
            Rc::new(rt),
            Rc::new(RefCell::new(conn)),
            Rc::new(catalog),
            filter,
        ))
    }

    /// The adapter over the connection a plan's door holds, with the
    /// catalog the door read where it read one
    /// (`SQL-OPTIMIZATION.md`, section 7, item 2): a run that ended
    /// in the adapter connected a second time and read the catalog
    /// again.
    pub fn from_door(door: PlanDoor, filter: Option<(String, String)>) -> Result<Self, MysqlError> {
        let PlanDoor { rt, conn, catalog } = door;
        let catalog = match catalog.into_inner() {
            Some(held) => held,
            None => {
                let read = rt.block_on(introspect(&mut conn.borrow_mut()))?;
                Rc::new(read)
            }
        };
        Ok(Self::over(rt, conn, catalog, filter))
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
        conn: Rc<RefCell<MySqlConnection>>,
        catalog: Rc<Catalog>,
        filter: Option<(String, String)>,
    ) -> Self {
        let (door_rt, door_conn, door_catalog) = (rt.clone(), conn.clone(), catalog.clone());
        let specs = catalog.specs.clone();
        // One row source with an optional WHERE: the whole read, the
        // listing under a pushed-down filter, and the keyed read a
        // step makes (`WHERE key IN (…)`) all derive from it.
        let (rt2, conn2) = (rt.clone(), conn.clone());
        let (rt3, conn3) = (rt.clone(), conn.clone());
        let (rt4, conn4) = (rt.clone(), conn.clone());
        let decodes = catalog.clone();
        let streamed_decodes = catalog;
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |t: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    let mut conn = conn.borrow_mut();
                    rt.block_on(fetch_rows(&mut conn, spec, &decodes.decodes[t], w, k))
                        .map_err(|e| e.to_string())
                },
            ),
            filter,
            quarb_relational::quote_backtick,
        )
        // A whole read hands its rows over as the cursor yields them:
        // no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |t, spec, sink| {
            let mut conn = conn4.borrow_mut();
            rt4.block_on(stream_rows(
                &mut conn,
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
            let mut conn = conn3.borrow_mut();
            let sql = format!(
                "SELECT count(*) FROM {}",
                quarb_relational::quote_backtick(&spec.name)
            );
            let row = rt3
                .block_on(sqlx::query(&sql).fetch_one(&mut *conn))
                .map_err(|e| e.to_string())?;
            let n: i64 = row.try_get(0).map_err(|e| e.to_string())?;
            Ok(n.max(0) as usize)
        }))
        // The planner's estimate: `EXPLAIN FORMAT=JSON` names the
        // rows it expects to examine.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let sql = format!(
                "EXPLAIN FORMAT=JSON SELECT * FROM {}{}",
                quarb_relational::quote_backtick(&spec.name),
                quarb_relational::where_suffix(spec, equals, quarb_relational::quote_backtick)
            );
            let mut conn = conn2.borrow_mut();
            let row = rt2
                .block_on(sqlx::query(&sql).fetch_one(&mut *conn))
                .map_err(|e| e.to_string())?;
            let text: String = row.try_get(0).map_err(|e| e.to_string())?;
            let n = quarb_relational::plan_number(&text, "\"rows_examined_per_scan\": ")
                .ok_or("no row estimate")?;
            Ok(quarb_relational::planner_estimate(n, None, false))
        }));
        MysqlAdapter {
            model,
            rt: door_rt,
            conn: door_conn,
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

/// The catalog: every table of the connected database, plus each
/// column's decode kind.
///
/// Read set-based: four statements for the whole database, whatever
/// the number of its tables. It was one statement for the tables'
/// names and then three for every table (`SQL-OPTIMIZATION.md`,
/// section 5.1, read there in source and measured on PostgreSQL:
/// 1 + 3T statements, each awaited before the next). The statements
/// read the views the loop read, with the table's name selected in
/// place of the test on it, so the tables listed, their columns and
/// their keys are the same.
async fn introspect(conn: &mut MySqlConnection) -> Result<Catalog, sqlx::Error> {
    // Every name of the catalog is cast to CHAR. MySQL 8 hands the
    // names of `information_schema` over as binary strings, and the
    // driver decodes no text from one: against MySQL 8.4 the adapter
    // stopped here, at the first row of the first query, with a
    // panic for a message. (It was written against MariaDB, whose
    // catalog answers text.)
    let names: Vec<String> = sqlx::query(
        "SELECT CAST(table_name AS CHAR) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' \
         ORDER BY table_name",
    )
    .fetch_all(&mut *conn)
    .await?
    .iter()
    .map(|r| r.try_get::<String, _>(0))
    .collect::<Result<_, _>>()?;
    // (the view lists a view's columns too: a table that is no base
    // table is left out below)
    let column_rows = sqlx::query(
        "SELECT CAST(table_name AS CHAR), CAST(column_name AS CHAR), \
                CAST(data_type AS CHAR), CAST(column_type AS CHAR) \
         FROM information_schema.columns \
         WHERE table_schema = DATABASE() \
         ORDER BY table_name, ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    // The primary keys (a key of one column names the rows).
    let primary_rows = sqlx::query(
        "SELECT CAST(table_name AS CHAR), CAST(column_name AS CHAR) \
         FROM information_schema.key_column_usage \
         WHERE table_schema = DATABASE() AND constraint_name = 'PRIMARY' \
         ORDER BY table_name, ordinal_position",
    )
    .fetch_all(&mut *conn)
    .await?;
    // Declared foreign keys, straight off key_column_usage: a row a
    // column of a key. A key of several columns declares no
    // reference (`quarb_relational::one_column_keys`, said here in
    // the query: the key's rows counted by its name).
    let foreign_rows = sqlx::query(
        "SELECT CAST(k.table_name AS CHAR), CAST(k.column_name AS CHAR), \
                CAST(k.referenced_table_name AS CHAR), \
                CAST(k.referenced_column_name AS CHAR) \
         FROM information_schema.key_column_usage k \
         WHERE k.table_schema = DATABASE() \
           AND k.referenced_table_name IS NOT NULL \
           AND (SELECT COUNT(*) FROM information_schema.key_column_usage k2 \
                WHERE k2.table_schema = k.table_schema \
                  AND k2.table_name = k.table_name \
                  AND k2.constraint_name = k.constraint_name \
                  AND k2.referenced_table_name IS NOT NULL) = 1 \
         ORDER BY k.table_name, k.constraint_name",
    )
    .fetch_all(&mut *conn)
    .await?;

    let at: std::collections::HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    // each table's rows of the three answers, in the answers' order
    let mut cols_of: Vec<Vec<(String, String, String)>> = vec![Vec::new(); names.len()];
    for r in &column_rows {
        if let Some(&t) = at.get(r.get::<String, _>(0).as_str()) {
            cols_of[t].push((r.get(1), r.get(2), r.get(3)));
        }
    }
    let mut pk_of: Vec<Vec<String>> = vec![Vec::new(); names.len()];
    for r in &primary_rows {
        if let Some(&t) = at.get(r.get::<String, _>(0).as_str()) {
            pk_of[t].push(r.get(1));
        }
    }
    let mut fk_of: Vec<Vec<(String, String, String)>> = vec![Vec::new(); names.len()];
    for r in &foreign_rows {
        if let Some(&t) = at.get(r.get::<String, _>(0).as_str()) {
            fk_of[t].push((r.get(1), r.get(2), r.get(3)));
        }
    }

    let mut specs = Vec::with_capacity(names.len());
    let mut all_decodes = Vec::with_capacity(names.len());
    let mut all_types = Vec::with_capacity(names.len());
    for (t, name) in names.iter().enumerate() {
        let cols = &cols_of[t];
        let columns: Vec<String> = cols.iter().map(|(c, _, _)| c.clone()).collect();
        all_types.push(
            cols.iter()
                .map(|(_, data_type, _)| data_type.clone())
                .collect(),
        );
        // The full column type (`int(11) unsigned`, `tinyint(1)`),
        // the cells' type trait; `tinyint(1)` is MySQL's boolean.
        let column_types: Vec<String> = cols.iter().map(|(_, _, full)| full.clone()).collect();
        // a JSON column declares its cells' notation (spec: Grafting)
        let json_columns: Vec<usize> = cols
            .iter()
            .enumerate()
            .filter(|(_, (_, data_type, _))| data_type.eq_ignore_ascii_case("json"))
            .map(|(i, _)| i)
            .collect();
        let decodes: Vec<Decode> = cols
            .iter()
            .map(|(_, data_type, _)| native_decode(data_type).unwrap_or(Decode::Text))
            .collect();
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
            json_columns,
            column_types,
            stored: None,
        });
        all_decodes.push(decodes);
    }
    Ok(Catalog {
        specs,
        decodes: all_decodes,
        types: all_types,
    })
}

/// The catalog of the connected database as one reading of it holds
/// it ([`introspect`]): the tables' specs, and beside each column how
/// its cells decode and its type as `information_schema` spells it.
/// The adapter is made of it, and a plan's door answers its questions
/// from it once it is held.
pub struct Catalog {
    specs: Vec<TableSpec>,
    decodes: Vec<Vec<Decode>>,
    types: Vec<Vec<String>>,
}

/// What a plan may take a column for, by its type: whether it is
/// numeric, whether it is JSON, and whether its text compares as the
/// engine reads it.
fn column_facts(data_type: &str) -> (bool, bool, bool) {
    let lower = data_type.to_ascii_lowercase();
    let numeric = matches!(
        lower.as_str(),
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "float" | "double" | "decimal"
    );
    let json = lower == "json";
    // text compares exactly: the plan writes a text
    // comparison over the bytes of both sides itself,
    // whatever the column's collation. A blob or a binary
    // string holds bytes, which to the engine have no text
    // (spec: Bytes), where MySQL matches a text literal
    // against them: no text comparison of such a column is
    // the scan's.
    let bytes = matches!(
        lower.as_str(),
        "tinyblob" | "blob" | "mediumblob" | "longblob" | "binary" | "varbinary"
    );
    (numeric, json, !bytes)
}

impl Catalog {
    /// The facts of every column of `tables`, each a table the arbor
    /// lists under that very spelling: what the door's statement
    /// over the same views answers ([`column_catalog_on`]).
    fn facts_of(&self, tables: &[&str]) -> Vec<(String, bool, bool, bool)> {
        let mut out = Vec::new();
        for table in tables {
            let Some(t) = self.specs.iter().position(|s| s.name == *table) else {
                continue;
            };
            for (i, name) in self.specs[t].columns.iter().enumerate() {
                let (numeric, json, exact) = column_facts(&self.types[t][i]);
                out.push((name.clone(), numeric, json, exact));
            }
        }
        out
    }
}

/// One table's rows as a vector: native columns bare, the rest cast
/// to CHAR; row order follows the key when one names rows.
async fn fetch_rows(
    conn: &mut MySqlConnection,
    spec: &TableSpec,
    decodes: &[Decode],
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, sqlx::Error> {
    let mut out = Vec::new();
    stream_rows(conn, spec, decodes, where_sql, limit, &mut |r| out.push(r)).await?;
    Ok(out)
}

/// The same rows handed over one at a time, in the same order, as
/// the cursor yields them.
async fn stream_rows(
    conn: &mut MySqlConnection,
    spec: &TableSpec,
    decodes: &[Decode],
    where_sql: Option<&str>,
    limit: Option<usize>,
    sink: &mut dyn FnMut(RowSpec),
) -> Result<(), sqlx::Error> {
    let select: Vec<String> = spec
        .columns
        .iter()
        .zip(decodes)
        .map(|(c, d)| match d {
            // (a blob is selected as it is: its bytes)
            Decode::Int | Decode::Float | Decode::Bytes => quarb_relational::quote_backtick(c),
            // Text covers both native character columns and every
            // cast column; casting a native text column is a no-op.
            Decode::Text => {
                let q = quarb_relational::quote_backtick(c);
                format!("CAST({q} AS CHAR) AS {q}")
            }
        })
        .collect();
    let order = match spec.pk {
        Some(i) => format!(
            " ORDER BY {}",
            quarb_relational::quote_backtick(&spec.columns[i])
        ),
        None => String::new(),
    };
    let filter = match where_sql {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    };
    // a prefix: the first rows in the order the whole read uses
    let cut = limit.map(|k| format!(" LIMIT {k}")).unwrap_or_default();
    let sql = format!(
        "SELECT {} FROM {}{filter}{order}{cut}",
        select.join(", "),
        quarb_relational::quote_backtick(&spec.name)
    );
    // a row cursor: the rows arrive one at a time and are kept only
    // in the model's own shape
    let mut stream = sqlx::query(&sql).fetch(&mut *conn);
    let mut i = 0i64;
    while let Some(r) = futures_util::TryStreamExt::try_next(&mut stream).await? {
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
/// whether its type is numeric. MySQL converts text to a number in
/// a mixed comparison by rules of its own (`n = 'abc'` is `n = 0`),
/// so a plan is Quarb's scan only where a column compared with a
/// number is numeric and one compared with text is not.
pub fn column_catalog(
    config: &str,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, MysqlError> {
    PlanDoor::connect(config)?.column_catalog(tables)
}

/// [`column_catalog`], over a connection that is open.
async fn column_catalog_on(
    conn: &mut MySqlConnection,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, MysqlError> {
    let mut catalog = Vec::new();
    for table in tables {
        // The table as the arbor lists it: a base table of the
        // database, under this very spelling. The catalog lists a
        // view's columns too, and compares a name by the server's
        // setting for table names (without regard to case on some
        // systems); the scan lists base tables and finds a name
        // exactly. A name the scan has no table for has no column
        // here, and a plan over it is not run (the review of
        // 2026-12-17, bridges B-P2).
        let cols = sqlx::query(
            "SELECT CAST(c.column_name AS CHAR), CAST(c.data_type AS CHAR), \
                    CAST(c.table_name AS CHAR) \
                 FROM information_schema.columns c \
                 JOIN information_schema.tables t \
                   ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
                 WHERE c.table_schema = DATABASE() AND c.table_name = ? \
                   AND t.table_type = 'BASE TABLE' \
                 ORDER BY c.ordinal_position",
        )
        .bind(*table)
        .fetch_all(&mut *conn)
        .await?;
        for r in &cols {
            let listed_as: String = r.get(2);
            if listed_as != *table {
                continue;
            }
            let name: String = r.get(0);
            let data_type: String = r.get(1);
            let (numeric, json, exact) = column_facts(&data_type);
            catalog.push((name, numeric, json, exact));
        }
    }
    Ok(catalog)
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given (the pushdown
/// contract: row order must match the adapter's document order).
pub fn raw_query(
    config: &str,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), MysqlError> {
    PlanDoor::connect(config)?.raw_query(sql, order, join_left)
}

/// [`raw_query`], over a connection that is open. `specs` are the
/// tables' specs as the door holds them, where the plan's order asks
/// for a key.
async fn raw_query_on(
    conn: &mut MySqlConnection,
    specs: Option<&[TableSpec]>,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), MysqlError> {
    // A first-witness JOIN is the engine's only where the ON
    // binds the joined table by a unique key (0.72: the catalog
    // is asked; every such plan was declined before). The keys:
    // the unique indexes, the primary key among them; one with a
    // functional part (no column name) is no key here.
    if let Some((table, cols)) = join_left {
        let rows = sqlx::query(
            "SELECT CAST(index_name AS CHAR), CAST(column_name AS CHAR) \
                 FROM information_schema.statistics \
                 WHERE table_schema = DATABASE() AND table_name = ? AND non_unique = 0 \
                 ORDER BY index_name, seq_in_index",
        )
        .bind(table)
        .fetch_all(&mut *conn)
        .await?;
        let mut keys: Vec<(String, Option<Vec<String>>)> = Vec::new();
        for r in &rows {
            let index: String = r.get(0);
            let column: Option<String> = r.get(1);
            if keys.last().is_none_or(|(last, _)| *last != index) {
                keys.push((index, Some(Vec::new())));
            }
            let columns = &mut keys.last_mut().expect("just pushed").1;
            match (column, columns.as_mut()) {
                (Some(c), Some(list)) => list.push(c),
                _ => *columns = None,
            }
        }
        let keys: Vec<Vec<String>> = keys.into_iter().filter_map(|(_, c)| c).collect();
        if !quarb_relational::binds_unique_key(&keys, cols) {
            return Err(MysqlError::Plan(
                quarb_relational::not_bound_by_a_unique_key(table),
            ));
        }
    }
    // The plan's order: its own sort where it has one, then
    // the primary keys the whole reads are ordered by. A plan
    // that needs a key a table lacks could not keep the scan's
    // order, and declines.
    let sql = match specs {
        Some(specs) => {
            let key_of = |name: &str| {
                specs
                    .iter()
                    .find(|s| s.name == name)
                    .and_then(|s| s.pk.map(|i| s.columns[i].clone()))
            };
            let clause =
                quarb_relational::order_clause(order, &key_of, &|t, k| format!("`{t}`.`{k}`"))
                    .map_err(MysqlError::Plan)?;
            format!("{sql}{clause}")
        }
        None => sql.to_string(),
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let rows = sqlx::query(&sql).fetch_all(&mut *conn).await?;
    let cols: Vec<String> = rows
        .first()
        .map(|r| {
            use sqlx::Column as _;
            r.columns().iter().map(|c| c.name().to_string()).collect()
        })
        .unwrap_or_default();
    // Without catalog types per result column, decode by probing:
    // int, then float, then text (see [`raw_cell`]). A non-null
    // value none of the three accept surfaces its decode error so
    // the caller falls back to the scan path rather than getting a
    // spurious null.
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

/// One connection for the length of a plan (the review of
/// 2026-11-23, adapters R4): the catalog its column types are held
/// against and the statement itself are asked over it. (Each
/// question connected again: [`column_catalog`] and [`raw_query`]
/// are this door opened for one question.)
pub struct PlanDoor {
    rt: Rc<tokio::runtime::Runtime>,
    conn: Rc<RefCell<MySqlConnection>>,
    catalog: std::cell::OnceCell<Rc<Catalog>>,
}

impl PlanDoor {
    /// Connect. `config` is as [`MysqlAdapter::connect`] takes it.
    pub fn connect(config: &str) -> Result<Self, MysqlError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        // (the client parses the address itself: it is handed the
        // login as it reads one, percent-encoded)
        let opts = MySqlConnectOptions::from_str(&quarb::target::for_client(config))?;
        let conn = rt.block_on(opts.connect())?;
        Ok(PlanDoor {
            rt: Rc::new(rt),
            conn: Rc::new(RefCell::new(conn)),
            catalog: std::cell::OnceCell::new(),
        })
    }

    /// The database's catalog, read at the first question that needs
    /// it and kept ([`introspect`]). (A plan in a table's key order
    /// read it at every statement.)
    fn catalog(&self) -> Result<&Catalog, MysqlError> {
        if self.catalog.get().is_none() {
            let read = self.rt.block_on(introspect(&mut self.conn.borrow_mut()))?;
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
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, MysqlError> {
        let specs = &self.catalog()?.specs;
        Ok(specs
            .iter()
            .find(|s| s.name == table)
            .map(|s| s.columns.clone())
            .unwrap_or_default())
    }

    /// Read the catalog now, where the run will need it whole: a
    /// plan in a table's key order, and every run that ends in the
    /// adapter ([`MysqlAdapter::from_door`]). The door's later
    /// questions are then lookups in it.
    pub fn hold_catalog(&self) -> Result<(), MysqlError> {
        self.catalog().map(|_| ())
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, MysqlError> {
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
    /// With no column, for a cut of the first or the last rows
    /// (`quarb_sql::head_rows_where`): the key alone, whose order is
    /// the table's whatever its type.
    /// MySQL keeps no nan.
    pub fn top_rows_key(
        &self,
        table: &str,
        column: Option<&str>,
    ) -> Result<Option<(String, Option<&'static str>)>, MysqlError> {
        let catalog = self.catalog()?;
        let Some(t) = catalog.specs.iter().position(|s| s.name == table) else {
            return Ok(None);
        };
        let spec = &catalog.specs[t];
        let number = column.is_none_or(|column| {
            spec.columns
                .iter()
                .position(|c| c == column)
                .is_some_and(|i| matches!(catalog.decodes[t][i], Decode::Int | Decode::Float))
        });
        let key = spec
            .pk
            .filter(|_| number)
            .map(|pk| quarb_relational::quote_backtick(&spec.columns[pk]));
        Ok(key.map(|key| (key, None)))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// From the catalog the door holds, where it holds one; else one
    /// statement a table of the plan, which is all an unordered
    /// aggregate of a one-shot run asks of the catalog.
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, MysqlError> {
        match self.catalog.get() {
            Some(held) => Ok(held.facts_of(tables)),
            None => self
                .rt
                .block_on(column_catalog_on(&mut self.conn.borrow_mut(), tables)),
        }
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order: &quarb_relational::PlanOrder<'_>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), MysqlError> {
        let specs = match order.table {
            Some(_) => Some(self.catalog()?.specs.as_slice()),
            None => None,
        };
        self.rt.block_on(raw_query_on(
            &mut self.conn.borrow_mut(),
            specs,
            sql,
            order,
            join_left,
        ))
    }
}

impl ArborAdapter for MysqlAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
}

#[cfg(test)]
mod address_tests {
    use super::*;

    /// A password that holds `?`, `#` or `/` reaches the client as
    /// the engine reads it: the client's own parser took the mark
    /// for the end of the authority and refused the address,
    /// `invalid port number`. (Lang's probes of 2026-12-17.)
    #[test]
    fn a_password_with_a_mark_reaches_the_client() {
        for written in [
            "mysql://root:wr?ng@127.0.0.1:13306/music",
            "mysql://root:wr#ng@127.0.0.1:13306/music",
            "mysql://root:wr/ng@127.0.0.1:13306/music",
        ] {
            assert!(MySqlConnectOptions::from_str(written).is_err(), "{written}");
            let opts = MySqlConnectOptions::from_str(&quarb::target::for_client(written))
                .unwrap_or_else(|e| panic!("{written}: {e}"));
            assert_eq!(opts.get_host(), "127.0.0.1", "{written}");
            assert_eq!(opts.get_port(), 13306, "{written}");
            assert_eq!(opts.get_username(), "root", "{written}");
            assert_eq!(opts.get_database(), Some("music"), "{written}");
        }
    }
}
