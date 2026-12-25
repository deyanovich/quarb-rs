//! DuckDB adapter for the Quarb query engine.
//!
//! The fifth catalog driver over the shared relational model —
//! and the side door to the columnar world: DuckDB reads Parquet
//! and CSV natively, so a `CREATE VIEW ... AS SELECT * FROM
//! read_parquet('data.parquet')` makes columnar files first-class
//! Quarb inputs through this adapter.
//!
//! Catalog from `information_schema` (tables and views, columns,
//! declared PRIMARY KEY / FOREIGN KEY constraints — DuckDB
//! records them), rows lazy per table, native decoding for the
//! numeric/text families with text fallback. `raw_query` serves
//! the pushdown ladder: DuckDB is the fastest scan engine in the
//! fleet, so pushed queries fly. Read-only (the connection opens
//! `ACCESS_MODE=READ_ONLY`).

use duckdb::Connection;
use quarb::{ArborAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};

/// An error opening or loading a database.
#[derive(Debug, thiserror::Error)]
pub enum DuckdbError {
    #[error("duckdb: {0}")]
    Duckdb(#[from] duckdb::Error),
    #[error("{0}")]
    Plan(String),
    #[error("duckdb: {0}")]
    Schema(String),
}

/// The database open read-only, in the schema the mount names
/// (`shop.duckdb?schema=archive`; the user's ruling AS140 (iii) of
/// 2026-12-16) or in `main`. The catalogue statements read the
/// connection's current schema, and a statement's bare table names
/// are found there, so the adapter's questions and a plan's are one
/// schema's. A schema the database does not have is refused, naming
/// the ones it has. (Four of the statements asked for a table by its
/// name in any schema: a table of another schema that bore the name
/// lent its key and its estimate.)
fn connection(path: &std::path::Path, schema: Option<&str>) -> Result<Connection, DuckdbError> {
    let conn = Connection::open_with_flags(
        path,
        duckdb::Config::default().access_mode(duckdb::AccessMode::ReadOnly)?,
    )?;
    let Some(schema) = schema else {
        return Ok(conn);
    };
    let mut there: Vec<String> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT schema_name FROM information_schema.schemata \
             WHERE catalog_name = current_database() \
               AND schema_name NOT IN ('information_schema', 'pg_catalog') \
             ORDER BY schema_name",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            there.push(r.get::<_, String>(0)?);
        }
    }
    if !there.iter().any(|s| s == schema) {
        return Err(DuckdbError::Schema(format!(
            "schema={schema}: the database has no such schema (its schemas: {})",
            there.join(", ")
        )));
    }
    conn.execute_batch(&format!("SET schema = '{}'", schema.replace('\'', "''")))?;
    Ok(conn)
}

/// A DuckDB database, exposed as an arbor.
pub struct DuckdbAdapter {
    model: RelationalModel,
    /// The connection the adapter reads over and the schema the
    /// mount names, for the door a session's cell asks beside it
    /// ([`DuckdbAdapter::door`]).
    conn: std::rc::Rc<Connection>,
    schema: Option<String>,
    /// The catalog as the adapter read it at the mount, for that
    /// door: the tables' specs, and their unique keys where a
    /// session asked for them to be held
    /// ([`DuckdbAdapter::hold_catalog`]).
    specs: std::rc::Rc<Vec<TableSpec>>,
    uniques: std::cell::OnceCell<std::rc::Rc<Uniques>>,
}

/// The unique keys of each table of a schema, by the table's name:
/// its primary key and its UNIQUE constraints, each as its columns.
type Uniques = std::collections::HashMap<String, Vec<Vec<String>>>;

/// Split a `TimeUnit`-scaled count into whole seconds and the
/// non-negative sub-second nanosecond remainder (so pre-epoch values
/// floor toward the earlier second, matching instant/duration nanos).
fn secs_nanos(unit: duckdb::types::TimeUnit, v: i64) -> (i64, u32) {
    use duckdb::types::TimeUnit;
    let per_sec: i64 = match unit {
        TimeUnit::Second => 1,
        TimeUnit::Millisecond => 1_000,
        TimeUnit::Microsecond => 1_000_000,
        TimeUnit::Nanosecond => 1_000_000_000,
    };
    let nanos_per = 1_000_000_000 / per_sec;
    (
        v.div_euclid(per_sec),
        (v.rem_euclid(per_sec) * nanos_per) as u32,
    )
}

/// A cell of a column declared `TIMESTAMP WITH TIME ZONE` is a
/// point of the timeline, `Z`; a plain `TIMESTAMP` is wall time and
/// stays written with no offset (ruling 2026-11-10: an instant with
/// no offset is the one an offset can be declared on). The value
/// reference hands both alike, so the column's declared type says.
fn with_zone(v: Value, declared: Option<&String>) -> Value {
    let zoned = declared.is_some_and(|t| {
        let t = t.to_ascii_uppercase();
        t.contains("WITH TIME ZONE") || t.contains("TIMESTAMPTZ")
    });
    match v {
        Value::Instant {
            secs,
            nanos,
            offset_min: None,
            calendar,
        } if zoned => Value::Instant {
            secs,
            nanos,
            offset_min: Some(0),
            calendar,
        },
        other => other,
    }
}

fn cell(row: &duckdb::Row<'_>, i: usize) -> Value {
    use duckdb::types::ValueRef;
    match row.get_ref(i) {
        Ok(ValueRef::Null) => Value::Null,
        Ok(ValueRef::Boolean(b)) => Value::Bool(b),
        Ok(ValueRef::TinyInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::SmallInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::Int(n)) => Value::Int(n as i64),
        Ok(ValueRef::BigInt(n)) => Value::Int(n),
        Ok(ValueRef::UTinyInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::USmallInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::UInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::UBigInt(n)) => Value::Int(n as i64),
        Ok(ValueRef::Float(f)) => Value::Float(f as f64),
        Ok(ValueRef::Double(f)) => Value::Float(f),
        Ok(ValueRef::Text(t)) => Value::Str(String::from_utf8_lossy(t).into_owned()),
        // The families `as_str()` never covers — decoded natively
        // rather than falling through to null. A 128-bit integer
        // narrows when it fits and keeps its decimal text when it
        // doesn't (i64 can't hold every HUGEINT).
        Ok(ValueRef::HugeInt(n)) => match i64::try_from(n) {
            Ok(v) => Value::Int(v),
            Err(_) => Value::Str(n.to_string()),
        },
        // DECIMAL joins the numeric family as a float (quarb has no
        // fixed-point scalar); the exact text is the fallback if it
        // somehow won't parse.
        Ok(ValueRef::Decimal(d)) => {
            let s = d.to_string();
            match s.parse::<f64>() {
                Ok(f) => Value::Float(f),
                Err(_) => Value::Str(s),
            }
        }
        // TIMESTAMP / DATE land on the UTC timeline; a DATE is a
        // midnight instant with no offset, so it prints as a bare date.
        Ok(ValueRef::Timestamp(unit, v)) => {
            let (secs, nanos) = secs_nanos(unit, v);
            Value::Instant {
                secs,
                nanos,
                offset_min: None,
                calendar: Default::default(),
            }
        }
        Ok(ValueRef::Date32(days)) => Value::Instant {
            secs: days as i64 * 86_400,
            nanos: 0,
            offset_min: None,
            calendar: Default::default(),
        },
        // TIME reads as the span from midnight; INTERVAL by DuckDB's
        // month = 30d, day = 24h expansion.
        Ok(ValueRef::Time64(unit, v)) => {
            let (secs, nanos) = secs_nanos(unit, v);
            Value::seconds(secs, nanos)
        }
        Ok(ValueRef::Interval {
            months,
            days,
            nanos,
        }) => {
            let total = (months as i128) * 30 * 86_400 * 1_000_000_000
                + (days as i128) * 86_400 * 1_000_000_000
                + nanos as i128;
            Value::seconds(
                total.div_euclid(1_000_000_000) as i64,
                total.rem_euclid(1_000_000_000) as u32,
            )
        }
        // A blob holds bytes (spec: Bytes; the user's ruling of
        // 2026-12-05, AS102: bytes on every driver, where this one
        // answered their hex digits as a text). A binary of a fixed
        // size is no blob (the driver has handed a UUID over so,
        // where the one locked here hands its text): it keeps the
        // hex text it had. The result's own column type says which,
        // so a row read by the scan and one a pushed statement
        // answers read alike.
        Ok(ValueRef::Blob(b)) => {
            let fixed = matches!(
                row.as_ref().column_type(i),
                duckdb::arrow::datatypes::DataType::FixedSizeBinary(_)
            );
            if fixed {
                Value::Str(b.iter().map(|byte| format!("{byte:02x}")).collect())
            } else {
                Value::bin(b.to_vec())
            }
        }
        // Nested / enum types have no scalar shape here.
        Ok(_) => Value::Null,
        Err(_) => Value::Null,
    }
}

impl DuckdbAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `?crosslinks=order,customer`): see
    /// [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Open a `.duckdb` file read-only; the catalog now, each
    /// table's rows on first touch.
    pub fn open(path: &std::path::Path) -> Result<Self, DuckdbError> {
        Self::open_impl(path, None, None)
    }

    /// [`open`](Self::open) in the schema the mount names, `main`
    /// where it names none.
    pub fn open_in(path: &std::path::Path, schema: Option<&str>) -> Result<Self, DuckdbError> {
        Self::open_impl(path, schema, None)
    }

    /// [`open_filtered`](Self::open_filtered) in the schema the mount
    /// names.
    pub fn open_filtered_in(
        path: &std::path::Path,
        schema: Option<&str>,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, DuckdbError> {
        Self::open_impl(
            path,
            schema,
            Some((table.to_string(), where_sql.to_string())),
        )
    }

    /// [`open`], with one table's listing filtered by a WHERE clause
    /// (partial pushdown; the engine re-applies the predicates, and
    /// steps into the table go by key, unfiltered).
    ///
    /// [`open`]: Self::open
    pub fn open_filtered(
        path: &std::path::Path,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, DuckdbError> {
        Self::open_impl(path, None, Some((table.to_string(), where_sql.to_string())))
    }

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

    fn open_impl(
        path: &std::path::Path,
        schema: Option<&str>,
        filter: Option<(String, String)>,
    ) -> Result<Self, DuckdbError> {
        let conn = connection(path, schema)?;
        let specs = introspect(&conn)?;
        let read = std::rc::Rc::new(specs.clone());
        // One row source with an optional WHERE: the whole read and
        // the keyed read a step makes (`WHERE key IN (…)`).
        let conn = std::rc::Rc::new(conn);
        let held = conn.clone();
        let conn2 = conn.clone();
        let conn3 = conn.clone();
        let streamed = conn.clone();
        let model = RelationalModel::lazy_where(
            specs,
            std::rc::Rc::new(
                move |_: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                    fetch_rows(&conn, spec, w, k).map_err(|e| e.to_string())
                },
            ),
            filter,
            quarb_relational::quote_double,
        )
        // A whole read hands its rows over as the statement steps to
        // them: no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |_, spec, sink| {
            stream_rows(&streamed, spec, None, None, sink).map_err(|e| e.to_string())
        }))
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_counter(Box::new(move |_, spec| {
            // (the name as the catalog gave it, quoted: it was
            // written bare here and in the fetch below, so a table
            // named `order` or `my table` was listed and could not
            // be read. The review of 2026-12-17, bridges-sql W-10.)
            conn3
                .query_row(
                    &format!(
                        "SELECT count(*) FROM {}",
                        quarb_relational::quote_double(&spec.name)
                    ),
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n.max(0) as usize)
                .map_err(|e| e.to_string())
        }))
        // The catalog's own estimate of the table's rows, read
        // without a scan.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let n: i64 = conn2
                .query_row(
                    "SELECT estimated_size FROM duckdb_tables() \
                     WHERE schema_name = current_schema() AND table_name = ?",
                    [spec.name.as_str()],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok(quarb::Estimate {
                nodes: (0, n.max(0) as u64),
                bytes: None,
                requests: Some(0),
                latency: quarb::Latency::Local,
                confidence: if equals.is_empty() {
                    quarb::Confidence::Bound
                } else {
                    quarb::Confidence::Guess
                },
            })
        }));
        Ok(DuckdbAdapter {
            model,
            conn: held,
            schema: schema.map(str::to_string),
            specs: read,
            uniques: Default::default(),
        })
    }

    /// A human-readable locator: `/table/key` for rows.
    pub fn locator(&self, node: NodeId) -> String {
        self.model.locator(node)
    }

    /// The relational model behind the adapter, on which a session
    /// sets a cell's prefilter (`RelationalModel::filter_listing`).
    pub fn model(&self) -> &RelationalModel {
        &self.model
    }

    /// Hold the catalog as the adapter read it, for the doors of a
    /// session's lines ([`DuckdbAdapter::door`]): asked where a
    /// session mounts the file. The specs are held from the opening;
    /// the unique keys, which only a plan with a join asks for, are
    /// read here, in one statement. "The tables and the columns that
    /// a session knows of a source are the ones it read at the mount,
    /// until remount, whatever the kind of the source" (spec: The
    /// session's sources; the user's ruling of 2026-12-23, L119).
    pub fn hold_catalog(&self) -> Result<(), DuckdbError> {
        if self.uniques.get().is_some() {
            return Ok(());
        }
        let mut uniques = Uniques::new();
        let mut stmt = self.conn.prepare(
            "SELECT table_name, array_to_string(constraint_column_names, chr(31)) \
             FROM duckdb_constraints() \
             WHERE schema_name = current_schema() \
               AND constraint_type IN ('PRIMARY KEY', 'UNIQUE')",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let table: String = r.get(0)?;
            let columns: String = r.get(1)?;
            uniques
                .entry(table)
                .or_default()
                .push(columns.split('\u{1f}').map(str::to_string).collect());
        }
        let _ = self.uniques.set(std::rc::Rc::new(uniques));
        Ok(())
    }

    /// Another connection to the database the adapter has open, in
    /// the mount's schema: a door of its own would open the file a
    /// second time in the process.
    fn beside(&self) -> Result<Connection, DuckdbError> {
        let conn = self.conn.try_clone()?;
        if let Some(schema) = &self.schema {
            conn.execute_batch(&format!("SET schema = '{}'", schema.replace('\'', "''")))?;
        }
        Ok(conn)
    }

    /// The door of a session's line, beside the adapter that stands
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6): a connection of its
    /// own for the line's statement and what it asks of the rows, and
    /// for everything it asks of the catalog the one the adapter read
    /// at the mount ([`DuckdbAdapter::hold_catalog`]). A table or a
    /// column made in the file since is then unknown to a plan as it
    /// is to the session's tree, and a statement over a name that is
    /// gone is the database's to refuse, as over a server. (The door
    /// read the file's own catalog at each line.)
    pub fn door(&self) -> Result<PlanDoor, DuckdbError> {
        self.hold_catalog()?;
        Ok(PlanDoor {
            conn: self.beside()?,
            specs: std::cell::OnceCell::from(self.specs.clone()),
            held: self.uniques.get().cloned(),
        })
    }
}

/// The catalog: base tables and views of the connection's schema,
/// `main` unless the mount names another ([`connection`]).
fn introspect(conn: &Connection) -> Result<Vec<TableSpec>, DuckdbError> {
    let mut names = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = current_schema() ORDER BY table_name",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            names.push(r.get::<_, String>(0)?);
        }
    }
    let mut specs = Vec::new();
    for name in names {
        let mut columns = Vec::new();
        let mut json_columns = Vec::new();
        let mut column_types: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT column_name, data_type FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = ? \
                 ORDER BY ordinal_position",
            )?;
            let mut rows = stmt.query([&name])?;
            while let Some(r) = rows.next()? {
                // a JSON column declares its cells' notation (spec:
                // Grafting)
                let declared: String = r.get(1)?;
                if declared.eq_ignore_ascii_case("json") {
                    json_columns.push(columns.len());
                }
                columns.push(r.get::<_, String>(0)?);
                column_types.push(declared);
            }
        }
        // Keys via DuckDB's native constraint catalog
        // (information_schema's constraint_column_usage reports
        // the referencing side for FKs — useless for targets).
        let one_name = |v: &duckdb::types::Value| -> Option<String> {
            match v {
                duckdb::types::Value::List(items) if items.len() == 1 => match &items[0] {
                    duckdb::types::Value::Text(s) => Some(s.clone()),
                    _ => None,
                },
                _ => None,
            }
        };
        let mut pk = None;
        // (the declared primary key's columns, in the key's order)
        let mut key: Vec<usize> = Vec::new();
        let mut fks = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT constraint_type, constraint_column_names, \
                        referenced_table, referenced_column_names \
                 FROM duckdb_constraints() \
                 WHERE schema_name = current_schema() AND table_name = ? \
                   AND constraint_type IN ('PRIMARY KEY', 'FOREIGN KEY')",
            )?;
            let mut rows = stmt.query([&name])?;
            while let Some(r) = rows.next()? {
                let kind: String = r.get(0)?;
                let cols: duckdb::types::Value = r.get(1)?;
                if kind == "PRIMARY KEY" {
                    if let Some(c) = one_name(&cols) {
                        pk = columns.iter().position(|x| *x == c);
                    }
                    if let duckdb::types::Value::List(names) = &cols {
                        key = names
                            .iter()
                            .filter_map(|n| match n {
                                duckdb::types::Value::Text(s) => {
                                    columns.iter().position(|x| x == s)
                                }
                                _ => None,
                            })
                            .collect();
                    }
                } else {
                    let target: String = r.get(2)?;
                    let rcols: duckdb::types::Value = r.get(3)?;
                    if let (Some(from), Some(to)) = (one_name(&cols), one_name(&rcols))
                        && let Some(idx) = columns.iter().position(|x| *x == from)
                    {
                        fks.push((idx, target, to));
                    }
                }
            }
        }
        specs.push(TableSpec {
            name,
            columns,
            pk,
            key,
            fks,
            json_columns,
            column_types,
            stored: None,
        });
    }
    Ok(specs)
}

/// One table's rows as a vector; order follows the key when one
/// names rows.
fn fetch_rows(
    conn: &Connection,
    spec: &TableSpec,
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, DuckdbError> {
    let mut out = Vec::new();
    stream_rows(conn, spec, where_sql, limit, &mut |r| out.push(r))?;
    Ok(out)
}

/// The same rows handed over one at a time, in the same order: a
/// whole read gives the model each row as the statement steps to it,
/// and holds no vector of the table.
fn stream_rows(
    conn: &Connection,
    spec: &TableSpec,
    where_sql: Option<&str>,
    limit: Option<usize>,
    sink: &mut dyn FnMut(RowSpec),
) -> Result<(), DuckdbError> {
    // a prefix: the first rows in the order the whole read uses
    let cut = limit.map(|k| format!(" LIMIT {k}")).unwrap_or_default();
    let cols = spec
        .columns
        .iter()
        .map(|c| quarb_relational::quote_double(c))
        .collect::<Vec<_>>()
        .join(", ");
    let order = match spec.pk {
        Some(i) => format!(
            " ORDER BY {}",
            quarb_relational::quote_double(&spec.columns[i])
        ),
        None => String::new(),
    };
    let filter = match where_sql {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {cols} FROM {}{filter}{order}{cut}",
        quarb_relational::quote_double(&spec.name)
    ))?;
    let mut rows = stmt.query([])?;
    let mut i = 0i64;
    while let Some(r) = rows.next()? {
        i += 1;
        sink(RowSpec {
            rowid: Some(i),
            values: (0..spec.columns.len())
                .map(|c| with_zone(cell(r, c), spec.column_types.get(c)))
                .collect(),
        });
    }
    Ok(())
}

/// Execute pushed-down SQL directly: the column names and rows,
/// ordered by `order_table`'s key when one is given (the pushdown
/// contract: row order must match the adapter's document order).
/// The catalog for a plan's column types: every column of `tables`
/// with whether its type is numeric, and whether it is declared
/// JSON. A sort, a fold and a distinct count are the scan's only
/// over a numeric column, and DuckDB would run them over a text one
/// by its own collation and grouping: the caller asks here first.
pub fn column_catalog(
    path: &std::path::Path,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, DuckdbError> {
    PlanDoor::open(path)?.column_catalog(tables)
}

/// [`column_catalog`], over a connection that is open.
fn column_catalog_on(
    conn: &Connection,
    tables: &[&str],
) -> Result<Vec<(String, bool, bool, bool)>, DuckdbError> {
    let mut catalog = Vec::new();
    for table in tables {
        let mut stmt = conn.prepare(
            "SELECT column_name, data_type FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name = ? \
             ORDER BY ordinal_position",
        )?;
        let mut rows = stmt.query([table])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(0)?;
            let declared: String = r.get(1)?;
            catalog.push(column_fact(name, &declared));
        }
    }
    Ok(catalog)
}

/// One column as a plan's assumptions are held against it, of its
/// name and its type as the catalog declares it.
fn column_fact(name: String, declared: &str) -> (String, bool, bool, bool) {
    let d = declared.to_ascii_uppercase();
    // the integer, floating and decimal types (DECIMAL(18,3)
    // carries its parameters in the name)
    let base = d.split('(').next().unwrap_or("").trim();
    let numeric = matches!(
        base,
        "TINYINT"
            | "SMALLINT"
            | "INTEGER"
            | "BIGINT"
            | "HUGEINT"
            | "UTINYINT"
            | "USMALLINT"
            | "UINTEGER"
            | "UBIGINT"
            | "UHUGEINT"
            | "FLOAT"
            | "DOUBLE"
            | "DECIMAL"
    );
    // text compares by bytes (a column declared under a
    // collation is not looked for). A blob holds bytes, which
    // to the engine have no text (spec: Bytes), so no text
    // comparison of such a column is the scan's and none is
    // taken to compare exactly, as on SQLite.
    (name, numeric, d == "JSON", d != "BLOB")
}

/// A plan's float sums in the form that adds in key order (0.71).
/// DuckDB adds a float column plainly and across its threads: the
/// last digits of a sum move from run to run. `fsum(x ORDER BY key)`
/// is its compensated sum in the order the scan reads the rows: the
/// same number every run, and on ordinary columns the engine's
/// careful sum to the last digit (the two methods part on a column
/// of huge cancelling terms). A four-byte column is widened first.
/// `None` for a column that is no float, where SUM is exact; a table
/// with no single-column key keeps the plain sum.
pub fn float_sum_forms(
    path: &std::path::Path,
    sums: &[quarb_relational::FloatSum<'_>],
) -> Result<Vec<Option<String>>, DuckdbError> {
    PlanDoor::open(path)?.float_sum_forms(sums)
}

/// [`float_sum_forms`], over the tables' specs as its door read
/// them, and each column's type as `type_of` answers it: of the
/// database for a one-shot run's door, of the catalog a session read
/// at the mount for the door of one of its lines.
fn float_sum_forms_on(
    type_of: &dyn Fn(&str, &str) -> Option<String>,
    specs: &[TableSpec],
    sums: &[quarb_relational::FloatSum<'_>],
) -> Result<Vec<Option<String>>, DuckdbError> {
    let mut forms = Vec::new();
    for s in sums {
        let data_type: Option<String> = type_of(s.table, s.column);
        let value = match data_type.as_deref() {
            Some("DOUBLE") => s.column_sql.to_string(),
            Some("FLOAT" | "REAL") => format!("({})::DOUBLE", s.column_sql),
            _ => {
                forms.push(None);
                continue;
            }
        };
        let key_of = |table: &str| {
            specs
                .iter()
                .find(|t| t.name == table)
                .and_then(|t| t.pk.map(|i| t.columns[i].clone()))
        };
        let keys = s.keys(&key_of, &|t, k| format!("\"{t}\".\"{k}\""));
        forms.push(match keys {
            Some(keys) => Some(format!(
                "{}({value} ORDER BY {keys})",
                if s.mean { "favg" } else { "fsum" }
            )),
            None if value != s.column_sql => {
                Some(format!("{}({value})", if s.mean { "avg" } else { "sum" }))
            }
            None => None,
        });
    }
    Ok(forms)
}

pub fn raw_query(
    path: &std::path::Path,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), DuckdbError> {
    PlanDoor::open(path)?.raw_query(sql, order, join_left)
}

/// [`raw_query`], over a door that is open: its connection, and
/// the tables' specs where the plan's order asks for a key.
fn raw_query_on(
    door: &PlanDoor,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), DuckdbError> {
    let conn = &door.conn;
    // A first-witness JOIN is the engine's only where the ON binds
    // the joined table by a unique key (0.72: the catalog is asked;
    // every such plan was declined before). The keys: the primary
    // key and the UNIQUE constraints (a unique index made apart from
    // the table is not looked for, and such a plan scans).
    if let Some((table, cols)) = join_left {
        let keys: Vec<Vec<String>> = match &door.held {
            // (a session's line: the keys the session read at the
            // mount)
            Some(held) => held.get(table).cloned().unwrap_or_default(),
            None => {
                let mut stmt = conn.prepare(
                    "SELECT array_to_string(constraint_column_names, chr(31)) \
                     FROM duckdb_constraints() \
                     WHERE schema_name = current_schema() AND table_name = ? \
                       AND constraint_type IN ('PRIMARY KEY', 'UNIQUE')",
                )?;
                let mut rows = stmt.query([table])?;
                let mut keys: Vec<Vec<String>> = Vec::new();
                while let Some(r) = rows.next()? {
                    let columns: String = r.get(0)?;
                    keys.push(columns.split('\u{1f}').map(str::to_string).collect());
                }
                keys
            }
        };
        if !quarb_relational::binds_unique_key(&keys, cols) {
            return Err(DuckdbError::Plan(
                quarb_relational::not_bound_by_a_unique_key(table),
            ));
        }
    }
    // The plan's order: its own sort where it has one, then the
    // primary keys the whole reads are ordered by. A plan that needs
    // a key a table lacks could not keep the scan's order, and
    // declines.
    let sql = match order.table {
        Some(_) => {
            let specs = door.specs()?;
            let key_of = |name: &str| {
                specs
                    .iter()
                    .find(|s| s.name == name)
                    .and_then(|s| s.pk.map(|i| s.columns[i].clone()))
            };
            let clause =
                quarb_relational::order_clause(order, &key_of, &|t, k| format!("\"{t}\".\"{k}\""))
                    .map_err(DuckdbError::Plan)?;
            format!("{sql}{clause}")
        }
        None => sql.to_string(),
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let mut stmt = conn.prepare(&sql)?;
    // duckdb's column metadata materializes on execution.
    let mut rows = stmt.query([])?;
    let mut out: Vec<Vec<Value>> = Vec::new();
    let mut n = 0;
    while let Some(r) = rows.next()? {
        if n == 0 {
            n = r.as_ref().column_count();
        }
        out.push((0..n).map(|i| cell(r, i)).collect());
    }
    drop(rows);
    let cols: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
    Ok((cols, out))
}

/// One connection for the length of a plan (the review of
/// 2026-11-23, adapters R4): the catalog its column types are held
/// against, the forms of its float sums and the statement itself are
/// asked over it, and the tables' specs are read once. (Each
/// question opened the file again, and a plan with a sum read the
/// whole catalog twice: [`column_catalog`], [`float_sum_forms`] and
/// [`raw_query`] are this door opened for one question.)
pub struct PlanDoor {
    conn: Connection,
    specs: std::cell::OnceCell<std::rc::Rc<Vec<TableSpec>>>,
    /// The door of a session's line ([`DuckdbAdapter::door`]): the
    /// specs are the ones the session read at the mount, these are
    /// the unique keys it read, and everything the door asks of the
    /// catalog is answered from the two. None for a one-shot run's
    /// door, which asks the database.
    held: Option<std::rc::Rc<Uniques>>,
}

impl PlanDoor {
    /// Open the database, read-only.
    pub fn open(path: &std::path::Path) -> Result<Self, DuckdbError> {
        Self::open_in(path, None)
    }

    /// [`open`](Self::open) in the schema the mount names.
    pub fn open_in(path: &std::path::Path, schema: Option<&str>) -> Result<Self, DuckdbError> {
        Ok(PlanDoor {
            conn: connection(path, schema)?,
            specs: std::cell::OnceCell::new(),
            held: None,
        })
    }

    /// The tables' specs, read at the first question that needs a
    /// key and kept.
    fn specs(&self) -> Result<&[TableSpec], DuckdbError> {
        if self.specs.get().is_none() {
            let read = introspect(&self.conn)?;
            let _ = self.specs.set(std::rc::Rc::new(read));
        }
        Ok(self
            .specs
            .get()
            .expect("the specs were just read")
            .as_slice())
    }

    /// The columns of `table` as the door's catalog lists them, in
    /// the catalog's order; none where it lists no such table. Read
    /// as the adapter reads its own, so that a session holds the two
    /// lists against each other.
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, DuckdbError> {
        Ok(self
            .specs()?
            .iter()
            .find(|s| s.name == table)
            .map(|s| s.columns.clone())
            .unwrap_or_default())
    }

    /// The columns of `table` as the database lists them now,
    /// whatever catalog the door holds: asked of the database, in the
    /// statement the adapter reads a table's columns by
    /// ([`introspect`]), where a session asks whether the catalog it
    /// holds is stale. None where the database lists no such table.
    pub fn columns_now(&self, table: &str) -> Result<Vec<String>, DuckdbError> {
        let mut stmt = self.conn.prepare(
            "SELECT column_name FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name = ? \
             ORDER BY ordinal_position",
        )?;
        let mut rows = stmt.query([table])?;
        let mut columns = Vec::new();
        while let Some(r) = rows.next()? {
            columns.push(r.get::<_, String>(0)?);
        }
        Ok(columns)
    }

    /// For the prefilter of a `top` or `bottom` that answers rows
    /// (`quarb_sql::top_rows_where`): the key column of `table` as
    /// the door's statements write it, quoted, where a single column
    /// is its key and the scan reads `column` as a number, with the
    /// database's test that such a number is nan where the column
    /// may hold one (`{}` for the column). The database's order of
    /// the column is then the engine's. A
    /// decimal is read as a float: one of more than fifteen digits
    /// may lose its last ones there, and no key is answered for it.
    /// With no column, for a cut of the first or the last rows
    /// (`quarb_sql::head_rows_where`): the key alone, whose order is
    /// the table's whatever its type.
    pub fn top_rows_key(
        &self,
        table: &str,
        column: Option<&str>,
    ) -> Result<Option<(String, Option<&'static str>)>, DuckdbError> {
        let Some(spec) = self.specs()?.iter().find(|s| s.name == table) else {
            return Ok(None);
        };
        let key = spec
            .pk
            .map(|pk| quarb_relational::quote_double(&spec.columns[pk]));
        let Some(column) = column else {
            return Ok(key.map(|key| (key, None)));
        };
        let declared = spec
            .columns
            .iter()
            .position(|c| c == column)
            .and_then(|i| spec.column_types.get(i))
            .map(|d| d.to_ascii_uppercase())
            .unwrap_or_default();
        let (base, rest) = declared.split_once('(').unwrap_or((declared.as_str(), ""));
        let is_nan = match base.trim() {
            "TINYINT" | "SMALLINT" | "INTEGER" | "BIGINT" | "UTINYINT" | "USMALLINT"
            | "UINTEGER" => None,
            "FLOAT" | "DOUBLE" => Some("isnan({})"),
            "DECIMAL" => {
                let digits = rest.split([',', ')']).next().unwrap_or("").trim();
                match digits.parse::<u32>() {
                    Ok(p) if p <= 15 => None,
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        Ok(key.map(|key| (key, is_nan)))
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// Of the specs a session read at the mount, for the door of one
    /// of its lines: the same columns under the same declared types
    /// as the database answered then.
    pub fn column_catalog(
        &self,
        tables: &[&str],
    ) -> Result<Vec<(String, bool, bool, bool)>, DuckdbError> {
        if self.held.is_none() {
            return column_catalog_on(&self.conn, tables);
        }
        let specs = self.specs()?;
        Ok(tables
            .iter()
            .filter_map(|table| specs.iter().find(|s| s.name == *table))
            .flat_map(|spec| {
                spec.columns
                    .iter()
                    .zip(&spec.column_types)
                    .map(|(name, declared)| column_fact(name.clone(), declared))
            })
            .collect())
    }

    /// A column's type as the door's catalog declares it.
    fn type_of(&self, table: &str, column: &str) -> Option<String> {
        if self.held.is_none() {
            return self
                .conn
                .query_row(
                    "SELECT data_type FROM information_schema.columns \
                     WHERE table_schema = current_schema() AND table_name = ? AND column_name = ?",
                    [table, column],
                    |r| r.get(0),
                )
                .ok();
        }
        let spec = self.specs().ok()?.iter().find(|s| s.name == table)?;
        let i = spec.columns.iter().position(|c| c == column)?;
        spec.column_types.get(i).cloned()
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, DuckdbError> {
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
    /// DuckDB keeps a nan in `FLOAT` and `DOUBLE`.
    pub fn column_catalog_asked(
        &self,
        tables: &[&str],
        numeric: &[String],
    ) -> Result<Vec<(String, bool, bool, bool)>, DuckdbError> {
        let mut out = Vec::new();
        for table in tables {
            let declared: Vec<String> = self
                .specs()?
                .iter()
                .find(|s| s.name == *table)
                .map(|s| s.column_types.clone())
                .unwrap_or_default();
            let columns: Vec<String> = self
                .specs()?
                .iter()
                .find(|s| s.name == *table)
                .map(|s| s.columns.clone())
                .unwrap_or_default();
            for mut fact in self.column_catalog(&[*table])? {
                let keeps_nan = columns
                    .iter()
                    .position(|c| *c == fact.0)
                    .and_then(|i| declared.get(i))
                    .is_some_and(|d| matches!(d.to_ascii_uppercase().as_str(), "FLOAT" | "DOUBLE"));
                if fact.1 && keeps_nan && numeric.contains(&fact.0) {
                    let found: bool = self.conn.query_row(
                        &format!(
                            "SELECT EXISTS (SELECT 1 FROM {} WHERE isnan({}))",
                            quarb_relational::quote_double(table),
                            quarb_relational::quote_double(&fact.0)
                        ),
                        [],
                        |r| r.get(0),
                    )?;
                    fact.1 = !found;
                }
                out.push(fact);
            }
        }
        Ok(out)
    }

    /// A plan's float sums in the form that adds in key order: see
    /// [`float_sum_forms`].
    pub fn float_sum_forms(
        &self,
        sums: &[quarb_relational::FloatSum<'_>],
    ) -> Result<Vec<Option<String>>, DuckdbError> {
        float_sum_forms_on(
            &|table, column| self.type_of(table, column),
            self.specs()?,
            sums,
        )
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order: &quarb_relational::PlanOrder<'_>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), DuckdbError> {
        raw_query_on(self, sql, order, join_left)
    }
}

impl ArborAdapter for DuckdbAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
}
