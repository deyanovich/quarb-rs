//! The shared relational model behind Quarb's database adapters.
//!
//! A relational database maps onto the arbor as a two-level tree
//! with the schema's foreign keys as its crosslink fabric: tables
//! as the unnamed root's children, rows named by primary key,
//! columns as properties, and declared foreign keys driving `-->`
//! resolution (with chains), `->`/`<-` crosslinks labeled by
//! column, and `<--` reverse resolution. The reference label names a
//! target table for undeclared references.
//!
//! This crate is engine-independent: an engine adapter
//! (`quarb-sqlite`, `quarb-postgres`, …) is a thin *catalog
//! driver* — it connects, introspects its catalog into
//! [`TableSpec`]s, and supplies rows.
//!
//! **Loading model: catalog eager, rows lazy, steps by key.** The
//! schema is read once at open. A table is read *whole* only when a
//! query asks for all of it — navigating into its rows (`/t/*`), its
//! `:::n-rows`, a walk — via the driver-supplied [`Fetcher`]. A step
//! reads the rows it lands on: a `-->` or `->` target, `/t/KEY`, the
//! referrers of `<-` and `<--`, through the driver's [`KeyFetcher`]
//! (`WHERE key IN (…)`, one statement per frontier where the engine
//! batches). Rows are cached for the adapter's lifetime and keep
//! their identity when the table is later read whole. A driver
//! without a keyed source, a table without a stable row key, and a
//! table that has answered [`KEYED_BUDGET`] keyed statements read
//! whole, as before. Untouched tables are never read. A fetch failure
//! surfaces as an empty table plus a warning on stderr (the adapter
//! trait has no error channel mid-navigation); `:::loaded` on a
//! table node reports whether it has materialized.
//! [`RelationalModel::build`] remains the fully-eager form (used by
//! in-memory loads and tests).

use quarb::{ArborAdapter, NodeId, Value};
use std::collections::{HashMap, HashSet};

/// The statement a driver last executed, verbatim — recorded at
/// the moment of execution because the ORDER BY key is a
/// catalog lookup each driver makes for itself, so the final SQL
/// exists nowhere earlier. `qua --explain` prints what was run,
/// not a description of what will be.
mod executed {
    use std::cell::RefCell;
    thread_local! {
        pub(super) static SQL: RefCell<Option<String>> = const { RefCell::new(None) };
    }
}

/// Record the statement about to be executed (drivers call this).
pub fn record_executed(sql: &str) {
    executed::SQL.with(|c| *c.borrow_mut() = Some(sql.to_string()));
}

/// Take the last recorded statement, if any (the tool layer).
pub fn take_executed() -> Option<String> {
    executed::SQL.with(|c| c.borrow_mut().take())
}

/// Parse a declared-references document — the client-side rung of
/// the reference-provenance ladder, for substrates whose catalog
/// cannot hold the mapping (a schemaless store, or a schema whose
/// containers are views): `{"refs": {"field": "container", ...}}`.
/// A field is a bare column name, or `table.column` to scope the
/// declaration to one table. Returns the (field, container) pairs
/// in document order.
pub fn parse_refs(text: &str) -> Result<Vec<(String, String)>, String> {
    let doc: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    let map = doc
        .get("refs")
        .and_then(|r| r.as_object())
        .ok_or_else(|| "expected {\"refs\": {\"field\": \"container\", ...}}".to_string())?;
    let mut out = Vec::new();
    for (field, target) in map {
        let container = target
            .as_str()
            .ok_or_else(|| format!("ref target for '{field}' must be a string"))?;
        out.push((field.clone(), container.to_string()));
    }
    Ok(out)
}

/// The references a table's foreign keys declare, from the catalog's
/// rows: one row a column of a key, each beside the key it belongs
/// to. A key of one column declares a reference. A key of several
/// columns declares none (the user's ruling of 2026-11-29, relayed by
/// lang: "R1 now"; spec: a table with foreign keys): no one column of
/// it names the row the whole key names, so each column read as a
/// reference of its own answered a row of the target by half its key,
/// a wrong row, in silence.
pub fn one_column_keys<K: PartialEq, T>(rows: Vec<(K, T)>) -> Vec<T> {
    let alone: Vec<bool> = rows
        .iter()
        .map(|(key, _)| rows.iter().filter(|(other, _)| other == key).count() == 1)
        .collect();
    rows.into_iter()
        .zip(alone)
        .filter_map(|((_, reference), alone)| alone.then_some(reference))
        .collect()
}

/// One table's shape, as introspected by an engine adapter.
#[derive(Clone)]
pub struct TableSpec {
    pub name: String,
    pub columns: Vec<String>,
    /// The single-column primary key's index, if any — it names the
    /// rows. `None` (absent or composite) falls back to the row id.
    pub pk: Option<usize>,
    /// The columns of the primary key the table DECLARES, in the
    /// key's order: one for a key of one column, several for a key
    /// of several, none where the table declares no primary key (a
    /// view, a table without one). A row's data-point identifier is
    /// made of them (spec: Data Provenance: "the key with the
    /// table's name, the parts of a key of several columns in the
    /// key's order"; the user's ruling of 2026-12-05, D22). `pk` is
    /// the column that NAMES the rows: this key where it is one
    /// column, and a view's one column where nothing is declared.
    pub key: Vec<usize>,
    /// Declared foreign keys of one column: (column index, target
    /// table, target column; an empty target column means the
    /// target's key). A key of several columns is not among them
    /// ([`one_column_keys`]).
    pub fks: Vec<(usize, String, String)>,
    /// The columns the schema types json or jsonb: their cells
    /// declare the JSON notation and graft as JSON (spec: Grafting).
    pub json_columns: Vec<usize>,
    /// Each column's declared type as the catalog spells it
    /// (`VARCHAR(20)`, `integer`, `timestamp with time zone`), one
    /// per column, empty where the source declares none; the cells
    /// carry it as a trait (spec: adapter traits, [`type_traits`]).
    pub column_types: Vec<String>,
    /// The names as the database stores them, where the arbor lists
    /// them otherwise: the table's, and each column's in the columns'
    /// order. Oracle folds a name written without quotes to capitals,
    /// and such a name is listed in lower case, "so that one query
    /// reads a schema on every database" (spec: Names Across Domains;
    /// the user's ruling of 2026-12-19, L45): a statement names it as
    /// it is stored ([`TableSpec::sql_name`],
    /// [`TableSpec::sql_column`]). `None` where the two are one, on
    /// every other database.
    pub stored: Option<(String, Vec<String>)>,
}

impl TableSpec {
    /// The table's name as a statement writes it: as the database
    /// stores it ([`TableSpec::stored`]).
    pub fn sql_name(&self) -> &str {
        self.stored.as_ref().map_or(&self.name, |(table, _)| table)
    }

    /// A column's name as a statement writes it.
    pub fn sql_column(&self, i: usize) -> Option<&str> {
        match &self.stored {
            Some((_, columns)) => columns.get(i),
            None => self.columns.get(i),
        }
        .map(String::as_str)
    }

    /// The label of each declared key's crosslink, aligned with
    /// `fks`: the column without its `_id` suffix, the later of two
    /// that would share a name keeping its full column name
    /// ([`quarb::adapter::reference_labels`]).
    pub fn fk_labels(&self) -> Vec<String> {
        // declaration order is the columns' order, whatever order
        // the catalog lists the keys in
        let mut order: Vec<usize> = (0..self.fks.len()).collect();
        order.sort_by_key(|&i| self.fks[i].0);
        let labels = quarb::adapter::reference_labels(
            order.iter().map(|&i| self.columns[self.fks[i].0].as_str()),
        );
        let mut out = vec![String::new(); self.fks.len()];
        for (label, i) in labels.into_iter().zip(order) {
            out[i] = label;
        }
        out
    }
}

/// The traits a declared SQL type gives a cell (spec: adapter
/// traits): the type name lowercased and stripped of its parameters
/// (`VARCHAR(20)` → `varchar`, `DECIMAL(18,3)` → `decimal`,
/// `INTEGER[]` → `integer`), and beside it the derived kind —
/// `number` for integer and floating-point types, `string` for the
/// character types, `boolean` for the boolean ones — so one spelling
/// selects the kind whatever the source. An empty declaration gives
/// no trait.
pub fn type_traits(declared: &str) -> Vec<String> {
    let raw = declared.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return Vec::new();
    }
    let name = raw
        .split(['(', '['])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        return Vec::new();
    }
    let kind = if raw.starts_with("tinyint(1)") || raw == "bit(1)" {
        // MySQL's BOOLEAN is tinyint(1); SQL Server's is bit.
        Some("boolean")
    } else {
        match name.as_str() {
            "boolean" | "bool" | "bit" => Some("boolean"),
            "int" | "integer" | "smallint" | "bigint" | "tinyint" | "mediumint" | "int2"
            | "int4" | "int8" | "serial" | "bigserial" | "smallserial" | "real" | "float"
            | "float4" | "float8" | "double" | "double precision" | "numeric" | "decimal"
            | "number" | "dec" | "hugeint" | "ubigint" | "uinteger" | "usmallint" | "utinyint"
            | "float64" | "int64" | "numeric64" | "bignumeric" | "binary_float"
            | "binary_double" => Some("number"),
            "char" | "character" | "varchar" | "character varying" | "nvarchar" | "nchar"
            | "varchar2" | "nvarchar2" | "text" | "ntext" | "clob" | "nclob" | "tinytext"
            | "mediumtext" | "longtext" | "string" | "bpchar" | "citext" | "name" => Some("string"),
            _ => None,
        }
        .or_else(|| {
            // SQLite's declared types are free text under its
            // affinity rules (`UNSIGNED BIG INT`, `VARYING CHARACTER`).
            if name.contains("int") {
                Some("number")
            } else if name.contains("char") || name.contains("clob") || name.contains("text") {
                Some("string")
            } else if name.contains("bool") {
                Some("boolean")
            } else if name.contains("real") || name.contains("floa") || name.contains("doub") {
                Some("number")
            } else {
                None
            }
        })
    };
    let mut out = vec![name];
    if let Some(k) = kind {
        out.push(k.to_string());
    }
    out
}

/// One row: an engine-side row identifier (SQLite's `rowid`, or an
/// ordinal) and the column values. `None` is a row read by key
/// whose place in the table is not yet known (any integer,
/// including 0, is a legal SQLite rowid).
pub struct RowSpec {
    pub rowid: Option<i64>,
    pub values: Vec<Value>,
}

/// The driver-supplied row source: given a table's index and spec,
/// stream its rows. Called at most once per table.
pub type Fetcher = Box<dyn Fn(usize, &TableSpec) -> Result<Vec<RowSpec>, String>>;

/// A driver's source of a whole table that hands its rows over one
/// at a time. The model takes each into its arena as it comes, so no
/// vector of the table stands beside the arena while it is read: the
/// vector was the peak of a whole read, 184 bytes a row of two
/// integers. A driver that gives one is asked this way for a whole
/// read; the [`Fetcher`] answers where none is given.
pub type RowStream = Box<dyn Fn(usize, &TableSpec, &mut dyn FnMut(RowSpec)) -> Result<(), String>>;

/// The driver-supplied keyed row source: the rows of a table whose
/// column — `Some(index)`, or `None` for the row key (the primary
/// key, else the driver's row id) — holds one of `values`, in the
/// table's own order (`SELECT … WHERE col IN (…) ORDER BY <key>`).
/// A step then reads the rows it lands on instead of the table. An
/// `Err` (a table whose rows have no stable key, a statement the
/// server rejects) sends the model to the whole-table fetch for
/// that table, so a driver may decline case by case.
pub type KeyFetcher =
    Box<dyn Fn(usize, &TableSpec, Option<usize>, &[Value]) -> Result<Vec<RowSpec>, String>>;

/// Whether an index of the store leads with a column of a table
/// (the column's index among the spec's): `Some(true)` where a
/// lookup by the column is the store's keyed read, `Some(false)`
/// where each statement scans the table, `None` where the driver
/// cannot say. Asked once a column, the first time a step reads the
/// table by it.
pub type IndexProbe = Box<dyn Fn(&TableSpec, usize) -> Option<bool>>;

/// The code of the info a step raises when it reads a table by a
/// column that no index leads (the user's word of 2026-11-17 on
/// the reverse resolution): the answer is the one asked for, and each
/// statement behind it scanned the table.
pub const UNINDEXED: &str = quarb::diagnostic::UNINDEXED;

/// A driver's row source with an optional WHERE and an optional
/// row limit: the one function from which
/// [`RelationalModel::lazy_where`] derives the whole read, the
/// filtered listing, the keyed read and the prefix read. The limit
/// cuts the statement in the table's own order (the order the whole
/// read uses), so the rows it answers are the whole read's first.
pub type WhereFetcher = std::rc::Rc<
    dyn Fn(usize, &TableSpec, Option<&str>, Option<usize>) -> Result<Vec<RowSpec>, String>,
>;

/// The driver-supplied prefix source (the pushdown scanning round,
/// 2026-11-06): the first `k` rows of a table in the table's own
/// order — the order the whole read uses, so `/t/* @| [..k]` reads
/// k rows and answers what the whole read's first k are. A driver
/// with no order to back the cut (a table without a key on a server
/// that orders nothing by itself) answers `Err`, and the table is
/// read whole as before.
pub type PrefixFetcher = Box<dyn Fn(usize, &TableSpec, usize) -> Result<Vec<RowSpec>, String>>;

/// The driver-supplied row counter (`SELECT count(*)`): `/t/* @|
/// count` on a table not yet read answers it exactly without loading
/// the table.
pub type Counter = Box<dyn Fn(usize, &TableSpec) -> Result<usize, String>>;

/// The `WHERE` text for a list of column equalities, each column
/// quoted by `quote`, each value as a portable SQL literal
/// ([`sql_literal`]); `None` for an empty list or a value with no
/// literal. The text every SQL driver's estimator puts after
/// `WHERE` for the plan's conjuncts.
pub fn where_equals(
    spec: &TableSpec,
    equals: &[(usize, Value)],
    quote: fn(&str) -> String,
) -> Option<String> {
    if equals.is_empty() {
        return None;
    }
    let parts: Option<Vec<String>> = equals
        .iter()
        .map(|(c, v)| {
            Some(format!(
                "{} = {}",
                quote(spec.sql_column(*c)?),
                sql_literal(v)?
            ))
        })
        .collect();
    Some(parts?.join(" AND "))
}

/// ` WHERE …` for the equalities, or nothing for none: what a
/// driver appends to the statement it prices.
pub fn where_suffix(
    spec: &TableSpec,
    equals: &[(usize, Value)],
    quote: fn(&str) -> String,
) -> String {
    match where_equals(spec, equals, quote) {
        Some(w) => format!(" WHERE {w}"),
        None => String::new(),
    }
}

/// The first `key=NUMBER` in a planner's text (`rows=1234`,
/// `width=8`), for the dialects whose `EXPLAIN` is prose.
pub fn plan_number(text: &str, key: &str) -> Option<u64> {
    let i = text.find(key)? + key.len();
    let digits: String = text[i..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// An estimate from a planner's row count and average row width —
/// `EXPLAIN`'s two numbers, in Postgres, MySQL, Oracle and their
/// kin: the rows a guess (the planner's), the bytes their product.
pub fn planner_estimate(rows: u64, width: Option<u64>, exact_rows: bool) -> quarb::Estimate {
    quarb::Estimate {
        nodes: if exact_rows { (rows, rows) } else { (0, rows) },
        bytes: width.map(|w| (0, rows.saturating_mul(w))),
        requests: Some(1),
        latency: quarb::Latency::Remote,
        confidence: if exact_rows {
            quarb::Confidence::Exact
        } else {
            quarb::Confidence::Guess
        },
    }
}

/// A value as a SQL literal for a keyed `IN (…)`: numbers bare,
/// text quoted with its quotes doubled. `None` for what has no
/// portable literal (a backslash, which some servers read as an
/// escape; booleans, lists, …) — the keyed read is then declined
/// and the table read whole.
fn sql_literal(v: &Value) -> Option<String> {
    match v {
        Value::Int(i) => Some(i.to_string()),
        Value::Float(f) if f.is_finite() => Some(format!("{f:?}")),
        Value::Str(s) if !s.contains('\\') && !s.contains('\0') => {
            Some(format!("'{}'", s.replace('\'', "''")))
        }
        _ => None,
    }
}

/// A cell as the model holds it. The engine's [`Value`] is 64 bytes
/// whatever it holds; a table's cells are numbers, short texts and
/// nulls, and a cell here is 24, what is none of them behind a
/// pointer. The value is made of it where one is read.
#[derive(Clone)]
enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Box<str>),
    Bytes(std::sync::Arc<[u8]>),
    Other(Box<Value>),
}

impl Cell {
    fn of(v: Value) -> Cell {
        match v {
            Value::Null => Cell::Null,
            Value::Bool(b) => Cell::Bool(b),
            Value::Int(i) => Cell::Int(i),
            Value::Float(f) => Cell::Float(f),
            Value::Str(s) => Cell::Str(s.into_boxed_str()),
            Value::Bytes(b) => Cell::Bytes(b),
            other => Cell::Other(Box::new(other)),
        }
    }

    fn value(&self) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Bool(b) => Value::Bool(*b),
            Cell::Int(i) => Value::Int(*i),
            Cell::Float(f) => Value::Float(*f),
            Cell::Str(s) => Value::Str(s.to_string()),
            Cell::Bytes(b) => Value::Bytes(b.clone()),
            Cell::Other(v) => (**v).clone(),
        }
    }

    fn is_null(&self) -> bool {
        matches!(self, Cell::Null)
    }

    /// Whether the cell holds what `v` would be held as: the same
    /// kind and the same value, a float by its bits (a nan is itself,
    /// which no comparison of numbers says).
    fn holds(&self, v: &Value) -> bool {
        match (self, v) {
            (Cell::Null, Value::Null) => true,
            (Cell::Bool(a), Value::Bool(b)) => a == b,
            (Cell::Int(a), Value::Int(b)) => a == b,
            (Cell::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
            (Cell::Str(a), Value::Str(b)) => **a == **b,
            (Cell::Bytes(a), Value::Bytes(b)) => a[..] == b[..],
            (Cell::Other(a), b) => a.to_quarb() == b.to_quarb(),
            _ => false,
        }
    }

    /// The cell's text, as its value prints: a row's name where the
    /// cell is its key, and what a column's index is keyed by.
    fn text(&self) -> String {
        match self {
            Cell::Null => String::new(),
            Cell::Int(i) => i.to_string(),
            Cell::Str(s) => s.to_string(),
            other => other.value().to_string(),
        }
    }
}

/// The whole number a name writes as that number prints (`7`, `-3`,
/// `0`): no sign but a minus, no zero before a digit, and within 64
/// bits. `007`, `+7`, `-0` and `7.0` are texts.
fn whole_number(name: &str) -> Option<i64> {
    let digits = name.strip_prefix('-').unwrap_or(name).as_bytes();
    if digits.is_empty()
        || digits.len() > 19
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits[0] == b'0' && (digits.len() > 1 || name.len() > 1))
    {
        return None;
    }
    name.parse().ok()
}

/// A row's name as it is taken in: the whole number it writes, or
/// its text.
enum Name {
    Number(i64),
    Text(String),
}

impl Name {
    fn of(text: String) -> Name {
        match whole_number(&text) {
            Some(i) => Name::Number(i),
            None => Name::Text(text),
        }
    }

    /// The name of a row the store handed over: its key's text, or
    /// its row id's.
    fn of_row(spec: &TableSpec, r: &RowSpec) -> Name {
        match spec.pk {
            Some(i) => match &r.values[i] {
                Value::Int(i) => Name::Number(*i),
                other => Name::of(other.to_string()),
            },
            None => Name::Number(r.rowid.unwrap_or_default()),
        }
    }
}

/// A table's rows by their names. A name that writes a whole number
/// is held as the number, twelve bytes an entry; every other name is
/// held as its text. Most keys are numbers, and each was a text of
/// its own allocation here beside the same text in its row. A name is
/// found by its text either way, so a key column that holds the
/// number 7 and one that holds the text `7` name one row, as they
/// did.
#[derive(Default)]
struct Keys {
    numbers: HashMap<i64, u32>,
    texts: HashMap<Box<str>, u32>,
}

impl Keys {
    fn find(&self, name: &Name) -> Option<usize> {
        match name {
            Name::Number(i) => self.numbers.get(i),
            Name::Text(text) => self.texts.get(text.as_str()),
        }
        .map(|&at| at as usize)
    }

    fn insert(&mut self, name: Name, at: usize) {
        match name {
            Name::Number(i) => self.numbers.insert(i, at as u32),
            Name::Text(text) => self.texts.insert(text.into_boxed_str(), at as u32),
        };
    }

    fn len(&self) -> usize {
        self.numbers.len() + self.texts.len()
    }
}

/// The pseudo-column of the row key in [`TableData::fetched`].
const KEY: usize = usize::MAX;

/// Keyed statements a table answers before it is read whole: past
/// this many round trips a scan is the cheaper way to go on.
const KEYED_BUDGET: usize = 64;

/// Values per keyed statement (`WHERE col IN (…)`).
const KEYED_CHUNK: usize = 400;

/// A table's rows as far as they have been read.
///
/// Rows live in an arena in order of first reading, and a row's
/// node id is its arena index: it does not change when more rows
/// arrive or when the table is later read whole. The table's own
/// order is kept beside it once known.
#[derive(Default)]
struct TableData {
    /// The cells of the rows read, a row after a row: the row at
    /// arena index `at` holds `width` cells from `at * width`. (A
    /// row was an allocation of its own that held a vector of the
    /// engine's values and its name as a text, which the index of
    /// names held again: 445 bytes for a row of two integers.)
    cells: Vec<Cell>,
    /// The cells a row holds: the table's columns.
    width: usize,
    /// Each row's identifier, by arena index: its length is the
    /// number of rows read.
    rowids: Vec<Option<i64>>,
    /// The column that names the rows (the table's `pk`), kept with
    /// the first row taken.
    pk: Option<usize>,
    /// The rows by their names, once the names have left their
    /// rising order ([`TableData::find`]); empty until then.
    by_key: Keys,
    /// Whether a name has come that was no whole number above the
    /// one before it. Until one does, the rows stand in the order of
    /// their numbers, as a table read whole by its key hands them
    /// over, and a row is found by a search of the rows themselves:
    /// no table of names is kept, which was a third of what a row of
    /// two integers held.
    scattered: bool,
    /// The table's own order (arena indices), once read whole.
    order: Option<std::rc::Rc<Vec<usize>>>,
    /// Per column: value text -> the arena indices of the rows
    /// holding it, in the table's order. Under a whole table the
    /// index of a column is complete; before that, exactly the
    /// values in `fetched` are.
    by_col: HashMap<usize, HashMap<String, Vec<usize>>>,
    /// The (column, value) pairs read by key ([`KEY`] for the row
    /// key), found or not.
    fetched: std::collections::HashSet<(usize, String)>,
    /// Keyed statements issued.
    statements: usize,
    /// Per column read by key: whether each such statement scans
    /// the table (no index leads the column), as the store's
    /// catalog answered when first asked.
    scans: HashMap<usize, bool>,
    /// Keyed reading is off for this table: unsupported, failed, or
    /// over budget.
    keyed_off: bool,
    /// `order` is the table's listing under a pushed-down filter
    /// (see [`RelationalModel::with_filtered_listing`]), not the
    /// whole table: lookups still go by key, and a need for the
    /// whole table reads it.
    filtered: bool,
    /// `order` holds a prefix of the table (its first k rows), not
    /// a listing: a later listing reads the table whole and finds
    /// these rows again by key.
    prefix: bool,
    /// The model stands for a session ([`RelationalModel::stand`]):
    /// a row a statement hands over under a name that is here already
    /// is held against the row that is here.
    watched: bool,
    /// Under `watched`: the rows that came again with other cells
    /// than the ones held, counted, and the first of them, its arena
    /// index and the first column that differed.
    differing: usize,
    differed: Option<(usize, usize)>,
}

impl TableData {
    /// A listing of the table has been taken: its order, and whether
    /// it is the listing under a filter.
    fn listed(&mut self, order: Vec<usize>, filtered: bool) {
        self.order = Some(std::rc::Rc::new(order));
        self.filtered = filtered;
        self.prefix = false;
        if !filtered {
            // The per-column indexes are rebuilt on demand, complete
            // and in the table's order.
            self.by_col.clear();
            self.fetched.clear();
        }
    }

    /// The rows read so far.
    fn len(&self) -> usize {
        self.rowids.len()
    }

    /// One cell of the row at `at`.
    fn cell(&self, at: usize, c: usize) -> Option<&Cell> {
        if at >= self.rowids.len() || c >= self.width {
            return None;
        }
        self.cells.get(at * self.width + c)
    }

    /// The name of the row at `at`: its key's text, or its row id's.
    fn key(&self, spec: &TableSpec, at: usize) -> Option<String> {
        let rowid = self.rowids.get(at)?;
        Some(match spec.pk {
            Some(i) => self.cell(at, i)?.text(),
            None => rowid.unwrap_or_default().to_string(),
        })
    }

    /// The whole number that names the row at `at`, where one does.
    fn number_at(&self, at: usize) -> Option<i64> {
        match self.pk {
            Some(i) => match self.cell(at, i)? {
                Cell::Int(n) => Some(*n),
                Cell::Str(s) => whole_number(s),
                other => whole_number(&other.text()),
            },
            None => Some(self.rowids.get(at)?.unwrap_or_default()),
        }
    }

    /// The arena index of the row a whole number names.
    fn at_number(&self, n: i64) -> Option<usize> {
        if self.scattered {
            return self.by_key.numbers.get(&n).map(|&at| at as usize);
        }
        // the rows in the rising order of their numbers: a search
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.number_at(mid)?.cmp(&n) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    /// The arena index of the row named `name`.
    fn at_name(&self, name: &str) -> Option<usize> {
        match whole_number(name) {
            Some(n) => self.at_number(n),
            None => self.by_key.texts.get(name).map(|&at| at as usize),
        }
    }

    fn find(&self, name: &Name) -> Option<usize> {
        match name {
            Name::Number(n) => self.at_number(*n),
            Name::Text(_) => self.by_key.find(name),
        }
    }

    /// The names the rows read go by: fewer than the rows where two
    /// rows share a name.
    fn names(&self) -> usize {
        if self.scattered {
            self.by_key.len()
        } else {
            self.len()
        }
    }

    /// The names leave their rising order: every row so far goes
    /// into the table of names, and the rows after it with it.
    fn scatter(&mut self) {
        for at in 0..self.len() {
            if let Some(n) = self.number_at(at) {
                self.by_key.numbers.insert(n, at as u32);
            }
        }
        self.scattered = true;
    }

    /// Take a row as the store handed it, and answer its arena
    /// index. Under `find` a row whose name is here already is that
    /// row, and nothing is taken.
    fn take(&mut self, spec: &TableSpec, r: RowSpec, find: bool) -> usize {
        let name = Name::of_row(spec, &r);
        if self.rowids.is_empty() {
            self.width = spec.columns.len();
            self.pk = spec.pk;
        }
        if find && let Some(at) = self.find(&name) {
            // The row stays as it was first read (the user's ruling
            // of 2026-12-21 on IM104). Where the model stands for a
            // session and the statement read other cells than the
            // ones held, the two have parted: counted, for the run's
            // warning ([`RelationalModel::take_met`]).
            // (the empty name names no one row: a declared key that
            // holds a NULL, which SQLite lets several rows hold, and
            // the empty text beside it)
            let named = !matches!(&name, Name::Text(text) if text.is_empty());
            if self.watched && named {
                let differs = (0..self.width).find(|&c| {
                    let read = r.values.get(c).unwrap_or(&Value::Null);
                    !self.cells[at * self.width + c].holds(read)
                });
                if let Some(c) = differs {
                    self.differing += 1;
                    self.differed.get_or_insert((at, c));
                }
            }
            return at;
        }
        let at = self.rowids.len();
        if !self.scattered {
            let rises = match (&name, at.checked_sub(1)) {
                (Name::Number(_), None) => true,
                (Name::Number(n), Some(last)) => self.number_at(last).is_some_and(|l| *n > l),
                (Name::Text(_), _) => false,
            };
            if !rises {
                self.scatter();
            }
        }
        if self.scattered {
            self.by_key.insert(name, at);
        }
        self.rowids.push(r.rowid);
        let mut taken = 0;
        for v in r.values.into_iter().take(self.width) {
            self.cells.push(Cell::of(v));
            taken += 1;
        }
        for _ in taken..self.width {
            self.cells.push(Cell::Null);
        }
        at
    }
}

struct LazyTable {
    spec: TableSpec,
    data: std::cell::RefCell<TableData>,
}

/// Node ids pack three levels — table, row, column — so they are
/// stable regardless of load order. The row field is the row's
/// arena index. The column field (low bits) is 0 for a table or
/// row node and `col+1` for a *cell* node (a row's per-column leaf,
/// which carries the column's value as its default projection so
/// composition can graft a JSON string there). The whole id stays
/// below bit 55, the bit `quarb-compose` claims when it grafts an
/// inner arbor onto such a leaf, and below the high byte
/// `quarb-mount` reserves.
const COL_BITS: u64 = 12;
const ROW_BITS: u64 = 32;
const TABLE_SHIFT: u64 = COL_BITS + ROW_BITS;
const COL_MASK: u64 = (1 << COL_BITS) - 1;
const ROW_MASK: u64 = (1 << ROW_BITS) - 1;

/// A database exposed as an arbor: eager or lazily materialized.
pub struct RelationalModel {
    tables: Vec<LazyTable>,
    fetcher: Fetcher,
    /// The whole read a row at a time, where the driver gives one.
    row_stream: Option<RowStream>,
    key_fetcher: Option<KeyFetcher>,
    /// What the store's catalog says of a column's index.
    index_probe: Option<IndexProbe>,
    /// The crosslinks held in memory (`?crosslinks=LABEL`), as
    /// (table, referring column): a step that reads such a table by
    /// that column reads it whole, once, and its index of the
    /// column answers the steps after.
    held: std::collections::HashSet<(usize, usize)>,
    /// The first k rows of a table, for a step that keeps a prefix.
    prefix_fetcher: Option<PrefixFetcher>,
    /// The exact row count of a table not read.
    counter: Option<Counter>,
    /// One table's listing under a pushed-down WHERE: (table index,
    /// reader). Set where the model is made
    /// ([`with_filtered_listing`](Self::with_filtered_listing)), or
    /// on a model that stands, for one run
    /// ([`filter_listing`](Self::filter_listing)).
    listing: std::cell::RefCell<Option<(usize, Fetcher)>>,
    /// The driver's row source under a WHERE, kept for a filter set
    /// on a model that stands.
    listing_source: Option<WhereFetcher>,
    /// The model stands for a session ([`stand`](Self::stand)).
    stands: std::cell::Cell<bool>,
    /// Under `stands`: the tables a whole read of which the database
    /// refused since [`take_met`](Self::take_met) last asked.
    refused: std::cell::RefCell<Vec<usize>>,
    /// Under `stands`: the tables a statement handed rows of since
    /// [`take_met`](Self::take_met) last asked.
    read: std::cell::RefCell<Vec<usize>>,
    /// Set once the engine asked for whole listings
    /// (`ArborAdapter::whole_listings`): the filtered listing is then
    /// bypassed and the table read whole on its next listing.
    listing_off: std::cell::Cell<bool>,
    estimator: Option<Estimator>,
    /// Estimates already asked of the driver, by table and the
    /// equalities' text: a plan is read many times per run.
    estimates: std::cell::RefCell<HashMap<(usize, String), quarb::Estimate>>,
}

/// What a model that stands for a session met in a run
/// ([`RelationalModel::take_met`]).
#[derive(Debug, Default)]
pub struct Met {
    /// By table: the rows a statement read with other cells than the
    /// ones the model holds under their names.
    pub rows: Vec<RowsMet>,
    /// The tables a whole read of which the database refused.
    pub refused: Vec<String>,
    /// The tables a statement handed rows of: read whole, under a
    /// condition sent ahead, by a prefix or by keys. Their rows were
    /// read under the columns the model's catalog lists, so a session
    /// whose source answers its catalog cheaply holds the two
    /// against each other for these.
    pub read: Vec<String>,
}

/// The rows of one table that a statement read otherwise than the
/// model holds them.
#[derive(Debug)]
pub struct RowsMet {
    pub table: String,
    /// The name of the first such row, and the first of its columns
    /// that differed.
    pub key: String,
    pub column: String,
    /// How many such rows the run met.
    pub rows: usize,
}

/// The driver's estimator: what reading the rows of a table whose
/// columns hold the given values (an empty list: the whole table)
/// would cost, said before reading — a warehouse's dry run, a
/// planner's `EXPLAIN`, the catalog's row count. The model asks it
/// for [`quarb::ArborAdapter::estimate`] and remembers the answer for
/// the run. An `Err` leaves the step unknown.
pub type Estimator =
    std::rc::Rc<dyn Fn(usize, &TableSpec, &[(usize, Value)]) -> Result<quarb::Estimate, String>>;

/// An identifier in the double-quoted dialects (SQL standard,
/// Postgres, DuckDB, Athena, SQLite): the quote doubled inside.
pub fn quote_double(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// An identifier in the backtick dialects (MySQL, BigQuery,
/// Cypher): the backtick doubled inside.
pub fn quote_backtick(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// Whether the columns a first-witness join binds on the joined
/// table hold one of that table's unique keys whole: the condition
/// for running such a join as SQL. The engine's `<=>` binds the
/// first candidate of each driver; a SQL JOIN answers every
/// candidate, so the two agree only where a driver can have one
/// candidate at most, which a unique key under the ON's equalities
/// says (a row whose key holds a NULL meets no value, so a nullable
/// unique key serves). `keys` are the table's unique keys as its
/// catalog lists them: the primary key and every unique constraint
/// or index over plain columns, none partial.
pub fn binds_unique_key(keys: &[Vec<String>], bound: &[String]) -> bool {
    keys.iter().any(|key| {
        !key.is_empty()
            && key
                .iter()
                .all(|c| bound.iter().any(|b| b.eq_ignore_ascii_case(c)))
    })
}

/// What a driver answers for a first-witness join it may not run.
pub fn not_bound_by_a_unique_key(table: &str) -> String {
    format!("join ON does not bind {table} by a unique key; the SQL JOIN would multiply rows")
}

/// A plan's sum or mean over a column, as a driver is asked for
/// its ordered form (`quarb_sql::FloatSum`, borrowed): the table,
/// the column's name, and the column as the statement writes it.
///
/// `order` is what the scan adds by: the tables whose keys order the
/// rows, each with the name the statement gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatSum<'a> {
    pub mean: bool,
    pub table: &'a str,
    pub column: &'a str,
    pub column_sql: &'a str,
    pub order: Vec<(&'a str, &'a str)>,
}

impl FloatSum<'_> {
    /// The ORDER BY of the sum's ordered form: each ordering table's
    /// key under its name in the statement, as `column` writes one.
    /// `None` where a table has no single-column key: the sum then
    /// stays as written.
    pub fn keys(
        &self,
        key_of: &dyn Fn(&str) -> Option<String>,
        column: &dyn Fn(&str, &str) -> String,
    ) -> Option<String> {
        let keys: Option<Vec<String>> = self
            .order
            .iter()
            .map(|(table, name)| key_of(table).map(|k| column(name, &k)))
            .collect();
        keys.filter(|k| !k.is_empty()).map(|k| k.join(", "))
    }
}

/// The table and the key column a column refers to, for a plan that
/// follows the reference in its statement (`quarb_sql::RefUse`): the
/// one foreign key the catalog declares for the column, where its
/// target is a table the arbor lists and a column of it. A column
/// with no declared key, or with two, has no one target, and the
/// reference is the engine's to follow.
pub fn reference_target(
    specs: &[TableSpec],
    table: &str,
    column: &str,
) -> Option<(String, String)> {
    let spec = specs.iter().find(|s| s.name == table)?;
    let at = spec.columns.iter().position(|c| c == column)?;
    let mut declared = spec.fks.iter().filter(|(c, _, _)| *c == at);
    let (_, far, key) = declared.next()?;
    if declared.next().is_some() {
        return None;
    }
    let far_spec = specs.iter().find(|s| s.name == *far)?;
    // (an empty target column means the far table's key)
    let key = match key.as_str() {
        "" => far_spec.columns.get(far_spec.pk?)?.clone(),
        key => far_spec.columns.iter().find(|c| *c == key)?.clone(),
    };
    Some((far.clone(), key))
}

/// The order a pushed plan owes, for the driver that runs it. A plan
/// answers what the scan answers, row for row, so the order of its
/// rows is part of it, and the keys that decide the order are a
/// catalog's to name: the driver looks them up and appends the
/// clause ([`order_clause`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanOrder<'a> {
    /// The table whose key orders the rows: the FROM table. `None`
    /// for an aggregate, which is one row.
    pub table: Option<&'a str>,
    /// An every-witness join's second table: the rows of one driver
    /// stand in this table's order.
    pub then: Option<&'a str>,
    /// The name the plan's statement gives that second table, where
    /// it is not the table's own: a table joined to itself stands
    /// there under an alias, and its key is written under it.
    pub then_as: Option<&'a str>,
    /// The plan's own sort, in SQL, before the keys: `(n IS NULL),
    /// n` for `sort_by(::n)`. The keys after it keep the ties in the
    /// tables' order, as the engine's stable sort does.
    pub first: Option<&'a str>,
    /// The keys descending: the context reversed.
    pub desc: bool,
    /// A fold: one row a group, in the order each group first
    /// appears, which is the least key among its rows.
    pub groups: bool,
    /// The first rows alone.
    pub limit: Option<u64>,
}

impl PlanOrder<'_> {
    /// Whether the plan needs more than the FROM table's key after
    /// its statement: a driver that appends that one key and nothing
    /// else cannot run it.
    pub fn is_plain(&self) -> bool {
        self.then.is_none()
            && self.first.is_none()
            && !self.desc
            && !self.groups
            && self.limit.is_none()
    }
}

/// The ORDER BY, and the LIMIT, a driver appends to a plan's
/// statement. `key_of` names the key a table's whole read is ordered
/// by (its primary key; SQLite's rowid where it has none), and
/// `column` writes a table's column in the driver's dialect
/// (`"t"."k"`). A plan whose order needs a key the table lacks is
/// declined: the reason comes back, and the caller scans. A plan
/// with nothing beyond the FROM table's key takes that key where
/// there is one and no clause where there is none, as before.
pub fn order_clause(
    order: &PlanOrder<'_>,
    key_of: &dyn Fn(&str) -> Option<String>,
    column: &dyn Fn(&str, &str) -> String,
) -> Result<String, String> {
    order_clause_by(order, &|t| key_of(t).map(|k| vec![k]), column)
}

/// [`order_clause`] for a driver whose whole read of a table may be
/// ordered by several columns: `keys_of` names them in their order
/// (SQLite reads a table that has no rowid and no key of one column
/// by every column). The groups of a plan come by their first row,
/// `MIN` of the key, which several columns have none of: such a plan
/// is declined, and the caller scans.
pub fn order_clause_by(
    order: &PlanOrder<'_>,
    keys_of: &dyn Fn(&str) -> Option<Vec<String>>,
    column: &dyn Fn(&str, &str) -> String,
) -> Result<String, String> {
    let Some(table) = order.table else {
        return Ok(String::new());
    };
    let dir = if order.desc { " DESC" } else { "" };
    let no_key = |t: &str| {
        format!("the plan keeps the scan's order by the primary key of {t}, and {t} has none")
    };
    let mut terms: Vec<String> = Vec::new();
    if let Some(first) = order.first {
        terms.push(first.to_string());
    }
    match keys_of(table) {
        Some(keys) if order.groups && keys.len() != 1 => {
            return Err(format!(
                "the plan keeps the scan's order of {table}, by {} columns, and its groups \
                 come by the first row of each, which one column alone names",
                keys.len()
            ));
        }
        Some(keys) => {
            for k in keys {
                let k = column(table, &k);
                terms.push(if order.groups {
                    format!("MIN({k}){dir}")
                } else {
                    format!("{k}{dir}")
                });
            }
        }
        None if order.is_plain() => {}
        None => return Err(no_key(table)),
    }
    if let Some(then) = order.then {
        match keys_of(then) {
            Some(keys) => {
                for k in keys {
                    terms.push(format!(
                        "{}{dir}",
                        column(order.then_as.unwrap_or(then), &k)
                    ));
                }
            }
            None => return Err(no_key(then)),
        }
    }
    let mut clause = String::new();
    if !terms.is_empty() {
        clause.push_str(" ORDER BY ");
        clause.push_str(&terms.join(", "));
    }
    if let Some(n) = order.limit {
        clause.push_str(&format!(" LIMIT {n}"));
    }
    Ok(clause)
}

impl RelationalModel {
    /// The fully-eager form: every table's rows supplied up front.
    pub fn build(input: Vec<(TableSpec, Vec<RowSpec>)>) -> Self {
        let model = RelationalModel {
            tables: input
                .iter()
                .map(|(spec, _)| LazyTable {
                    spec: TableSpec {
                        name: spec.name.clone(),
                        columns: spec.columns.clone(),
                        pk: spec.pk,
                        key: spec.key.clone(),
                        fks: spec.fks.clone(),
                        // the columns the schema types json keep
                        // their declaration: an eager load (a
                        // database from its bytes, the browser's
                        // only door) dropped it, and no cell of one
                        // grafted
                        json_columns: spec.json_columns.clone(),
                        column_types: spec.column_types.clone(),
                        stored: spec.stored.clone(),
                    },
                    data: Default::default(),
                })
                .collect(),
            fetcher: Box::new(|_, spec| {
                unreachable!("eager model refetched table '{}'", spec.name)
            }),
            row_stream: None,
            key_fetcher: None,
            index_probe: None,
            held: std::collections::HashSet::new(),
            prefix_fetcher: None,
            counter: None,
            listing: std::cell::RefCell::new(None),
            listing_source: None,
            stands: std::cell::Cell::new(false),
            refused: Default::default(),
            read: Default::default(),
            listing_off: std::cell::Cell::new(false),
            estimator: None,
            estimates: Default::default(),
        };
        for (t, (_, rows)) in input.into_iter().enumerate() {
            model.absorb_whole(t, rows);
        }
        model
    }

    /// The lazy form: the catalog now, each table's rows on first
    /// touch via `fetcher`.
    pub fn lazy(specs: Vec<TableSpec>, fetcher: Fetcher) -> Self {
        RelationalModel {
            tables: specs
                .into_iter()
                .map(|spec| LazyTable {
                    spec,
                    data: Default::default(),
                })
                .collect(),
            fetcher,
            row_stream: None,
            key_fetcher: None,
            index_probe: None,
            held: std::collections::HashSet::new(),
            prefix_fetcher: None,
            counter: None,
            listing: std::cell::RefCell::new(None),
            listing_source: None,
            stands: std::cell::Cell::new(false),
            refused: Default::default(),
            read: Default::default(),
            listing_off: std::cell::Cell::new(false),
            estimator: None,
            estimates: Default::default(),
        }
    }

    /// The lazy form for a driver whose one row source takes an
    /// optional WHERE (`fetch`): the whole read, the listing under
    /// a pushed-down filter (`filter`: table and WHERE text, see
    /// [`with_filtered_listing`](Self::with_filtered_listing)), and
    /// the keyed read — `WHERE <quoted column> IN (<literals>)` —
    /// all derive from it. `quote` renders an identifier in the
    /// driver's dialect.
    ///
    /// The keyed read is declined for a table without a
    /// single-column primary key (its rows are named by ordinal,
    /// which a keyed read cannot know) and for a value with no
    /// portable literal; a statement the server rejects (a text
    /// literal against a strictly typed number column) declines it
    /// too. Declined means: that table is read whole, as before.
    /// Keyed rows carry no row id ("position unknown");
    /// `:::rowid` then reads the table to find it.
    pub fn lazy_where(
        specs: Vec<TableSpec>,
        fetch: WhereFetcher,
        filter: Option<(String, String)>,
        quote: fn(&str) -> String,
    ) -> Self {
        let (whole, keyed, prefix) = (fetch.clone(), fetch.clone(), fetch.clone());
        let mut model =
            RelationalModel::lazy(specs, Box::new(move |t, spec| whole(t, spec, None, None)))
                .with_listing_source(fetch.clone())
                .with_prefix_fetcher(Box::new(move |t, spec, k| {
                    // the whole read orders by the primary key alone: without
                    // one the server orders nothing, and a cut of an unordered
                    // scan is no prefix of the whole read
                    if spec.pk.is_none() {
                        return Err("rows have no order to back a prefix".to_string());
                    }
                    let mut rows = prefix(t, spec, None, Some(k))?;
                    for r in &mut rows {
                        r.rowid = None;
                    }
                    Ok(rows)
                }))
                .with_key_fetcher(Box::new(move |t, spec, col, values| {
                    let Some(pk) = spec.pk else {
                        return Err("rows are named by ordinal".to_string());
                    };
                    let column = quote(
                        spec.sql_column(col.unwrap_or(pk))
                            .ok_or("the key's column is not among the table's")?,
                    );
                    let literals: Option<Vec<String>> = values.iter().map(sql_literal).collect();
                    let literals = literals.ok_or("a value with no portable SQL literal")?;
                    if literals.is_empty() {
                        return Ok(Vec::new());
                    }
                    let where_sql = format!("{column} IN ({})", literals.join(", "));
                    let mut rows = keyed(t, spec, Some(&where_sql), None)?;
                    for r in &mut rows {
                        r.rowid = None;
                    }
                    Ok(rows)
                }));
        if let Some((table, where_sql)) = filter {
            model = model.with_filtered_listing(
                &table,
                Box::new(move |t, spec| fetch(t, spec, Some(&where_sql), None)),
            );
        }
        model
    }

    /// Give the lazy model its whole read a row at a time
    /// ([`RowStream`]): a table read whole is taken into the arena
    /// as the driver hands its rows over.
    pub fn with_row_stream(mut self, row_stream: RowStream) -> Self {
        self.row_stream = Some(row_stream);
        self
    }

    /// Give the lazy model a keyed row source: steps, key lookups
    /// and backlinks then read the rows they need, and a table is
    /// read whole only when a query asks for all of it.
    pub fn with_key_fetcher(mut self, key_fetcher: KeyFetcher) -> Self {
        self.key_fetcher = Some(key_fetcher);
        self
    }

    /// Hold the crosslinks of these labels in memory: the mount's
    /// `?crosslinks=order,customer` (the user's ruling of
    /// 2026-11-17; a name is the link's label, as in `<-order`).
    /// Every table that carries a reference so labelled is read
    /// whole at the first step along it, and its index of the
    /// referring column answers the steps after: what the keyed
    /// read falls back to when its statements are spent, chosen
    /// from the start. It costs the table's memory, and a standing
    /// session serves the table as read. `Err` names a label no
    /// reference of the database carries.
    pub fn hold_crosslinks(&mut self, labels: &[String]) -> Result<(), String> {
        for label in labels {
            let mut found = false;
            for (t, table) in self.tables.iter().enumerate() {
                for (i, l) in table.spec.fk_labels().iter().enumerate() {
                    if l == label {
                        self.held.insert((t, table.spec.fks[i].0));
                        found = true;
                    }
                }
            }
            if !found {
                let mut known: Vec<String> = self
                    .tables
                    .iter()
                    .flat_map(|t| t.spec.fk_labels())
                    .collect();
                known.sort();
                known.dedup();
                let known = if known.is_empty() {
                    "it declares no reference".to_string()
                } else {
                    format!("its labels: {}", known.join(", "))
                };
                return Err(format!(
                    "crosslinks={label:?}: no reference of this database is labelled \
                     {label:?} ({known})"
                ));
            }
        }
        Ok(())
    }

    /// Give the model the store's word on its indexes: a step that
    /// reads a table by a column no index leads then says so
    /// ([`UNINDEXED`]).
    pub fn with_index_probe(mut self, index_probe: IndexProbe) -> Self {
        self.index_probe = Some(index_probe);
        self
    }

    pub fn with_prefix_fetcher(mut self, prefix_fetcher: PrefixFetcher) -> Self {
        self.prefix_fetcher = Some(prefix_fetcher);
        self
    }

    pub fn with_counter(mut self, counter: Counter) -> Self {
        self.counter = Some(counter);
        self
    }

    /// Give the model the driver's estimator: the static plan then
    /// carries what a table read would cost before it runs.
    pub fn with_estimator(mut self, estimator: Estimator) -> Self {
        self.estimator = Some(estimator);
        self
    }

    /// Let `table`'s listing — its rows as children, `/table/*` —
    /// come from `reader`, which fetches them under a WHERE the
    /// planner pushed down (the engine re-applies the predicates,
    /// so the listing may be any superset of the rows the query
    /// keeps). Only the listing is filtered: a step into the table
    /// still reads its row by key, and anything that needs the
    /// whole table reads it whole, so crosslinks and resolutions
    /// stay exact beside the prefilter. Requires a keyed source
    /// for that guarantee to be cheap; without one the first step
    /// into the table reads it whole.
    pub fn with_filtered_listing(self, table: &str, reader: Fetcher) -> Self {
        if let Some(t) = self.table_index(table) {
            *self.listing.borrow_mut() = Some((t, reader));
        }
        self
    }

    /// Give the model the driver's row source under a WHERE, for a
    /// filter set on the model while it stands
    /// ([`filter_listing`](Self::filter_listing)).
    /// [`lazy_where`](Self::lazy_where) keeps its own.
    pub fn with_listing_source(mut self, source: WhereFetcher) -> Self {
        self.listing_source = Some(source);
        self
    }

    /// The model stands for a session, which asks it line after line
    /// (`SQL-OPTIMIZATION.md`, section 7, item 6; the user's ruling
    /// of 2026-12-21 on IM104: "(a), and I would add that if an
    /// inconsistency is detected, a warning should be issued
    /// suggesting to remount the db as the catalog might be stale").
    /// From here on a row a statement hands over under a name the
    /// model holds is held against the row it holds, and a whole read
    /// the database refuses is kept count of: what a run met of
    /// either is the session's to take ([`take_met`](Self::take_met)).
    /// A model made for one run is asked none of this, and pays
    /// nothing for it.
    pub fn stand(&self) {
        self.stands.set(true);
        for table in &self.tables {
            table.data.borrow_mut().watched = true;
        }
    }

    /// For the run that follows, let `table`'s listing come under
    /// `where_sql`: [`with_filtered_listing`](Self::with_filtered_listing)
    /// on a model that stands, which a session sets for one line. The
    /// rows the listing reads are taken as rows read by key are: one
    /// that is held already stays as it was read. `false`, and nothing
    /// set, where the model has no source under a WHERE, lists no
    /// such table, holds the table whole (its listing is then what is
    /// held, and no statement is sent for it), or was asked for whole
    /// listings. [`unfilter_listing`](Self::unfilter_listing) lifts
    /// it when the run is done.
    pub fn filter_listing(&self, table: &str, where_sql: &str) -> bool {
        let (Some(t), Some(source)) = (self.table_index(table), self.listing_source.clone()) else {
            return false;
        };
        if self.listing_off.get() || self.is_whole(t) {
            return false;
        }
        let where_sql = where_sql.to_string();
        *self.listing.borrow_mut() = Some((
            t,
            Box::new(move |t, spec| source(t, spec, Some(&where_sql), None)),
        ));
        true
    }

    /// Lift the filter [`filter_listing`](Self::filter_listing) set.
    /// The listing read under it is no listing of the table and is
    /// dropped; the rows it took stay, found by their keys, so the
    /// table's next listing reads the table.
    pub fn unfilter_listing(&self) {
        if let Some((t, _)) = self.listing.borrow_mut().take() {
            let mut d = self.tables[t].data.borrow_mut();
            if d.filtered {
                d.order = None;
                d.filtered = false;
            }
        }
    }

    /// Whether `table` has been read whole: its rows are held, and a
    /// listing of it sends no statement.
    pub fn holds_whole(&self, table: &str) -> bool {
        self.table_index(table).is_some_and(|t| self.is_whole(t))
    }

    /// The columns of `table` as the model's catalog lists them, read
    /// when the model was made; `None` where it lists no such table.
    pub fn columns_of(&self, table: &str) -> Option<&[String]> {
        self.table_index(table)
            .map(|t| self.tables[t].spec.columns.as_slice())
    }

    /// What the model met since it was last asked, where it stands
    /// for a session ([`stand`](Self::stand)): the rows that a
    /// statement read with other cells than the ones held under the
    /// same name, by table, and the tables a whole read of which the
    /// database refused. Asked once a run; nothing is kept after.
    pub fn take_met(&self) -> Met {
        let mut met = Met::default();
        for table in &self.tables {
            let mut d = table.data.borrow_mut();
            let rows = std::mem::take(&mut d.differing);
            let Some((at, c)) = d.differed.take() else {
                continue;
            };
            met.rows.push(RowsMet {
                table: table.spec.name.clone(),
                key: d.key(&table.spec, at).unwrap_or_default(),
                column: table.spec.columns.get(c).cloned().unwrap_or_default(),
                rows,
            });
        }
        let names = |mut tables: Vec<usize>| -> Vec<String> {
            tables.sort_unstable();
            tables.dedup();
            tables
                .into_iter()
                .map(|t| self.tables[t].spec.name.clone())
                .collect()
        };
        met.refused = names(std::mem::take(&mut *self.refused.borrow_mut()));
        met.read = names(std::mem::take(&mut *self.read.borrow_mut()));
        met
    }

    /// The table's rows as its children: under the pushed-down
    /// filter where one is set for it, else the whole table.
    fn listed(&self, t: usize) -> std::rc::Rc<Vec<usize>> {
        // The engine asked for whole listings: a filtered read, made
        // or pending, gives way to the whole table.
        if self.listing_off.get() {
            return self.whole(t);
        }
        {
            let d = self.tables[t].data.borrow();
            if let (Some(order), false) = (&d.order, d.prefix) {
                return order.clone();
            }
        }
        // A table without a single-column primary key names its
        // rows by ordinal, and a filtered listing's ordinals are
        // not the table's: a later whole read would meet the wrong
        // rows under the same keys. Such a table is read whole (the
        // engine re-applies the pushed predicates anyway), as the
        // keyed read declines it.
        if let Some((lt, reader)) = &*self.listing.borrow()
            && *lt == t
            && self.tables[t].spec.pk.is_some()
        {
            match reader(t, &self.tables[t].spec) {
                Ok(rows) => {
                    self.absorb(t, rows, true);
                    return self.tables[t]
                        .data
                        .borrow()
                        .order
                        .clone()
                        .expect("just absorbed");
                }
                Err(e) => eprintln!(
                    "quarb-relational: filtered read of '{}': {e}; reading it whole",
                    self.tables[t].spec.name
                ),
            }
        }
        self.whole(t)
    }

    /// Take a whole table's rows, in the table's order. Rows read
    /// earlier by key keep their arena places.
    fn absorb_whole(&self, t: usize, rows: Vec<RowSpec>) {
        self.absorb(t, rows, false)
    }

    /// Take the first k rows of the table, in the table's order: no
    /// listing, the rows kept by key for the whole read to find.
    fn absorb_prefix(&self, t: usize, rows: Vec<RowSpec>) {
        self.absorb(t, rows, false);
        self.tables[t].data.borrow_mut().prefix = true;
    }

    /// Take a listing of the table — whole, or under a filter — in
    /// the table's order.
    fn absorb(&self, t: usize, rows: Vec<RowSpec>, filtered: bool) {
        self.note_read(t);
        let spec = &self.tables[t].spec;
        let mut d = self.tables[t].data.borrow_mut();
        let fresh = d.len() == 0;
        if fresh {
            // a listing of a table not read: its cells in one place,
            // asked for once
            d.cells.reserve_exact(rows.len() * spec.columns.len());
            d.rowids.reserve_exact(rows.len());
        }
        let mut order = Vec::with_capacity(rows.len());
        for r in rows {
            // Rows read by key are found again by their key (keyed
            // tables have unique keys).
            order.push(d.take(spec, r, !fresh));
        }
        d.listed(order, filtered);
    }

    /// Read a whole table from a driver that hands its rows over one
    /// at a time: each is taken into the arena as it comes. `false`
    /// where the read failed, which is refused and is no table to
    /// keep; the rows taken before it failed are rows of the table
    /// all the same, found by their keys as rows read by key are.
    fn absorb_stream(&self, t: usize, stream: &RowStream) -> bool {
        self.note_read(t);
        let table = &self.tables[t];
        let spec = &table.spec;
        let fresh = table.data.borrow().len() == 0;
        let mut order: Vec<usize> = Vec::new();
        let read = quarb::fetched_opt(
            || {
                stream(t, spec, &mut |r| {
                    order.push(table.data.borrow_mut().take(spec, r, !fresh));
                })
                .inspect_err(|_| self.note_refused(t))
            },
            || format!("loading table '{}'", spec.name),
        );
        if read.is_none() {
            return false;
        }
        table.data.borrow_mut().listed(order, false);
        true
    }

    /// A whole read of `t` that the database refused, kept for the
    /// session the model stands for ([`take_met`](Self::take_met)).
    fn note_refused(&self, t: usize) {
        if self.stands.get() {
            self.refused.borrow_mut().push(t);
        }
    }

    /// Rows of `t` handed over by a statement, kept for the session
    /// the model stands for ([`take_met`](Self::take_met)).
    fn note_read(&self, t: usize) {
        if self.stands.get() {
            self.read.borrow_mut().push(t);
        }
    }

    /// Whether `t` has been read whole.
    fn is_whole(&self, t: usize) -> bool {
        let d = self.tables[t].data.borrow();
        d.order.is_some() && !d.filtered && !d.prefix
    }

    /// Whether `t` may still be read by key.
    fn keyed(&self, t: usize) -> bool {
        self.key_fetcher.is_some() && !self.tables[t].data.borrow().keyed_off && !self.is_whole(t)
    }

    /// Force `table`'s rows now, surfacing the fetch error the
    /// lazy path swallows into an empty table — the door for
    /// callers that must fall back rather than answer empty (a
    /// partial-pushdown prefilter the server rejects must send
    /// the caller to the scan). A no-op once materialized.
    pub fn prefetch(&self, table: &str) -> Result<(), String> {
        let t = self
            .tables
            .iter()
            .position(|tb| tb.spec.name == table)
            .ok_or_else(|| format!("no table named {table}"))?;
        // (a prefix the table holds is no listing of it: on a model
        // that stands, a filter set after one is read here)
        {
            let d = self.tables[t].data.borrow();
            if d.order.is_some() && !d.prefix {
                return Ok(());
            }
        }
        // A table without a single-column primary key names its
        // rows by ordinal, and a filtered listing's ordinals are
        // not the table's: a later whole read would meet the wrong
        // rows under the same keys. Such a table is read whole (the
        // engine re-applies the pushed predicates anyway), as the
        // keyed read declines it.
        if let Some((lt, reader)) = &*self.listing.borrow()
            && *lt == t
            && self.tables[t].spec.pk.is_some()
        {
            let rows = reader(t, &self.tables[t].spec)?;
            self.absorb(t, rows, true);
            return Ok(());
        }
        let rows = (self.fetcher)(t, &self.tables[t].spec)?;
        self.absorb_whole(t, rows);
        Ok(())
    }

    /// Whether the filter set for `table`'s listing is declined, and
    /// where it is, the number of columns of the key the table
    /// declares (none, or several). Such a table's rows are named by
    /// their place in the whole table, which a filtered listing does
    /// not give, so the table is read whole ([`Self::prefetch`], the
    /// listing itself). The tool asks before its account says a
    /// filter was sent ahead: until 0.78 it said "partial pushdown:
    /// WHERE …; the rest scans the filtered set" of a table that was
    /// read whole.
    pub fn declines_filter(&self, table: &str) -> Option<usize> {
        let t = self.table_index(table)?;
        let set = self
            .listing
            .borrow()
            .as_ref()
            .is_some_and(|(lt, _)| *lt == t);
        (set && self.tables[t].spec.pk.is_none()).then(|| self.tables[t].spec.key.len())
    }

    /// The table's rows in its own order, reading it whole on first
    /// need.
    fn whole(&self, t: usize) -> std::rc::Rc<Vec<usize>> {
        {
            let d = self.tables[t].data.borrow();
            if let (Some(order), false, false) = (&d.order, d.filtered, d.prefix) {
                return order.clone();
            }
        }
        let table = &self.tables[t];
        if let Some(stream) = &self.row_stream {
            if !self.absorb_stream(t, stream) {
                return std::rc::Rc::new(Vec::new());
            }
            return table.data.borrow().order.clone().expect("just absorbed");
        }
        // A failed whole read is refused (the query errors) and is
        // no table to keep. (Its empty answer was absorbed as the
        // table: the next run of the session read a table with no
        // row, with no word said.)
        let Some(rows) = quarb::fetched_opt(
            || (self.fetcher)(t, &table.spec).inspect_err(|_| self.note_refused(t)),
            || format!("loading table '{}'", table.spec.name),
        ) else {
            return std::rc::Rc::new(Vec::new());
        };
        self.absorb_whole(t, rows);
        self.tables[t]
            .data
            .borrow()
            .order
            .clone()
            .expect("just absorbed")
    }

    /// The first `k` rows of `t` for a child step that keeps a prefix
    /// (`/t/* @| [..k]`, `@| first(k)`): from the rows already here
    /// when the table is read whole or a prefix at least as long is
    /// cached, else through the driver's prefix read; `None` where
    /// the walk must do it (a filtered listing in force for the
    /// table, a driver without the read, a driver declining it).
    fn prefix(&self, t: usize, k: usize) -> Option<Vec<usize>> {
        {
            let d = self.tables[t].data.borrow();
            if let Some(order) = &d.order
                && !d.filtered
                && (!d.prefix || order.len() >= k)
            {
                return Some(order.iter().copied().take(k).collect());
            }
        }
        if !self.listing_off.get()
            && let Some((lt, _)) = &*self.listing.borrow()
            && *lt == t
        {
            return None;
        }
        let fetcher = self.prefix_fetcher.as_ref()?;
        let rows = fetcher(t, &self.tables[t].spec, k).ok()?;
        self.absorb_prefix(t, rows);
        let d = self.tables[t].data.borrow();
        Some(
            d.order
                .as_ref()
                .expect("just absorbed")
                .iter()
                .copied()
                .collect(),
        )
    }

    /// Whether the arena of `t` holds a row at `r`.
    fn has_row(&self, t: usize, r: usize) -> bool {
        r < self.tables[t].data.borrow().len()
    }

    /// One cell of a row of the arena, as a value.
    fn cell_value(&self, t: usize, r: usize, c: usize) -> Option<Value> {
        self.tables[t].data.borrow().cell(r, c).map(Cell::value)
    }

    /// The name of a row of the arena.
    fn row_key(&self, t: usize, r: usize) -> Option<String> {
        self.tables[t].data.borrow().key(&self.tables[t].spec, r)
    }

    /// Read by key the rows of `t` whose column `col` ([`KEY`] for
    /// the row key) holds one of `values`, unless they are known
    /// already. Returns false when the table had to be (or already
    /// was) read whole instead.
    fn fetch_keyed(&self, t: usize, col: usize, values: &[Value]) -> bool {
        if !self.keyed(t) {
            self.whole(t);
            return false;
        }
        // A held crosslink (`?crosslinks=LABEL`): the table whole,
        // now, and its index of the column from here on.
        if col != KEY && self.held.contains(&(t, col)) {
            self.tables[t].data.borrow_mut().keyed_off = true;
            self.whole(t);
            return false;
        }
        let mut wanted: Vec<(String, Value)> = Vec::new();
        {
            let d = self.tables[t].data.borrow();
            // The values met so far, as a set. A sweep hands over
            // one value a thread, the same keys again and again (a
            // million items over 50,000 orders), and a scan of
            // `wanted` for each made the read quadratic: 146 s where
            // a thread at a time took 6.
            let mut met: HashSet<String> = HashSet::new();
            for v in values {
                if matches!(v, Value::Null) {
                    continue;
                }
                let text = v.to_string();
                if met.contains(&text) {
                    continue;
                }
                met.insert(text.clone());
                if d.fetched.contains(&(col, text.clone()))
                    // a row already here by its key is the row
                    || (col == KEY && d.at_name(&text).is_some())
                {
                    continue;
                }
                wanted.push((text, v.clone()));
            }
        }
        if wanted.is_empty() {
            return true;
        }
        if col != KEY {
            self.note_scan(t, col);
        }
        let spec = &self.tables[t].spec;
        let fetcher = self.key_fetcher.as_ref().expect("keyed() checked");
        self.note_read(t);
        for chunk in wanted.chunks(KEYED_CHUNK) {
            let over = {
                let mut d = self.tables[t].data.borrow_mut();
                d.statements += 1;
                d.statements > KEYED_BUDGET
            };
            let vals: Vec<Value> = chunk.iter().map(|(_, v)| v.clone()).collect();
            let fetched = if over {
                Err("keyed budget spent".to_string())
            } else {
                fetcher(t, spec, (col != KEY).then_some(col), &vals)
            };
            let rows = match fetched {
                Ok(rows) => rows,
                Err(_) => {
                    self.tables[t].data.borrow_mut().keyed_off = true;
                    self.whole(t);
                    return false;
                }
            };
            let mut d = self.tables[t].data.borrow_mut();
            let mut at_of: Vec<usize> = Vec::with_capacity(rows.len());
            for r in rows {
                at_of.push(d.take(spec, r, true));
            }
            if col != KEY {
                // Each value's rows, in the order the statement
                // returned them — the table's own.
                let mut lists: HashMap<String, Vec<usize>> = HashMap::new();
                for &at in &at_of {
                    let text = d.cell(at, col).map(Cell::text).unwrap_or_default();
                    lists.entry(text).or_default().push(at);
                }
                let index = d.by_col.entry(col).or_default();
                for (text, _) in chunk {
                    match lists.remove(text) {
                        Some(list) => {
                            index.insert(text.clone(), list);
                        }
                        None => {
                            index.remove(text);
                        }
                    }
                }
            }
            for (text, _) in chunk {
                d.fetched.insert((col, text.clone()));
            }
        }
        true
    }

    /// The arena index of the row of `t` named `key`, read by key
    /// when the table is not whole.
    fn key_lookup(&self, t: usize, key: &str, value: &Value) -> Option<usize> {
        if let Some(at) = self.tables[t].data.borrow().at_name(key) {
            return Some(at);
        }
        if self.is_whole(t) {
            return None;
        }
        self.fetch_keyed(t, KEY, std::slice::from_ref(value));
        self.tables[t].data.borrow().at_name(key)
    }

    /// The arena indices of the rows of `t` whose column `col`
    /// holds `value` (by its text), in the table's order — read by
    /// key when the table is not whole.
    fn col_lookup(&self, t: usize, col: usize, value: &Value) -> Vec<usize> {
        let text = value.to_string();
        if !self.is_whole(t) && self.fetch_keyed(t, col, std::slice::from_ref(value)) {
            let d = self.tables[t].data.borrow();
            return d
                .by_col
                .get(&col)
                .and_then(|ix| ix.get(&text))
                .cloned()
                .unwrap_or_default();
        }
        // Whole: the column's complete index, built on first use.
        let order = self.whole(t);
        let mut d = self.tables[t].data.borrow_mut();
        if !d.by_col.contains_key(&col) {
            let mut map: HashMap<String, Vec<usize>> = HashMap::new();
            for &at in order.iter() {
                let Some(cell) = d.cell(at, col) else {
                    continue;
                };
                if cell.is_null() {
                    continue;
                }
                map.entry(cell.text()).or_default().push(at);
            }
            d.by_col.insert(col, map);
        }
        d.by_col[&col].get(&text).cloned().unwrap_or_default()
    }

    fn table_node(t: usize) -> NodeId {
        NodeId((t as u64 + 1) << TABLE_SHIFT)
    }

    fn row_node(t: usize, r: usize) -> NodeId {
        NodeId((t as u64 + 1) << TABLE_SHIFT | (r as u64 + 1) << COL_BITS)
    }

    fn cell_node(t: usize, r: usize, c: usize) -> NodeId {
        NodeId((t as u64 + 1) << TABLE_SHIFT | (r as u64 + 1) << COL_BITS | (c as u64 + 1))
    }

    /// Decode a table or row node: `(table, Some(row))` for a row,
    /// `(table, None)` for a table node. A cell node (column field
    /// set) is *not* one of these, so this returns `None` for it —
    /// the reference/link machinery that keys on `entry` then
    /// naturally no-ops on cells.
    fn entry(&self, node: NodeId) -> Option<(usize, Option<usize>)> {
        if node.0 & COL_MASK != 0 {
            return None;
        }
        let t = (node.0 >> TABLE_SHIFT).checked_sub(1)? as usize;
        if t >= self.tables.len() {
            return None;
        }
        let r = (node.0 >> COL_BITS) & ROW_MASK;
        Some((t, r.checked_sub(1).map(|r| r as usize)))
    }

    /// Decode a cell node into `(table, row, column)`; `None` for a
    /// table or row node (no column field).
    fn cell(&self, node: NodeId) -> Option<(usize, usize, usize)> {
        let c = (node.0 & COL_MASK).checked_sub(1)? as usize;
        let t = (node.0 >> TABLE_SHIFT).checked_sub(1)? as usize;
        if t >= self.tables.len() {
            return None;
        }
        let r = ((node.0 >> COL_BITS) & ROW_MASK).checked_sub(1)? as usize;
        Some((t, r, c))
    }

    fn table_index(&self, table: &str) -> Option<usize> {
        self.tables.iter().position(|t| t.spec.name == table)
    }

    /// A read of table `t` by its column `col` where no index of the
    /// store leads the column: each statement behind the step scans
    /// the table. Said once a run, as an info; the answer is the one
    /// asked for. Silent where the driver gives no word on indexes.
    fn note_scan(&self, t: usize, col: usize) {
        let Some(probe) = self.index_probe.as_ref() else {
            return;
        };
        let spec = &self.tables[t].spec;
        let known = self.tables[t].data.borrow().scans.get(&col).copied();
        let scans = match known {
            Some(scans) => scans,
            None => {
                let scans = probe(spec, col) == Some(false);
                self.tables[t].data.borrow_mut().scans.insert(col, scans);
                scans
            }
        };
        if scans {
            let (table, column) = (&spec.name, &spec.columns[col]);
            // the second remedy, for a database nobody may alter:
            // the reference's label, where the column is one
            let held = spec
                .fks
                .iter()
                .position(|(c, _, _)| *c == col)
                .map(|i| {
                    format!(
                        ", or mount with ?crosslinks={} to hold the reference in memory",
                        spec.fk_labels()[i]
                    )
                })
                .unwrap_or_default();
            quarb::record_info(
                UNINDEXED,
                &format!("{table}.{column}"),
                format!(
                    "{table} is read by {column}, which has no index, so each statement of \
                     the step scans the table; CREATE INDEX {table}_{column} ON \
                     {table}({column}) lets the database answer by key{held}"
                ),
            );
        }
    }

    /// The row node of `table` whose key column equals `value`.
    /// An empty target column means the table's key.
    fn find_target(&self, table: &str, column: &str, value: &Value) -> Option<NodeId> {
        let t = self.table_index(table)?;
        if column.is_empty() {
            let at = self.key_lookup(t, &value.to_string(), value)?;
            return Some(Self::row_node(t, at));
        }
        let col = self.tables[t]
            .spec
            .columns
            .iter()
            .position(|c| c == column)?;
        let at = *self.col_lookup(t, col, value).first()?;
        Some(Self::row_node(t, at))
    }

    /// The value a referring column must hold to point at `row` of
    /// table `tt` through a key whose target column is `to` (empty:
    /// the row key).
    fn referred_value(&self, tt: usize, row: usize, to: &str) -> Option<Value> {
        if to.is_empty() {
            return match self.tables[tt].spec.pk {
                Some(i) => self.cell_value(tt, row, i),
                None => {
                    let rowid = *self.tables[tt].data.borrow().rowids.get(row)?;
                    Some(rowid.map_or(Value::Null, Value::Int))
                }
            };
        }
        let i = self.tables[tt].spec.columns.iter().position(|c| c == to)?;
        self.cell_value(tt, row, i)
    }

    /// A human-readable locator: `/table/key` for rows, each name
    /// as a path step writes it (a key with a space or a slash in
    /// quotes), so the locator reads as a query.
    pub fn locator(&self, node: NodeId) -> String {
        let step = |name: &str| quarb::step_name(name);
        if let Some((t, r, c)) = self.cell(node) {
            let table = &self.tables[t];
            let col = table.spec.columns.get(c).cloned().unwrap_or_default();
            return match self.row_key(t, r) {
                Some(key) => format!("/{}/{}/{}", step(&table.spec.name), step(&key), step(&col)),
                None => format!("/{}/{}", step(&table.spec.name), step(&col)),
            };
        }
        match self.entry(node) {
            None => "/".to_string(),
            Some((t, None)) => format!("/{}", step(&self.tables[t].spec.name)),
            Some((t, Some(r))) => {
                let table = &self.tables[t];
                match self.row_key(t, r) {
                    Some(key) => format!("/{}/{}", step(&table.spec.name), step(&key)),
                    None => format!("/{}", step(&table.spec.name)),
                }
            }
        }
    }
}

impl ArborAdapter for RelationalModel {
    fn whole_listings(&self) {
        self.listing_off.set(true);
    }
    /// A row's data-point identifier, and its cells': the identifier
    /// the source itself gives the datum, which for a row of a table
    /// that declares a primary key is the key with the table's name,
    /// written as steps: `books/2`, and `seats/A/2` for a key of two
    /// columns, in the key's order (spec: Data Provenance; the
    /// user's rulings of 2026-12-05, D22 and AS109). A row of a
    /// table that declares no key has none: its place in the path is
    /// an ordinal, which another reading may give to another row.
    /// The source and the path are the mount's to answer.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let at = match (self.cell(node), self.entry(node)) {
            (Some((t, r, _)), _) => Some((t, r)),
            (None, Some((t, Some(r)))) => Some((t, r)),
            _ => None,
        };
        let dpid = at.and_then(|(t, r)| {
            let spec = &self.tables[t].spec;
            if spec.key.is_empty() {
                return None;
            }
            if !self.has_row(t, r) {
                return None;
            }
            let mut steps = vec![quarb::step_name(&spec.name)];
            for &column in &spec.key {
                // (a key that holds a NULL identifies no row: SQLite
                // lets a declared key that is no row id hold one, in
                // any number of rows, and each answered `nk/""`)
                let part = self.cell_value(t, r, column)?;
                if matches!(part, Value::Null) {
                    return None;
                }
                steps.push(quarb::step_name(&part.to_string()));
            }
            Some(steps.join("/"))
        });
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }
    /// The kind first (spec: Traits): `database`, `table`, `row`,
    /// `cell`; a cell then carries its column's declared type and
    /// the derived kind (spec: adapter traits).
    fn traits(&self, node: NodeId) -> Vec<String> {
        if let Some((t, _, c)) = self.cell(node) {
            let mut out = vec!["cell".to_string()];
            if let Some(d) = self.tables[t].spec.column_types.get(c) {
                out.extend(type_traits(d));
            }
            return out;
        }
        match self.entry(node) {
            Some((_, Some(_))) => vec!["row".to_string()],
            Some((_, None)) => vec!["table".to_string()],
            None => vec!["database".to_string()],
        }
    }

    /// How a database's nodes hold their children (spec: Digests,
    /// "The chain and the nesting"): none of them in an order of the
    /// source's own. The tables are a set under their names, and a
    /// row's cells a set under their columns' names. A table's rows
    /// are a set under their keys where the table declares a key and
    /// the key names the rows, a key of one column: a row's name is
    /// then its key, as a step writes it. Where the table declares no
    /// key, or one of several columns, a row is named by its row id
    /// or its place, which is this reader's name for it and no data:
    /// the rows stand by their digests, and the key's columns are in
    /// each row's record all the same.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        if self.cell(node).is_some() {
            return None;
        }
        Some(match self.entry(node) {
            Some((_, Some(_))) => ChildrenStand::Members,
            Some((t, None)) => {
                let spec = &self.tables[t].spec;
                if spec.pk.is_some() && !spec.key.is_empty() {
                    ChildrenStand::Members
                } else {
                    ChildrenStand::Unordered
                }
            }
            None => ChildrenStand::Members,
        })
    }

    fn declared_notation(&self, node: NodeId) -> Option<String> {
        // a cell of a column typed json/jsonb declares JSON
        let (t, _, c) = self.cell(node)?;
        self.tables[t]
            .spec
            .json_columns
            .contains(&c)
            .then(|| "json".to_string())
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            return (0..self.tables.len()).map(Self::table_node).collect();
        }
        match self.entry(node) {
            Some((t, None)) => self
                .listed(t)
                .iter()
                .map(|&r| Self::row_node(t, r))
                .collect(),
            // A row's children are its cells — one leaf per
            // column, mirroring dual exposure: every scalar field
            // answers as a child node and as a property. (String
            // cells additionally let composition graft a JSON
            // document in place.) NULL cells stay properties only,
            // as an absent child is how "no value" navigates.
            Some((t, Some(r))) => {
                let d = self.tables[t].data.borrow();
                (0..d.width)
                    .filter(|&c| d.cell(r, c).is_some_and(|cell| !cell.is_null()))
                    .map(|c| Self::cell_node(t, r, c))
                    .collect()
            }
            None => Vec::new(),
        }
    }

    /// A child step under a table with one leading equality on a
    /// column (`/invoices/*[::customer = "Kitty"]`): the rows holding
    /// the value, read by key when the table is not whole, in the
    /// table's order — the keyed read the model already makes for
    /// a resolution, offered to the plan.
    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        let Some((t, None)) = self.entry(from) else {
            return quarb::adapter::select_by_hooks(self, from, plan);
        };
        if plan.axis != quarb::PlanAxis::Child || plan.name.is_some() {
            return quarb::adapter::select_by_hooks(self, from, plan);
        }
        // A step that keeps a prefix and tests nothing reads k rows
        // (the pushdown scanning round, 2026-11-06).
        if plan.conjuncts.is_empty() {
            let rows = self.prefix(t, plan.limit?)?;
            return Some(quarb::Selection {
                nodes: rows
                    .into_iter()
                    .map(|r| (Self::row_node(t, r), 1))
                    .collect(),
                applied: Vec::new(),
            });
        }
        let [quarb::Conjunct::Equals(prop, value)] = plan.conjuncts.as_slice() else {
            return None;
        };
        // Only a text or integer value compares as the engine does
        // under the keyed read; anything else walks.
        if !matches!(value, Value::Str(_) | Value::Int(_)) {
            return None;
        }
        let col = self.tables[t].spec.columns.iter().position(|c| c == prop)?;
        let rows = self.col_lookup(t, col, value);
        Some(quarb::Selection {
            nodes: rows
                .into_iter()
                .map(|r| (Self::row_node(t, r), 1))
                .collect(),
            applied: vec![true],
        })
    }

    /// From the catalog: under a table, a child step's equality on a
    /// column the table has, with a text or integer value, is the
    /// keyed read's to apply; anything else is the engine's.
    fn select_plan(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<Vec<bool>> {
        let [table] = scope else {
            return None;
        };
        let t = self.table_index(table)?;
        if plan.axis != quarb::PlanAxis::Child || plan.name.is_some() {
            return Some(vec![false; plan.conjuncts.len()]);
        }
        let spec = &self.tables[t].spec;
        Some(
            plan.conjuncts
                .iter()
                .enumerate()
                .map(|(i, c)| match c {
                    quarb::Conjunct::Equals(prop, value) => {
                        i == 0
                            && spec.columns.iter().any(|col| col == prop)
                            && matches!(value, Value::Str(_) | Value::Int(_))
                    }
                    quarb::Conjunct::Compare(..) => false,
                })
                .collect(),
        )
    }

    /// Under a table, a child step's cost: the driver's estimator
    /// when the model has one (a warehouse's dry run, a planner's
    /// `EXPLAIN`), asked once per run for the table and the
    /// equalities the keyed read would apply; else, a table already
    /// read whole knows its rows exactly and pays nothing more; a
    /// table not yet read with no estimator is unknown.
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let [table] = scope else {
            return None;
        };
        let t = self.table_index(table)?;
        if plan.axis != quarb::PlanAxis::Child {
            return None;
        }
        // A step by name under a table is a row by key: at most one,
        // read keyed. The estimator, when there is one, says what
        // that read costs; the rows are clamped to the key's.
        if let Some(name) = plan.name {
            let spec = &self.tables[t].spec;
            let whole = self.is_whole(t);
            let keyed = self.estimator.as_ref().and_then(|est| {
                let pk = spec.pk?;
                est(t, spec, &[(pk, Value::Str(name.to_string()))]).ok()
            });
            return Some(quarb::Estimate {
                nodes: (0, 1),
                bytes: keyed
                    .as_ref()
                    .and_then(|e| e.bytes.map(|b| (0, b.1.min(b.1)))),
                requests: Some(if whole { 0 } else { 1 }),
                latency: keyed.as_ref().map_or(
                    if whole {
                        quarb::Latency::Memory
                    } else {
                        quarb::Latency::Local
                    },
                    |e| e.latency,
                ),
                confidence: quarb::Confidence::Exact,
            });
        }
        if let Some(est) = &self.estimator {
            let spec = &self.tables[t].spec;
            let mut equals: Vec<(usize, Value)> = Vec::new();
            for c in &plan.conjuncts {
                // An equality on a column, text or number, is what a
                // store's statistics price; another comparison
                // leaves the table's count as the bound.
                let (prop, value) = match c {
                    quarb::Conjunct::Equals(p, v) => (p, v),
                    quarb::Conjunct::Compare(p, quarb::Cmp::Eq, v) => (p, v),
                    quarb::Conjunct::Compare(..) => continue,
                };
                let col = spec.columns.iter().position(|c| c == prop)?;
                equals.push((col, (*value).clone()));
            }
            let key = (
                t,
                equals
                    .iter()
                    .map(|(c, v)| format!("{c}={}", v.to_json()))
                    .collect::<Vec<_>>()
                    .join("&"),
            );
            if let Some(e) = self.estimates.borrow().get(&key) {
                return Some(e.clone());
            }
            let e = est(t, spec, &equals).ok()?;
            self.estimates.borrow_mut().insert(key, e.clone());
            return Some(e);
        }
        if !self.is_whole(t) {
            return None;
        }
        let n = self.whole(t).len() as u64;
        let rows = if plan.conjuncts.is_empty() {
            (n, n)
        } else {
            (0, n)
        };
        Some(quarb::Estimate {
            nodes: rows,
            bytes: None,
            requests: Some(0),
            latency: quarb::Latency::Memory,
            confidence: if plan.conjuncts.is_empty() {
                quarb::Confidence::Exact
            } else {
                quarb::Confidence::Bound
            },
        })
    }

    /// `/table/* @| count` on a table already read whole: its
    /// length; on a table not read, the driver's `SELECT count(*)`
    /// (the pushdown scanning round, 2026-11-06), unless a filtered
    /// listing stands for the table.
    fn count(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<usize> {
        let Some((t, None)) = self.entry(from) else {
            return None;
        };
        if plan.axis != quarb::PlanAxis::Child || plan.name.is_some() || !plan.conjuncts.is_empty()
        {
            return None;
        }
        if self.is_whole(t) {
            return Some(self.whole(t).len());
        }
        if !self.listing_off.get()
            && let Some((lt, _)) = &*self.listing.borrow()
            && *lt == t
        {
            return None;
        }
        let counter = self.counter.as_ref()?;
        counter(t, &self.tables[t].spec).ok()
    }

    /// A child by name without the scan: a table by its name, a row
    /// by its key (`/books/7` reads one row, not the table), a cell
    /// by its column.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        if node.0 == 0 {
            return self
                .table_index(name)
                .map(Self::table_node)
                .into_iter()
                .collect();
        }
        match self.entry(node) {
            Some((t, None)) => {
                // (the empty name is a row's whose key is NULL, or
                // the empty text: a keyed read asks `k IN ('')` and
                // finds no NULL, so the listing below answers it,
                // as it answers a count of the same step)
                if (self.keyed(t) && !name.is_empty())
                    || self.tables[t].data.borrow().at_name(name).is_some()
                {
                    // The name as the key value: a number where it
                    // reads as one, so an integer key compares as
                    // such on a typed server.
                    let value = match name.parse::<i64>() {
                        Ok(i) if i.to_string() == name => Value::Int(i),
                        _ => Value::Str(name.to_string()),
                    };
                    if let Some(at) = self.key_lookup(t, name, &value) {
                        // Row names that repeat (a sheet keyed by a
                        // column with duplicates) are all wanted:
                        // the scan below answers.
                        let d = self.tables[t].data.borrow();
                        if d.order.is_none() || d.filtered || d.names() == d.len() {
                            return vec![Self::row_node(t, at)];
                        }
                    } else if !self.is_whole(t) {
                        return Vec::new();
                    }
                }
                let order = self.whole(t);
                let d = self.tables[t].data.borrow();
                if d.names() != d.len() {
                    let spec = &self.tables[t].spec;
                    return order
                        .iter()
                        .filter(|&&r| d.key(spec, r).as_deref() == Some(name))
                        .map(|&r| Self::row_node(t, r))
                        .collect();
                }
                d.at_name(name)
                    .map(|r| Self::row_node(t, r))
                    .into_iter()
                    .collect()
            }
            Some((t, Some(r))) => {
                let Some(c) = self.tables[t].spec.columns.iter().position(|c| c == name) else {
                    return Vec::new();
                };
                match self.tables[t].data.borrow().cell(r, c) {
                    Some(cell) if !cell.is_null() => {
                        vec![Self::cell_node(t, r, c)]
                    }
                    _ => Vec::new(),
                }
            }
            None => Vec::new(),
        }
    }

    /// A table read whole whose rows' names repeat holds them, so a
    /// row's path tells it from the others of its name by its ordinal
    /// (spec: Data Provenance, "with its ordinal among the siblings
    /// of that name wherever the name repeats"; the review of
    /// 2026-12-17, bridges-sql B-R1). Two cases repeat a name: a
    /// view of one column, which names its rows by that column, and
    /// a NULL in a declared key that is no row id, which SQLite
    /// permits. Two rows answered one path there, `/v2/a` twice.
    /// A table whose keys do not repeat, and one not read whole, is
    /// not listed for a row's path.
    fn siblings_held(&self, parent: NodeId) -> bool {
        match self.entry(parent) {
            Some((t, None)) => {
                self.is_whole(t) && {
                    let d = self.tables[t].data.borrow();
                    d.names() != d.len()
                }
            }
            _ => false,
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        if let Some((t, _, c)) = self.cell(node) {
            return self.tables[t].spec.columns.get(c).cloned();
        }
        match self.entry(node) {
            None => None,
            Some((t, None)) => Some(self.tables[t].spec.name.clone()),
            Some((t, Some(r))) => self.row_key(t, r),
        }
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        if let Some((t, r, _)) = self.cell(node) {
            return Some(Self::row_node(t, r));
        }
        match self.entry(node) {
            None => None,
            Some((_, None)) => Some(NodeId(0)),
            Some((t, Some(_))) => Some(Self::table_node(t)),
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let (t, r) = self.entry(node)?;
        let r = r?;
        if !self.has_row(t, r) {
            return None;
        }
        let col = self.tables[t].spec.columns.iter().position(|c| c == name)?;
        self.cell_value(t, r, col)
    }

    /// A cell node projects to its column's value — the hook
    /// composition reads to graft a JSON string as a subtree.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let (t, r, c) = self.cell(node)?;
        self.cell_value(t, r, c)
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["n-rows", "columns", "loaded", "n-loaded", "table", "rowid"]
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        match self.entry(node) {
            Some((t, None)) => match key {
                "n-rows" => Some(Value::Int(self.whole(t).len() as i64)),
                "columns" => Some(Value::list(
                    self.tables[t]
                        .spec
                        .columns
                        .iter()
                        .map(|c| Value::Str(c.clone()))
                        .collect(),
                )),
                // Whether this table has been read whole (reads do
                // not trigger a load — this is the lazy model's
                // introspection surface); `n-loaded` counts the
                // rows read so far, by key or whole.
                "loaded" => Some(Value::Bool(self.is_whole(t))),
                "n-loaded" => Some(Value::Int(self.tables[t].data.borrow().len() as i64)),
                _ => None,
            },
            Some((t, Some(r))) => match key {
                "table" => Some(Value::Str(self.tables[t].spec.name.clone())),
                // A row read by key from a driver that names rows
                // by ordinal carries no row id yet: its place in
                // the table is its row id, and finding it reads the
                // table.
                "rowid" => {
                    let rowid = *self.tables[t].data.borrow().rowids.get(r)?;
                    Some(Value::Int(match rowid {
                        None => self.whole(t).iter().position(|&at| at == r)? as i64 + 1,
                        Some(id) => id,
                    }))
                }
                _ => None,
            },
            None => None,
        }
    }

    /// Follow a reference column to its target row. A declared
    /// foreign key knows its target; the reference label names a target table
    /// for undeclared references (`::owner-->users`, resolved
    /// against that table's key).
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let (t, r) = self.entry(node)?;
        let spec = &self.tables[t].spec;
        let col = spec.columns.iter().position(|c| c == property)?;
        let value = self.cell_value(t, r?, col)?;
        if matches!(value, Value::Null) {
            return None;
        }
        if let Some(target) = hint {
            // A label that names the table the column's declared key
            // points at keeps the key's target column (a key to a
            // unique column other than the primary one); any other
            // table is matched by its own key.
            let to = spec
                .fks
                .iter()
                .find(|(c, t, _)| *c == col && t == target)
                .map_or("", |(_, _, to)| to.as_str());
            return self.find_target(target, to, &value);
        }
        let (_, target, to) = spec.fks.iter().find(|(c, _, _)| *c == col)?;
        self.find_target(target, to, &value)
    }

    /// A table declares its surface (ruling 2026-11-10): its columns
    /// are the properties of its rows, and the labels that leave or
    /// reach them are those of its declared keys and of the keys of
    /// other tables that point at it. Answered for a row: the table
    /// node has no columns of its own.
    fn surface(&self, node: NodeId) -> Option<quarb::Surface> {
        let (t, Some(_)) = self.entry(node)? else {
            return None;
        };
        let spec = &self.tables[t].spec;
        // the table's own keys leave its rows; the keys that point
        // at the table, its own among them, reach them
        let leaving = spec.fk_labels();
        let mut labels = leaving.clone();
        let mut reaching: Vec<String> = Vec::new();
        for other in &self.tables {
            let theirs = other.spec.fk_labels();
            for (i, (_, target, _)) in other.spec.fks.iter().enumerate() {
                if *target == spec.name {
                    if !labels.contains(&theirs[i]) {
                        labels.push(theirs[i].clone());
                    }
                    if !reaching.contains(&theirs[i]) {
                        reaching.push(theirs[i].clone());
                    }
                }
            }
        }
        Some(quarb::Surface {
            container: format!("/{}", spec.name),
            properties: Some(spec.columns.clone()),
            labels: Some(labels),
            leaving,
            reaching,
        })
    }

    /// A database declares its rows' surfaces: a table and a cell
    /// are no members, and what they lack is no evidence.
    fn judged_by_the_run(&self, _node: NodeId, _name: &str) -> bool {
        false
    }

    /// A database declares its tables (the user's ruling of
    /// 2026-12-22, UNKNOWN_TABLE): the catalog is read whole at the
    /// open, so a child step from the root under a name that is none
    /// of them names no table, and the run says so with these. A
    /// table's rows are data: a key that no row has is an ordinary
    /// answer, and the table declares nothing.
    fn declared_children(&self, node: NodeId) -> Option<quarb::adapter::DeclaredChildren> {
        (node.0 == 0).then(|| quarb::adapter::DeclaredChildren {
            one: "table",
            many: "tables",
            names: self.tables.iter().map(|t| t.spec.name.clone()).collect(),
        })
    }

    /// Each declared FK column with a non-null value is an outgoing
    /// crosslink, labeled by the column name without its `_id`
    /// suffix ([`TableSpec::fk_labels`]).
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.links_under(node, None)
    }

    /// The links a step by one label takes: the row that label's key
    /// points at, read by key. The other keys of the row are not
    /// followed, so their tables are not read.
    fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.links_under(node, Some(label))
            .into_iter()
            .map(|(l, t)| (l, t, None))
            .collect()
    }

    /// The links a step is about to follow from `nodes`, read in one
    /// statement per key: the rows the outgoing keys point at, or
    /// the rows pointing here.
    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        self.prefetch_under(nodes, dir, None)
    }

    /// The same for a step that names what it follows: the one key
    /// under the label, or the one column a resolution reads.
    fn prefetch_links_by(&self, nodes: &[NodeId], dir: quarb::LinkDir, by: quarb::LinkBy<'_>) {
        self.prefetch_under(nodes, dir, Some(by))
    }

    /// The reverse of `-->` through the declared keys: every row of
    /// a table with a foreign key into this row's table whose key
    /// column (`property`, or any) holds this row's key — the indexed
    /// answer the engine takes before any walk. `None` when no table
    /// declares a key into this one (an undeclared column needs a
    /// scope: `<--(/books/*::author_id)`).
    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        let (tt, Some(_)) = self.entry(node)? else {
            return None;
        };
        let target_name = &self.tables[tt].spec.name;
        // A reference label names the table the property resolves
        // into: under another table's name nothing lands here.
        if hint.is_some_and(|h| h != target_name) {
            return Some(Vec::new());
        }
        let declared = self.tables.iter().any(|t| {
            t.spec.fks.iter().any(|(col, target, _)| {
                target == target_name && property.is_none_or(|p| t.spec.columns[*col] == p)
            })
        });
        if !declared {
            return None;
        }
        // Per referring table, in its own order; a row reached
        // through two of its columns counts once. The property
        // names the column, not the edge's label.
        let mut out: Vec<NodeId> = Vec::new();
        for (_, _, n) in self.referrers_under(node, property.map(quarb::LinkBy::Property)) {
            if !out.contains(&n) {
                out.push(n);
            }
        }
        // Where a table refers here through several columns its
        // rows are merged into the table's order (which needs the
        // table whole).
        for s in 0..self.tables.len() {
            let cols = self.tables[s]
                .spec
                .fks
                .iter()
                .filter(|(col, target, _)| {
                    target == target_name
                        && property.is_none_or(|p| self.tables[s].spec.columns[*col] == p)
                })
                .count();
            if cols > 1 {
                let order = self.whole(s);
                let place: HashMap<usize, usize> =
                    order.iter().enumerate().map(|(i, &at)| (at, i)).collect();
                let key = |n: &NodeId| match self.entry(*n) {
                    Some((t, Some(r))) => (t, place.get(&r).copied().unwrap_or(usize::MAX)),
                    Some((t, None)) => (t, 0),
                    None => (usize::MAX, 0),
                };
                // Stable: only this table's rows move among
                // themselves.
                let mut mine: Vec<NodeId> = out
                    .iter()
                    .copied()
                    .filter(|n| matches!(self.entry(*n), Some((t, _)) if t == s))
                    .collect();
                mine.sort_by_key(key);
                let mut it = mine.into_iter();
                for n in out.iter_mut() {
                    if matches!(self.entry(*n), Some((t, _)) if t == s) {
                        *n = it.next().expect("same count");
                    }
                }
            }
        }
        Some(out)
    }

    /// A scope that is one table's rows, `/books/*`, with a named
    /// column: the rows whose column holds the value that points at
    /// `target`, read by key instead of the table — the candidates
    /// of `t<--(/books/*::author_id)`, which the engine still
    /// tests. `None` hands the scope back to the engine (another
    /// shape of scope, a table already whole, keyed reading off).
    fn index_referrers(
        &self,
        scope: &str,
        property: &str,
        _label: Option<&str>,
        target: NodeId,
    ) -> Option<Vec<NodeId>> {
        let table = scope.strip_prefix('/')?.strip_suffix("/*")?;
        let s = self.table_index(table)?;
        if !self.keyed(s) {
            return None;
        }
        let col = self.tables[s]
            .spec
            .columns
            .iter()
            .position(|c| c == property)?;
        let (tt, Some(tr)) = self.entry(target)? else {
            return None;
        };
        if !self.has_row(tt, tr) {
            return None;
        }
        // The value a referrer holds: the target's key — which is
        // what a label or the target's own container resolves by —
        // and, under a declared key to another of its columns, that
        // column's value. Two different values: the engine's turn.
        let by_key = self.referred_value(tt, tr, "")?;
        let target_name = &self.tables[tt].spec.name;
        if let Some((_, _, to)) = self.tables[s]
            .spec
            .fks
            .iter()
            .find(|(c, t, to)| *c == col && t == target_name && !to.is_empty())
            && self.referred_value(tt, tr, to)?.to_string() != by_key.to_string()
        {
            return None;
        }
        let hits = self.col_lookup(s, col, &by_key);
        if !self.keyed(s) && !self.is_whole(s) {
            return None;
        }
        Some(hits.into_iter().map(|r| Self::row_node(s, r)).collect())
    }

    /// The catalog answers for a row or a table: does the source's
    /// table declare a key into the target's table?
    fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
        let (st, _) = self.entry(source)?;
        let (tt, _) = self.entry(target)?;
        let target_name = &self.tables[tt].spec.name;
        Some(
            self.tables[st]
                .spec
                .fks
                .iter()
                .any(|(_, t, _)| t == target_name),
        )
    }

    /// With no label written, a referrer's column is also read as a
    /// key into the table the asked-about row stands in.
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        match self.entry(target)? {
            (t, Some(_)) => Some(self.tables[t].spec.name.clone()),
            _ => None,
        }
    }

    /// A column with no declared key names its target only under a
    /// reference label (`::owner-->users`).
    fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
        let Some((t, Some(_))) = self.entry(node) else {
            return false;
        };
        let spec = &self.tables[t].spec;
        match spec.columns.iter().position(|c| c == property) {
            Some(col) => !spec.fks.iter().any(|(c, _, _)| *c == col),
            None => false,
        }
    }

    /// The source table's key columns into the target's table.
    fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
        let (Some((st, _)), Some((tt, _))) = (self.entry(source), self.entry(target)) else {
            return Vec::new();
        };
        let target_name = &self.tables[tt].spec.name;
        let spec = &self.tables[st].spec;
        spec.fks
            .iter()
            .filter(|(_, t, _)| t == target_name)
            .map(|(c, _, _)| spec.columns[*c].clone())
            .collect()
    }

    /// Which rows point here: every table with a FK into this row's
    /// table contributes the rows whose FK value matches, in the
    /// referring table's order — read by key where the driver can
    /// (`WHERE fk = …`), else from the table's value index.
    /// The backlinks, labeled as the forward crosslinks are
    /// ([`TableSpec::fk_labels`]).
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.backlinks_under(node, None)
    }

    /// The backlinks a step by one label takes: the rows that refer
    /// here through the key that carries the label. The tables that
    /// refer here under another label are not read.
    fn backlink_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.backlinks_under(node, Some(quarb::LinkBy::Label(label)))
            .into_iter()
            .map(|(l, s)| (l, s, None))
            .collect()
    }
}

impl RelationalModel {
    /// The rows that refer to this one, each under its key's label:
    /// through every key, or through the one a step names.
    fn backlinks_under(
        &self,
        node: NodeId,
        by: Option<quarb::LinkBy<'_>>,
    ) -> Vec<(String, NodeId)> {
        let mut labels: HashMap<usize, Vec<String>> = HashMap::new();
        self.referrers_under(node, by)
            .into_iter()
            .map(|(t, col, n)| {
                let labels = labels
                    .entry(t)
                    .or_insert_with(|| self.tables[t].spec.fk_labels());
                let i = self.tables[t]
                    .spec
                    .fks
                    .iter()
                    .position(|(c, _, _)| *c == col);
                (
                    i.map_or_else(
                        || self.tables[t].spec.columns[col].clone(),
                        |i| labels[i].clone(),
                    ),
                    n,
                )
            })
            .collect()
    }
}

impl RelationalModel {
    /// Whether key `i` of table `t` is the one a step names: the
    /// key under its label, or the key on its column; every key
    /// where the step names none.
    fn key_named(&self, t: usize, i: usize, by: Option<quarb::LinkBy<'_>>) -> bool {
        let spec = &self.tables[t].spec;
        match by {
            None => true,
            Some(quarb::LinkBy::Property(p)) => spec.columns[spec.fks[i].0] == p,
            Some(quarb::LinkBy::Label(l)) => spec.fk_labels().get(i).is_some_and(|x| x == l),
        }
    }

    /// Every row with a declared key into this row: its table, the
    /// key column's index, and the row — the backlinks before their
    /// labeling. Under `by`, the rows that refer here through the
    /// key a step names and no other: a step by one label reads one
    /// referring table by one column (it read every table with a key
    /// into this one, and a notice of a column with no index named
    /// each of them).
    fn referrers_under(
        &self,
        node: NodeId,
        by: Option<quarb::LinkBy<'_>>,
    ) -> Vec<(usize, usize, NodeId)> {
        let Some((tt, Some(tr))) = self.entry(node) else {
            return Vec::new();
        };
        if !self.has_row(tt, tr) {
            return Vec::new();
        }
        let target_name = self.tables[tt].spec.name.clone();
        let mut out = Vec::new();
        for t in 0..self.tables.len() {
            for (i, (col, target, to)) in self.tables[t].spec.fks.iter().enumerate() {
                if *target != target_name || !self.key_named(t, i, by) {
                    continue;
                }
                let Some(value) = self.referred_value(tt, tr, to) else {
                    continue;
                };
                for r in self.col_lookup(t, *col, &value) {
                    out.push((t, *col, Self::row_node(t, r)));
                }
            }
        }
        out
    }

    /// The rows this one's keys point at, each under its key's label:
    /// every key, or the one under `label`.
    fn links_under(&self, node: NodeId, label: Option<&str>) -> Vec<(String, NodeId)> {
        let Some((t, Some(r))) = self.entry(node) else {
            return Vec::new();
        };
        if !self.has_row(t, r) {
            return Vec::new();
        }
        let spec = &self.tables[t].spec;
        let labels = spec.fk_labels();
        let mut out = Vec::new();
        for (i, (col, target, to)) in spec.fks.iter().enumerate() {
            if label.is_some_and(|l| labels[i] != l) {
                continue;
            }
            let Some(value) = self.cell_value(t, r, *col) else {
                continue;
            };
            if matches!(value, Value::Null) {
                continue;
            }
            if let Some(n) = self.find_target(target, to, &value) {
                out.push((labels[i].clone(), n));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The batching hint: the rows the keys of `nodes` point at, or
    /// the rows that point at them, read in statements of many keys;
    /// under `by`, through the one key a step names.
    fn prefetch_under(&self, nodes: &[NodeId], dir: quarb::LinkDir, by: Option<quarb::LinkBy<'_>>) {
        // (the rows by their arena indices: a cell is read where a
        // key is)
        let mut by_table: HashMap<usize, Vec<usize>> = HashMap::new();
        for &n in nodes {
            if let Some((t, Some(r))) = self.entry(n)
                && self.has_row(t, r)
            {
                by_table.entry(t).or_default().push(r);
            }
        }
        for (t, rows) in by_table {
            match dir {
                quarb::LinkDir::Out => {
                    for (i, (col, target, to)) in self.tables[t].spec.fks.iter().enumerate() {
                        if !self.key_named(t, i, by) {
                            continue;
                        }
                        let Some(tt) = self.table_index(target) else {
                            continue;
                        };
                        if !self.keyed(tt) {
                            continue;
                        }
                        let to_col = if to.is_empty() {
                            KEY
                        } else {
                            match self.tables[tt].spec.columns.iter().position(|c| c == to) {
                                Some(i) => i,
                                None => continue,
                            }
                        };
                        let values: Vec<Value> = rows
                            .iter()
                            .filter_map(|&r| self.cell_value(t, r, *col))
                            .collect();
                        self.fetch_keyed(tt, to_col, &values);
                    }
                }
                quarb::LinkDir::In => {
                    let name = &self.tables[t].spec.name;
                    for s in 0..self.tables.len() {
                        if !self.keyed(s) {
                            continue;
                        }
                        for (i, (col, target, to)) in self.tables[s].spec.fks.iter().enumerate() {
                            if target != name || !self.key_named(s, i, by) {
                                continue;
                            }
                            let values: Vec<Value> = rows
                                .iter()
                                .filter_map(|&r| self.referred_value(t, r, to))
                                .collect();
                            self.fetch_keyed(s, *col, &values);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A first-witness join runs as SQL where its ON binds the
    /// joined table by one of its unique keys whole.
    #[test]
    fn a_unique_key_is_bound_whole() {
        let s = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let keys = vec![s(&["id"]), s(&["pair_a", "pair_b"])];
        assert!(binds_unique_key(&keys, &s(&["id"])));
        // more than the key is bound: still at most one row
        assert!(binds_unique_key(&keys, &s(&["id", "name"])));
        assert!(binds_unique_key(&keys, &s(&["pair_b", "pair_a"])));
        // names meet without regard to case, as a catalog folds them
        assert!(binds_unique_key(&keys, &s(&["ID"])));
        // part of a key, another column, nothing
        assert!(!binds_unique_key(&keys, &s(&["pair_a"])));
        assert!(!binds_unique_key(&keys, &s(&["name"])));
        assert!(!binds_unique_key(&keys, &[]));
        assert!(!binds_unique_key(&[], &s(&["id"])));
        assert!(!binds_unique_key(&[vec![]], &s(&["id"])));
    }

    /// A whole read ordered by several columns: each in its place,
    /// each reversed with the context, and no groups.
    #[test]
    fn a_plans_order_by_a_key_of_several_columns() {
        let keys = |t: &str| match t {
            "legs" => Some(vec!["src".to_string(), "dst".to_string()]),
            "t" => Some(vec!["id".to_string()]),
            _ => None,
        };
        let col = |t: &str, c: &str| format!("\"{t}\".\"{c}\"");
        let clause = |o: PlanOrder<'_>| order_clause_by(&o, &keys, &col);
        let legs = PlanOrder {
            table: Some("legs"),
            ..PlanOrder::default()
        };
        assert_eq!(
            clause(legs).unwrap(),
            " ORDER BY \"legs\".\"src\", \"legs\".\"dst\""
        );
        assert_eq!(
            clause(PlanOrder { desc: true, ..legs }).unwrap(),
            " ORDER BY \"legs\".\"src\" DESC, \"legs\".\"dst\" DESC"
        );
        // the joined side's columns after the FROM table's key
        assert_eq!(
            clause(PlanOrder {
                table: Some("t"),
                then: Some("legs"),
                ..PlanOrder::default()
            })
            .unwrap(),
            " ORDER BY \"t\".\"id\", \"legs\".\"src\", \"legs\".\"dst\""
        );
        // the groups come by their first row: declined
        let declined = clause(PlanOrder {
            groups: true,
            ..legs
        })
        .unwrap_err();
        assert!(declined.contains("by 2 columns"), "{declined}");
    }

    #[test]
    fn a_plans_order_is_composed_from_its_parts() {
        let keys = |t: &str| match t {
            "t" => Some("id".to_string()),
            "j" => Some("jid".to_string()),
            _ => None,
        };
        let col = |t: &str, c: &str| format!("\"{t}\".\"{c}\"");
        let clause = |o: PlanOrder<'_>| order_clause(&o, &keys, &col);
        let t = PlanOrder {
            table: Some("t"),
            ..PlanOrder::default()
        };
        // an aggregate: no clause; a plain plan: the FROM table's key
        assert_eq!(clause(PlanOrder::default()).unwrap(), "");
        assert_eq!(clause(t).unwrap(), " ORDER BY \"t\".\"id\"");
        // an every-witness join: both keys
        assert_eq!(
            clause(PlanOrder {
                then: Some("j"),
                ..t
            })
            .unwrap(),
            " ORDER BY \"t\".\"id\", \"j\".\"jid\""
        );
        // the plan's own sort before the key, the first rows after
        assert_eq!(
            clause(PlanOrder {
                first: Some("(n IS NULL), n DESC"),
                limit: Some(3),
                ..t
            })
            .unwrap(),
            " ORDER BY (n IS NULL), n DESC, \"t\".\"id\" LIMIT 3"
        );
        // the context reversed; the groups by their first row
        assert_eq!(
            clause(PlanOrder { desc: true, ..t }).unwrap(),
            " ORDER BY \"t\".\"id\" DESC"
        );
        assert_eq!(
            clause(PlanOrder { groups: true, ..t }).unwrap(),
            " ORDER BY MIN(\"t\".\"id\")"
        );
        // a table joined to itself: the second key is the table's,
        // written under the alias the statement gives the joined side
        assert_eq!(
            clause(PlanOrder {
                then: Some("t"),
                then_as: Some("t_2"),
                ..t
            })
            .unwrap(),
            " ORDER BY \"t\".\"id\", \"t_2\".\"id\""
        );
        // a table with no key: a plain plan runs unordered as before,
        // any other is declined
        let loose = PlanOrder {
            table: Some("loose"),
            ..PlanOrder::default()
        };
        assert_eq!(clause(loose).unwrap(), "");
        assert!(
            clause(PlanOrder {
                limit: Some(2),
                ..loose
            })
            .unwrap_err()
            .contains("loose has none")
        );
        assert!(
            clause(PlanOrder {
                then: Some("loose"),
                ..t
            })
            .unwrap_err()
            .contains("loose has none")
        );
    }

    #[test]
    fn identifiers_quote_with_their_quote_doubled() {
        assert_eq!(quote_double("plain"), "\"plain\"");
        assert_eq!(quote_double("a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_backtick("plain"), "`plain`");
        assert_eq!(quote_backtick("a`b"), "`a``b`");
    }

    fn model() -> RelationalModel {
        // one table `orders`, two columns: an int `id` (the key)
        // and a text `data` holding a JSON string.
        let spec = TableSpec {
            name: "orders".into(),
            columns: vec!["id".into(), "data".into()],
            pk: Some(0),
            key: vec![0],
            fks: vec![],
            json_columns: Vec::new(),
            column_types: Vec::new(),
            stored: None,
        };
        let rows = vec![
            RowSpec {
                rowid: Some(1),
                values: vec![Value::Int(1), Value::Str("{\"p\":\"hi\"}".into())],
            },
            RowSpec {
                rowid: Some(2),
                values: vec![Value::Int(2), Value::Str("{\"p\":\"lo\"}".into())],
            },
        ];
        RelationalModel::build(vec![(spec, rows)])
    }

    #[test]
    fn text_columns_become_cell_leaves() {
        let m = model();
        let table = RelationalModel::table_node(0);
        let rows = m.children(table);
        assert_eq!(rows.len(), 2);
        // A row's children are its cells — every non-null column,
        // mirroring dual exposure (`id` and `data` both).
        let cells = m.children(rows[0]);
        assert_eq!(cells.len(), 2);
        assert_eq!(m.name(cells[0]).as_deref(), Some("id"));
        let cells = cells[1..].to_vec();
        assert_eq!(m.name(cells[0]).as_deref(), Some("data"));
        // The cell carries its value through default_value (the
        // hook composition reads to graft), and is childless.
        assert_eq!(
            m.default_value(cells[0]),
            Some(Value::Str("{\"p\":\"hi\"}".into()))
        );
        assert!(m.children(cells[0]).is_empty());
        // Its parent is the row; its locator is /table/key/col.
        assert_eq!(m.parent(cells[0]), Some(rows[0]));
        assert_eq!(m.locator(cells[0]), "/orders/1/data");
        // The column is still reachable as a property, unchanged.
        assert_eq!(m.property(rows[0], "data"), m.default_value(cells[0]));
        // A cell decodes back to its (table, row, col); a row does
        // not decode as a cell.
        assert_eq!(m.cell(cells[0]), Some((0, 0, 1)));
        assert_eq!(m.cell(rows[0]), None);
    }

    /// What a column refers to, for a plan that follows the
    /// reference in its statement: the one declared key, its target
    /// a listed table and a column of it; a target with no column
    /// named is the far table's key.
    #[test]
    fn a_reference_has_one_target_or_none() {
        let table =
            |name: &str, columns: &[&str], pk: Option<usize>, fks: &[(usize, &str, &str)]| {
                TableSpec {
                    name: name.to_string(),
                    columns: columns.iter().map(|c| c.to_string()).collect(),
                    pk,
                    key: pk.into_iter().collect(),
                    fks: fks
                        .iter()
                        .map(|(c, t, k)| (*c, t.to_string(), k.to_string()))
                        .collect(),
                    json_columns: Vec::new(),
                    column_types: Vec::new(),
                    stored: None,
                }
            };
        let specs = [
            table("authors", &["id", "name", "code"], Some(0), &[]),
            table(
                "books",
                &[
                    "id",
                    "author_id",
                    "editor_id",
                    "code",
                    "both",
                    "lost",
                    "gone",
                ],
                Some(0),
                &[
                    (1, "authors", "id"),
                    (2, "authors", ""),
                    (3, "authors", "code"),
                    (4, "authors", "id"),
                    (4, "books", "id"),
                    (5, "nosuch", "id"),
                    (6, "authors", "nosuch"),
                ],
            ),
            table("loose", &["n", "about"], None, &[(1, "loose", "")]),
        ];
        let target = |t: &str, c: &str| reference_target(&specs, t, c);
        let to = |t: &str, k: &str| Some((t.to_string(), k.to_string()));
        assert_eq!(target("books", "author_id"), to("authors", "id"));
        assert_eq!(target("books", "editor_id"), to("authors", "id"));
        assert_eq!(target("books", "code"), to("authors", "code"));
        // two keys declared for one column, a table that is not
        // listed, a column the far table lacks, no key at all
        assert_eq!(target("books", "both"), None);
        assert_eq!(target("books", "lost"), None);
        assert_eq!(target("books", "gone"), None);
        assert_eq!(target("books", "id"), None);
        assert_eq!(target("books", "nosuch"), None);
        assert_eq!(target("nosuch", "id"), None);
        // the far table's key, where it has none
        assert_eq!(target("loose", "about"), None);
    }
}
