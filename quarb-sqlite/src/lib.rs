//! SQLite adapter for the Quarb query engine.
//!
//! A thin catalog driver over the shared relational model
//! (`quarb-relational`): it introspects the schema via PRAGMAs
//! (`table_info`, `foreign_key_list`), supplies rows lazily (a
//! table whole only when a query asks for all of it, else the rows
//! a step lands on, by key), maps SQLite's storage classes to
//! values (`NULL` → null, `INTEGER`/`REAL` → numbers, text as
//! itself, a blob as bytes), and hands the result to
//! [`RelationalModel`].
//!
//! The arbor mapping, the foreign-key reference machinery (`-->`
//! chains, `->`/`<-` crosslinks, `<--` reverse resolution, the
//! table-naming hint), and the metadata surface are documented on
//! the shared model.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use rusqlite::Connection;
use rusqlite::types::ValueRef;

/// An error loading a database.
#[derive(Debug, thiserror::Error)]
pub enum SqliteError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Plan(String),
}

/// A SQLite database, materialized as an arbor.
pub struct SqliteAdapter {
    model: RelationalModel,
    /// The file the adapter reads and its connection to it, for the
    /// door of a session's line ([`SqliteAdapter::door`]); none for a
    /// database loaded whole.
    file: Option<(std::path::PathBuf, std::rc::Rc<Connection>)>,
    /// The catalog as the adapter read it at the mount, for that door
    /// ([`SqliteAdapter::hold_catalog`]).
    catalog: std::cell::OnceCell<std::rc::Rc<Connection>>,
}

fn to_value(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::Int(n),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(t) => Value::Str(String::from_utf8_lossy(t).into_owned()),
        // a blob holds bytes (spec: Bytes); until 0.76.0 the cell
        // answered a text naming its size, "<blob 16 bytes>"
        ValueRef::Blob(b) => Value::bin(b.to_vec()),
    }
}

/// Quote an identifier (table or column name) for interpolation into
/// SQL: wrap in double quotes, doubling any embedded quote, so
/// reserved words and special characters survive.
fn quote_ident(name: &str) -> String {
    quarb_relational::quote_double(name)
}

/// Introspect the schema: every user table's and view's spec, via
/// PRAGMAs. Views are containers like tables — a single-column view
/// (the `SELECT DISTINCT` dimension idiom) is named by that column,
/// the way a single-column primary key names a table's rows.
/// `refs` is the declared-references document: each `(field,
/// container)` pair synthesizes a foreign-key edge from every
/// matching column (bare `column`, or `table.column` to scope) to
/// the target container's key, unless the schema already declares
/// one there.
fn specs(conn: &Connection, refs: &[(String, String)]) -> Result<Vec<TableSpec>, SqliteError> {
    Ok(specs_and_views(conn, refs)?.0)
}

/// [`specs`], and which of the specs are views: asked of nothing
/// more, since the listing says of each name whether it is one.
fn specs_and_views(
    conn: &Connection,
    refs: &[(String, String)],
) -> Result<(Vec<TableSpec>, Views), SqliteError> {
    let named: Vec<(String, bool)> = conn
        .prepare(
            "SELECT name, type = 'view' FROM sqlite_master \
             WHERE type IN ('table', 'view') \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let views = Views(std::rc::Rc::new(
        named
            .iter()
            .filter(|(_, is_view)| *is_view)
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect(),
    ));

    let mut out = Vec::new();
    for (name, is_view) in named {
        // Columns and the primary key (a single-column pk names the
        // rows; a composite or absent pk falls back to rowid).
        let mut columns = Vec::new();
        let mut json_columns = Vec::new();
        let mut pk_cols: Vec<(i64, usize)> = Vec::new();
        let mut column_types: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote_ident(&name)))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let col: String = r.get(1)?;
                let declared: String = r.get(2)?;
                let pk: i64 = r.get(5)?;
                if pk > 0 {
                    pk_cols.push((pk, columns.len()));
                }
                // a column declared JSON or JSONB declares its
                // cells' notation (spec: Grafting)
                if declared.trim().eq_ignore_ascii_case("json")
                    || declared.trim().eq_ignore_ascii_case("jsonb")
                {
                    json_columns.push(columns.len());
                }
                columns.push(col);
                column_types.push(declared);
            }
        }
        pk_cols.sort();
        // A single-column primary key names the rows. A view has no
        // primary key ever; when it projects exactly one column —
        // the `SELECT DISTINCT` dimension idiom — that column is
        // the row's identity, so it names the rows (and keys `-->`
        // resolution into the view).
        let pk = (pk_cols.len() == 1)
            .then(|| pk_cols[0].1)
            .or_else(|| (is_view && columns.len() == 1).then_some(0));

        // Declared foreign keys (an omitted target column means the
        // target's primary key). The pragma lists a row a column,
        // each with its key's id: a key of several columns declares
        // no reference ([`quarb_relational::one_column_keys`]).
        let mut keyed = Vec::new();
        {
            let mut stmt =
                conn.prepare(&format!("PRAGMA foreign_key_list({})", quote_ident(&name)))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let key: i64 = r.get(0)?;
                let target: String = r.get(2)?;
                let from: String = r.get(3)?;
                let to: Option<String> = r.get(4)?;
                keyed.push((key, (from, target, to.unwrap_or_default())));
            }
        }
        let mut fks: Vec<(usize, String, String)> = quarb_relational::one_column_keys(keyed)
            .into_iter()
            .filter_map(|(from, target, to)| {
                let idx = columns.iter().position(|c| *c == from)?;
                Some((idx, target, to))
            })
            .collect();
        // Declared client-side references: synthesize an edge to the
        // target container's key for every matching column the
        // schema does not already cover.
        for (field, container) in refs {
            let col = match field.split_once('.') {
                Some((table, col)) if table == name => col,
                Some(_) => continue,
                None => field.as_str(),
            };
            if let Some(idx) = columns.iter().position(|c| c == col)
                && !fks.iter().any(|(i, _, _)| *i == idx)
                // A container's key column pointing at the container
                // itself is the identity, not an edge.
                && !(*container == name && pk == Some(idx))
            {
                fks.push((idx, container.clone(), String::new()));
            }
        }
        out.push(TableSpec {
            name,
            columns,
            pk,
            // (the declared primary key's columns, in the key's
            // order: a view declares none)
            key: pk_cols.iter().map(|(_, column)| *column).collect(),
            fks,
            json_columns,
            column_types,
            stored: None,
        });
    }
    Ok((out, views))
}

/// The views among a database's tables and views, by name in lower
/// case. A row read of the reader's that names one keeps SQLite's own
/// reading of a name in double quotes ([`NamesOnly`]).
#[derive(Clone)]
struct Views(std::rc::Rc<Vec<String>>);

impl Views {
    /// Whether a read of `table`'s rows names tables alone: `table`
    /// is no view, and where the read has a condition, the
    /// condition's text holds no view's name (a reference that the
    /// condition follows into a view is a read of the view too). The
    /// text is searched as it stands: a view whose name is also a
    /// word of the condition counts, and such a read is read as it
    /// always was.
    fn none_in(&self, table: &str, where_sql: Option<&str>) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let table = table.to_ascii_lowercase();
        let condition = where_sql.map(str::to_ascii_lowercase);
        !self.0.iter().any(|view| {
            *view == table
                || condition
                    .as_deref()
                    .is_some_and(|condition| condition.contains(view.as_str()))
        })
    }
}

/// For the life of one row read of the reader's own over a table, a
/// name in double quotes is a name and nothing else.
///
/// SQLite reads a name in double quotes that is no column as a text
/// (its double-quoted string setting, on in the builds this workspace
/// ships). The reader writes every column in double quotes, and reads
/// the columns its catalog lists: under a session whose catalog was
/// stale, a column that another program had renamed was read as its
/// own name, row after row, and the line answered it
/// (`/works/1::kind` answered `kind`, and
/// `/works/*[::kind = "epic"] @| count` answered 0). With the setting
/// off SQLite refuses the statement, "no such column", as a server
/// refuses it, and the session's line is refused in the words of a
/// stale catalog.
///
/// The setting is the connection's, and it is off for these reads
/// alone: never for a whole connection, never around a question of
/// the catalog, never around a read that names a view. A view's body
/// is resolved inside the statement that reads the view, and inside
/// `PRAGMA table_info` of it, under this very setting: a view of the
/// user's written with a text in double quotes
/// (`SELECT "new" AS state …`) would be refused, and the whole
/// database with it, since the reader lists every view's columns as
/// it opens. A table's own declaration (a default, a generated
/// column, a partial index) is read under the setting for DDL, which
/// is left as it is. So a column of a VIEW that is gone still reads
/// as a text: accepted for now (2026-12-23), a view's own texts and
/// its gone columns being one case to SQLite.
///
/// The setting is off from before the statement is prepared until
/// its rows are done ([`RowRead`]): SQLite prepares a statement
/// again by itself where the schema has changed under it, at the
/// statement's first step, and resolves the names again under the
/// setting the connection has at that moment.
struct NamesOnly<'c> {
    conn: &'c Connection,
    /// Whether the setting was on and is to be given back.
    restore: bool,
}

/// SQLite's setting that reads a name in double quotes as a text in
/// a statement that reads or writes rows (the one for DDL is
/// another).
const TEXTS_IN_DOUBLE_QUOTES: rusqlite::config::DbConfig =
    rusqlite::config::DbConfig::SQLITE_DBCONFIG_DQS_DML;

impl<'c> NamesOnly<'c> {
    fn over(conn: &'c Connection) -> Self {
        // (a library that does not know the setting answers an
        // error, and the read is read as it was)
        let restore = conn.db_config(TEXTS_IN_DOUBLE_QUOTES).unwrap_or(false)
            && conn.set_db_config(TEXTS_IN_DOUBLE_QUOTES, false).is_ok();
        NamesOnly { conn, restore }
    }
}

impl Drop for NamesOnly<'_> {
    fn drop(&mut self) {
        if self.restore {
            let _ = self.conn.set_db_config(TEXTS_IN_DOUBLE_QUOTES, true);
        }
    }
}

/// A row read of the reader's own: its statement, and for a read
/// that names tables alone the bracket it was prepared in
/// ([`NamesOnly`]), which closes when the statement is gone. The
/// statement cannot outlive the bracket, so no step of it, the first
/// with the preparing-again it may do, runs under another setting
/// than its prepare did. No row read of the reader's is kept from
/// one call to the next.
struct RowRead<'c> {
    stmt: rusqlite::Statement<'c>,
    // (after the statement, in the order the fields are dropped)
    _names: Option<NamesOnly<'c>>,
}

impl<'c> RowRead<'c> {
    fn prepare(conn: &'c Connection, sql: &str, names_only: bool) -> rusqlite::Result<Self> {
        let names = names_only.then(|| NamesOnly::over(conn));
        let stmt = conn.prepare(sql)?;
        Ok(RowRead {
            stmt,
            _names: names,
        })
    }
}

/// A row read's refusal in the reader's words: SQLite's, up to the
/// hint it adds where a name in double quotes is no column, "should
/// this be a string literal in single-quotes?". The hint is for the
/// writer of the statement, which is the reader: the writer of a
/// Quarb line would look for a quote of their own to change. What
/// follows the hint goes with it, the statement's text and the place
/// in it, which a refusal at the prepare carries and one at a step
/// does not: the two read alike, `no such column: "kind"`.
fn read_refused(e: rusqlite::Error) -> SqliteError {
    const HINT: &str = " - should this be a string literal in single-quotes?";
    let said = e.to_string();
    match said.find(HINT) {
        Some(at) => SqliteError::Plan(format!("sqlite: {}", &said[..at])),
        None => SqliteError::Sqlite(e),
    }
}

/// The name a statement asks a table's row id under: `rowid`, or the
/// next of SQLite's other two names for it where the table has a
/// column of that name ("If a table contains a user defined column
/// named 'rowid', 'oid' or '_rowid_', then that name always refers
/// the explicitly declared column"). `None` where the table's columns
/// take all three.
///
/// The statements asked for `rowid` alone, so a table with a text
/// column of that name was refused by the scan ("Invalid column type
/// Text at index: 0, name: rowid"), one with an integer column of
/// that name had the column taken for its rows' identity (two rows
/// under one path, the rows in the column's order), and the plan
/// ordered by the column. (The review of 2026-12-17, bridges-sql
/// B-P4.)
fn rowid_name(columns: &[String]) -> Option<&'static str> {
    ["rowid", "_rowid_", "oid"]
        .into_iter()
        .find(|id| !columns.iter().any(|c| c.eq_ignore_ascii_case(id)))
}

/// One table's rows, optionally filtered (partial pushdown: the
/// engine re-applies the pushed predicates), as a vector.
fn fetch_rows_where(
    conn: &Connection,
    views: &Views,
    spec: &TableSpec,
    where_sql: Option<&str>,
    limit: Option<usize>,
) -> Result<Vec<RowSpec>, SqliteError> {
    let mut out = Vec::new();
    stream_rows_where(conn, views, spec, where_sql, limit, &mut |r| out.push(r))?;
    Ok(out)
}

/// The same rows handed over one at a time, in the same order: a
/// whole read gives the model each row as the statement steps to it,
/// and holds no vector of the table.
fn stream_rows_where(
    conn: &Connection,
    views: &Views,
    spec: &TableSpec,
    where_sql: Option<&str>,
    limit: Option<usize>,
    sink: &mut dyn FnMut(RowSpec),
) -> Result<(), SqliteError> {
    // (a read of a table: each column in double quotes is a column,
    // or the statement is refused)
    let names_only = views.none_in(&spec.name, where_sql);
    // a prefix: the first rows in the order the whole read uses
    let cut = limit.map(|k| format!(" LIMIT {k}")).unwrap_or_default();
    let cols = spec
        .columns
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let table = quote_ident(&spec.name);
    let filter = match where_sql {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    };
    // Prefer SQLite's rowid: stable row identity, and the row's edge
    // name for tables without a single-column primary key. WITHOUT
    // ROWID tables have no rowid column, so `SELECT rowid` fails to
    // prepare; fall back to a positional ordinal (below), ordered by
    // the key for determinism.
    let with_rowid = rowid_name(&spec.columns)
        .map(|id| format!("SELECT {id}, {cols} FROM {table}{filter} ORDER BY {id}{cut}"));
    if let Some(with_rowid) = with_rowid
        && let Ok(mut read) = RowRead::prepare(conn, &with_rowid, names_only)
    {
        let mut rows = read.stmt.query([]).map_err(read_refused)?;
        while let Some(r) = rows.next().map_err(read_refused)? {
            let rowid: i64 = r.get(0)?;
            let values: Vec<Value> = (0..spec.columns.len())
                .map(|i| to_value(r.get_ref(i + 1).expect("column in range")))
                .collect();
            sink(RowSpec {
                rowid: Some(rowid),
                values,
            });
        }
        return Ok(());
    }
    // WITHOUT ROWID: no rowid column to select or order by. Order by
    // the single-column primary key (which names the rows) when
    // present, else by every column so the ordinal keys are stable.
    let order = match spec.pk {
        Some(i) => quote_ident(&spec.columns[i]),
        None => cols.clone(),
    };
    let mut read = RowRead::prepare(
        conn,
        &format!("SELECT {cols} FROM {table}{filter} ORDER BY {order}{cut}"),
        names_only,
    )
    .map_err(read_refused)?;
    let mut rows = read.stmt.query([]).map_err(read_refused)?;
    let mut rowid = 0i64;
    while let Some(r) = rows.next().map_err(read_refused)? {
        rowid += 1;
        let values: Vec<Value> = (0..spec.columns.len())
            .map(|i| to_value(r.get_ref(i).expect("column in range")))
            .collect();
        sink(RowSpec {
            rowid: Some(rowid),
            values,
        });
    }
    Ok(())
}

/// Whether an index leads with column `col` of `spec`'s table: the
/// primary key (the rowid's alias has no entry in the index list),
/// or the first column of an index, a declared one or the one
/// behind a UNIQUE or PRIMARY KEY constraint. `None` where the
/// catalog does not answer.
fn leads_an_index(conn: &Connection, spec: &TableSpec, col: usize) -> Option<bool> {
    if spec.pk == Some(col) {
        return Some(true);
    }
    let column = spec.columns.get(col)?;
    let names: Vec<String> = {
        let mut list = conn
            .prepare(&format!("PRAGMA index_list({})", quote_ident(&spec.name)))
            .ok()?;
        list.query_map([], |r| r.get::<_, String>(1))
            .ok()?
            .collect::<Result<_, _>>()
            .ok()?
    };
    for name in names {
        // the rows come by their place in the index: the first is
        // its leading column (no name for an expression)
        let leading: Option<String> = conn
            .query_row(
                &format!("PRAGMA index_info({})", quote_ident(&name)),
                [],
                |r| r.get::<_, Option<String>>(2),
            )
            .ok()
            .flatten();
        if leading.is_some_and(|c| c.eq_ignore_ascii_case(column)) {
            return Some(true);
        }
    }
    Some(false)
}

/// The rows of a table whose column — `col`, or the row key (the
/// primary key, else `rowid`) — holds one of `values`, in rowid
/// order: what a step reads instead of the table. Each value is
/// bound in its own storage class and, where it reads as a number
/// or is one, in the other too, so the comparison finds what the
/// engine's text equality would under any column affinity; the
/// statement can only return more, never less, and the model
/// matches by text afterwards. A WITHOUT ROWID table is declined
/// (its rows carry positional ids, which a keyed read cannot
/// assign).
fn fetch_rows_keyed(
    conn: &Connection,
    views: &Views,
    spec: &TableSpec,
    filter: Option<&str>,
    col: Option<usize>,
    values: &[Value],
) -> Result<Vec<RowSpec>, String> {
    use rusqlite::types::Value as Sql;
    // (a read of a table: each column in double quotes is a column,
    // or the statement is refused)
    let names_only = views.none_in(&spec.name, filter);
    // (the row id under a name no column of the table bears)
    let Some(id) = rowid_name(&spec.columns) else {
        return Err(format!(
            "table '{}' has a column under each of the row id's three names",
            spec.name
        ));
    };
    let column = match col.or(spec.pk) {
        Some(i) => quote_ident(&spec.columns[i]),
        None => id.to_string(),
    };
    let mut binds: Vec<Sql> = Vec::new();
    for v in values {
        match v {
            Value::Int(i) => {
                binds.push(Sql::Integer(*i));
                binds.push(Sql::Text(i.to_string()));
            }
            Value::Float(f) => {
                binds.push(Sql::Real(*f));
                binds.push(Sql::Text(v.to_string()));
            }
            Value::Bool(b) => binds.push(Sql::Integer(*b as i64)),
            Value::Null => {}
            other => {
                let text = other.to_string();
                if let Ok(i) = text.parse::<i64>() {
                    binds.push(Sql::Integer(i));
                } else if let Ok(f) = text.parse::<f64>() {
                    binds.push(Sql::Real(f));
                }
                binds.push(Sql::Text(text));
            }
        }
    }
    if binds.is_empty() {
        return Ok(Vec::new());
    }
    let cols = spec
        .columns
        .iter()
        .map(|c| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let marks = vec!["?"; binds.len()].join(", ");
    let filter = match filter {
        Some(w) => format!("({w}) AND "),
        None => String::new(),
    };
    let sql = format!(
        "SELECT {id}, {cols} FROM {} WHERE {filter}{column} IN ({marks}) ORDER BY {id}",
        quote_ident(&spec.name)
    );
    let refused = |e: rusqlite::Error| read_refused(e).to_string();
    let mut read = RowRead::prepare(conn, &sql, names_only).map_err(refused)?;
    let mut rows = read
        .stmt
        .query(rusqlite::params_from_iter(binds.iter()))
        .map_err(refused)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(refused)? {
        let rowid: i64 = r.get(0).map_err(|e| e.to_string())?;
        let values: Vec<Value> = (0..spec.columns.len())
            .map(|i| to_value(r.get_ref(i + 1).expect("column in range")))
            .collect();
        out.push(RowSpec {
            rowid: Some(rowid),
            values,
        });
    }
    Ok(out)
}

/// `ANALYZE`'s figure for one value of `column`: the average rows
/// per distinct key of an index that opens with the column
/// (`sqlite_stat1.stat`'s second number). An error when no index
/// opens with it or the statistics are missing.
fn index_rows_per_key(conn: &Connection, table: &str, column: &str) -> Result<u64, String> {
    let mut list = conn
        .prepare(&format!("PRAGMA index_list({})", quote_ident(table)))
        .map_err(|e| e.to_string())?;
    let names: Vec<String> = list
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    for idx in names {
        let first: Option<String> = conn
            .query_row(
                &format!("PRAGMA index_info({})", quote_ident(&idx)),
                [],
                |r| r.get(2),
            )
            .ok();
        if first.as_deref() != Some(column) {
            continue;
        }
        let stat: String = conn
            .query_row(
                "SELECT stat FROM sqlite_stat1 WHERE tbl = ?1 AND idx = ?2",
                [table, idx.as_str()],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        return stat
            .split_whitespace()
            .nth(1)
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| "no per-key figure in sqlite_stat1".to_string());
    }
    Err(format!("no index opens with {column}"))
}

impl SqliteAdapter {
    /// Hold the crosslinks of these labels in memory (the mount's
    /// `?crosslinks=order,customer`): see
    /// [`RelationalModel::hold_crosslinks`].
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        self.model.hold_crosslinks(labels)
    }

    /// Open a database file (read-only): the catalog now, each
    /// table's rows on first touch (the connection stays owned by
    /// the adapter).
    pub fn open(path: &std::path::Path) -> Result<Self, SqliteError> {
        Self::open_impl(path, None, &[])
    }

    /// [`open`], with a declared-references document: each `(field,
    /// container)` pair supplies the edge the schema does not
    /// declare (see [`quarb_relational::parse_refs`]).
    pub fn open_with_refs(
        path: &std::path::Path,
        refs: &[(String, String)],
    ) -> Result<Self, SqliteError> {
        Self::open_impl(path, None, refs)
    }

    /// [`open`], with one table's fetch filtered by a WHERE clause
    /// (partial pushdown; the engine re-applies the predicates). The
    /// clause is the planner's: where the read names no view, a name
    /// in double quotes in it is a name and nothing else
    /// ([`NamesOnly`]), and a text is written in single quotes, as the
    /// planner writes one.
    pub fn open_filtered(
        path: &std::path::Path,
        table: &str,
        where_sql: &str,
    ) -> Result<Self, SqliteError> {
        Self::open_impl(path, Some((table.to_string(), where_sql.to_string())), &[])
    }

    /// [`open_filtered`], with a declared-references document.
    pub fn open_filtered_with_refs(
        path: &std::path::Path,
        table: &str,
        where_sql: &str,
        refs: &[(String, String)],
    ) -> Result<Self, SqliteError> {
        Self::open_impl(path, Some((table.to_string(), where_sql.to_string())), refs)
    }

    fn open_impl(
        path: &std::path::Path,
        filter: Option<(String, String)>,
        refs: &[(String, String)],
    ) -> Result<Self, SqliteError> {
        let conn = std::rc::Rc::new(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?);
        let (specs, views) = specs_and_views(&conn, refs)?;
        let (of_whole, of_stream, of_keys, of_prefix, of_listing) = (
            views.clone(),
            views.clone(),
            views.clone(),
            views.clone(),
            views,
        );
        let file = Some((path.to_path_buf(), conn.clone()));
        let (whole, streamed, keyed, stats, prefix, counting, indexes, listed) = (
            conn.clone(),
            conn.clone(),
            conn.clone(),
            conn.clone(),
            conn.clone(),
            conn.clone(),
            conn.clone(),
            conn,
        );
        let mut model = RelationalModel::lazy(
            specs,
            Box::new(move |_, spec| {
                fetch_rows_where(&whole, &of_whole, spec, None, None).map_err(|e| e.to_string())
            }),
        )
        // A whole read hands its rows over as the statement steps to
        // them: no vector of the table stands beside the model.
        .with_row_stream(Box::new(move |_, spec, sink| {
            stream_rows_where(&streamed, &of_stream, spec, None, None, sink)
                .map_err(|e| e.to_string())
        }))
        // A step reads the rows it lands on, by key.
        .with_key_fetcher(Box::new(move |_, spec, col, values| {
            fetch_rows_keyed(&keyed, &of_keys, spec, None, col, values)
        }))
        // What the catalog says of a column's index: a step that
        // reads a table by a column no index leads says so.
        .with_index_probe(Box::new(move |spec, col| {
            leads_an_index(&indexes, spec, col)
        }))
        // the first k rows by rowid for a step that keeps a prefix, and
        // the exact count of a table not read (the pushdown scanning
        // round, 2026-11-06)
        .with_prefix_fetcher(Box::new(move |_, spec, k| {
            fetch_rows_where(&prefix, &of_prefix, spec, None, Some(k)).map_err(|e| e.to_string())
        }))
        .with_counter(Box::new(move |_, spec| {
            counting
                .query_row(
                    &format!("SELECT count(*) FROM {}", quote_ident(&spec.name)),
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n.max(0) as usize)
                .map_err(|e| e.to_string())
        }))
        // `ANALYZE`'s statistics, when the file carries them: the
        // table's row count as the planner knows it. A table with
        // no index has one row with a null `idx`; an indexed table
        // has one row per index, each opening with the table's row
        // count. Without statistics the estimate is unknown — a
        // count would be the scan.
        .with_estimator(std::rc::Rc::new(move |_, spec, equals| {
            let stat: String = stats
                .query_row(
                    "SELECT stat FROM sqlite_stat1 WHERE tbl = ?1 \
                     ORDER BY idx IS NULL DESC LIMIT 1",
                    [spec.name.as_str()],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let n: u64 = stat
                .split_whitespace()
                .next()
                .and_then(|t| t.parse().ok())
                .ok_or("no row count in sqlite_stat1")?;
            // An equality on a column some index opens with: the
            // index's statistics say how many rows one value of it
            // selects on average, the planner's own figure. The
            // smallest over the equalities bounds the read.
            let mut per_key: Option<u64> = None;
            for (col, _) in equals {
                let column = &spec.columns[*col];
                if let Ok(k) = index_rows_per_key(&stats, &spec.name, column) {
                    per_key = Some(per_key.map_or(k, |p| p.min(k)));
                }
            }
            Ok(quarb::Estimate {
                nodes: match (equals.is_empty(), per_key) {
                    (true, _) => (n, n),
                    (false, Some(k)) => (0, k.min(n)),
                    (false, None) => (0, n),
                },
                bytes: None,
                requests: Some(0),
                latency: quarb::Latency::Local,
                confidence: quarb::Confidence::Guess,
            })
        }));
        // The pushed-down WHERE filters the table's listing only:
        // steps into it go by key, unfiltered, so they stay exact.
        // The source under a WHERE is the model's to keep as well: a
        // session sets a line's filter on the model that stands
        // (`RelationalModel::filter_listing`).
        let listing: quarb_relational::WhereFetcher = std::rc::Rc::new(
            move |_: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                fetch_rows_where(&listed, &of_listing, spec, w, k).map_err(|e| e.to_string())
            },
        );
        model = model.with_listing_source(listing.clone());
        if let Some((table, where_sql)) = filter {
            model = model.with_filtered_listing(
                &table,
                Box::new(move |t, spec| listing(t, spec, Some(&where_sql), None)),
            );
        }
        Ok(SqliteAdapter {
            model,
            file,
            catalog: Default::default(),
        })
    }

    /// Open a database held entirely in memory — the bytes of a
    /// `.db` file that never touched a filesystem (the browser's
    /// uploaded files). Deserializes read-only, then materializes
    /// eagerly, as [`SqliteAdapter::load`] does.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SqliteError> {
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(rusqlite::MAIN_DB, bytes, bytes.len(), true)?;
        Self::load(&conn)
    }

    /// Materialize every user table of an open connection, eagerly
    /// (in-memory databases, tests).
    pub fn load(conn: &Connection) -> Result<Self, SqliteError> {
        Self::load_with_refs(conn, &[])
    }

    /// [`load`], with a declared-references document.
    pub fn load_with_refs(
        conn: &Connection,
        refs: &[(String, String)],
    ) -> Result<Self, SqliteError> {
        let mut input = Vec::new();
        let (specs, views) = specs_and_views(conn, refs)?;
        for spec in specs {
            let rows = fetch_rows_where(conn, &views, &spec, None, None)?;
            input.push((spec, rows));
        }
        Ok(SqliteAdapter {
            model: RelationalModel::build(input),
            file: None,
            catalog: Default::default(),
        })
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

    /// The relational model behind the adapter, on which a session
    /// sets a line's prefilter (`RelationalModel::filter_listing`).
    pub fn model(&self) -> &RelationalModel {
        &self.model
    }

    /// Hold the catalog as the adapter read it, for the doors of a
    /// session's lines ([`SqliteAdapter::door`]): asked where a
    /// session mounts the file, so that what a line's plan is made of
    /// is what the session's tree was made of. "The tables and the
    /// columns that a session knows of a source are the ones it read
    /// at the mount, until remount, whatever the kind of the source"
    /// (spec: The session's sources; the user's ruling of 2026-12-23,
    /// L119). Nothing for a database loaded whole, which has no door.
    pub fn hold_catalog(&self) -> Result<(), SqliteError> {
        if self.catalog.get().is_some() {
            return Ok(());
        }
        let Some((_, conn)) = &self.file else {
            return Ok(());
        };
        let copy = schema_copy(conn, &self.model)?;
        let _ = self.catalog.set(std::rc::Rc::new(copy));
        Ok(())
    }

    /// The door of a session's line, over the adapter that stands: a
    /// connection of its own to the file, for the line's statement
    /// and what it asks of the rows, and for everything it asks of
    /// the catalog the one the adapter read at the mount
    /// ([`SqliteAdapter::hold_catalog`]). A table or a column made in
    /// the file since is then unknown to a plan as it is to the
    /// session's tree, and a statement over a name that is gone is
    /// the database's to refuse, as over a server. (The door read the
    /// file's own catalog at each line: a line over a column made
    /// since the mount was answered by its statement, where over a
    /// server the name is unknown.)
    pub fn door(&self) -> Result<PlanDoor, SqliteError> {
        let Some((path, _)) = &self.file else {
            return Err(SqliteError::Plan(
                "a database loaded whole has no file for a plan to ask".to_string(),
            ));
        };
        self.hold_catalog()?;
        let mut door = PlanDoor::open(path)?;
        door.catalog = self.catalog.get().cloned();
        Ok(door)
    }
}

/// A database's catalog as a database of its own, in memory: the
/// declarations of `conn`'s tables, views and indexes, and no row.
/// The door of a session's line asks it what a one-shot run's door
/// asks the file (the pragmas of a table's columns, keys and indexes,
/// its statement in `sqlite_master`), so the catalog a session holds
/// is asked by the same questions and answers them as the file did
/// when it was read.
///
/// It lists what `model` lists, under the model's columns, and
/// nothing else: a declaration the copy refuses (a virtual table
/// whose module this build lacks) leaves its table out, and a table
/// whose columns are not the model's, declared between the two
/// readings, is taken out. No plan is made over a table the copy
/// lacks, and the engine reads it as it did.
///
/// Each declaration is run as one statement, the first of its text
/// and no more: the text SQLite itself read as a `CREATE` of a
/// table, an index or a view when it loaded the file's schema, or
/// the file would not have opened. Nothing else of a file's text is
/// run, whatever a file made by hand holds after it.
fn schema_copy(conn: &Connection, model: &RelationalModel) -> Result<Connection, SqliteError> {
    let copy = Connection::open_in_memory()?;
    let declared: Vec<String> = conn
        .prepare(
            "SELECT sql FROM sqlite_master \
             WHERE sql IS NOT NULL AND type IN ('table', 'index', 'view') \
             AND name NOT LIKE 'sqlite_%' \
             ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'index' THEN 1 ELSE 2 END, rowid",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    for sql in declared {
        // (`execute` prepares the first statement of a text and runs
        // that one)
        let _ = copy.execute(&sql, []);
    }
    let listed: Vec<(String, bool)> = copy
        .prepare(
            "SELECT name, type = 'view' FROM sqlite_master \
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (name, is_view) in listed {
        let columns: Vec<String> = copy
            .prepare(&format!("PRAGMA table_info({})", quote_ident(&name)))
            .and_then(|mut stmt| {
                stmt.query_map([], |r| r.get::<_, String>(1))?
                    .collect::<Result<_, _>>()
            })
            .unwrap_or_default();
        if model.columns_of(&name) != Some(columns.as_slice()) {
            let kind = if is_view { "VIEW" } else { "TABLE" };
            let _ = copy.execute_batch(&format!("DROP {kind} IF EXISTS {}", quote_ident(&name)));
        }
    }
    Ok(copy)
}

/// The unique keys of `table` as its catalog lists them: the primary
/// key, and every UNIQUE index that is not partial and is over plain
/// columns (an index over an expression has a column with no name,
/// and is no key a join's equalities can bind).
fn unique_keys(conn: &Connection, table: &str) -> Result<Vec<Vec<String>>, SqliteError> {
    let mut keys: Vec<Vec<String>> = Vec::new();
    // Primary key (pk ordinal > 0 in table_info).
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote_ident(table)))?;
    let mut pk: Vec<String> = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let name: String = r.get(1)?;
        let ord: i64 = r.get(5)?;
        if ord > 0 {
            pk.push(name);
        }
    }
    keys.push(pk);
    // Non-partial UNIQUE indexes.
    let mut stmt = conn.prepare(&format!("PRAGMA index_list({})", quote_ident(table)))?;
    let mut uniques: Vec<String> = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let name: String = r.get(1)?;
        let is_unique: i64 = r.get(2)?;
        let partial: i64 = r.get(4).unwrap_or(0);
        if is_unique == 1 && partial == 0 {
            uniques.push(name);
        }
    }
    for idx in uniques {
        let mut stmt = conn.prepare(&format!("PRAGMA index_info({})", quote_ident(&idx)))?;
        let mut cols_of: Vec<Option<String>> = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            cols_of.push(r.get(2)?);
        }
        if let Some(plain) = cols_of.into_iter().collect::<Option<Vec<String>>>() {
            keys.push(plain);
        }
    }
    Ok(keys)
}

/// Whether `cols` covers the primary key or a non-partial UNIQUE
/// index of `table` — the soundness condition for executing a
/// witness-JOIN pushdown (see `raw_query`): the shared test of every
/// relational driver (this one restated it, comparing the names
/// exactly where the others do not regard case, and raising an error
/// on an index over an expression).
fn unique_key(conn: &Connection, table: &str, cols: &[String]) -> Result<bool, SqliteError> {
    Ok(quarb_relational::binds_unique_key(
        &unique_keys(conn, table)?,
        cols,
    ))
}

/// The catalog for a pushed plan's column-type assumptions
/// (`quarb_sql::ColumnTypes::hold`): every column of `tables`, with
/// whether SQLite gives it a numeric affinity. A column of INTEGER,
/// REAL or NUMERIC affinity holds numbers and compares with a
/// numeric literal as Quarb's scan does; a TEXT or untyped column
/// compares by storage class (`'150'` is not `150`, and any text
/// is greater than any number), which the scan's comparison by
/// value is not.
///
/// The affinity alone is no proof: SQLite keeps a text it cannot
/// convert in a column of numeric affinity, and gives that affinity
/// to `DATE`, `DATETIME`, `BOOLEAN` and `DECIMAL`, which commonly
/// hold text. A column named in `numeric`, one the plan compares as
/// a number, is numeric only where the table holds no text and no
/// blob in it ([`holds_text`]). The affinity was taken at its word,
/// and a pushed `[::qty > 2]` answered the rows whose `qty` is a
/// text, any text being greater than any number to SQL; `max`
/// answered the text.
pub fn column_catalog(
    path: &std::path::Path,
    tables: &[&str],
    numeric: &[String],
) -> Result<Vec<(String, bool, bool, bool)>, SqliteError> {
    PlanDoor::open(path)?.column_catalog(tables, numeric)
}

/// [`column_catalog`], over a connection that is open. Whether a
/// column the plan compares as a number holds a text is `texts`'s to
/// answer, asked of each such column of numeric affinity: the scan
/// of the table, its answer where it was asked ahead, or a note of
/// the question for later ([`PlanDoor::column_catalog_ahead`]).
fn column_catalog_on(
    conn: &Connection,
    tables: &[&str],
    numeric: &[String],
    mut texts: impl FnMut(&str, &str) -> Result<bool, SqliteError>,
) -> Result<Vec<(String, bool, bool, bool)>, SqliteError> {
    let mut catalog = Vec::new();
    for table in tables {
        // The table as the arbor lists it ([`specs`]): a table or a
        // view under this very spelling, and none of SQLite's own.
        // SQLite finds a table whatever the case of its name, and
        // `sqlite_master` by a name no listing holds. The scan finds
        // neither, so neither has a column here, and a plan over
        // such a name is not run (the review of 2026-12-17, bridges
        // B-P2: `/T/* @| count` answered the 11 rows of `t`,
        // `/sqlite_master/* | ::name` the database's own catalog).
        let mut ask = conn.prepare(
            "SELECT type = 'table', sql FROM sqlite_master \
             WHERE type IN ('table', 'view') \
             AND name NOT LIKE 'sqlite_%' AND name = ?1",
        )?;
        let listed = ask
            .query_map([table], |r| {
                Ok((r.get::<_, bool>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .next()
            .transpose()?;
        let Some((is_table, sql)) = listed else {
            continue;
        };
        // SQLite compares text by its bytes unless a column is
        // declared under a collation (NOCASE, RTRIM, one an
        // application registered). The catalog's pragmas do not say
        // which column is, the table's own statement does: where it
        // names a collation at all, no text of the table is taken
        // to compare exactly. (A view has no such statement to read,
        // and none of its text is.)
        let collated =
            !is_table || sql.is_none_or(|sql| sql.to_ascii_lowercase().contains("collate"));
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote_ident(table)))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        for row in rows {
            let (name, declared) = row?;
            // numeric affinity, and whether the column is declared
            // json (the graft's declaration, kept by SQLite as the
            // type name)
            let json = matches!(
                declared.trim().to_ascii_lowercase().as_str(),
                "json" | "jsonb"
            );
            let holds_numbers =
                numeric_affinity(&declared) && !(numeric.contains(&name) && texts(table, &name)?);
            // A column declared a blob holds bytes, which to the
            // engine have no text (spec: Bytes): a substring test
            // matches none of them, where SQLite's `instr` and LIKE
            // search a blob's bytes. No text comparison of such a
            // column is the scan's, so none is taken to compare
            // exactly. (`[::image *= "PNG"]` was pushed as
            // `instr(image, 'PNG') > 0` and answered the row whose
            // blob holds those three bytes, where the scan answered
            // none: found on 0.76.0 while the bytes kind was built.)
            let blob = declared.to_ascii_uppercase().contains("BLOB");
            catalog.push((name, holds_numbers, json, !collated && !blob));
        }
    }
    Ok(catalog)
}

/// Whether a column holds a text or a blob in some row. SQLite
/// orders every text and every blob above every number, so the
/// values that are no numbers are the ones at or above the empty
/// text: a range on the column, which an index on it answers by a
/// seek and a table without one by a scan that stops at the first.
fn holds_text(conn: &Connection, table: &str, column: &str) -> Result<bool, SqliteError> {
    let sql = format!(
        "SELECT EXISTS(SELECT 1 FROM {} WHERE {} >= '')",
        quote_ident(table),
        quote_ident(column)
    );
    Ok(conn.query_row(&sql, [], |r| r.get::<_, bool>(0))?)
}

/// Whether a declared type gives a column REAL affinity: by the
/// same rules, after the names that give INTEGER, TEXT and BLOB. A
/// column of INTEGER or NUMERIC affinity keeps a whole number as an
/// INTEGER, and holds a REAL only where the value has a fraction or
/// is past 64 bits. One of REAL affinity holds every number as a
/// REAL.
fn real_affinity(declared: &str) -> bool {
    let d = declared.to_ascii_uppercase();
    numeric_affinity(declared)
        && !d.contains("INT")
        && (d.contains("REAL") || d.contains("FLOA") || d.contains("DOUB"))
}

/// The pairs among `pairs` over which a plan and the scan would
/// part, each as its whole column and its float column: the two
/// columns are declared of two kinds, one whole and one float, and
/// the whole one holds a number past 2^53
/// (`quarb_sql::ColumnTypes::one_kind`). SQLite compares an INTEGER
/// with a REAL exactly, and the engine compares the two as floats.
/// Up to 2^53 a whole number is a float exactly and the two
/// comparisons are one, so a pair of the two kinds is the plan's
/// until the table holds such a number, which is asked of the table
/// for a pair of the two kinds alone. Two columns of one kind
/// compare alike on both sides. (One case is left: a REAL of exactly
/// 2^63 in a column declared whole, beside a whole number within 512
/// of it, which the engine calls equal.) A column that no table
/// lists, or that is no number by its declaration, is left to the
/// catalog's own question. The declarations are `catalog`'s (the
/// file's own for a one-shot run, the session's for a session's
/// line), the numbers are asked of the file, `conn`.
fn of_two_kinds(
    catalog: &Connection,
    conn: &Connection,
    tables: &[&str],
    pairs: &[(String, String)],
) -> Result<Vec<(String, String)>, SqliteError> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    // every numeric column of the tables, with its table and whether
    // it is a float
    let mut kinds: Vec<(&str, String, bool)> = Vec::new();
    for table in tables {
        let mut stmt = catalog.prepare(&format!("PRAGMA table_info({})", quote_ident(table)))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        for row in rows {
            let (name, declared) = row?;
            if numeric_affinity(&declared) {
                kinds.push((table, name, real_affinity(&declared)));
            }
        }
    }
    // (a name two tables hold under two kinds is of both)
    let is = |column: &str, float: bool| {
        kinds
            .iter()
            .any(|(_, name, f)| name == column && *f == float)
    };
    // whether a whole column holds a number that no float holds
    // exactly: an INTEGER past 2^53 either way
    let past = |column: &str| -> Result<bool, SqliteError> {
        for (table, name, float) in &kinds {
            if name != column || *float {
                continue;
            }
            let c = quote_ident(name);
            let sql = format!(
                "SELECT EXISTS(SELECT 1 FROM {} WHERE typeof({c}) = 'integer' \
                 AND ({c} > 9007199254740992 OR {c} < -9007199254740992))",
                quote_ident(table)
            );
            if conn.query_row(&sql, [], |r| r.get::<_, bool>(0))? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mut parted = Vec::new();
    for (a, b) in pairs {
        let (whole, float) = if is(a, false) && is(b, true) {
            (a, b)
        } else if is(a, true) && is(b, false) {
            (b, a)
        } else {
            continue;
        };
        if past(whole)? {
            parted.push((whole.clone(), float.clone()));
        }
    }
    Ok(parted)
}

/// SQLite's affinity rules (its "Datatypes" document, section 3.1),
/// reduced to the question asked: INTEGER, REAL or NUMERIC.
fn numeric_affinity(declared: &str) -> bool {
    let d = declared.to_ascii_uppercase();
    if d.contains("INT") {
        true
    } else if d.contains("CHAR") || d.contains("CLOB") || d.contains("TEXT") {
        false
    } else {
        !(d.contains("BLOB") || d.trim().is_empty())
    }
}

/// Whether a SQLite of this version number adds floats as the
/// engine does: the compensated sum came with 3.43.
pub fn adds_carefully(version_number: i32) -> bool {
    version_number >= 3_043_000
}

/// The refusal of a plan that holds a sum, where the SQLite this
/// build is linked against adds floats by a plain total (before
/// 3.43): its SUM would differ from the engine's in the last digits.
/// `None` on a library that adds as the engine does, which every
/// build that vendors SQLite has.
pub fn plain_sum_refusal() -> Option<SqliteError> {
    (!adds_carefully(rusqlite::version_number())).then(|| {
        SqliteError::Plan(format!(
            "SQLite {} adds floats by a plain total; a sum is the engine's from SQLite 3.43",
            rusqlite::version()
        ))
    })
}

/// Whether a sum or a mean of a pushed statement came back NULL.
/// SQLite has no nan: its SUM of +inf and -inf is NULL, where the
/// engine's sum is nan, and NULL is also its answer for no number at
/// all. The caller asks the scan, which tells the two apart. `sums`
/// are the reductions as the statement writes them (`SUM(qty)`,
/// `AVG(t.price)`), found in its select list by their text.
pub fn sum_answered_null(sql: &str, sums: &[&str], rows: &[Vec<Value>]) -> bool {
    let summed: Vec<usize> = select_items(sql)
        .iter()
        .enumerate()
        .filter(|(_, item)| sums.iter().any(|s| item.contains(s)))
        .map(|(i, _)| i)
        .collect();
    rows.iter().any(|row| {
        summed
            .iter()
            .any(|&i| matches!(row.get(i), Some(Value::Null)))
    })
}

/// The items of a statement's select list, as written: split at the
/// commas that stand outside parentheses and quotes, up to the FROM
/// that does.
fn select_items(sql: &str) -> Vec<&str> {
    let Some(list) = sql.strip_prefix("SELECT ") else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let (mut depth, mut quote, mut start) = (0usize, None::<char>, 0usize);
    for (i, c) in list.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                items.push(list[start..i].trim());
                start = i + 1;
            }
            (None, ' ') if depth == 0 && list[i..].starts_with(" FROM ") => {
                items.push(list[start..i].trim());
                return items;
            }
            _ => {}
        }
    }
    items.push(list[start..].trim());
    items
}

/// Execute pushed-down SQL directly (read-only): the column names
/// and rows, ordered by `order_table`'s key when one is given (the
/// pushdown contract: row order must match the adapter's document
/// order, which is that key).
pub fn raw_query(
    path: &std::path::Path,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), SqliteError> {
    PlanDoor::open(path)?.raw_query(sql, order, join_left)
}

/// [`raw_query`], over a connection that is open: `conn` runs the
/// statement, and `catalog` answers for the keys (the same
/// connection for a one-shot run; for a session's line the catalog
/// the session read at the mount).
fn raw_query_on(
    catalog: &Connection,
    conn: &Connection,
    sql: &str,
    order: &quarb_relational::PlanOrder<'_>,
    join_left: Option<(&str, &[String])>,
) -> Result<(Vec<String>, Vec<Vec<Value>>), SqliteError> {
    // A witness-JOIN plan is only sound when the ON binds the left
    // table by a unique key (else SQL multiplies rows where
    // Quarb's existential binding does not). Verify against the
    // catalog; refusing sends the caller back to the scan.
    if let Some((table, cols)) = join_left
        && !unique_key(catalog, table, cols)?
    {
        return Err(SqliteError::Plan(
            quarb_relational::not_bound_by_a_unique_key(table),
        ));
    }
    // The plan's order: its own sort where it has one, then the keys
    // the whole reads are ordered by (a table with no primary key is
    // read by its rowid), so the plan's rows are the scan's.
    let sql = match order.table {
        Some(_) => {
            let listed = specs(catalog, &[])?;
            // The whole read's own key (`fetch`): the rowid of every
            // table that has one, the primary key of a WITHOUT ROWID
            // table. The plan took the declared primary key first, so
            // on a rowid table whose key is text the plan and the
            // scan ordered the rows differently, and a pushed
            // `@| [..3]` answered other rows than the scan's.
            // (An `INTEGER PRIMARY KEY` is the rowid under another
            // name, and the plan goes on naming it: it is the one
            // primary key SQLite keeps no index of its own for.)
            //
            // A table without a rowid whose key is of several columns
            // is read by every column, in the order declared, and the
            // plan orders by them too. (It named `rowid` there, a
            // column the table lacks: the statement was refused and
            // the run scanned. Lang's finding of 2026-12-19, fix F52.)
            let keys_of = |t: &str| {
                // (the row id under a name no column of the table
                // bears, as the scan asks for it)
                let id = listed
                    .iter()
                    .find(|s| s.name == t)
                    .map_or(Some("rowid"), |s| rowid_name(&s.columns));
                let has_rowid = id.is_some_and(|id| {
                    catalog
                        .prepare(&format!("SELECT {id} FROM {} LIMIT 0", quote_ident(t)))
                        .is_ok()
                });
                let key_is_indexed = catalog
                    .query_row(
                        "SELECT count(*) FROM pragma_index_list(?1) WHERE origin = 'pk'",
                        [t],
                        |r| r.get::<_, i64>(0),
                    )
                    .is_ok_and(|n| n > 0);
                let declared = listed
                    .iter()
                    .find(|s| s.name == t)
                    .and_then(|s| s.pk.map(|i| s.columns[i].clone()));
                match (has_rowid, declared) {
                    (true, Some(key)) if !key_is_indexed => Some(vec![key]),
                    (true, _) => Some(vec![id.unwrap_or("rowid").to_string()]),
                    (false, Some(key)) => Some(vec![key]),
                    // (each written as the scan writes it)
                    (false, None) => listed
                        .iter()
                        .find(|s| s.name == t)
                        .map(|s| s.columns.iter().map(|c| quote_ident(c)).collect()),
                }
            };
            let clause =
                quarb_relational::order_clause_by(order, &keys_of, &|t, k| format!("{t}.{k}"))
                    .map_err(SqliteError::Plan)?;
            format!("{sql}{clause}")
        }
        None => sql.to_string(),
    };
    // --explain prints what ran: the ORDER BY key is a
    // catalog lookup made here, so the final statement
    // exists nowhere earlier.
    quarb_relational::record_executed(&sql);
    let mut stmt = conn.prepare(&sql)?;
    let cols: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
    let n = cols.len();
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        out.push(
            (0..n)
                .map(|i| to_value(r.get_ref(i).expect("column in range")))
                .collect(),
        );
    }
    Ok((cols, out))
}

/// One connection for the length of a plan (the review of
/// 2026-11-23, adapters R4): the catalog its column types are held
/// against and the statement itself are asked over it. (Each
/// question opened the file again: [`column_catalog`] and
/// [`raw_query`] are this door opened for one question.)
///
/// Whether a numeric column holds a text is asked of the table
/// itself ([`holds_text`]), and where the column has no index the
/// answer "no" costs a read of every row: as much as the plan's
/// statement, for each column the plan computes or compares. The
/// door asks these questions BESIDE the statement, each on a
/// connection of its own in a thread of its own
/// ([`PlanDoor::column_catalog_ahead`], [`PlanDoor::ask_ahead`]),
/// and gives the whole catalog when both are in
/// ([`PlanDoor::column_catalog`]): the same verdict, in the time of
/// the slower of the two where it took their sum. (0.74.0 asked
/// first: a pushed sum of two columns over a million rows took 0.11
/// s where the statement takes 0.04.)
pub struct PlanDoor {
    conn: Connection,
    /// The catalog a session read at the mount, for the door of one
    /// of its lines ([`SqliteAdapter::door`]): everything the door
    /// asks of the catalog is asked of it. None for a one-shot run's
    /// door, which asks the file.
    catalog: Option<std::rc::Rc<Connection>>,
    /// Where the database is, for the connections of the questions
    /// asked beside the statement.
    path: std::path::PathBuf,
    /// Whether a column holds a text, by table and column: to be
    /// asked, being asked, or answered.
    texts: std::cell::RefCell<std::collections::HashMap<(String, String), HoldsText>>,
}

/// What a door knows of whether a column holds a text.
enum HoldsText {
    /// The plan's catalog was given with the question open.
    Wanted,
    /// Asked beside the statement.
    Asked(std::thread::JoinHandle<Result<bool, SqliteError>>),
    Answered(bool),
}

impl PlanDoor {
    /// Open the database, read-only.
    pub fn open(path: &std::path::Path) -> Result<Self, SqliteError> {
        Ok(PlanDoor {
            conn: Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?,
            catalog: None,
            path: path.to_path_buf(),
            texts: Default::default(),
        })
    }

    /// The connection the door asks its catalog of: the one a session
    /// read at the mount, or the file itself.
    fn catalog(&self) -> &Connection {
        self.catalog.as_deref().unwrap_or(&self.conn)
    }

    /// The table and the key column `column` of `table` refers to,
    /// by the one foreign key the catalog declares for it
    /// (`quarb_relational::reference_target`): for a plan that
    /// follows the reference in its statement.
    /// The references a file declares beside the database (`--refs`)
    /// are none of the catalog's: a source that reads any asks no
    /// target here.
    pub fn reference_target(
        &self,
        table: &str,
        column: &str,
    ) -> Result<Option<(String, String)>, SqliteError> {
        let specs = specs(self.catalog(), &[])?;
        Ok(quarb_relational::reference_target(&specs, table, column))
    }

    /// For the prefilter of a `top` or `bottom` that answers rows
    /// (`quarb_sql::top_rows_where`): the row id of `table` as a
    /// statement asks for it, where the table has one. The whole
    /// read is in the row id's order, so the ties of the command are
    /// too. A view has no row id, and a table declared WITHOUT ROWID
    /// is read by its key's columns: neither has a key here. Whether
    /// the column the command orders by holds numbers alone is the
    /// catalog's to say ([`PlanDoor::column_catalog`]); SQLite keeps
    /// no nan.
    pub fn top_rows_key(
        &self,
        table: &str,
    ) -> Result<Option<(String, Option<&'static str>)>, SqliteError> {
        let catalog = self.catalog();
        let is_table = catalog.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |r| r.get::<_, i64>(0),
        )? > 0;
        if !is_table {
            return Ok(None);
        }
        let columns: Vec<String> = catalog
            .prepare("SELECT name FROM pragma_table_info(?1)")?
            .query_map([table], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        let id = rowid_name(&columns).filter(|id| {
            catalog
                .prepare(&format!("SELECT {id} FROM {} LIMIT 0", quote_ident(table)))
                .is_ok()
        });
        Ok(id.map(|id| (id.to_string(), None)))
    }

    /// The columns of `table` as the database lists them now, in
    /// their order; none where it lists no such table or view. Read
    /// as the adapter reads its own ([`specs`]), so that a session
    /// holds the two lists against each other. Asked of the file
    /// itself, whatever catalog the door holds.
    pub fn columns_listed(&self, table: &str) -> Result<Vec<String>, SqliteError> {
        let listed = self.conn.query_row(
            "SELECT count(*) FROM sqlite_master \
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' AND name = ?1",
            [table],
            |r| r.get::<_, i64>(0),
        )? > 0;
        if !listed {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA table_info({})", quote_ident(table)))?;
        let columns = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<_, _>>()?;
        Ok(columns)
    }

    /// The pairs of columns a plan compares as numbers over which it
    /// would part from the scan, the whole one first: see
    /// [`of_two_kinds`].
    pub fn of_two_kinds(
        &self,
        tables: &[&str],
        pairs: &[(String, String)],
    ) -> Result<Vec<(String, String)>, SqliteError> {
        of_two_kinds(self.catalog(), &self.conn, tables, pairs)
    }

    /// The catalog for a plan's column types: see [`column_catalog`].
    /// A question asked ahead is waited for here, and none is asked
    /// twice.
    pub fn column_catalog(
        &self,
        tables: &[&str],
        numeric: &[String],
    ) -> Result<Vec<(String, bool, bool, bool)>, SqliteError> {
        column_catalog_on(self.catalog(), tables, numeric, |table, column| {
            self.text_in(table, column)
        })
    }

    /// The catalog a plan is held against before its statement runs:
    /// what the pragmas say, with every column of numeric affinity
    /// taken at its word and the question whether it holds a text
    /// left open. [`PlanDoor::ask_ahead`] asks the open questions,
    /// and [`PlanDoor::column_catalog`] is the catalog with their
    /// answers, which the plan is held against again before its rows
    /// are used.
    pub fn column_catalog_ahead(
        &self,
        tables: &[&str],
        numeric: &[String],
    ) -> Result<Vec<(String, bool, bool, bool)>, SqliteError> {
        column_catalog_on(self.catalog(), tables, numeric, |table, column| {
            self.texts
                .borrow_mut()
                .entry((table.to_string(), column.to_string()))
                .or_insert(HoldsText::Wanted);
            Ok(false)
        })
    }

    /// Ask the questions [`PlanDoor::column_catalog_ahead`] left
    /// open, each on a read-only connection of its own in a thread
    /// of its own, so that they are answered while the plan's
    /// statement runs on the door's connection. As many at once as
    /// the machine has processors to spare; a question that finds no
    /// thread is asked when its answer is wanted, as it would have
    /// been.
    pub fn ask_ahead(&self) {
        let spare = std::thread::available_parallelism()
            .map_or(1, |n| n.get().saturating_sub(1))
            .max(1);
        let mut texts = self.texts.borrow_mut();
        let mut asked = texts
            .values()
            .filter(|t| matches!(t, HoldsText::Asked(_)))
            .count();
        for ((table, column), known) in texts.iter_mut() {
            if asked >= spare {
                break;
            }
            if !matches!(known, HoldsText::Wanted) {
                continue;
            }
            let (path, table, column) = (self.path.clone(), table.clone(), column.clone());
            let question = std::thread::Builder::new()
                .name("quarb-sqlite-holds-text".to_string())
                .spawn(move || {
                    let conn = Connection::open_with_flags(
                        &path,
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )?;
                    holds_text(&conn, &table, &column)
                });
            if let Ok(handle) = question {
                *known = HoldsText::Asked(handle);
                asked += 1;
            }
        }
    }

    /// Whether a column holds a text: the answer of the question
    /// asked ahead, waited for, or the question asked now.
    fn text_in(&self, table: &str, column: &str) -> Result<bool, SqliteError> {
        let key = (table.to_string(), column.to_string());
        let known = self.texts.borrow_mut().remove(&key);
        let answer = match known {
            Some(HoldsText::Answered(answer)) => answer,
            Some(HoldsText::Asked(question)) => match question.join() {
                Ok(Ok(answer)) => answer,
                // the connection beside could not be opened or could
                // not answer, or its thread ended: the question is
                // the door's own to ask, as it was before any was
                // asked beside
                Ok(Err(_)) | Err(_) => holds_text(&self.conn, table, column)?,
            },
            Some(HoldsText::Wanted) | None => holds_text(&self.conn, table, column)?,
        };
        self.texts
            .borrow_mut()
            .insert(key, HoldsText::Answered(answer));
        Ok(answer)
    }

    /// Whether a statement answers a row: a question asked on the
    /// door's connection before a plan runs (`SELECT 1 … LIMIT 1`).
    pub fn any_row(&self, sql: &str) -> Result<bool, SqliteError> {
        Ok(self.conn.prepare(sql)?.exists([])?)
    }

    /// Run a plan's statement: see [`raw_query`].
    pub fn raw_query(
        &self,
        sql: &str,
        order: &quarb_relational::PlanOrder<'_>,
        join_left: Option<(&str, &[String])>,
    ) -> Result<(Vec<String>, Vec<Vec<Value>>), SqliteError> {
        raw_query_on(self.catalog(), &self.conn, sql, order, join_left)
    }
}

impl ArborAdapter for SqliteAdapter {
    // Every trait method, through the relational model: the search
    // fast paths, the plan and its estimate included.
    quarb::forward_arbor_adapter!(model);
}

#[cfg(test)]
mod select_list_tests {
    use super::*;

    #[test]
    fn the_select_list_splits_outside_parentheses_and_quotes() {
        assert_eq!(select_items("SELECT SUM(qty) FROM items"), ["SUM(qty)"]);
        assert_eq!(
            select_items(
                "SELECT grp, SUM(CASE WHEN a = ',' THEN 1 ELSE qty END) AS t FROM items GROUP BY grp"
            ),
            ["grp", "SUM(CASE WHEN a = ',' THEN 1 ELSE qty END) AS t"]
        );
        assert_eq!(
            select_items("SELECT (SELECT MAX(x) FROM u), AVG(t.price) FROM t"),
            ["(SELECT MAX(x) FROM u)", "AVG(t.price)"]
        );
        assert!(select_items("WITH x AS (SELECT 1) SELECT 1").is_empty());
    }

    #[test]
    fn a_null_sum_is_seen_in_its_own_column() {
        let sql = "SELECT grp, SUM(qty) FROM items GROUP BY grp";
        let rows = vec![
            vec![Value::Null, Value::Int(5)],
            vec![Value::Str("a".into()), Value::Int(17)],
        ];
        // a null key is no null sum
        assert!(!sum_answered_null(sql, &["SUM(qty)"], &rows));
        let rows = vec![vec![Value::Str("a".into()), Value::Null]];
        assert!(sum_answered_null(sql, &["SUM(qty)"], &rows));
        // a statement that holds no sum of the plan's
        assert!(!sum_answered_null(
            "SELECT MAX(qty) FROM items",
            &[],
            &[vec![Value::Null]]
        ));
    }
}

#[cfg(test)]
mod names_only_tests {
    use super::*;

    /// A file with a table of works, a connection that writes it and
    /// one that reads it, opened as the reader opens its own.
    fn works() -> (tempfile::TempDir, Connection, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("works.db");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch(
                "CREATE TABLE works (id INTEGER PRIMARY KEY, title TEXT, kind TEXT);
                 INSERT INTO works VALUES (1, 'Iliad', 'epic'), (2, 'Works and Days', 'didactic');",
            )
            .unwrap();
        let reader =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        (dir, writer, reader)
    }

    /// The whole read of the table as the reader writes it.
    const READ: &str = r#"SELECT rowid, "id", "title", "kind" FROM "works" ORDER BY rowid"#;

    /// What a statement's steps answer: the last cell of each row, or
    /// the refusal in the reader's words.
    fn stepped(stmt: &mut rusqlite::Statement<'_>) -> String {
        let mut answer = || -> Result<Vec<String>, rusqlite::Error> {
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push(r.get::<_, String>(3)?);
            }
            Ok(out)
        };
        match answer() {
            Ok(cells) => format!("answered {cells:?}"),
            Err(e) => format!("refused: {}", read_refused(e)),
        }
    }

    /// A row read that is prepared while a column stands and stepped
    /// after another program has renamed it. SQLite prepares the
    /// statement again by itself at that step, and resolves its names
    /// under the setting the connection has then: the bracket is
    /// still open, the statement being inside it ([`RowRead`]), so
    /// the name is no text and the read is refused. With the bracket
    /// closed after the prepare the read answers the column's name
    /// for each row, which is what the bracket is for.
    #[test]
    fn a_read_prepared_before_a_rename_and_stepped_after_it_is_refused() {
        let (_dir, writer, reader) = works();
        let as_opened = reader.db_config(TEXTS_IN_DOUBLE_QUOTES).unwrap();
        let mut read = RowRead::prepare(&reader, READ, true).unwrap();
        writer
            .execute_batch("ALTER TABLE works RENAME COLUMN kind TO genre;")
            .unwrap();
        assert_eq!(
            stepped(&mut read.stmt),
            "refused: sqlite: no such column: \"kind\""
        );
        drop(read);
        // the rows done, the setting is the connection's own again
        assert_eq!(reader.db_config(TEXTS_IN_DOUBLE_QUOTES).unwrap(), as_opened);
        // prepared anew after the rename, the read is refused at once
        let anew = match RowRead::prepare(&reader, READ, true) {
            Ok(_) => "prepared".to_string(),
            Err(e) => format!("refused: {}", read_refused(e)),
        };
        assert_eq!(anew, "refused: sqlite: no such column: \"kind\"");
        // What the bracket is against, in a library that takes a name
        // in double quotes for a text: the same read prepared under
        // the setting and stepped after the setting was given back.
        if as_opened {
            writer
                .execute_batch("ALTER TABLE works RENAME COLUMN genre TO kind;")
                .unwrap();
            let mut loose = {
                let _names = NamesOnly::over(&reader);
                reader.prepare(READ).unwrap()
            };
            writer
                .execute_batch("ALTER TABLE works RENAME COLUMN kind TO genre;")
                .unwrap();
            assert_eq!(stepped(&mut loose), "answered [\"kind\", \"kind\"]");
        }
    }

    /// A read that names a view is no read of tables alone, by the
    /// view's own name or in the condition's text.
    #[test]
    fn a_read_that_names_a_view_is_told_apart() {
        let views = Views(std::rc::Rc::new(vec!["epics".to_string()]));
        assert!(views.none_in("works", None));
        assert!(views.none_in("works", Some("works.lines > 10000")));
        assert!(!views.none_in("epics", None));
        assert!(!views.none_in("Epics", None));
        assert!(!views.none_in(
            "notes",
            Some("notes.work_id IN (SELECT epics.id FROM epics)")
        ));
        // (no view, nothing to tell apart)
        assert!(Views(Default::default()).none_in("works", Some("epics")));
    }
}
