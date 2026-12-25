//! The reverse direction: Quarb → SQL.
//!
//! Walks the query's *reflection arbor* — the locked vocabulary is
//! the stable surface for query-rewriting tooling — and emits an
//! equivalent `SELECT` statement, refusing what the SQL query core
//! cannot express. Fragments and pure macros expand before
//! reflection, so they translate for free.
//!
//! The translatable subset mirrors the importer: `/table/*`
//! branches with predicates (→ `WHERE`), witness joins (`<=>` with
//! `$$1` equality → `JOIN ... ON`, remaining conditions → `WHERE`,
//! `$$k` select fields qualified), `%(…)` select lists,
//! whole-table and grouped aggregates (`GROUP BY`, a filter after
//! the reduction → `HAVING`), `sort_by`/`reverse`/`top` →
//! `ORDER BY`/`LIMIT`, `@| [..n]` → `LIMIT`, and single-column
//! `unique` → `DISTINCT`.
//!
//! Deliberately refused: `-->` resolution chains — the foreign-key
//! targets live in the *schema*, not the query text, so a chain
//! cannot be compiled to a join without a database at hand; spell
//! the join explicitly with `<=>` to export it. Also refused:
//! registers beyond the grouped-aggregate pattern, windows,
//! captures, and regex matching (`LIKE` dialects disagree).
//!
//! Notes carry the standing divergences: truthiness (`[::c]` →
//! `IS NOT NULL`, but Quarb also treats `0` and `''` as falsy),
//! `*=` → `LIKE` case-folding dialects, and join cardinality
//! (Quarb's existential binding never multiplies rows; SQL `JOIN`
//! does when several left rows match).

use crate::{Refusal, SqlError, Translation};
use quarb::diagnostic as d;
use quarb::reflect::QueryArbor;
use quarb::{ArborAdapter, NodeId, Value};

/// Translate a Quarb query to a SQL `SELECT` statement. A construct
/// whose SQL form answers otherwise is refused, the refusal naming
/// `--lenient`.
pub fn export(quarb: &str) -> Result<Translation, SqlError> {
    export_with(quarb, false)
}

/// The same under `--lenient`: such a construct is written in its
/// nearest SQL form, with a warning that names what differs.
pub fn export_lenient(quarb: &str) -> Result<Translation, SqlError> {
    export_with(quarb, true)
}

fn export_with(quarb: &str, lenient: bool) -> Result<Translation, SqlError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| SqlError::Query(e.to_string()))?;
    refuse_groups(&arbor)?;
    let mut ex = Exporter::new(arbor, false, None, false);
    ex.lenient = lenient;
    let query = ex.query()?;
    Ok(Translation {
        query,
        notes: ex.notes,
        warnings: ex.warnings,
    })
}

/// A part SQL has no form for, under the word its refusal is told
/// by.
fn not_pushed(word: Refusal, reason: String) -> SqlError {
    SqlError::NotPushed {
        word,
        mismatch: false,
        reason,
    }
}

/// A part SQL can spell, with other semantics: the reason names the
/// divergence.
fn mismatch(word: Refusal, reason: String) -> SqlError {
    SqlError::NotPushed {
        word,
        mismatch: true,
        reason,
    }
}

/// A sum or a mean over a column, as a plan's statement writes it
/// (`text`: `SUM(unit_price)`). The engine adds a float column by
/// the careful sum, in key order; SQLite adds the same way, and its
/// SUM is the engine's to the last digit. PostgreSQL and DuckDB add
/// plainly and across workers, in no fixed order, so a float sum
/// there moves in its last digits from one run to the next: their
/// doors ask the catalog whether the column is a float and rewrite
/// the sum in the dialect's ordered form (`sum(x ORDER BY key)`),
/// which is the same number every run. The plan says which sums it
/// holds; the door does the rest.
///
/// `table` is the table the column is looked up in. `order` is what
/// the scan adds by: the tables whose keys order the rows, each with
/// the name the statement gives it (the driver; after it the joined
/// table where every witness is bound, under its alias where it is
/// joined to itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatSum {
    pub text: String,
    pub mean: bool,
    pub table: String,
    pub column: String,
    pub column_sql: String,
    pub order: Vec<(String, String)>,
}

/// The refusal of a reducer over a read that is null where the value
/// before it is (`| ::a | ::b @| sum`): the statement says such a
/// read row by row, and a pushed reducer is planned by the column it
/// folds.
fn read_under_null_reduced(reducer: &str) -> SqlError {
    not_pushed(
        Refusal::Reducer,
        format!(
            "'{reducer}' over a read that is null where the value before it is ('| ::a | ::b': \
             reduce the read alone, '| ::b @| {reducer}')"
        ),
    )
}

/// A pushdown plan: SQL whose execution is provably identical to
/// the Quarb query's — plus the table whose primary key must order
/// the rows (`None` for a single aggregate row, where order is
/// moot). The driver appends the `ORDER BY`, since the key lives in
/// its catalog.
#[derive(Clone)]
pub struct Pushdown {
    pub sql: String,
    /// The plan's sums and means over a column, for a source that
    /// adds floats in its own order: see [`FloatSum`].
    pub sums: Vec<FloatSum>,
    pub order_table: Option<String>,
    /// Present when the plan contains a witness JOIN: the joined
    /// table and the columns its ON equalities bind on it
    /// (collected structurally from the arbor, so query text
    /// cannot spoof them).
    /// The plan is only sound if those columns form a unique key
    /// of the joined table — each FROM row must find at most one
    /// witness, else SQL multiplies rows where Quarb's existential
    /// binding does not. The *driver* must verify against its
    /// catalog before executing, and fall back to the scan if it
    /// cannot.
    pub join_left: Option<(String, Vec<String>)>,
    /// Present when the plan is an every-witness JOIN (`<=>*`,
    /// ruling 2026-11-11): the joined table. Such a JOIN is what the
    /// query asks, so it carries no uniqueness obligation
    /// (`join_left` is absent); its obligation is the ORDER: the
    /// rows of one driver stand in the joined table's own order,
    /// after the driver's (`order_table`'s key, then this table's).
    /// A driver that cannot order by both must decline the plan.
    pub order_then: Option<String>,
    /// The name that second table bears in the statement where it
    /// is not its own: a table joined to itself is aliased, and the
    /// driver writes its key under the alias.
    pub order_then_as: Option<String>,
    /// The plan's own sort, in SQL, where it has one: `(n IS NULL),
    /// n` for `sort_by(::n)`, a null key last as the engine puts it.
    /// The driver writes it before the keys, which keep the ties in
    /// the tables' order as the engine's stable sort does.
    pub order_first: Option<String>,
    /// The keys descending: the context reversed (`@| reverse`).
    pub order_desc: bool,
    /// The plan is a fold: one row a group, in the order each group
    /// first appears, which the driver writes as the least key of
    /// each (`ORDER BY MIN(key)`).
    pub order_groups: bool,
    /// The first rows alone (`@| [..n]`), after the order.
    pub limit: Option<u64>,
    /// The plan's rows are records the query built (`| %(…)`, the
    /// `%.` of a fold): a row of one column is then a record of one
    /// field, where a projection's is the bare value.
    pub record: bool,
    /// The plan's rows are the records of the rows' own properties
    /// (`| %`): a NULL cell is no property of its row, and is left
    /// out of that row's record, as the scan leaves it out.
    pub properties: bool,
    /// The column a sort, a fold or a distinct count goes by, with
    /// the word of that construct. The plan is the scan's only where
    /// the catalog says the column is numeric (it is among
    /// `column_types.numeric`), and unlike a comparison the database
    /// would not refuse it over a text column: it would run, and
    /// answer its collation's order or its own groups. A caller with
    /// no catalog to ask scans; one whose catalog says the column is
    /// not numeric scans and tells of it under the word.
    pub keyed_by: Option<(Refusal, String)>,
    /// What the plan takes for granted about column types. Quarb
    /// compares by value (a numeric-looking text and a number meet
    /// as numbers, a number and other text never meet); SQL
    /// compares by the column's type, and the loosely typed engines
    /// (SQLite, MySQL) coerce by rules of their own. The plan is
    /// the scan's only where the columns it compares with a number
    /// are numeric-typed and those it compares with text are not:
    /// the caller asks its catalog and scans when one is otherwise.
    /// (A strictly typed engine rejects the mismatch itself, which
    /// sends the caller to the scan as well.)
    pub column_types: ColumnTypes,
    /// The tables the plan reads (the FROM table, then a joined one).
    pub tables: Vec<String>,
    /// The references the statement follows, where the plan was
    /// asked to write them ([`pushdown_resolving`]): the statement
    /// is none to run until [`Pushdown::resolve_refs`] has written
    /// their far tables in.
    pub refs: Vec<RefUse>,
    /// The fold's statement where its key is no numeric column
    /// ([`TextFold`]); `None` where the plan has no such fold or the
    /// dialect's binary grouping is not written here.
    pub text_fold: Option<TextFold>,
    /// The column of a count of distinct values that the count alone
    /// took for numeric: where the catalog says it is a text the
    /// database compares exactly, COUNT(DISTINCT) tells its texts
    /// apart as the engine does, by what is written, and the plan
    /// stands with the column held to that instead (the user's
    /// ruling of 2026-11-29, relayed by lang: the count is pushed
    /// over a text key as the fold is).
    pub text_unique: Option<String>,
    /// The names of the answer's columns as the query writes them,
    /// in the statement's order: a field's alias, or a column's name.
    /// A database returns a column under a label of its own making,
    /// and two of them fold it: PostgreSQL to lower case, Oracle to
    /// capitals. A record made of the rows is named by these, as the
    /// scan names its fields. (It was named by the labels:
    /// `%(Title = ::title)` answered `title` by the plan on
    /// PostgreSQL and `Title` by the scan.) Empty where the statement
    /// selects every column (`*`) or an item with no name of its own;
    /// the labels serve there.
    pub fields: Vec<String>,
}

/// A fold by a key that is no numeric column (the user's word of
/// 2026-11-26: push it where a guard shows the plan answers what the
/// scan answers).
///
/// To the engine a text keys as it is written (the rule of
/// 2026-11-29: `"1"` and `"1.0"` are two keys), and to GROUP BY by
/// the column's collation, which may fold what the engine keeps
/// apart. So the statement groups under the binary collation, where
/// two keys are one group only if they are one text, and gives its
/// keys back; the caller holds them pairwise apart under the engine's
/// own key, which still decides for what a column of no declared
/// type holds beside its texts. (Until that rule a text keyed by its
/// reading as a number, a quantity, a span or an instant before its
/// plain text, and the guard was what told such keys.) Where two of
/// them are one key to the engine the rows are
/// dropped and the query scans; where none are, every group is a
/// group of the scan's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFold {
    /// The statement: the plan's, grouped by the key under the
    /// binary collation, with the key among its columns.
    pub sql: String,
    /// The key's column, as the catalog names it.
    pub column: String,
    /// The key's place among the statement's columns.
    pub key_at: usize,
    /// The key is no column of the plan's answer: it was added for
    /// the check, last, and is dropped from the rows.
    pub hidden: bool,
}

/// The column types a pushed plan assumes (see
/// [`Pushdown::column_types`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnTypes {
    /// Columns compared with a numeric literal.
    pub numeric: Vec<String>,
    /// Columns compared with a text literal.
    pub text: Vec<String>,
    /// Columns set equal to a text literal in a prefilter where the
    /// database's own equality keeps every row the engine's does, and
    /// the engine checks again (SQL Server, whose collation folds
    /// case, accents and trailing spaces): the column is no number,
    /// and its text need not compare exactly.
    pub text_superset: Vec<String>,
    /// Two plain columns compared with each other (`[::a = ::b]`, a
    /// join's key equality): the engine compares two numbers as
    /// numbers and two texts as texts (the rule of 2026-11-29), and
    /// so does SQL where it compares the texts exactly. The pair is
    /// the scan's where both columns are numeric, or both are text
    /// compared exactly; a text against a number is not, since the
    /// engine reads the text as the number it stands beside. (Both
    /// columns were filed as numeric, the old engine's reading of
    /// two texts by what they write: a join by a text key stayed
    /// with the scan.) Where the dialect compares two text columns
    /// under their collation the pair is [`collated`](Self::collated)
    /// instead.
    pub pairs: Vec<(String, String)>,
    /// Two plain columns compared where the database compares two
    /// text columns under their collation: MySQL and SQL Server
    /// under every operator (case and accents folded by default),
    /// PostgreSQL under the ordered ones (the database's order of
    /// texts). Such a pair is the scan's only as two numbers.
    pub collated: Vec<(String, String)>,
    /// Two plain columns that one comparison reads as numbers, where
    /// the database compares a whole number with a float exactly:
    /// SQLite. The engine compares the two as two floats (the
    /// specification's rule for an integer beside a float), so past
    /// 2^53 the two part: over `n` 9007199254740993 and `r`
    /// 9007199254740992.0 the scan finds `[::n = ::r]` and the plan
    /// found `[::n > ::r]`. The pair is the scan's only where both
    /// columns are of one kind, whole or float, which the door
    /// answers from the columns' declarations. (PostgreSQL, MySQL,
    /// SQL Server and Oracle turn the whole number into a float for
    /// such a comparison, as the engine does: run on the four on
    /// 2026-12-21. The review of 2026-12-17, bridges-sql B-P3.)
    pub one_kind: Vec<(String, String)>,
    /// Columns the plan extracts a JSON path from on the strength
    /// of the column's declaration alone (the step carried no
    /// `<json>`): the pushed `json_extract` is the scan's only where
    /// the catalog declares the column json, since the scan grafts
    /// a leaf only as declared (spec: Grafting).
    pub json: Vec<String>,
    /// Whether the plan reads a JSON value as a child node of its
    /// column (`/col/key::`, or the bare `/col/key` of an existence
    /// test), with `<json>` on the step or without: the scan's only
    /// where the mount's grafts list scalars as children, which the
    /// property reading (`?graft=json2`) does not. The property
    /// form (`/col::key`) answers under both readings and does not
    /// set it. No assumption about the catalog ([`is_empty`] and
    /// [`unmet`] leave it out): the front end holds it against its
    /// mount's reading.
    ///
    /// [`is_empty`]: Self::is_empty
    /// [`unmet`]: Self::unmet
    pub json_children: bool,
    /// Whether the plan compares two values of the row with each
    /// other (`[::a = ::b]`, a join's key equality, a column against
    /// an arithmetic): the engine compares them by value, SQL by
    /// their types, and the two agree only where every column
    /// compared is numeric. The columns are among [`numeric`]; this
    /// says that no typed engine enforces the assumption by itself
    /// (two text columns compare without complaint, as texts), so a
    /// source whose catalog is not asked does not get the plan.
    ///
    /// [`numeric`]: Self::numeric
    pub columns_compared: bool,
    /// The columns among [`numeric`] that a computation assumed
    /// (`::a + 1`), and those a reducer assumed (`::a @| sum`): what
    /// a front end names when it tells an assumption the catalog did
    /// not bear out. A column in neither was assumed by a
    /// comparison.
    ///
    /// [`numeric`]: Self::numeric
    pub computed: Vec<String>,
    pub reduced: Vec<String>,
    /// The columns the query names where the plan's statement reads
    /// none of what was read: a count of the rows is COUNT(*)
    /// whatever its input read, so `/employees/*::nosuch @| count`
    /// is `SELECT COUNT(*) FROM employees`, and no database refuses
    /// a column the statement does not hold. The scan tells of a
    /// column the table lacks (UNKNOWN_PROPERTY); the plan is the
    /// scan's only where the catalog lists every one of these
    /// ([`unmet`]). Empty where the statement reads what the query
    /// read: there the database refuses the name itself.
    ///
    /// [`unmet`]: Self::unmet
    pub unread: Vec<String>,
    /// The JSON keys the plan's conditions test as properties
    /// (`[/col/a::b = "x"]`, the truth test `[/col::b]`): the column,
    /// then the path under it with the key last. A JSON value
    /// declares nothing, so the scan judges such a name by the run: a
    /// key that no node it read has is told when the run ends
    /// (UNKNOWN_PROPERTY). A statement reads no node, and a prefilter
    /// that keeps the rows with the key leaves the scan none to judge
    /// by, so the plan tells what the scan tells only where some row
    /// it would read has the key. No assumption about the catalog
    /// ([`is_empty`] and [`unmet`] leave it out): the front end asks
    /// the source ([`json_key_questions`]).
    ///
    /// [`is_empty`]: Self::is_empty
    /// [`unmet`]: Self::unmet
    pub json_keys: Vec<(String, Vec<String>)>,
    /// The columns a step of the plan reads as JSON by its own word
    /// (`[/raw<json>/k:: = 2]`). The scan tells of each text there
    /// that is not written in the notation (NOT_IN_NOTATION). A
    /// statement keeps such rows out before any is read (the guard
    /// `json_valid(raw) AND …`), so the rows the scan would have told
    /// of never arrive, and the warning was the scan's alone (the
    /// review of 2026-12-17, bridges-sql W-9). The plan tells what
    /// the scan tells only where no row it would read holds such a
    /// text. No assumption about the catalog ([`is_empty`] and
    /// [`unmet`] leave it out): the front end asks the source
    /// ([`json_text_question`]).
    ///
    /// [`is_empty`]: Self::is_empty
    /// [`unmet`]: Self::unmet
    pub json_asserted: Vec<String>,
    /// Every column the plan writes by its name, in a statement or
    /// in a prefilter's condition. A database resolves a bare name
    /// its own way: without regard to case, and on SQLite `rowid`,
    /// `oid` and `_rowid_` on any table that has a rowid. The scan
    /// resolves a name exactly, and one it does not find is null
    /// and told (UNKNOWN_PROPERTY): `/t/*[::N = 10]::id` answered
    /// the rows of the column `n`, `/nopk/* | ::rowid` five numbers
    /// where the scan answers five nulls (the review of 2026-12-17,
    /// bridges B-P2). The plan is the scan's only where the catalog
    /// lists every one of these in the query's own spelling
    /// ([`unlisted`]). No assumption about a type ([`is_empty`]
    /// leaves it out).
    ///
    /// [`unlisted`]: Self::unlisted
    /// [`is_empty`]: Self::is_empty
    pub named: Vec<String>,
}

/// One column of a source's catalog, as a plan's assumptions are
/// held against it: its name; whether its type is numeric; whether
/// it is declared json; and whether the database compares its text
/// exactly, by characters, case and trailing spaces included (false
/// for a `char(n)` of PostgreSQL, which ignores the padding it
/// answers with, and for a column of SQLite declared under a
/// collation).
pub type ColumnFact = (String, bool, bool, bool);

impl ColumnTypes {
    /// The columns whose type the catalog is asked to stand for: the
    /// ones assumed numeric, and the two of every pair compared
    /// (a pair of numeric columns is held to numbers as any numeric
    /// column is). What a door's slower question is asked about.
    pub fn asked(&self) -> Vec<String> {
        let mut out = self.numeric.clone();
        for c in self
            .pairs
            .iter()
            .chain(&self.collated)
            .flat_map(|(a, b)| [a, b])
        {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.numeric.is_empty()
            && self.text.is_empty()
            && self.text_superset.is_empty()
            && self.pairs.is_empty()
            && self.collated.is_empty()
            && self.json.is_empty()
            && self.unread.is_empty()
    }

    /// The columns the plan writes ([`named`](Self::named)) or
    /// leaves unread ([`unread`](Self::unread)) that the catalog
    /// does not list: named by the query, held under that spelling
    /// by no table the plan reads. A name meets the catalog's
    /// exactly, as the scan meets it.
    pub fn unlisted(&self, catalog: &[ColumnFact]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in self.named.iter().chain(&self.unread) {
            if !catalog.iter().any(|(name, ..)| name == c) && !out.contains(c) {
                out.push(c.clone());
            }
        }
        out
    }

    /// The pairs among [`collated`](Self::collated) that the catalog
    /// lists as two text columns: what the database would compare
    /// under their collation, where the engine compares the two
    /// texts as they are written. (A text beside a number is not
    /// among them: there the engine reads the text as a number.)
    pub fn collated_texts(&self, catalog: &[ColumnFact]) -> Vec<(String, String)> {
        let text = |column: &str| {
            let mut found = catalog
                .iter()
                .filter(|(name, ..)| name == column)
                .peekable();
            found.peek().is_some() && found.all(|entry| !entry.1)
        };
        self.collated
            .iter()
            .filter(|(a, b)| text(a) && text(b))
            .cloned()
            .collect()
    }

    /// The assumptions a catalog does not bear out: the columns
    /// compared with a number (or with each other, or computed
    /// with) that are not numeric-typed, and those compared with
    /// text that are, or whose text the database does not compare
    /// exactly. `catalog` lists every column of the tables read
    /// ([`ColumnFact`]); a name meets the catalog's exactly. A column
    /// the catalog does not list is unknown, and counts as unmet.
    pub fn unmet(&self, catalog: &[ColumnFact]) -> Vec<String> {
        let met = |column: &str, pick: fn(&ColumnFact) -> bool, want: bool| {
            let mut found = catalog
                .iter()
                .filter(|(name, ..)| name == column)
                .peekable();
            found.peek().is_some() && found.all(|entry| pick(entry) == want)
        };
        let numeric = |e: &ColumnFact| e.1;
        let json = |e: &ColumnFact| e.2;
        // a text comparison: no number, and compared exactly
        let exact_text = |e: &ColumnFact| !e.1 && e.3;
        // a superset of a text equality: no number
        let no_number = |e: &ColumnFact| !e.1;
        let mut out: Vec<String> = Vec::new();
        for (columns, pick, want) in [
            (&self.numeric, numeric as fn(&ColumnFact) -> bool, true),
            (&self.text, exact_text, true),
            (&self.text_superset, no_number, true),
            (&self.json, json, true),
        ] {
            for c in columns {
                if !met(c, pick, want) && !out.contains(c) {
                    out.push(c.clone());
                }
            }
        }
        // two columns compared: both numeric, or both exact text
        for (a, b) in &self.pairs {
            let agree = (met(a, numeric, true) && met(b, numeric, true))
                || (met(a, exact_text, true) && met(b, exact_text, true));
            if !agree {
                for c in [a, b] {
                    if !out.contains(c) {
                        out.push(c.clone());
                    }
                }
            }
        }
        // two columns compared where two texts would be compared
        // under their collation: both numeric
        for (a, b) in &self.collated {
            if !(met(a, numeric, true) && met(b, numeric, true)) {
                for c in [a, b] {
                    if !out.contains(c) {
                        out.push(c.clone());
                    }
                }
            }
        }
        for c in self.unlisted(catalog) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }
}

/// The target SQL dialect, for the one construct whose emitted
/// SQL is not portable: a filter that navigates *into* a JSON
/// column, which each engine extracts with its own operator.
/// The rest of a pushdown is dialect-agnostic. A query with no
/// JSON-column filter emits identical SQL regardless of dialect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialect {
    Postgres,
    MySql,
    Sqlite,
    Mssql,
    Oracle,
}

/// Attempt the pushdown translation: `Some` only when every
/// construct in the query is in the verified-safe set. Anything
/// else — including everything `export` would merely annotate with
/// a divergence note — returns `None`, and the caller scans.
///
/// `dialect` enables JSON-column-path pushdown for that engine
/// (fixed-path string equality only); `None` keeps such filters
/// on the client-side graft.
pub fn pushdown(quarb: &str, dialect: Option<Dialect>) -> Option<Pushdown> {
    pushdown_explained(quarb, dialect).ok()
}

/// [`pushdown`], keeping the refusal: the error names the first
/// construct that kept the query on the scan path.
pub fn pushdown_explained(quarb: &str, dialect: Option<Dialect>) -> Result<Pushdown, SqlError> {
    planned(quarb, dialect, false)
}

/// [`pushdown_explained`] with a reference in a comparison of the
/// row step written as a semi-join ([`RefUse`]): the caller owes
/// [`Pushdown::resolve_refs`] before the statement is run.
pub fn pushdown_resolving(quarb: &str, dialect: Option<Dialect>) -> Result<Pushdown, SqlError> {
    planned(quarb, dialect, true)
}

/// The whole plan; `refs`: references are written for the caller to
/// resolve.
fn planned(quarb: &str, dialect: Option<Dialect>, refs: bool) -> Result<Pushdown, SqlError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| SqlError::Query(e.to_string()))?;
    refuse_groups(&arbor)?;
    let mut ex = Exporter::new(arbor, true, dialect, false);
    ex.refs_allowed = refs;
    let sql = ex.query()?;
    let order_table = if ex.aggregate && !ex.order.groups {
        None
    } else {
        // Rows come back in the driver's document order — the FROM
        // table's (driver-first correlation).
        Some(ex.from_table.clone())
    };
    // an every-witness JOIN multiplies rows by design: no uniqueness
    // to verify, the joined table's order to keep instead
    let join_left = if ex.join_every {
        None
    } else {
        ex.join_table.clone().map(|t| (t, ex.join_on_cols.clone()))
    };
    let order_then = if ex.join_every && !ex.aggregate {
        ex.join_table.clone()
    } else {
        None
    };
    let mut tables = vec![ex.from_table.clone()];
    tables.extend(ex.join_table.clone());
    // the plan's own sort: a null key last, the ties left to the
    // keys; reversed, every term turns
    let order_first = ex.order.sort.as_ref().map(|(e, desc)| {
        let nulls = if ex.order.reversed { " DESC" } else { "" };
        let dir = if *desc != ex.order.reversed {
            " DESC"
        } else {
            ""
        };
        format!("({e} IS NULL){nulls}, {e}{dir}")
    });
    // A sum's column is the driver's or, under the joined table's
    // name in the statement, the joined table's; the order the scan
    // adds in is the driver's key and, where every witness is bound,
    // the joined table's after it (a first witness is one row a
    // driver).
    let sums: Vec<FloatSum> = {
        let from = ex.from_table.clone();
        let joined: Option<(String, String)> = ex
            .join_table
            .clone()
            .map(|t| (t.clone(), ex.join_alias.clone().unwrap_or(t)));
        let mut order = vec![(from.clone(), from.clone())];
        if let (true, Some(j)) = (ex.join_every, joined.as_ref()) {
            order.push(j.clone());
        }
        ex.sums
            .iter()
            .map(|(mean, column, column_sql)| {
                let table = match (column_sql.rsplit_once('.'), joined.as_ref()) {
                    (Some((qual, _)), Some((t, name))) if qual == name => t.clone(),
                    _ => from.clone(),
                };
                FloatSum {
                    // (as `sql_agg` writes it: the text is found in
                    // the statement by a door that rewrites it)
                    text: match (*mean, ex.dialect) {
                        (true, Some(Dialect::Mssql)) => {
                            format!("AVG(CAST({column_sql} AS FLOAT))")
                        }
                        (true, _) => format!("AVG({column_sql})"),
                        (false, _) => format!("SUM({column_sql})"),
                    },
                    mean: *mean,
                    table,
                    column: column.clone(),
                    column_sql: column_sql.clone(),
                    order: order.clone(),
                }
            })
            .collect()
    };
    Ok(Pushdown {
        sql,
        sums,
        order_table,
        join_left,
        order_then_as: order_then.as_ref().and(ex.join_alias.clone()),
        order_then,
        order_first,
        order_desc: ex.order.reversed,
        order_groups: ex.order.groups,
        limit: ex.order.limit,
        record: ex.order.record,
        properties: ex.order.properties,
        keyed_by: ex.order.keyed_by.clone(),
        column_types: ex.column_types.clone(),
        tables,
        refs: std::mem::take(&mut ex.refs),
        text_fold: ex.text_fold.take(),
        text_unique: ex.text_unique.take(),
        fields: std::mem::take(&mut ex.fields),
    })
}

/// The names of a statement's columns as its select list writes
/// them ([`Pushdown::fields`]): the alias after `AS`, or the column of
/// a plain `table.column`. None at all where one item has no name of
/// its own (`*`, an expression with no alias).
fn field_names(select: &[String]) -> Vec<String> {
    let plain =
        |name: &str| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    let names: Option<Vec<String>> = select
        .iter()
        .map(|item| match item.rsplit_once(" AS ") {
            Some((_, alias)) => {
                let alias = alias.trim();
                let bare = alias
                    .strip_prefix('"')
                    .and_then(|a| a.strip_suffix('"'))
                    .map(|a| a.replace("\"\"", "\""));
                match bare {
                    Some(quoted) => Some(quoted),
                    None => plain(alias).then(|| alias.to_string()),
                }
            }
            None => {
                let column = item.rsplit_once('.').map_or(item.as_str(), |(_, c)| c);
                let table = item.rsplit_once('.').map_or("", |(t, _)| t);
                (plain(column) && (table.is_empty() || plain(table))).then(|| column.to_string())
            }
        })
        .collect();
    names.unwrap_or_default()
}

/// The dialect-specific SQL that extracts a JSON scalar at a
/// fixed object path, unquoted to text. `path` holds plain
/// object keys (identifier-safe, per `json_path`), so no
/// per-dialect path-escaping is needed. Each engine's operator
/// returns the value as text and yields NULL for an absent path
/// or a non-scalar — matching the graft, which excludes those
/// rows too.
fn json_extract(dialect: Dialect, qual: Option<&str>, col: &str, path: &[String]) -> String {
    let qcol = match qual {
        Some(q) => format!("{q}.{col}"),
        None => col.to_string(),
    };
    match dialect {
        // `#>>` takes a text-array path and returns text; the
        // `::jsonb` cast lets it work on json, jsonb, and
        // text-holding-JSON columns alike (an invalid-JSON row
        // errors, and the driver falls back to the scan).
        Dialect::Postgres => format!("({qcol}::jsonb #>> '{{{}}}')", path.join(",")),
        // JSON_UNQUOTE(JSON_EXTRACT(...)) is the `->>` shorthand
        // spelled out — portable across MySQL and MariaDB, where
        // the `->>` operator itself is not.
        Dialect::MySql => {
            format!("JSON_UNQUOTE(JSON_EXTRACT({qcol}, '$.{}'))", path.join("."))
        }
        Dialect::Sqlite => format!("json_extract({qcol}, '$.{}')", path.join(".")),
        // JSON_VALUE returns a scalar as text (lax mode: NULL on a
        // missing path or a non-scalar, no error).
        Dialect::Mssql | Dialect::Oracle => format!("JSON_VALUE({qcol}, '$.{}')", path.join(".")),
    }
}

/// The columns SQLite's `json_each` answers: inside a subquery over
/// it an unqualified name of these is its own.
const JSON_EACH_COLUMNS: &[&str] = &[
    "key", "value", "type", "atom", "id", "parent", "fullkey", "path", "json", "root",
];

/// Wrap a JSON-path condition in the dialect's validity guard,
/// where a cheap one exists. SQLite and MySQL error the whole
/// statement on one malformed-JSON row — which turned every
/// pushdown over a dirty table into a silent fallback scan — and
/// the graft excludes such rows anyway (no parse, no subtree), so
/// the guard is observationally identical. SQL Server gets ISJSON;
/// Oracle's JSON_VALUE is lax already; PostgreSQL has no guard
/// short of the ::jsonb cast itself (an invalid row errors and the
/// caller falls back to the scan).
fn json_valid_guard(dialect: Dialect, qual: Option<&str>, col: &str, cond: String) -> String {
    let qcol = match qual {
        Some(q) => format!("{q}.{col}"),
        None => col.to_string(),
    };
    match dialect {
        Dialect::Sqlite => format!("(json_valid({qcol}) AND {cond})"),
        Dialect::MySql => format!("(JSON_VALID({qcol}) AND {cond})"),
        Dialect::Mssql => format!("(ISJSON({qcol}) = 1 AND {cond})"),
        Dialect::Postgres | Dialect::Oracle => format!("({cond})"),
    }
}

/// The dialect's JSON type probe at a fixed path — non-NULL iff
/// the path exists. A JSON `null` value reports its type ('null'),
/// so existence still sees it, matching the graft, where a
/// null-valued key is a node. Only the dialects with a native
/// probe participate.
fn json_type_probe(
    dialect: Dialect,
    qual: Option<&str>,
    col: &str,
    path: &[String],
) -> Option<String> {
    let qcol = match qual {
        Some(q) => format!("{q}.{col}"),
        None => col.to_string(),
    };
    match dialect {
        Dialect::Sqlite => Some(format!("json_type({qcol}, '$.{}')", path.join("."))),
        Dialect::Postgres => Some(format!(
            "jsonb_typeof({qcol}::jsonb #> '{{{}}}')",
            path.join(",")
        )),
        Dialect::MySql | Dialect::Mssql | Dialect::Oracle => None,
    }
}

/// The two questions a front end asks of its source before a plan
/// that tests a JSON key as a property runs
/// ([`ColumnTypes::json_keys`]), each a statement of one row at most:
/// whether any row has the key, and whether any row has the node the
/// key is read on (the cell's own value for a key of the column, the
/// value at the path before the key otherwise). A row answers yes.
///
/// `narrowed` is a condition on the same table that the plan's rows
/// keep (the prefilter of the query's other conditions), so that
/// neither question reads more of the table than the plan would, and
/// a key that only other rows have is not taken for one of the
/// plan's.
///
/// `None` for a dialect whose form is not verified live: SQLite's is.
pub fn json_key_questions(
    dialect: Dialect,
    table: &str,
    column: &str,
    path: &[String],
    narrowed: Option<&str>,
) -> Option<(String, String)> {
    if dialect != Dialect::Sqlite {
        return None;
    }
    let (_, owner) = path.split_last()?;
    let narrowed = narrowed.map(|w| format!("({w}) AND ")).unwrap_or_default();
    // the column under the table's name, as a plan writes it
    // ([`Exporter::own`]), and the table as SQLite's fetch writes
    // it: a table whose name is no plain word (`order`) is asked as
    // any other. (The bare name was a statement SQLite refused, a
    // refusal was taken for a yes, and the prefilter ran where no
    // row has the key, with no word of the name.)
    let table = TableQuoting::Double.name(table);
    let table = table.as_str();
    let there = |path: &[String]| {
        json_type_probe(dialect, Some(table), column, path).map(|probe| {
            json_valid_guard(dialect, Some(table), column, format!("{probe} IS NOT NULL"))
        })
    };
    let key = there(path)?;
    let node = if owner.is_empty() {
        format!("json_valid({table}.{column})")
    } else {
        there(owner)?
    };
    let asked = |cond: String| format!("SELECT 1 FROM {table} WHERE {narrowed}{cond} LIMIT 1");
    Some((asked(key), asked(node)))
}

/// The question a front end asks of its source before a plan over
/// a column that a step reads as JSON by its own word runs
/// ([`ColumnTypes::json_asserted`]), a statement of one row at most:
/// whether any row holds a text in the column that is not written
/// in JSON. A row answers yes. What is no text is not asked: a
/// number and a blob are told of by nothing, and a NULL has no
/// node.
///
/// `narrowed` is a condition on the same table that the plan's rows
/// keep, as in [`json_key_questions`]: the scan tells of the texts
/// of the rows it reads, and of no others.
///
/// `None` for a dialect whose form is not verified live: SQLite's is.
pub fn json_text_question(
    dialect: Dialect,
    table: &str,
    column: &str,
    narrowed: Option<&str>,
) -> Option<String> {
    if dialect != Dialect::Sqlite {
        return None;
    }
    let narrowed = narrowed.map(|w| format!("({w}) AND ")).unwrap_or_default();
    let table = TableQuoting::Double.name(table);
    Some(format!(
        "SELECT 1 FROM {table} WHERE {narrowed}typeof({table}.{column}) = 'text' AND NOT \
         json_valid({table}.{column}) LIMIT 1"
    ))
}

/// The literals no match of `pattern` can do without: each is a
/// substring of every text the regex matches. Read from the regex
/// crate's own parse (the engine compiles with its defaults): a
/// literal of a concatenation, of a group, of a repetition that
/// runs at least once. An alternation, a class (a letter under
/// `(?i)` is one) and an optional part promise nothing.
pub(crate) fn required_literals(pattern: &str) -> Vec<String> {
    use regex_syntax::hir::{Hir, HirKind};
    fn walk(h: &Hir, out: &mut Vec<String>) {
        match h.kind() {
            HirKind::Literal(lit) => {
                if let Ok(s) = std::str::from_utf8(&lit.0)
                    && !s.is_empty()
                    && !out.iter().any(|o| o == s)
                {
                    out.push(s.to_string());
                }
            }
            HirKind::Capture(c) => walk(&c.sub, out),
            HirKind::Concat(parts) => parts.iter().for_each(|p| walk(p, out)),
            HirKind::Repetition(r) if r.min >= 1 => walk(&r.sub, out),
            _ => {}
        }
    }
    let Ok(hir) = regex_syntax::parse(pattern) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk(&hir, &mut out);
    out
}

/// "`l` holds `lit`", as a filter that keeps every row whose text
/// holds the literal by bytes and case, and may keep more (the
/// engine runs the regex over what is fetched):
/// - SQLite's `instr` is exactly that test;
/// - PostgreSQL's `LIKE` is case-sensitive there;
/// - MySQL's `instr` follows the column's collation, which folds
///   case and accents by default: it keeps every text that holds
///   the literal exactly, and some that hold it in another case;
/// - under no dialect (the doors of DuckDB, BigQuery and Athena)
///   `strpos`, which the three have, by characters and case.
///
/// `None` for SQL Server and Oracle, and for a literal a SQL string
/// would not carry as written on every server (a quote, a
/// backslash, a control character).
fn contains_sql(dialect: Option<Dialect>, l: &str, lit: &str) -> Option<String> {
    if lit
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == '\'')
    {
        return None;
    }
    match dialect {
        Some(Dialect::Sqlite | Dialect::MySql) => Some(format!("instr({l}, '{lit}') > 0")),
        Some(Dialect::Postgres) => {
            let pat = lit.replace('%', "\\%").replace('_', "\\_");
            Some(format!("{l} LIKE '%{pat}%' ESCAPE '\\'"))
        }
        None => Some(format!("strpos({l}, '{lit}') > 0")),
        Some(Dialect::Mssql | Dialect::Oracle) => None,
    }
}

/// Flip a comparison for a swapped operand order (`lit OP path` →
/// `path OP' lit`).
fn flip_op(op: &str) -> String {
    match op {
        "<" => ">".into(),
        "<=" => ">=".into(),
        ">" => "<".into(),
        ">=" => "<=".into(),
        other => other.into(),
    }
}

/// SQL keywords that must not appear as a bare identifier or `AS`
/// alias — quoting them portably differs by dialect, so strict
/// mode refuses and export mode quotes with double quotes plus a
/// note.
const SQL_KEYWORDS: &[&str] = &[
    "all",
    "and",
    "as",
    "asc",
    "by",
    "case",
    "cross",
    "desc",
    "distinct",
    "else",
    "end",
    "except",
    "exists",
    "from",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "intersect",
    "into",
    "is",
    "join",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "offset",
    "on",
    "or",
    "order",
    "outer",
    "right",
    "select",
    "set",
    "table",
    "then",
    "union",
    "unique",
    "update",
    "using",
    "values",
    "when",
    "where",
];

/// A bare SQL identifier, portable across the target dialects: a
/// letter or underscore, then letters, digits, and underscores,
/// and not a reserved word.
fn is_plain_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !SQL_KEYWORDS.contains(&name.to_ascii_lowercase().as_str())
}

/// The core fields that tell a node's place: its ordinal among its
/// siblings and how many they are, the number of nodes under it, and
/// the numbers the adapter gave it and its ancestors, which follow
/// the order of the fetch. Beside a prefilter each answers among
/// the rows that were fetched (`/t/*[::n > 3] | :index` was 1, 2, 3
/// where the scan answers 1, 3, 6; a cell's `:parent-index`, a row's
/// `:id` the same way), so a query that reads one is not
/// prefiltered. The fields of a node's own content (`:name`, `:path`,
/// `:kind`, `:props`, `:depth`) are the same under both.
const FIELDS_OF_PLACE: &[&str] = &[
    "index",
    "n-siblings",
    "n-children",
    "n-descendants",
    "is-first-child",
    "is-last-child",
    "index-path",
    "parent-index",
    "id",
    "parent-id",
    "id-path",
];

/// A plain object key of a path into a column: a letter or an
/// underscore, then letters, digits and underscores. No array
/// index, and no character that would need a dialect's path
/// escaping.
fn plain_key(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The SELECT under construction.
#[derive(Default, Clone)]
struct Select {
    select: Vec<String>,
    distinct: bool,
    from: String,
    join: Option<(String, String)>, // (table, ON condition)
    /// The join keeps every FROM row (`<=>?`, the outer
    /// correlation): a LEFT JOIN.
    join_outer: bool,
    wheres: Vec<String>,
    group_by: Option<String>,
    having: Option<String>,
    order_by: Option<(String, bool)>, // (expr, desc)
    limit: Option<String>,
}

impl Select {
    fn render(&self) -> String {
        let mut out = String::from("SELECT ");
        if self.distinct {
            out.push_str("DISTINCT ");
        }
        if self.select.is_empty() {
            out.push('*');
        } else {
            out.push_str(&self.select.join(", "));
        }
        out.push_str(&format!(" FROM {}", self.from));
        if let Some((t, on)) = &self.join {
            let kind = if self.join_outer { "LEFT JOIN" } else { "JOIN" };
            out.push_str(&format!(" {kind} {t} ON {on}"));
        }
        if !self.wheres.is_empty() {
            out.push_str(&format!(" WHERE {}", self.wheres.join(" AND ")));
        }
        if let Some(g) = &self.group_by {
            out.push_str(&format!(" GROUP BY {g}"));
        }
        if let Some(h) = &self.having {
            out.push_str(&format!(" HAVING {h}"));
        }
        if let Some((e, desc)) = &self.order_by {
            out.push_str(&format!(" ORDER BY {e}"));
            if *desc {
                out.push_str(" DESC");
            }
        }
        if let Some(n) = &self.limit {
            out.push_str(&format!(" LIMIT {n}"));
        }
        out
    }
}

/// A partial-pushdown plan: the leading row predicates as a WHERE
/// clause for `table`'s fetch. The caller runs the *original* query
/// against the filtered adapter — the engine re-applies the pushed
/// predicates (a no-op on pre-filtered rows), so no rewriting.
pub struct Partial {
    pub table: String,
    /// The conditions, each column under the table's name
    /// ([`TableQuoting::name`]): `t.n > 3`.
    pub where_sql: String,
    /// As [`Pushdown::column_types`]: the prefilter keeps every row
    /// the scan would only where these assumptions hold.
    pub column_types: ColumnTypes,
    /// The rows a `top` or `bottom` at the head of the pipeline
    /// keeps, where the plan was asked for them
    /// ([`top_rows_pushdown`]).
    pub top: Option<TopRows>,
    /// The rows a cut of the first or the last keeps of the rows the
    /// conditions keep, where the plan was asked for them
    /// ([`top_rows_pushdown`]).
    pub head: Option<HeadRows>,
    /// The references the condition follows, where the plan was
    /// asked to write them ([`partial_pushdown_resolving`]): the
    /// condition is no statement's until [`Partial::resolve_refs`]
    /// has written their far tables in.
    pub refs: Vec<RefUse>,
    /// The far tables of the references, once they are written in.
    pub far_tables: Vec<String>,
}

/// A reference a plan's condition follows to another table
/// (`SQL-OPTIMIZATION.md`, section 7, item 5): `::fk-->::col` in a
/// comparison of the row step, written as a semi-join,
///
/// ```text
/// EXISTS (SELECT 1 FROM far quarb_r1
///         WHERE quarb_r1.key = near.fk AND quarb_r1.col = 'x')
/// ```
///
/// A row whose reference is null, or lands on no row, fails every
/// comparison as it does in the engine, the `!=` among them, and a
/// negation stands outside the EXISTS. Which table and key the
/// column refers to is the schema's to say, and the plan is written
/// before a catalog is read: the statement holds a place for the
/// two names until [`Pushdown::resolve_refs`] writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefUse {
    /// The table the reference is read from, as the query names it.
    pub table: String,
    /// The column that refers.
    pub column: String,
    /// The reference's number in the statement.
    slot: usize,
}

/// The place a statement holds for the far table of a reference
/// (`T`) and for the key the reference lands on (`K`).
fn ref_place(kind: char, slot: usize) -> String {
    format!("\u{1}{kind}{slot}\u{1}")
}

/// A statement with its references' far tables and keys written in,
/// and the far tables; or the table and the column of the first
/// reference that has no one target, or whose target's name is none
/// the statement writes bare. `target` answers the far table and the
/// key column a column of a table refers to. The two key columns are
/// held to numbers ([`ColumnTypes::numeric`]): the engine follows a
/// reference by the key's value, and a text key would be compared
/// under the database's collation.
fn refs_written(
    sql: &str,
    refs: &[RefUse],
    dialect: Option<Dialect>,
    types: &mut ColumnTypes,
    target: &dyn Fn(&str, &str) -> Option<(String, String)>,
) -> Result<(String, Vec<String>), (String, String)> {
    let bare = |name: &str| {
        let folds = matches!(dialect, Some(Dialect::Postgres))
            && name.chars().any(|c| c.is_ascii_uppercase());
        (is_plain_ident(name) && !folds).then(|| name.to_string())
    };
    let mut sql = sql.to_string();
    let mut far_tables = Vec::new();
    for r in refs {
        let unnamed = || (r.table.clone(), r.column.clone());
        let (far, key) = target(&r.table, &r.column).ok_or_else(unnamed)?;
        let (far_sql, key_sql) = bare(&far).zip(bare(&key)).ok_or_else(unnamed)?;
        sql = sql
            .replace(&ref_place('T', r.slot), &far_sql)
            .replace(&ref_place('K', r.slot), &key_sql);
        for column in [r.column.as_str(), key.as_str()] {
            for list in [&mut types.numeric, &mut types.named] {
                if !list.iter().any(|c| c == column) {
                    list.push(column.to_string());
                }
            }
        }
        if !far_tables.contains(&far) {
            far_tables.push(far);
        }
    }
    Ok((sql, far_tables))
}

impl Pushdown {
    /// Write the far table and key of each reference into the
    /// statement ([`RefUse`]), by what `target` says a column of a
    /// table refers to. Where one has no target the statement can
    /// name, its table and column: the plan is then not to be run.
    /// The far tables join [`Pushdown::tables`], so that the catalog
    /// is asked of their columns too.
    pub fn resolve_refs(
        &mut self,
        dialect: Option<Dialect>,
        target: &dyn Fn(&str, &str) -> Option<(String, String)>,
    ) -> Result<(), (String, String)> {
        let (sql, far) = refs_written(
            &self.sql,
            &self.refs,
            dialect,
            &mut self.column_types,
            target,
        )?;
        self.sql = sql;
        for table in far {
            if !self.tables.contains(&table) {
                self.tables.push(table);
            }
        }
        self.refs.clear();
        Ok(())
    }
}

impl Partial {
    /// [`Pushdown::resolve_refs`] for a prefilter's condition; the
    /// far tables are listed in [`Partial::far_tables`].
    pub fn resolve_refs(
        &mut self,
        dialect: Option<Dialect>,
        target: &dyn Fn(&str, &str) -> Option<(String, String)>,
    ) -> Result<(), (String, String)> {
        let (sql, far) = refs_written(
            &self.where_sql,
            &self.refs,
            dialect,
            &mut self.column_types,
            target,
        )?;
        self.where_sql = sql;
        self.far_tables = far;
        self.refs.clear();
        Ok(())
    }
}

/// The first or the last k of the rows a row step's conditions keep,
/// in the table's order (`SQL-OPTIMIZATION.md`, section 7, item 4,
/// "the limit beside a pushed filter"): `/t/*[cond] @| [..k]`,
/// `@| first(k)`, the step's own `[cond][..k]`, and the same of the
/// last, `@| [-k..]`, `@| last(k)`, `[cond][-k..]`. The prefilter
/// sent the conditions and no limit, so every row they keep was
/// read for the k the query takes: 50,000 rows for 5, 0.20 s and
/// 163 MB where the statement with its limit is 0.01 s. The door
/// writes the condition with the table's key ([`head_rows_where`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadRows {
    /// The table as the conditions write it before a column.
    pub from: String,
    /// How many rows are kept.
    pub limit: u64,
    /// The last k and not the first.
    pub last: bool,
}

/// The rows `@| top(k; ::n)` or `@| bottom(k; ::n)` keeps of the
/// table, for a prefilter that fetches those rows alone
/// (`SQL-OPTIMIZATION.md`, section 7, item 3). The command answers
/// rows, so no statement can answer for it, and the table was read
/// whole and sorted by the engine: 7 s and 2.2 GB over a million
/// rows, where the same command with a column read after it is one
/// statement of 0.1 s. The door writes the condition with the
/// table's key ([`top_rows_where`]): the rows whose key is among the
/// first k by the plan's order. The engine then runs the query over
/// those rows, and its own `top` keeps and orders them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopRows {
    /// The table as the conditions write it before a column.
    pub from: String,
    /// The column the command orders by, as the query names it.
    pub column: String,
    /// The same column as the conditions write one: `events.amount`.
    pub key_sql: String,
    /// Whether the row step's conditions take the column for a
    /// number too. Where they do not, the one place the statement
    /// reads it as a number is its order, which
    /// [`top_rows_where`] keeps a nan out of.
    pub compared: bool,
    /// `top`, and a sort under `--desc`: the greatest first.
    pub desc: bool,
    /// How many rows are kept.
    pub limit: u64,
    /// A sorted prefix, `@| sort_by(::n) @| [..k]`: a row whose key
    /// is null is kept and stands last, and one whose key is nan
    /// before it, after every number. `top` and `bottom` pass over
    /// both.
    pub nulls_last: bool,
}

/// The prefilter for a `top` or `bottom` that answers rows: `Ok`
/// where the pipeline opens with one over the rows of `/table/*`,
/// by one column of the table, and every condition of the row step
/// is one the database takes exactly. The partial plan's gates hold
/// as for any prefilter; its conditions may be none
/// ([`Partial::where_sql`] empty). A condition the database would
/// take as a superset is refused here: the first k of more rows are
/// not the first k of the rows the query keeps.
pub fn top_rows_pushdown(
    quarb: &str,
    dialect: Option<Dialect>,
    keyed_steps: bool,
    quoting: TableQuoting,
) -> Result<Partial, SqlError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| SqlError::Query(e.to_string()))?;
    refuse_groups(&arbor)?;
    let mut ex = Exporter::new(arbor, true, dialect, keyed_steps);
    ex.partial(quoting, true)
}

/// The condition that keeps the rows of [`Partial::top`]: the
/// table's key among the first k keys by the plan's order, under the
/// plan's own conditions. `key` is the table's key column as the
/// door's statements write it, quoted. The order is the command's:
/// the rows whose key is a number, by the key descending or
/// ascending, the ties in the table's order, which is its key's.
/// `is_nan` is the database's test that a float is no number, with
/// `{}` for the column, where the column may hold one: the command
/// passes over such a key as over a null, and a database that keeps
/// one orders it above every number (PostgreSQL answered the row of
/// a nan first for `top`).
///
/// Each dialect has its own word for the first k rows of a
/// subquery ([`first_keys`]).
pub fn top_rows_where(
    dialect: Option<Dialect>,
    partial: &Partial,
    key: &str,
    is_nan: Option<&str>,
) -> Option<String> {
    let top = partial.top.as_ref()?;
    let (from, k, column) = (&top.from, top.limit, &top.key_sql);
    let dir = if top.desc { " DESC" } else { "" };
    let nan = is_nan.map(|test| test.replace("{}", column));
    let (conds, by) = if top.nulls_last {
        // a sort's order: the numbers, a nan, a null, whichever way
        // the numbers run
        let by = match (&nan, dialect) {
            (Some(nan), _) => format!(
                "CASE WHEN {column} IS NULL THEN 2 WHEN {nan} THEN 1 ELSE 0 END, {column}{dir}"
            ),
            (None, Some(Dialect::Postgres | Dialect::Oracle | Dialect::Sqlite)) => {
                format!("{column}{dir} NULLS LAST")
            }
            (None, Some(Dialect::Mssql)) => {
                format!("CASE WHEN {column} IS NULL THEN 1 ELSE 0 END, {column}{dir}")
            }
            (None, _) => format!("({column} IS NULL), {column}{dir}"),
        };
        (partial.where_sql.clone(), by)
    } else {
        let mut conds = if partial.where_sql.is_empty() {
            format!("{column} IS NOT NULL")
        } else {
            format!("{} AND {column} IS NOT NULL", partial.where_sql)
        };
        if let Some(nan) = &nan {
            conds.push_str(&format!(" AND NOT ({nan})"));
        }
        (conds, format!("{column}{dir}"))
    };
    let filter = if conds.is_empty() {
        String::new()
    } else {
        format!(" WHERE {conds}")
    };
    let order = format!("{by}, {from}.{key}");
    let keys = first_keys(dialect, from, key, &filter, &order, k);
    Some(format!("{from}.{key} IN ({keys})"))
}

/// The condition that keeps the rows of [`Partial::head`]: the
/// table's key among the first k keys, or the last k, of the rows
/// the plan's conditions keep. `key` is the table's key column as
/// the door's statements write it, quoted: the table's order is its
/// key's, whatever the key's type, since the same database orders
/// the whole read by it.
pub fn head_rows_where(dialect: Option<Dialect>, partial: &Partial, key: &str) -> Option<String> {
    let head = partial.head.as_ref()?;
    let (from, k) = (&head.from, head.limit);
    let dir = if head.last { " DESC" } else { "" };
    let filter = if partial.where_sql.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", partial.where_sql)
    };
    let order = format!("{from}.{key}{dir}");
    let keys = first_keys(dialect, from, key, &filter, &order, k);
    Some(format!("{from}.{key} IN ({keys})"))
}

/// The statement of a table's first k keys under a filter and an
/// order, in each dialect's own words for the first rows of a
/// subquery. MySQL takes no limit in an `IN` subquery, and reads it
/// through a derived table.
fn first_keys(
    dialect: Option<Dialect>,
    from: &str,
    key: &str,
    filter: &str,
    order: &str,
    k: u64,
) -> String {
    match dialect {
        Some(Dialect::Mssql) => {
            format!("SELECT TOP ({k}) {from}.{key} FROM {from}{filter} ORDER BY {order}")
        }
        Some(Dialect::Oracle) => format!(
            "SELECT {from}.{key} FROM {from}{filter} ORDER BY {order} FETCH FIRST {k} ROWS ONLY"
        ),
        Some(Dialect::MySql) => format!(
            "SELECT quarb_top.k FROM (SELECT {from}.{key} AS k FROM {from}{filter} \
             ORDER BY {order} LIMIT {k}) AS quarb_top"
        ),
        _ => format!("SELECT {from}.{key} FROM {from}{filter} ORDER BY {order} LIMIT {k}"),
    }
}

/// Attempt a partial pushdown: `Some` when the query's leading row
/// predicates translate strictly and the rest of the query provably
/// cannot observe the filtering. The gates, each with its reason:
/// a single `/table/*` branch with no correlations (other shapes
/// address other data); only the *leading* run of conditional
/// predicates pushes (an ordinal predicate before a conditional
/// one sees unfiltered rows on the scan path); the table's name
/// appears exactly once among the query's steps (a second reach —
/// `^`-anchored subcontexts, self-references — would see the
/// filtered subset); no crosslink or resolution axes anywhere
/// (backlinks and reverse resolution into the table would too);
/// and no `:` / `:::` metadata anywhere (a filtered `:::n-rows`
/// would lie).
pub fn partial_pushdown(quarb: &str, dialect: Option<Dialect>) -> Option<Partial> {
    partial_pushdown_explained(quarb, dialect).ok()
}

/// [`partial_pushdown`], keeping the refusal reason. `dialect`
/// enables the JSON-column prefilters — the strict fixed-path
/// string equality, plus the relaxed superset forms (numeric
/// comparisons, existence) that are safe here and only here,
/// because the caller re-runs the original query over the
/// fetched subset.
pub fn partial_pushdown_explained(
    quarb: &str,
    dialect: Option<Dialect>,
) -> Result<Partial, SqlError> {
    partial_pushdown_with(quarb, dialect, false, TableQuoting::default())
}

/// [`partial_pushdown_explained`] for an adapter that reads steps by
/// key and filters only the table's listing
/// (`RelationalModel::with_filtered_listing`): crosslinks and
/// resolutions no longer refuse the prefilter, since a step into the
/// filtered table reads its row unfiltered. What still refuses: a
/// second navigation into the table, and a `<--` or `=>` scope that
/// could list it.
pub fn partial_pushdown_keyed(quarb: &str, dialect: Option<Dialect>) -> Result<Partial, SqlError> {
    partial_pushdown_with(quarb, dialect, true, TableQuoting::default())
}

/// [`partial_pushdown_explained`], or [`partial_pushdown_keyed`]
/// where `keyed_steps`, with the name the condition's columns are
/// written under ([`Partial::where_sql`]): the table's, as the
/// door's own fetch writes it in its FROM (`quoting`).
pub fn partial_pushdown_under(
    quarb: &str,
    dialect: Option<Dialect>,
    keyed_steps: bool,
    quoting: TableQuoting,
) -> Result<Partial, SqlError> {
    partial_pushdown_with(quarb, dialect, keyed_steps, quoting)
}

/// [`partial_pushdown_under`] with a reference in a leading
/// comparison written as a semi-join ([`RefUse`]): the caller owes
/// [`Partial::resolve_refs`] before the condition is sent.
pub fn partial_pushdown_resolving(
    quarb: &str,
    dialect: Option<Dialect>,
    keyed_steps: bool,
    quoting: TableQuoting,
) -> Result<Partial, SqlError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| SqlError::Query(e.to_string()))?;
    refuse_groups(&arbor)?;
    let mut ex = Exporter::new(arbor, true, dialect, keyed_steps);
    ex.refs_allowed = true;
    ex.partial(quoting, false)
}

/// How a door's fetch writes a table's name in its FROM, and so the
/// name a prefilter's condition may write the table's columns under.
/// A plain name stands bare where the database reads the bare word
/// as it reads the quoted one, and is quoted as the fetch quotes it
/// everywhere else: under a bare `Books` PostgreSQL looks for
/// `books`, and the condition would name a table the FROM does not
/// have.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TableQuoting {
    /// Double quotes, and a bare name is the quoted one whatever its
    /// case (SQLite, DuckDB, Athena). Oracle's door too: the server
    /// reads a bare name in upper case, and the arbor lists a name it
    /// folded in lower case (the user's ruling of 2026-12-19, L45),
    /// so the bare name is the one meant; a name that was written in
    /// quotes there is in no plan's catalog, and none is written.
    #[default]
    Double,
    /// Double quotes, and a bare name is read in lower case
    /// (PostgreSQL).
    DoubleLower,
    /// Backticks, and a bare name keeps its case (MySQL, BigQuery).
    Backtick,
    /// Square brackets, and a bare name keeps its case (SQL Server).
    Bracket,
}

impl TableQuoting {
    /// The table's name as a condition writes it before a column.
    pub fn name(self, table: &str) -> String {
        let bare = is_plain_ident(table)
            && match self {
                TableQuoting::DoubleLower => !table.chars().any(|c| c.is_ascii_uppercase()),
                TableQuoting::Double | TableQuoting::Backtick | TableQuoting::Bracket => true,
            };
        if bare {
            return table.to_string();
        }
        match self {
            TableQuoting::Double | TableQuoting::DoubleLower => {
                format!("\"{}\"", table.replace('"', "\"\""))
            }
            TableQuoting::Backtick => format!("`{}`", table.replace('`', "``")),
            TableQuoting::Bracket => format!("[{}]", table.replace(']', "]]")),
        }
    }
}

fn partial_pushdown_with(
    quarb: &str,
    dialect: Option<Dialect>,
    keyed_steps: bool,
    quoting: TableQuoting,
) -> Result<Partial, SqlError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| SqlError::Query(e.to_string()))?;
    refuse_groups(&arbor)?;
    let mut ex = Exporter::new(arbor, true, dialect, keyed_steps);
    ex.partial(quoting, false)
}

/// Refuse a query carrying path-pattern groups: neither the SQL
/// translation nor the pushdown safe set covers them, and the shape
/// checks below count only `step` children — an unguarded group
/// would silently vanish from the translation. Refused queries fall
/// back to the scan path, which evaluates groups correctly.
fn refuse_groups(arbor: &QueryArbor) -> Result<(), SqlError> {
    let mut stack = vec![arbor.root()];
    while let Some(n) = stack.pop() {
        if arbor.name(n).as_deref() == Some("group") {
            return Err(not_pushed(
                Refusal::Walk,
                "path patterns (groups and quantifiers)".into(),
            ));
        }
        stack.extend(arbor.children(n));
    }
    Ok(())
}

/// What stands in the thread after a command of the pipeline: the
/// topic's shape (the review of 2026-11-23, adapters R1). Each
/// command names the shapes it takes and is refused in any other, so
/// the scan answers. (The shape was spread over the select list, a
/// pending column, a grouped triple and two flags, and a command met
/// where it had no plan wrote SQL all the same: a reducer after a
/// record reduced the column read before the record, a key pushed
/// after a reducer grouped the rows again, and a reducer, a push or
/// a filter on `$_` after `%.` rewrote the fold.)
enum Topic {
    /// The rows the path selected, each a node.
    Rows,
    /// A value read on each row.
    Column(Read),
    /// A record of each row: `| %(…)`, or the row's own, `| %`. (In
    /// the shown translation a column made distinct stands so too:
    /// the select list holds it.)
    Record,
    /// One value of all the rows: a reducer's.
    Reduced,
    /// One value of each group: a fold's.
    Fold(Fold),
    /// The fold's record, `| %.`.
    FoldRecord(Fold),
    /// A fold's record of several fields, `@|{.k} %($.k; n = count;
    /// t = sum(--of=::col))`: the plan's last word. A command after
    /// it is the engine's.
    Sealed,
}

impl Topic {
    /// The thread stands on a row: no reducer and no fold before.
    fn on_rows(&self) -> bool {
        matches!(self, Topic::Rows | Topic::Column(_) | Topic::Record)
    }

    /// A fold stands before: one value of each group, or its record.
    fn folded(&self) -> bool {
        matches!(self, Topic::Fold(_) | Topic::FoldRecord(_) | Topic::Sealed)
    }

    /// The plan has said its last word.
    fn sealed(&self) -> bool {
        matches!(self, Topic::Sealed)
    }

    /// The value read on each row, taken for a reducer; the topic is
    /// `then` from here.
    fn take_read(&mut self, then: Topic) -> Option<Read> {
        match std::mem::replace(self, then) {
            Topic::Column(read) => Some(read),
            _ => None,
        }
    }
}

/// A value read on each row (`| ::col`, or the path's own
/// projection) that feeds an aggregate or is the answer.
struct Read {
    sql: String,
    /// The column it names, where it is one.
    name: Option<String>,
    /// The value is the thread's topic, in value mode: a bare
    /// projection read after it is null where it is (spec:
    /// Projectors, "a read on a null topic later in a pipeline is
    /// null"). A record is never null, and a push returns the thread
    /// to navigation mode, where the read is the node's.
    live: bool,
    /// The value is such a read, said row by row in the statement:
    /// no plain column for a reducer's plan.
    under_null: bool,
}

/// A fold (`@|{.k} agg`): the GROUP BY key, the aggregate, the name
/// the aggregate was pushed under (its own SQL until a push names
/// it), and the regula the fold went by, the name its key has in the
/// record `%.` answers.
struct Fold {
    key: String,
    agg: String,
    alias: String,
    reg: String,
}

/// A pushed key awaiting its fold (`| .k(::k)`): the regula's name,
/// the key as SQL, and the column it is where it is one plain column.
struct Key {
    reg: String,
    sql: String,
    column: Option<String>,
}

/// The pipeline as it is consumed: the topic's shape and the key a
/// fold will go by.
struct Pipe<'j> {
    /// Over a join, the driver's name in the statement and the
    /// joined side's.
    join: Option<(&'j str, &'j str)>,
    topic: Topic,
    key: Option<Key>,
}

impl<'j> Pipe<'j> {
    /// The qualifier of the driver's columns, over a join.
    fn qual(&self) -> Option<&'j str> {
        self.join.map(|(l, _)| l)
    }

    /// A key pushed for a fold: the thread is in navigation mode
    /// again, and a value read before it stays the reducer's.
    fn push_key(&mut self, key: Key) {
        self.key = Some(key);
        if let Topic::Column(read) = &mut self.topic {
            read.live = false;
        }
    }
}

/// The order a strict plan asks its driver for ([`Pushdown`]'s
/// `order_first`, `order_desc`, `order_groups`, `limit`).
#[derive(Default)]
struct PlanOrder {
    /// `sort_by(::n)`: the key as SQL, and whether `--desc`.
    sort: Option<(String, bool)>,
    /// `@| reverse`.
    reversed: bool,
    /// `@| [..n]`.
    limit: Option<u64>,
    /// A fold by one key.
    groups: bool,
    /// The numeric column the plan sorts, folds or counts distinct
    /// by, and the word of the construct.
    keyed_by: Option<(Refusal, String)>,
    /// The rows are records the query built.
    record: bool,
    /// The records are the rows' own properties (`| %`): a NULL
    /// cell is left out of its row's record.
    properties: bool,
}

struct Exporter {
    arbor: QueryArbor,
    /// Whether a reference in a comparison is written as a semi-join
    /// for the caller to resolve ([`RefUse`]); refused otherwise.
    refs_allowed: bool,
    /// The references written so far.
    refs: Vec<RefUse>,
    /// The reference operand being read as a column of its far
    /// table, with the name the far table stands under.
    reference: Option<(NodeId, String)>,
    /// The table a prefilter's conditions are written for.
    near: Option<String>,
    notes: Vec<String>,
    /// `--lenient`, in the shown translation: write the nearest form
    /// and warn.
    lenient: bool,
    warnings: Vec<String>,
    /// Pushdown mode: refuse every construct whose SQL semantics
    /// are not provably identical to Quarb's (LIKE case folding,
    /// truthiness, group/distinct/sort ordering).
    strict: bool,
    /// The target dialect for JSON-column-path pushdown; `None`
    /// leaves such filters on the client-side graft.
    dialect: Option<Dialect>,
    from_table: String,
    join_on_cols: Vec<String>,
    join_table: Option<String>,
    /// The correlation is `<=>*`: every witness, the SQL JOIN itself.
    join_every: bool,
    /// What the comparisons assume of column types (see
    /// [`Pushdown::column_types`]).
    column_types: ColumnTypes,
    from_sql: String,
    /// In a strict plan over one table, the name every column of the
    /// table is written under: the table's own, in a statement and
    /// in a prefilter's condition. A database reads a bare word its
    /// own way where the word is one of its values that take no
    /// parentheses (`current_date`, `user`, `sysdate`), and a column
    /// of that name was the clock to it: `SELECT current_date FROM
    /// log` answered today's date for every row. Under the table's
    /// name the word is the column, or the statement fails and the
    /// query scans (the review of 2026-12-17, bridges B-P1). `None`
    /// over a join, whose columns are written under a side's name
    /// as they always were, and in the export, which prints a
    /// statement for a reader.
    own: Option<String>,
    join_sql: Option<String>,
    in_on: bool,
    /// The ordering a negated ordering is being written as: `<` for
    /// `!<`, while the comparison beneath the negation is written.
    ordering_of: Option<&'static str>,
    /// The order of a strict plan, for its driver.
    order: PlanOrder,
    aggregate: bool,
    /// The adapter reads steps by key (the pushed-down WHERE filters
    /// the table's listing only), so crosslinks and resolutions are
    /// safe beside the prefilter.
    keyed_steps: bool,
    /// The names the driver's rows are marked under (`/tracks/* .t`)
    /// and the names the joined expression marks its witness under
    /// (`<=> /albums/*[…] .al`): `$$.t::col` is the FROM table's
    /// column, `$$.al::col` the joined table's.
    from_marks: Vec<String>,
    join_marks: Vec<String>,
    /// The joined table's name in the statement where it is not its
    /// own: the alias of a table joined to itself.
    join_alias: Option<String>,
    /// The sums and means over a column the plan writes: the mean
    /// flag, the column's name, the column as the statement writes
    /// it. See [`FloatSum`].
    sums: Vec<(bool, String, String)>,
    /// How many constructs took each column for numeric: a fold's
    /// key that the fold alone took so may be a text
    /// ([`TextFold`]).
    numeric_uses: std::collections::HashMap<String, usize>,
    /// The fold's statement for a key that is no numeric column.
    text_fold: Option<TextFold>,
    /// The distinct count's column where the count alone took it for
    /// numeric ([`Pushdown::text_unique`]).
    text_unique: Option<String>,
    /// The names of the answer's columns ([`Pushdown::fields`]).
    fields: Vec<String>,
}

impl Exporter {
    /// An exporter over a reflected query: the display translation
    /// (`strict` false) or a plan a database runs, in a dialect, with
    /// steps read by a key where the adapter reads them so. Every
    /// other field starts empty. (The literal was written three
    /// times, and a field added to the exporter in three places.)
    /// A construct whose SQL form answers otherwise, in the shown
    /// translation: refused by its code, or under `--lenient` written
    /// with the warning, told once.
    fn differs(&mut self, code: &'static str, what: &str) -> Result<(), SqlError> {
        if !self.lenient {
            return Err(SqlError::Lenient(code, what.to_string()));
        }
        if !self.warnings.iter().any(|w| w == what) {
            self.warnings.push(what.to_string());
        }
        Ok(())
    }

    fn new(arbor: QueryArbor, strict: bool, dialect: Option<Dialect>, keyed_steps: bool) -> Self {
        Exporter {
            arbor,
            refs_allowed: false,
            refs: Vec::new(),
            reference: None,
            near: None,
            notes: Vec::new(),
            lenient: false,
            warnings: Vec::new(),
            strict,
            dialect,
            from_table: String::new(),
            join_on_cols: Vec::new(),
            join_table: None,
            join_every: false,
            column_types: ColumnTypes::default(),
            from_sql: String::new(),
            own: None,
            join_sql: None,
            in_on: false,
            ordering_of: None,
            order: PlanOrder::default(),
            aggregate: false,
            keyed_steps,
            from_marks: Vec::new(),
            join_marks: Vec::new(),
            join_alias: None,
            sums: Vec::new(),
            numeric_uses: std::collections::HashMap::new(),
            text_fold: None,
            text_unique: None,
            fields: Vec::new(),
        }
    }

    fn kids(&self, n: NodeId, kind: &str) -> Vec<NodeId> {
        self.arbor
            .children(n)
            .into_iter()
            .filter(|&c| self.arbor.name(c).as_deref() == Some(kind))
            .collect()
    }

    fn kid(&self, n: NodeId, kind: &str) -> Option<NodeId> {
        self.kids(n, kind).into_iter().next()
    }

    fn prop(&self, n: NodeId, key: &str) -> Option<Value> {
        self.arbor.property(n, key)
    }

    fn prop_s(&self, n: NodeId, key: &str) -> String {
        self.prop(n, key).map(|v| v.to_string()).unwrap_or_default()
    }

    fn kind(&self, n: NodeId) -> String {
        self.arbor.name(n).unwrap_or_default()
    }

    /// Whether `n` is a bare `null` literal operand.
    fn is_null_literal(&self, n: NodeId) -> bool {
        self.kind(n) == "literal" && self.prop_s(n, "type") == "null"
    }

    /// The partial-pushdown analysis (see [`partial_pushdown`]).
    /// `top_rows`: the plan asked for is the one of a `top` or
    /// `bottom` at the pipeline's head ([`top_rows_pushdown`]).
    fn partial(&mut self, quoting: TableQuoting, top_rows: bool) -> Result<Partial, SqlError> {
        let root = self.arbor.root();
        let q = self
            .kid(root, "query")
            .ok_or_else(|| not_pushed(Refusal::Name, "empty query".into()))?;
        // A correlation does not forbid the prefilter: the driver's
        // own predicates restrict the driver's rows whatever the join
        // then binds. What must not happen is the join (or anything
        // else) reaching the filtered table a second time — a
        // self-join would see only the filtered rows — and the
        // whole-query gates below refuse exactly that: they walk the
        // correlation entries too.
        let branches = self.kids(q, "branch");
        if branches.len() != 1 {
            return Err(not_pushed(Refusal::Union, "a branch union".into()));
        }
        let (table, preds) = self.table_branch_lead(branches[0], self.keyed_steps)?;
        let lead = branches[0];
        // (the two steps of `/table/*`, which the reader above held)
        let lead_steps: Vec<NodeId> = self.kids(lead, "step").into_iter().take(2).collect();
        // A mark before the rows names the table, or the root: a
        // read from it lists the rows the prefilter left.
        self.row_marks(lead)?;

        // Whole-query gates. The prefilter leaves the table with the
        // rows its conditions keep, and the query runs again over
        // them: it is the scan's only where nothing the query reads
        // can tell that the other rows are away. The gates admit what
        // is proved so and refuse the rest (the review of 2026-12-17,
        // bridges R-1): a step downward (a child, a descendant) or,
        // where steps are read by key, a crosslink; a path that
        // begins on a row of the query, or with a child step by a
        // name; a field that does not tell a node's place. A new axis
        // or a new anchor is refused until it is admitted here.
        let all = self.walk_all(root);
        let mut table_mentions = 0;
        for n in &all {
            match self.kind(*n).as_str() {
                "step" if lead_steps.contains(n) => {
                    if self.prop_s(*n, "matcher") == table {
                        table_mentions += 1;
                    }
                }
                "step" => {
                    let axis = self.prop_s(*n, "axis");
                    // A crosslink, a resolution or a value match may
                    // land in (or search) the filtered table and would
                    // see only its filtered rows: `=>` and the scoped
                    // `<--` carry their scope as text, so the table
                    // count below cannot see them.
                    if matches!(axis.as_str(), "->" | "<-" | "--" | "-->" | "<--" | "=>") {
                        // Where steps are read by key they are exact
                        // beside the prefilter. A scope is a listing,
                        // though: it is safe only when it plainly
                        // lists another table (`/other/…`), and an
                        // unscoped `=>` walks every table.
                        let scope = self.prop_s(*n, "scope");
                        let lists_other_table = scope
                            .strip_prefix('/')
                            .and_then(|rest| rest.split(['/', '[', '<']).next())
                            .is_some_and(|first| {
                                !first.is_empty()
                                    && first != table
                                    && first.chars().all(|c| c.is_alphanumeric() || c == '_')
                            });
                        let safe = self.keyed_steps
                            && if scope.is_empty() {
                                axis != "=>"
                            } else {
                                lists_other_table
                            };
                        if !safe {
                            return Err(not_pushed(
                                Refusal::Condition,
                                "crosslink/resolution axes could reach \
                                 the filtered table"
                                    .into(),
                            ));
                        }
                    }
                    // Any other step goes downward, into what the
                    // node it leaves holds: a row's cells and what
                    // is grafted under them are the same under the
                    // prefilter. A parent, an ancestor, a sibling,
                    // `~` and `*//` reach the table's other rows
                    // (`\/* @| count`, `>>*`, `*//name`).
                    else if !matches!(axis.as_str(), "/" | "//" | "//?" | "//!") {
                        return Err(not_pushed(
                            Refusal::Condition,
                            format!(
                                "a step by '{axis}' could reach the rows the prefilter \
                                 leaves out"
                            ),
                        ));
                    }
                    if self.prop_s(*n, "matcher") == table {
                        table_mentions += 1;
                    }
                }
                "branch" | "path" | "context" => self.begins_clear_of(*n, lead)?,
                "projection" if self.prop_s(*n, "kind") != "property" => {
                    return Err(not_pushed(
                        Refusal::Condition,
                        "metadata would observe the filtering \
                         (:::n-rows, :index)"
                            .into(),
                    ));
                }
                // A core field after a pipe (`| :index`), in a
                // predicate (`[:index = 3]`), or read through a node a
                // value holds (`$.r:index`): the fields of a node's
                // place answer among the rows that were fetched.
                "field" | "through" => {
                    let name = match self.kind(*n).as_str() {
                        "field" => self.prop_s(*n, "name"),
                        _ => self.prop_s(*n, "key"),
                    };
                    if FIELDS_OF_PLACE.contains(&name.as_str()) {
                        return Err(not_pushed(
                            Refusal::Condition,
                            format!(
                                "':{name}' would observe the filtering (a node's place among \
                                 the rows that were fetched)"
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
        if table_mentions != 1 {
            return Err(not_pushed(
                Refusal::Condition,
                "the table is reached more than once".into(),
            ));
        }

        // The leading run of conditional predicates. Strict
        // translation first; a predicate the strict translator
        // refuses tries the relaxed prefilter ladder — superset
        // semantics: the fetched set may hold extra rows, because
        // the caller re-runs the ORIGINAL query, which re-applies
        // every predicate; it must never lose a matching row. An
        // untranslatable predicate is skipped, not fatal — a
        // shorter conjunction is still a superset filter. An
        // ordinal predicate (index/range) ends the run:
        // predicates after it filter a positionally-selected
        // subsequence.
        // Each column of a condition is written under the table's
        // name ([`Exporter::own`]), as the door's fetch has it.
        self.own = Some(quoting.name(&table));
        self.near = Some(table.clone());
        let mut conds = Vec::new();
        // whether every predicate of the row step is in the
        // conditions as the database takes it exactly
        let mut exact = true;
        // the cut that ends the row step's predicates, where one
        // does: `[cond][..k]`, the first k of the rows the conditions
        // keep (the rows of a table are one context)
        let mut step_cut = None;
        let last = preds.len().saturating_sub(1);
        for (i, p) in preds.into_iter().enumerate() {
            if self.prop_s(p, "kind") != "expr" {
                step_cut = self.cut_of(p).filter(|_| i == last);
                exact = exact && step_cut.is_some();
                break;
            }
            let before = self.column_types.clone();
            let refs_before = self.refs.len();
            match self.predicate_cond(p, None) {
                Ok(c) => conds.push(c),
                Err(_) => {
                    exact = false;
                    self.refs.truncate(refs_before);
                    // (what the refused attempt noted of the columns'
                    // types is not the statement's:
                    // `strict_or_superset`)
                    self.column_types = before;
                    if let Some(c) = self.prefilter_cond(p) {
                        conds.push(c);
                    }
                }
            }
        }
        let (top, head) = if top_rows {
            // (a text equality the database takes as a superset, and
            // a condition on JSON, which the door has questions of
            // its own for, are no exact conditions here)
            let types = &self.column_types;
            let exact = exact
                && types.text_superset.is_empty()
                && types.json.is_empty()
                && types.json_keys.is_empty()
                && types.json_asserted.is_empty()
                && !types.json_children;
            // The step's own cut comes before anything of the
            // pipeline. A cut with no condition before it is left to
            // the engine, which asks the source for a prefix itself.
            let top = match step_cut {
                None => self.top_rows(q, lead),
                Some(_) => None,
            };
            let cut = match (step_cut, &top) {
                (Some(cut), _) => Some(cut),
                (None, None) => self.head_cut(q, lead),
                (None, Some(_)) => None,
            };
            let head = cut.filter(|_| !conds.is_empty()).and_then(|(limit, last)| {
                Some(HeadRows {
                    from: self.own.clone()?,
                    limit,
                    last,
                })
            });
            if !exact || (top.is_none() && head.is_none()) {
                return Err(not_pushed(
                    Refusal::Sort,
                    "no 'top', 'bottom', sorted prefix or cut of the first or last rows at \
                     the pipeline's head, over conditions the database takes exactly"
                        .into(),
                ));
            }
            (top, head)
        } else {
            (None, None)
        };
        // (a cut the plan was not asked for ends the leading run, as
        // any ordinal predicate does)
        if conds.is_empty() && top.is_none() {
            return Err(not_pushed(
                Refusal::Nothing,
                "no leading conditional predicates to push".into(),
            ));
        }
        Ok(Partial {
            table,
            where_sql: conds.join(" AND "),
            column_types: self.column_types.clone(),
            top,
            head,
            refs: std::mem::take(&mut self.refs),
            far_tables: Vec::new(),
        })
    }

    /// The cut an ordinal predicate makes, where it keeps the first
    /// k or the last k: how many, and whether the last. `[..k]` and
    /// `[-k..]`, with no stride.
    fn cut_of(&self, p: NodeId) -> Option<(u64, bool)> {
        if self.prop_s(p, "kind") != "range" || self.prop(p, "stride").is_some() {
            return None;
        }
        match (self.prop(p, "from"), self.prop(p, "to")) {
            (None, Some(Value::Int(n))) if n > 0 => Some((n as u64, false)),
            (Some(Value::Int(n)), None) if n < 0 => Some((n.unsigned_abs(), true)),
            _ => None,
        }
    }

    /// The cut at the pipeline's head over the rows of `/table/*`:
    /// `@| [..k]`, `@| [-k..]`, `@| first`, `@| first(k)`, `@| last`
    /// and `@| last(k)`, under no option.
    fn head_cut(&self, q: NodeId, lead: NodeId) -> Option<(u64, bool)> {
        if self.kids(lead, "step").len() != 2 || self.kid(lead, "projection").is_some() {
            return None;
        }
        let pipe = self.kid(q, "pipeline")?;
        let first = *self.arbor.children(pipe).first()?;
        match self.kind(first).as_str() {
            "select" => self.cut_of(*self.arbor.children(first).first()?),
            "agg" if self.prop(first, "group").is_none() => {
                let last = match self.prop_s(first, "name").as_str() {
                    "first" => false,
                    "last" => true,
                    _ => return None,
                };
                match self.arbor.children(first).as_slice() {
                    [] => Some((1, last)),
                    [n] if self.kind(*n) == "literal" => match self.prop(*n, "value") {
                        Some(Value::Int(k)) if k > 0 => Some((k as u64, last)),
                        _ => None,
                    },
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The `top` or `bottom` at the pipeline's head, or the sort
    /// with the cut of its first rows after it, where it is one over
    /// the rows of `/table/*` by one column of the table
    /// ([`TopRows`]): the plan's conditions for the command
    /// ([`plan_top`](Self::plan_top), [`plan_sort`](Self::plan_sort)),
    /// with the rows for its answer. The key is held to a numeric
    /// column, as a plan's sort is.
    fn top_rows(&mut self, q: NodeId, lead: NodeId) -> Option<TopRows> {
        if self.kids(lead, "step").len() != 2 || self.kid(lead, "projection").is_some() {
            return None;
        }
        let pipe = self.kid(q, "pipeline")?;
        let first = *self.arbor.children(pipe).first()?;
        if self.kind(first) != "agg" || self.prop(first, "group").is_some() {
            return None;
        }
        let name = self.prop_s(first, "name");
        let kids = self.arbor.children(first);
        // the operand that is the key, the direction, the count,
        // and whether a null key is kept
        let (key, desc, k, nulls_last) = match name.as_str() {
            "top" | "bottom" => {
                if kids.len() != 2 {
                    return None;
                }
                let count = (self.kind(kids[0]) == "literal")
                    .then(|| self.prop(kids[0], "value"))
                    .flatten();
                let Some(Value::Int(k)) = count else {
                    return None;
                };
                (kids[1], name == "top", k, false)
            }
            // a sorted prefix: the sort, then the cut of its first
            // rows, under no option but the direction's
            "sort_by" => {
                let (&key, options) = kids.split_first()?;
                let mut desc = false;
                for &o in options {
                    let named = (self.kind(o) == "option").then(|| self.prop_s(o, "name"));
                    match named.as_deref() {
                        Some("--desc" | "-d") => desc = true,
                        _ => return None,
                    }
                }
                let cut = *self.arbor.children(pipe).get(1)?;
                if self.kind(cut) != "select" {
                    return None;
                }
                (key, desc, self.first_rows(cut).ok()?, true)
            }
            _ => return None,
        };
        if k < 1 {
            return None;
        }
        let column = self.column_operand(key)?;
        let before = self.column_types.clone();
        let Ok(key_sql) = self.operand(key, None) else {
            self.column_types = before;
            return None;
        };
        let compared = self.column_types.asked().contains(&column);
        self.assume_numeric(Some(column.clone()));
        Some(TopRows {
            from: self.own.clone()?,
            column,
            key_sql,
            compared,
            desc,
            limit: k as u64,
            nulls_last,
        })
    }

    /// Whether the path `p` (a `branch`, a `path`, a `context`) begins
    /// where no row the prefilter left out can be reached from, for
    /// [`partial`](Self::partial)'s gate. Its steps are held one by
    /// one there (downward, or a crosslink read by key); this is
    /// where the first of them starts.
    ///
    /// A path begins on a row of the query for certain in three
    /// places: the query's own branch after `/table/*`, a path
    /// standing in a predicate of that branch, and a read of a bound
    /// row (`$$1/…`). Any step downward is admitted there. Anywhere
    /// else the path may begin at the root: an anchored path does,
    /// and so does a relative one on a thread that stands on no node
    /// (`… @| count | %(all = (/*/* @| count))` counted the rows of
    /// every table, 6 under the prefilter and 9 scanned). Such a path
    /// is admitted where its first step is a child step by a name:
    /// from the root that is another table (the filtered one is
    /// counted by its name), from a row a cell. A path from a node
    /// read by its id, or from an end of the edge that was walked
    /// (the source of a child step is the table), is refused.
    fn begins_clear_of(&self, p: NodeId, lead: NodeId) -> Result<(), SqlError> {
        // (`$$` with no number is the thread's own node, as a
        // relative path's start is)
        let bound_row = self.kind(p) == "context" && self.prop(p, "index").is_some();
        if p == lead || bound_row {
            return Ok(());
        }
        for anchor in ["node-id", "edge-end"] {
            if self.prop(p, anchor).is_some() {
                return Err(not_pushed(
                    Refusal::Condition,
                    "a path from a node read by its id or from an edge's end could reach \
                     the rows the prefilter leaves out"
                        .into(),
                ));
            }
        }
        const ANCHORS: [&str; 7] = [
            "anchored",
            "mark",
            "mark-index",
            "mark-top",
            "mark-back",
            "marks-all",
            "marks-name",
        ];
        let anchored = ANCHORS.iter().any(|a| self.prop(p, a).is_some());
        if !anchored && self.stands_in_predicate_of(p, lead) {
            return Ok(());
        }
        // the first thing walked: a step, or what stands for one (a
        // group, a parameter, an expansion)
        let first = self.arbor.children(p).into_iter().find(|c| {
            matches!(
                self.kind(*c).as_str(),
                "step" | "group" | "param" | "expansion"
            )
        });
        let Some(first) = first else {
            return Ok(());
        };
        if self.kind(first) == "step" {
            let axis = self.prop_s(first, "axis");
            // A step by another axis is refused as the step it is; a
            // crosslink is held there too (from the root it leads
            // nowhere, from a row it is read by key).
            if !matches!(axis.as_str(), "/" | "//" | "//?" | "//!") {
                return Ok(());
            }
            if axis == "/" && self.prop_s(first, "matcher-kind") == "name" {
                return Ok(());
            }
        }
        Err(not_pushed(
            Refusal::Condition,
            "a path that may begin at the root and does not begin with a name could reach \
             the filtered table"
                .into(),
        ))
    }

    /// Whether the path `p` is an operand of a predicate of the
    /// branch `lead`, with nothing between the two but the predicate's
    /// own operators: it is read on the node the predicate tests. A
    /// pipe, a call or a subcontext on the way may move the thread or
    /// reduce it, and the path is then not known to begin there.
    fn stands_in_predicate_of(&self, p: NodeId, lead: NodeId) -> bool {
        let mut at = p;
        let mut in_predicate = false;
        while let Some(up) = self.arbor.parent(at) {
            if up == lead {
                return in_predicate;
            }
            match self.kind(up).as_str() {
                "predicate" => in_predicate = true,
                "step" | "group" | "alt" | "compare" | "chain" | "and" | "or" | "not"
                | "parens" | "arith" | "neg" | "concat" | "coalesce" => {}
                _ => return false,
            }
            at = up;
        }
        false
    }

    /// The relaxed prefilter for one refused conditional predicate:
    /// the AND of whatever conjuncts translate, each a superset of
    /// the rows its Quarb counterpart keeps. None when nothing
    /// does — the predicate stays entirely on the engine.
    fn prefilter_cond(&mut self, p: NodeId) -> Option<String> {
        let parts: Vec<String> = self
            .arbor
            .children(p)
            .into_iter()
            .filter_map(|c| self.strict_or_superset(c))
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" AND "))
        }
    }

    /// One conjunct of a relaxed prefilter: its strict form where it
    /// translates, else its superset form. What the strict writer
    /// noted of the columns' types before it refused is not kept: the
    /// statement holds nothing of that attempt, and a superset form
    /// notes what it asks itself. (The notes stayed. SQL Server's
    /// superset of a text equality, `col = 'x'` under the collation,
    /// was so held to a text compared exactly, which no column of
    /// that server is: where the catalog is asked the prefilter was
    /// declined.)
    fn strict_or_superset(&mut self, c: NodeId) -> Option<String> {
        let before = self.column_types.clone();
        match self.pred_expr(c, None) {
            Ok(sql) => Some(sql),
            Err(_) => {
                self.column_types = before;
                self.prefilter_expr(c)
            }
        }
    }

    /// One conjunct's superset prefilter — fixed-path JSON shapes
    /// only, per dialect. Every form here is proven to keep every
    /// row the graft would match (extras are fine; the engine
    /// re-checks). The proofs lean on three graft facts: absent
    /// paths match no comparison; `value_eq`/`value_cmp` read a
    /// text beside a number as a number; and Str-to-Str ordering
    /// is bytewise.
    fn prefilter_expr(&mut self, e: NodeId) -> Option<String> {
        // (the JSON forms are a dialect's; a conjunction, a
        // disjunction and a regex's literals need none)
        let dialect = self.dialect;
        match self.kind(e).as_str() {
            // A bare truthy path: existence (with `::`, value
            // truthiness — existence is its superset). The type
            // probe sees JSON null too, as the graft does.
            "path" => {
                // The property form (`/col/a::b`) is truthy on a
                // scalar and on a list with an item: the key is
                // present either way, so existence is its superset
                // too.
                let dialect = dialect?;
                let keyed = self.json_path_loose(e).is_none();
                let (col, path) = self
                    .json_path_loose(e)
                    .or_else(|| self.json_property_path(e))?;
                self.note_json_column(e, &col);
                let probe = json_type_probe(dialect, self.own.as_deref(), &col, &path)?;
                if keyed {
                    self.note_json_key(&col, &path);
                }
                Some(json_valid_guard(
                    dialect,
                    self.own.as_deref(),
                    &col,
                    format!("{probe} IS NOT NULL"),
                ))
            }
            // A conjunction keeps what either side keeps and more
            // when one side is left out; a disjunction needs both.
            "and" | "or" => {
                let kind = self.kind(e);
                let sides: Vec<Option<String>> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.strict_or_superset(c))
                    .collect();
                if kind == "or" {
                    let sides: Option<Vec<String>> = sides.into_iter().collect();
                    return sides
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("({})", s.join(" OR ")));
                }
                let sides: Vec<String> = sides.into_iter().flatten().collect();
                (!sides.is_empty()).then(|| format!("({})", sides.join(" AND ")))
            }
            "compare" => {
                let op = self.prop_s(e, "op");
                let kids = self.arbor.children(e);
                if kids.len() != 2 {
                    return None;
                }
                if op == "==" {
                    return self.regex_prefilter(dialect, &kids);
                }
                let dialect = dialect?;
                for (pi, li) in [(0usize, 1usize), (1, 0)] {
                    let Some((col, path)) = self.json_path(kids[pi]) else {
                        continue;
                    };
                    if self.kind(kids[li]) != "literal" {
                        continue;
                    }
                    let ty = self.prop_s(kids[li], "type");
                    if ty == "null" {
                        return None;
                    }
                    let raw = self
                        .prop(kids[li], "value")
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    let op = if pi == 0 { op.clone() } else { flip_op(&op) };
                    self.note_json_column(kids[pi], &col);
                    return self.json_prefilter(dialect, &col, &path, &op, &ty, &raw);
                }
                // The property form, `/col/a::b OP literal`.
                for (pi, li) in [(0usize, 1usize), (1, 0)] {
                    let Some((col, path)) = self.json_property_path(kids[pi]) else {
                        continue;
                    };
                    if self.kind(kids[li]) != "literal" {
                        continue;
                    }
                    let ty = self.prop_s(kids[li], "type");
                    if ty == "null" {
                        return None;
                    }
                    let raw = self
                        .prop(kids[li], "value")
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    let op = if pi == 0 { op.clone() } else { flip_op(&op) };
                    self.note_json_column(kids[pi], &col);
                    let kept = self.json_property_prefilter(dialect, &col, &path, &op, &ty, &raw);
                    // (`!=` keeps the rows that have the node the key
                    // is read on, with the key or without it: the
                    // scan has its rows to judge the name by)
                    if kept.is_some() && op != "!=" {
                        self.note_json_key(&col, &path);
                    }
                    return kept;
                }
                // SQL Server: a text column equal to a text literal.
                // The whole plan leaves the comparison to the engine
                // there (the collation folds case, accents and
                // trailing spaces), but what the collation calls
                // equal holds every row the engine calls equal: a
                // superset, which the engine checks again. A literal
                // that reads as a number is left out: the engine
                // meets it with '1.0' and '01' too.
                if dialect == Dialect::Mssql && op == "=" {
                    for (ci, li) in [(0usize, 1usize), (1, 0)] {
                        let plain = self.column_operand(kids[ci]).is_some()
                            && self.is_text_literal(kids[li])
                            && self.prop(kids[li], "value").is_some_and(|v| {
                                Value::Str(v.to_string()).numeric_reading().is_none()
                            });
                        if plain {
                            let l = self.operand(kids[ci], None).ok()?;
                            let r = self.operand(kids[li], None).ok()?;
                            // (a number column would be asked to
                            // convert the text, and refuse it)
                            if let Some(column) = self.column_operand(kids[ci])
                                && !self.column_types.text_superset.contains(&column)
                            {
                                self.column_types.text_superset.push(column);
                            }
                            return Some(format!("{l} = {r}"));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// The superset prefilter for `::col == (/regex/)`: every literal
    /// the regex cannot match without is a substring of the text it
    /// matches, so the rows that hold them all are a superset of the
    /// rows the engine keeps; the engine runs the regex itself over
    /// what is fetched. A NULL holds no substring and matches no
    /// regex. The column is recorded as a text one, for the caller's
    /// catalog check: a number would be searched in the database's
    /// rendering of it, not the engine's.
    fn regex_prefilter(&mut self, dialect: Option<Dialect>, kids: &[NodeId]) -> Option<String> {
        if !self.is_text_literal(kids[1]) {
            return None;
        }
        let column = self.column_operand(kids[0])?;
        let pattern = self.prop(kids[1], "value")?.to_string();
        let literals = required_literals(&pattern);
        let l = self.operand(kids[0], None).ok()?;
        let conds: Vec<String> = literals
            .iter()
            .filter_map(|lit| contains_sql(dialect, &l, lit))
            .collect();
        if conds.is_empty() {
            return None;
        }
        if !self.column_types.text.contains(&column) {
            self.column_types.text.push(column);
        }
        Some(conds.join(" AND "))
    }

    /// The superset prefilter for `/col/a::b OP literal`, the
    /// property form of a JSON path. It is [`json_prefilter`] with
    /// the two places where a property differs from a child's value:
    ///
    /// - an ARRAY of scalars is a list, and a list in a comparison
    ///   matches when any item does (`[::tags = 'a']` keeps
    ///   `{"tags": ["a", "b"]}`); the child form's `/tags::` has no
    ///   value there. So every form lets the arrays through for the
    ///   engine to decide;
    /// - `!=` keeps a row whose key is ABSENT (null is not the
    ///   literal), where the child form has no node and no thread.
    ///   Its floor is the existence of the node the property is
    ///   read on; on the column itself there is none (a cell that
    ///   is no JSON still answers a null property).
    ///
    /// [`json_prefilter`]: Self::json_prefilter
    fn json_property_prefilter(
        &self,
        d: Dialect,
        col: &str,
        path: &[String],
        op: &str,
        lit_ty: &str,
        raw: &str,
    ) -> Option<String> {
        if !matches!(op, "=" | "!=" | "<" | "<=" | ">" | ">=") {
            return None;
        }
        if op == "!=" {
            let owner = &path[..path.len() - 1];
            if owner.is_empty() {
                return None;
            }
            let probe = json_type_probe(d, self.own.as_deref(), col, owner)?;
            return Some(json_valid_guard(
                d,
                self.own.as_deref(),
                col,
                format!("{probe} IS NOT NULL"),
            ));
        }
        let ty = json_type_probe(d, self.own.as_deref(), col, path)?;
        let numeric_lit = raw.trim().parse::<f64>().is_ok_and(|f| f.is_finite())
            && (lit_ty != "text" || !raw.trim().is_empty());
        if numeric_lit {
            let num: f64 = raw.trim().parse().ok()?;
            if num.abs() >= 9_007_199_254_740_992.0 {
                return None;
            }
            let lit = raw.trim();
            match d {
                Dialect::Sqlite => {
                    let ex = json_extract(d, self.own.as_deref(), col, path);
                    Some(json_valid_guard(
                        d,
                        self.own.as_deref(),
                        col,
                        format!("({ex} {op} {lit} OR {ty} IN ('text', 'array'))"),
                    ))
                }
                Dialect::Postgres => {
                    let text = json_extract(d, self.own.as_deref(), col, path);
                    Some(format!(
                        "(CASE WHEN {ty} = 'number' THEN ({text})::float8 {op} {lit} \
                         WHEN {ty} IN ('string', 'array') THEN true ELSE false END)"
                    ))
                }
                Dialect::MySql | Dialect::Mssql | Dialect::Oracle => None,
            }
        } else if lit_ty == "text" {
            if raw.contains('\'') || raw.contains('\\') {
                return None;
            }
            match d {
                Dialect::Sqlite => {
                    let ex = json_extract(d, self.own.as_deref(), col, path);
                    Some(json_valid_guard(
                        d,
                        self.own.as_deref(),
                        col,
                        format!("({ex} {op} '{raw}' OR {ty} = 'array')"),
                    ))
                }
                // Equality alone: a string equals the literal or it
                // does not (a looser collation keeps more, never
                // fewer); ordering runs into collation, as in the
                // child form.
                Dialect::Postgres if op == "=" => {
                    let text = json_extract(d, self.own.as_deref(), col, path);
                    Some(format!(
                        "(CASE WHEN {ty} = 'string' THEN {text} = '{raw}' \
                         WHEN {ty} = 'array' THEN true ELSE false END)"
                    ))
                }
                _ => None,
            }
        } else {
            None
        }
    }

    /// Build the dialect's superset prefilter for
    /// `json_path OP literal`.
    fn json_prefilter(
        &self,
        d: Dialect,
        col: &str,
        path: &[String],
        op: &str,
        lit_ty: &str,
        raw: &str,
    ) -> Option<String> {
        if !matches!(op, "=" | "!=" | "<" | "<=" | ">" | ">=") {
            return None;
        }
        // `!=` matches every present path whose value isn't the
        // literal — including JSON null and cross-typed values —
        // so its floor is existence.
        if op == "!=" {
            let probe = json_type_probe(d, self.own.as_deref(), col, path)?;
            return Some(json_valid_guard(
                d,
                self.own.as_deref(),
                col,
                format!("{probe} IS NOT NULL"),
            ));
        }
        let numeric_lit = raw.trim().parse::<f64>().is_ok_and(|f| f.is_finite())
            && (lit_ty != "text" || !raw.trim().is_empty());
        if numeric_lit {
            let num: f64 = raw.trim().parse().ok()?;
            // Past 2^53 the engines' exact integers and the
            // graft's f64 part ways at the boundary.
            if num.abs() >= 9_007_199_254_740_992.0 {
                return None;
            }
            let lit = raw.trim();
            match d {
                // Typed extract: JSON numbers compare numerically
                // (both sides parse the same source text to f64);
                // string values escape through the type probe —
                // the graft may coerce them, the server must not
                // drop them.
                Dialect::Sqlite => {
                    let ex = json_extract(d, self.own.as_deref(), col, path);
                    let ty = json_type_probe(d, self.own.as_deref(), col, path)?;
                    Some(json_valid_guard(
                        d,
                        self.own.as_deref(),
                        col,
                        format!("({ex} {op} {lit} OR {ty} = 'text')"),
                    ))
                }
                // float8 is the graft's f64; jsonb numbers print
                // exactly, so the cast parses the same decimal.
                // Strings escape; everything else can't match.
                Dialect::Postgres => {
                    let text = json_extract(d, self.own.as_deref(), col, path);
                    let ty = json_type_probe(d, self.own.as_deref(), col, path)?;
                    Some(format!(
                        "(CASE WHEN {ty} = 'number' THEN ({text})::float8 {op} {lit} \
                         WHEN {ty} = 'string' THEN true ELSE false END)"
                    ))
                }
                Dialect::MySql | Dialect::Mssql | Dialect::Oracle => None,
            }
        } else if lit_ty == "text" {
            if raw.contains('\'') || raw.contains('\\') {
                return None;
            }
            match d {
                // Typed extract again: string values order bytewise
                // on both sides; numbers and booleans sit below
                // text in SQLite's cross-type order, so `<` keeps
                // them (extras, re-checked) and `>` drops them
                // (the graft refuses to order Str against them).
                Dialect::Sqlite => {
                    let ex = json_extract(d, self.own.as_deref(), col, path);
                    Some(json_valid_guard(
                        d,
                        self.own.as_deref(),
                        col,
                        format!("{ex} {op} '{raw}'"),
                    ))
                }
                // Text ordering elsewhere runs into collation; the
                // engine keeps those.
                _ => None,
            }
        } else {
            None
        }
    }

    /// Whether a JSON path under a column reads the column as JSON
    /// on the strength of its declaration alone: the column step
    /// (the first step) carries no `<json>` trait. Such a column is
    /// an assumption of the plan ([`ColumnTypes::json`]); with the
    /// trait the graft is declared on the step and holds on both
    /// roads.
    fn note_json_column(&mut self, o: NodeId, col: &str) {
        self.note_named(col);
        let declared_on_step = self.kids(o, "step").first().is_some_and(|s| {
            self.kids(*s, "trait").iter().any(|t| {
                matches!(self.prop(*t, "alts"), Some(Value::List(alts))
                    if alts.iter().any(|a| matches!(a, Value::Str(x) if x == "json")))
            })
        });
        if !declared_on_step && !self.column_types.json.iter().any(|c| c == col) {
            self.column_types.json.push(col.to_string());
        }
        if declared_on_step && !self.column_types.json_asserted.iter().any(|c| c == col) {
            self.column_types.json_asserted.push(col.to_string());
        }
        // The child form (the bare `::`, or no projection): what the
        // property reading leaves empty.
        let keyed = self
            .kid(o, "projection")
            .is_some_and(|p| self.prop(p, "key").is_some());
        if !keyed {
            self.column_types.json_children = true;
        }
    }

    /// A JSON key a condition of the plan tests as a property, once
    /// the condition is written: see [`ColumnTypes::json_keys`].
    fn note_json_key(&mut self, col: &str, path: &[String]) {
        let keys = &mut self.column_types.json_keys;
        if !keys.iter().any(|(c, p)| c == col && p == path) {
            keys.push((col.to_string(), path.to_vec()));
        }
    }

    /// [`json_path`], loosened for existence: the projection may
    /// be absent (a bare structural path) as well as the bare
    /// `::`.
    fn json_path_loose(&self, o: NodeId) -> Option<(String, Vec<String>)> {
        if self.json_path(o).is_some() {
            return self.json_path(o);
        }
        if self.kind(o) != "path" || self.kid(o, "projection").is_some() {
            return None;
        }
        let steps = self.kids(o, "step");
        if steps.len() < 2 {
            return None;
        }
        let mut names = self.plain_steps(&steps)?;
        let col = names.remove(0);
        Some((col, names))
    }

    /// The names of a path of plain steps into a column: the one
    /// reader of what a plan may take of a step (the review of
    /// 2026-12-17, bridges R-2). Every step is a child step by a
    /// plain object key (no array index, no character that would
    /// need a dialect's path escaping), with no predicate and no
    /// trait. A trait is a filter on the step, and a plan has no
    /// word for one: `[/payload<xml>/city:: = "Troy"]` was written
    /// as the JSON read of the column, and `/who<list>/name` as the
    /// read of an object (B-P5). The one trait a plan reads is
    /// `<json>` alone on the first step, the notation the path
    /// declares for its column ([`note_json_column`]). `None` for
    /// any other step: the condition stays with the engine.
    ///
    /// [`note_json_column`]: Self::note_json_column
    fn plain_steps(&self, steps: &[NodeId]) -> Option<Vec<String>> {
        let mut names = Vec::with_capacity(steps.len() + 1);
        for (at, s) in steps.iter().enumerate() {
            if self.prop_s(*s, "axis") != "/"
                || self.prop_s(*s, "matcher-kind") != "name"
                || self.kid(*s, "predicate").is_some()
            {
                return None;
            }
            let traits = self.kids(*s, "trait");
            let json_alone = at == 0
                && traits.len() == 1
                && matches!(self.prop(traits[0], "alts"), Some(Value::List(alts))
                    if alts.len() == 1
                        && alts.iter().all(|a| matches!(a, Value::Str(x) if x == "json")));
            if !traits.is_empty() && !json_alone {
                return None;
            }
            let name = self.prop_s(*s, "matcher");
            if !plain_key(&name) {
                return None;
            }
            names.push(name);
        }
        Some(names)
    }

    fn walk_all(&self, n: NodeId) -> Vec<NodeId> {
        let mut out = vec![n];
        let mut i = 0;
        while i < out.len() {
            out.extend(self.arbor.children(out[i]));
            i += 1;
        }
        out
    }

    fn query(&mut self) -> Result<String, SqlError> {
        let root = self.arbor.root();
        let q = self
            .kid(root, "query")
            .ok_or_else(|| not_pushed(Refusal::Name, "empty query".into()))?;
        let mut sel = Select::default();

        // Correlations: exactly one becomes the JOIN's left table.
        let corrs = self.kids(q, "query");
        let branches = self.kids(q, "branch");
        if branches.len() != 1 {
            return Err(not_pushed(
                Refusal::Union,
                "a branch union (SQL has UNION, but result shapes differ; export one branch)"
                    .into(),
            ));
        }

        if corrs.len() > 1 {
            return Err(not_pushed(
                Refusal::Join,
                "more than one correlation context".into(),
            ));
        }
        if let Some(corr) = corrs.first() {
            // Driver-first: the query's own branch is the FROM
            // table (the driver); the correlation entry is the
            // joined table, whose `$$` equalities form the ON.
            let (ltable, lpreds) = self.table_branch(branches[0])?;
            let (rtable, rpreds) = self.table_branch(self.kids(*corr, "branch")[0])?;
            self.from_marks = self.row_marks(branches[0])?;
            self.join_marks = self.row_marks(self.kids(*corr, "branch")[0])?;
            // a joined expression with a pipeline of its own binds
            // what that pipeline leaves: not a row of its table
            if self.kid(*corr, "pipeline").is_some() {
                return Err(not_pushed(
                    Refusal::Join,
                    "a joined expression with a pipeline of its own".into(),
                ));
            }
            // The SQL renderings of the two table names (validated
            // or quoted); the raw names stay in the plan metadata,
            // which the driver matches against its catalog.
            let lsql = self.sql_ident(&ltable, "table name")?;
            let rtable_sql = self.sql_ident(&rtable, "table name")?;
            // A table joined to itself stands in the statement
            // twice, and one of the two needs a name of its own:
            // the joined side is aliased, and everything said of it
            // (the ON, the witness's columns, the second key of the
            // order) is said under the alias. (It was written under
            // the one name, `FROM employees JOIN employees ON
            // employees.manager_id = employees.id`, which every
            // database rejects as ambiguous: such a query always
            // fell back to the scan.)
            self.join_alias = (ltable == rtable).then(|| {
                if is_plain_ident(&rtable) {
                    format!("{rtable}_2")
                } else {
                    "joined_2".to_string()
                }
            });
            let rsql = self
                .join_alias
                .clone()
                .unwrap_or_else(|| rtable_sql.clone());
            self.from_sql = lsql.clone();
            self.join_sql = Some(rsql.clone());
            // The driver's own predicates are plain WHERE.
            let driver_conds: Vec<NodeId> = lpreds;
            // Split the joined expression's predicates: `$$`
            // equalities form the ON, the rest the WHERE.
            let mut on = Vec::new();
            let mut wheres = Vec::new();
            for p in rpreds {
                self.split_join_pred(p, &rsql, &mut on, &mut wheres)?;
            }
            // `<=>?` — the outer correlation keeps a driver row no
            // joined row admits, its witness null: a LEFT JOIN. The
            // joined expression's own predicates then select the
            // witness, so they belong to the ON; in a WHERE they
            // would discard the unmatched rows again.
            let outer = matches!(self.prop(*corr, "outer"), Some(Value::Bool(true)));
            if outer {
                on.append(&mut wheres);
            }
            sel.join_outer = outer;
            if on.is_empty() {
                return Err(not_pushed(
                    Refusal::Join,
                    "a correlation without a '$$' equality (no JOIN condition)".into(),
                ));
            }
            for p in driver_conds {
                let cond = self.predicate_cond(p, Some(&lsql.clone()))?;
                wheres.push(cond);
            }
            // `<=>*` — every witness: the JOIN as SQL means it, one
            // row per matching pair; the plain `<=>` binds one.
            self.join_every = matches!(self.prop(*corr, "every"), Some(Value::Bool(true)));
            if !self.join_every {
                if self.strict {
                    self.notes.push(
                        "JOIN: Quarb's binding is existential (one row per FROM row, \
                         bound to its first witness); SQL multiplies rows when \
                         several joined rows match"
                            .to_string(),
                    );
                } else {
                    self.differs(
                        d::CORRELATION_NOT_TRANSLATED,
                        "JOIN: a correlation, '<=>', keeps one row for each driving node, \
                         bound to its first witness, where a JOIN answers a row for every \
                         matching pair",
                    )?;
                }
            }
            sel.from = lsql.clone();
            self.from_table = ltable;
            self.join_table = Some(rtable);
            // (no AS: Oracle takes a table alias without the word)
            let joined = match &self.join_alias {
                Some(alias) => format!("{rtable_sql} {alias}"),
                None => rtable_sql.clone(),
            };
            sel.join = Some((joined, on.join(" AND ")));
            sel.wheres = wheres;
            // A terminal projection on the driving branch is a
            // one-column select of the FROM table.
            let mut projected = None;
            if let Some(proj) = self.kid(branches[0], "projection") {
                let name = self.projection_col(proj)?;
                let col = self.column_ident(&name)?;
                let col = format!("{lsql}.{col}");
                sel.select.push(col.clone());
                projected = Some((col, name));
            }
            if self
                .kid(self.kids(*corr, "branch")[0], "projection")
                .is_some()
            {
                return Err(not_pushed(
                    Refusal::Join,
                    "a projection on the joined expression (project the witness \
                     in the pipeline: '$$1::col')"
                        .into(),
                ));
            }
            self.pipeline(q, &mut sel, Some((&lsql, &rsql)), projected)?;
        } else {
            let (table, preds) = self.table_branch(branches[0])?;
            self.from_marks = self.row_marks(branches[0])?;
            sel.from = self.sql_ident(&table, "table name")?;
            self.own = self.strict.then(|| sel.from.clone());
            self.from_table = table;
            for p in preds {
                let cond = self.predicate_cond(p, None)?;
                sel.wheres.push(cond);
            }
            // A terminal projection is a one-column select.
            let mut projected = None;
            if let Some(proj) = self.kid(branches[0], "projection") {
                let name = self.projection_col(proj)?;
                let col = self.column_ident(&name)?;
                let col = self.own_column(col);
                sel.select.push(col.clone());
                projected = Some((col, name));
            }
            self.pipeline(q, &mut sel, None, projected)?;
        }
        // A whole plan answers values: a column, a record, a
        // reduction. A query that ends on row nodes is answered by
        // their locators, which are the scan's to write (ruling
        // 2026-11-18); it was pushed as SELECT * and printed each
        // row as a record, where the scan printed `/books/1`. Its
        // conditions still go ahead of the scan through the partial
        // plan, and nothing the reader wrote is refused, so the
        // refusal carries no code.
        if self.strict && sel.select.is_empty() {
            return Err(not_pushed(
                Refusal::Nodes,
                "a selection of row nodes is answered by their locators".into(),
            ));
        }
        self.text_fold = self.text_fold_of(&sel);
        self.text_unique = match &self.order.keyed_by {
            Some((Refusal::Unique, column)) if self.numeric_uses.get(column) == Some(&1) => {
                Some(column.clone())
            }
            _ => None,
        };
        self.fields = field_names(&sel.select);
        Ok(sel.render())
    }

    /// A `/table/*[preds]` branch: the table name and the row-step
    /// predicate nodes.
    fn table_branch(&mut self, b: NodeId) -> Result<(String, Vec<NodeId>), SqlError> {
        self.table_branch_lead(b, false)
    }

    /// [`table_branch`]; with `more`, the branch may go on after
    /// `/table/*[…]` (a step, a cell): the prefilter concerns its
    /// first two steps only, and the steps after them are held to
    /// the whole-query gates.
    fn table_branch_lead(
        &mut self,
        b: NodeId,
        more: bool,
    ) -> Result<(String, Vec<NodeId>), SqlError> {
        let steps = self.kids(b, "step");
        if steps.len() < 2 || (steps.len() > 2 && !more) {
            return Err(not_pushed(
                Refusal::Walk,
                "navigation beyond /table/* (SQL sees tables and rows)".into(),
            ));
        }
        let (t, rows) = (steps[0], steps[1]);
        if self.prop_s(t, "axis") != "/"
            || self.prop_s(t, "matcher-kind") != "name"
            || self.prop_s(rows, "axis") != "/"
            || self.prop_s(rows, "matcher-kind") != "any"
        {
            return Err(not_pushed(
                Refusal::Walk,
                "navigation beyond /table/* (SQL sees tables and rows)".into(),
            ));
        }
        if self.kid(t, "predicate").is_some() {
            return Err(not_pushed(
                Refusal::Walk,
                "a predicate on the table step".into(),
            ));
        }
        // A trait is a filter on its step, and the statement has no
        // word for one: `/orders/*<nosuch> @| count` was `SELECT
        // COUNT(*) FROM orders`, 7 where the scan answers 0, and
        // `/orders<nosuch>/*[::id < 3]::id` two rows where it
        // answers none (the review of 2026-12-17, bridges B-P5).
        if self.kid(t, "trait").is_some() || self.kid(rows, "trait").is_some() {
            return Err(not_pushed(Refusal::Walk, "a trait filter on a step".into()));
        }
        Ok((self.prop_s(t, "matcher"), self.kids(rows, "predicate")))
    }

    /// The names a `/table/*` branch marks its rows under: the marks
    /// standing after the row step. A mark anywhere else names a
    /// node SQL has no row for (the table) and is not translated.
    fn row_marks(&self, b: NodeId) -> Result<Vec<String>, SqlError> {
        let kids = self.arbor.children(b);
        let rows = self.kids(b, "step").get(1).copied();
        let after = rows
            .and_then(|r| kids.iter().position(|k| *k == r))
            .unwrap_or(kids.len());
        let mut names = Vec::new();
        for (i, k) in kids.iter().enumerate() {
            if self.kind(*k) != "mark" {
                continue;
            }
            if i < after {
                return Err(not_pushed(
                    Refusal::Walk,
                    "a mark before the rows (SQL sees tables and rows)".into(),
                ));
            }
            // (a mark with no name is read by ordinal alone, and
            // a read by ordinal is not translated)
            if let Some(Value::Str(n)) = self.prop(*k, "name") {
                names.push(n);
            }
        }
        Ok(names)
    }

    /// A path operand read through the thread's node side (`$$.al`,
    /// `$$.2`, `((@))`): the mark's name where the anchor is one
    /// mark by name, and whether it is any mark anchor at all.
    fn mark_anchor(&self, o: NodeId) -> (Option<String>, bool) {
        let named = match self.prop(o, "mark") {
            Some(Value::Str(n)) => Some(n),
            _ => None,
        };
        let any = named.is_some()
            || [
                "mark-index",
                "mark-top",
                "mark-back",
                "marks-all",
                "marks-name",
                "edge-end",
                "node-id",
            ]
            .iter()
            .any(|k| self.prop(o, k).is_some());
        (named, any)
    }

    /// One row predicate as a WHERE condition (qualify columns with
    /// `qualifier` when joining).
    fn predicate_cond(&mut self, p: NodeId, qual: Option<&str>) -> Result<String, SqlError> {
        if self.prop_s(p, "kind") != "expr" {
            return Err(not_pushed(
                Refusal::Take,
                "an ordinal predicate on rows (SQL rows are unordered; ORDER BY + LIMIT)".into(),
            ));
        }
        let parts: Vec<String> = self
            .arbor
            .children(p)
            .into_iter()
            .map(|c| self.pred_expr(c, qual))
            .collect::<Result<_, _>>()?;
        Ok(parts.join(" AND "))
    }

    /// The one operand of a comparison that is a reference read,
    /// `::fk-->::col`: a path of one resolution step by a property,
    /// with no condition or trait on it, from the row under test,
    /// and a property read after it. None where neither operand is
    /// one, or both are.
    fn reference_operand(&self, e: NodeId) -> Option<NodeId> {
        const ANCHORS: [&str; 9] = [
            "anchored",
            "mark",
            "mark-index",
            "mark-top",
            "mark-back",
            "marks-all",
            "marks-name",
            "node-id",
            "edge-end",
        ];
        let is_reference = |o: &NodeId| {
            let o = *o;
            if self.kind(o) != "path" || ANCHORS.iter().any(|a| self.prop(o, a).is_some()) {
                return false;
            }
            let steps = self.kids(o, "step");
            let [step] = steps.as_slice() else {
                return false;
            };
            self.prop_s(*step, "axis") == "-->"
                && self.prop(*step, "property").is_some()
                && self.prop_s(*step, "matcher-kind") == "any"
                && self.kid(*step, "predicate").is_none()
                && self.kid(*step, "trait").is_none()
                && self.arbor.children(o).len() == 2
                && self
                    .kid(o, "projection")
                    .is_some_and(|p| self.prop_s(p, "kind") == "property")
        };
        let kids = self.arbor.children(e);
        let mut found = kids.iter().filter(|o| is_reference(o));
        match (found.next(), found.next()) {
            (Some(o), None) => Some(*o),
            _ => None,
        }
    }

    /// The comparison `e`, whose operand `reference` is a reference
    /// read, as a semi-join ([`RefUse`]): the comparison is written
    /// as one of the far table's column, under the name the far
    /// table stands under, and wrapped in the EXISTS that joins the
    /// far key to the column that refers.
    fn semi_join(
        &mut self,
        e: NodeId,
        reference: NodeId,
        qual: Option<&str>,
    ) -> Result<String, SqlError> {
        let step = self.kids(reference, "step")[0];
        let column = self.prop_s(step, "property");
        let near = self
            .near
            .clone()
            .or_else(|| (!self.from_table.is_empty()).then(|| self.from_table.clone()));
        let Some(near) = near else {
            return Err(not_pushed(
                Refusal::Resolution,
                "a '-->' resolution chain outside the conditions of the query's own table".into(),
            ));
        };
        let refers = self.column_ident(&column)?;
        let refers = self.own_column(refers);
        let slot = self.refs.len() + 1;
        let alias = format!("quarb_r{slot}");
        self.reference = Some((reference, alias.clone()));
        let cond = self.pred_expr(e, qual);
        self.reference = None;
        let cond = cond?;
        self.refs.push(RefUse {
            table: near,
            column,
            slot,
        });
        Ok(format!(
            "EXISTS (SELECT 1 FROM {} {alias} WHERE {alias}.{} = {refers} AND {cond})",
            ref_place('T', slot),
            ref_place('K', slot)
        ))
    }

    /// A condition beneath a negation inside a join's bracket, in
    /// SQL whose three truth values are the engine's there. The
    /// engine reads a key comparison (one that reads the other side
    /// of the join) as unknown for a null on either side and every
    /// other test as true or false; unknown passes through `!`,
    /// yields to a true under `||` and to a false under `&&`, and
    /// only a true admits the candidate. SQL's AND, OR and NOT keep
    /// the same table over TRUE, FALSE and UNKNOWN, and its
    /// comparison is unknown for a NULL as the key comparison is. So
    /// a key comparison is written as it stands, AND / OR / NOT as
    /// themselves, and every other test is made two-valued (`CASE
    /// WHEN … THEN 1 ELSE 0 END = 1`), since a NOT above it would
    /// otherwise keep SQL's UNKNOWN where the engine has a plain
    /// false to turn.
    fn join_cond3(&mut self, e: NodeId, qual: Option<&str>) -> Result<String, SqlError> {
        let kids = |ex: &mut Self, e: NodeId| -> Result<Vec<String>, SqlError> {
            ex.arbor
                .children(e)
                .into_iter()
                .map(|c| ex.join_cond3(c, qual))
                .collect()
        };
        match self.kind(e).as_str() {
            kind @ ("and" | "or") => {
                let op = kind.to_uppercase();
                Ok(format!("({})", kids(self, e)?.join(&format!(" {op} "))))
            }
            "not" => Ok(format!("NOT ({})", kids(self, e)?.join(" AND "))),
            "parens" => Ok(format!("({})", kids(self, e)?.join(" AND "))),
            "compare" if self.subtree_has_driver(e) => self.pred_expr(e, qual),
            _ => Ok(format!(
                "(CASE WHEN {} THEN 1 ELSE 0 END = 1)",
                self.pred_expr(e, qual)?
            )),
        }
    }

    fn pred_expr(&mut self, e: NodeId, qual: Option<&str>) -> Result<String, SqlError> {
        // A comparison of a reference, `::fk-->::col op …`: a
        // semi-join. (A negated ordering is first turned into the
        // negation of its ordering below, and the EXISTS is written
        // for the ordering: the negation stands outside it, as the
        // engine's does.)
        if self.refs_allowed
            && self.reference.is_none()
            && qual.is_none()
            && !self.in_on
            && self.kind(e) == "compare"
            && (self.ordering_of.is_some()
                || !matches!(self.prop_s(e, "op").as_str(), "!<" | "!<=" | "!>" | "!>="))
            && let Some(reference) = self.reference_operand(e)
        {
            return self.semi_join(e, reference, qual);
        }
        match self.kind(e).as_str() {
            "and" | "or" => {
                let op = self.kind(e).to_uppercase();
                let kids: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c, qual))
                    .collect::<Result<_, _>>()?;
                Ok(format!("({})", kids.join(&format!(" {op} "))))
            }
            "not" => {
                // SQL's `NOT` propagates UNKNOWN: `NOT (x = 5)` is
                // UNKNOWN for a NULL `x` and drops the row, but Quarb's
                // negation keeps it (the inner `value_eq` is false, so
                // its negation is true). A pushed plan says the
                // negation the way that keeps the row on every
                // engine: the condition as a CASE, which takes
                // UNKNOWN to its ELSE. Inside a join's bracket the
                // engine's own logic is three-valued for the key
                // comparisons and two-valued for the rest: a
                // negation with no key comparison beneath it is the
                // CASE form like any other, and one over a key
                // comparison is written in SQL's own three values
                // ([`join_cond3`]). (0.70 left both to the engine.)
                //
                // [`join_cond3`]: Self::join_cond3
                if self.strict && self.in_on && self.subtree_has_driver(e) {
                    let inner: Vec<String> = self
                        .arbor
                        .children(e)
                        .into_iter()
                        .map(|c| self.join_cond3(c, qual))
                        .collect::<Result<_, _>>()?;
                    return Ok(format!("NOT ({})", inner.join(" AND ")));
                }
                let inner: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c, qual))
                    .collect::<Result<_, _>>()?;
                // (The shown translation writes the same form. It
                // wrote the bare `NOT (…)`, which loses the row with a
                // NULL beneath the negation: `[!(::g = "a" || ::n =
                // 3)]` answered five ids from the statement shown
                // where the query answers six. The CASE form is
                // portable, so it is the exact form in both modes.
                // The review of 2026-12-17, bridges-sql B-ES1.)
                Ok(format!(
                    "(CASE WHEN {} THEN 0 ELSE 1 END = 1)",
                    inner.join(" AND ")
                ))
            }
            "parens" => {
                let inner: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c, qual))
                    .collect::<Result<_, _>>()?;
                Ok(format!("({})", inner.join(" AND ")))
            }
            // A negated ordering, `a !> b`, is the negation of its
            // ordering (the user's ruling of 2026-11-29: "(a !op b)
            // === !(a op b)"), and is written as the negation is:
            // the CASE that takes UNKNOWN to its ELSE, so the row
            // with a NULL on a side is kept, as the engine keeps it;
            // over a join's key, SQL's own three values, where a
            // NULL key is unknown to the engine too.
            "compare"
                if self.ordering_of.is_none()
                    && matches!(self.prop_s(e, "op").as_str(), "!<" | "!<=" | "!>" | "!>=") =>
            {
                self.ordering_of = Some(match self.prop_s(e, "op").as_str() {
                    "!<" => "<",
                    "!<=" => "<=",
                    "!>" => ">",
                    _ => ">=",
                });
                let ordering = self.pred_expr(e, qual);
                self.ordering_of = None;
                let ordering = ordering?;
                if self.strict && !(self.in_on && self.subtree_has_driver(e)) {
                    return Ok(format!("(CASE WHEN {ordering} THEN 0 ELSE 1 END = 1)"));
                }
                Ok(format!("NOT ({ordering})"))
            }
            "compare" => {
                let op = match self.ordering_of.take() {
                    Some(ordering) => ordering.to_string(),
                    None => self.prop_s(e, "op"),
                };
                let kids = self.arbor.children(e);
                // A comparison against a bare `null` literal. Quarb's
                // `value_eq` treats NULL as an ordinary value
                // (`value_eq(NULL, NULL)` is true, `value_eq(NULL, x)`
                // false), so `= null` keeps exactly the NULL rows and
                // `!= null` the non-NULL rows. SQL's `= NULL` / `<>
                // NULL` are always UNKNOWN and drop every row; the
                // `IS [NOT] NULL` forms are provably identical (and
                // portable across every target dialect).
                if matches!(op.as_str(), "=" | "!=")
                    && (self.is_null_literal(kids[0]) || self.is_null_literal(kids[1]))
                {
                    let other = if self.is_null_literal(kids[0]) {
                        kids[1]
                    } else {
                        kids[0]
                    };
                    // A comparison with the literal null is the
                    // presence test wherever it stands, inside a join
                    // condition too (ruling 2026-11-18: no key
                    // comparison, true or false): IS [NOT] NULL. In
                    // 0.69 the engine left it unknown there and the
                    // plan was refused.
                    let col = self.operand(other, qual)?;
                    return Ok(if op == "=" {
                        format!("{col} IS NULL")
                    } else {
                        format!("{col} IS NOT NULL")
                    });
                }
                // JSON-column-path pushdown: `[/col/a/b:: = 'lit']`
                // navigates into a JSON column and compares a fixed
                // path to a string literal. Only this exact shape —
                // fixed object path, string equality, and a literal
                // that does NOT look numeric — is provably identical
                // to the client-side graft (each engine's scalar
                // extractor unquotes to text, and an absent path or
                // non-string value excludes the row on both sides,
                // matching Quarb's `value_eq` on non-numeric text).
                // Numeric casts, `!=`, wildcards, and deeper
                // predicates fall through to the ordinary operand
                // logic below, which refuses the navigation; the
                // partial-pushdown prefilter ladder picks those up
                // with superset semantics. Enabled only when a
                // dialect is set.
                if op == "="
                    && let Some(dialect) = self.dialect
                {
                    for (pi, li) in [(0usize, 1usize), (1, 0)] {
                        if self.is_text_literal(kids[li])
                            && let Some((col, path)) = self.json_path(kids[pi])
                        {
                            self.note_json_column(kids[pi], &col);
                            // A comparison with a number on one side
                            // reads the other side as a number: '150'
                            // matches the JSON numbers 150 and 150.0
                            // (and the JSON string "150", two texts;
                            // the string "150.0" is another text). No
                            // engine's text extractor reads a literal
                            // that way, so the pushed compare would
                            // drop rows the graft keeps. Refuse; the
                            // prefilter ladder handles it as a
                            // superset.
                            let raw = self
                                .prop(kids[li], "value")
                                .map(|v| v.to_string())
                                .unwrap_or_default();
                            if raw.trim().parse::<f64>().is_ok() {
                                return Err(mismatch(
                                    Refusal::Type,
                                    "a text literal that reads as a number is \
                                     compared with a JSON number as a number in \
                                     Quarb, and no SQL extractor does that"
                                        .into(),
                                ));
                            }
                            // An extractor answers a container as
                            // its JSON text (SQLite `[1,2]`,
                            // PostgreSQL `[1, 2]`), so a literal that
                            // is such a text equalled the array or
                            // the object itself, which has no value
                            // in the graft: the push kept a row the
                            // scan drops. No scalar's text opens
                            // with a bracket or a brace that a
                            // container's does not, so such a
                            // literal rides the prefilter.
                            if raw.starts_with('[') || raw.starts_with('{') {
                                return Err(mismatch(
                                    Refusal::Type,
                                    "a text literal that opens like a JSON container \
                                     could equal an array's or an object's own text \
                                     in the extractor, which has no value in Quarb"
                                        .into(),
                                ));
                            }
                            let lit = self.operand(kids[li], qual)?;
                            let under = self.under(qual);
                            let extract = json_extract(dialect, under.as_deref(), &col, &path);
                            return Ok(json_valid_guard(
                                dialect,
                                under.as_deref(),
                                &col,
                                format!("{extract} = {lit}"),
                            ));
                        }
                    }
                    // The property form, `[/col/a::b = 'lit']`: the
                    // same question on a scalar, and on an array of
                    // scalars the list, which equals the literal when
                    // any item does (an array that holds a container
                    // is no property). SQLite says both in one
                    // condition, exactly: the scalar branch by the
                    // value's type and text, the array branch by
                    // `json_each`. The other engines' array branches
                    // are not verified live, so there the shape rides
                    // the prefilter (PostgreSQL) or the scan.
                    for (pi, li) in [(0usize, 1usize), (1, 0)] {
                        if self.is_text_literal(kids[li])
                            && let Some((col, path)) = self.json_property_path(kids[pi])
                        {
                            self.note_json_column(kids[pi], &col);
                            let raw = self
                                .prop(kids[li], "value")
                                .map(|v| v.to_string())
                                .unwrap_or_default();
                            if raw.trim().parse::<f64>().is_ok() {
                                return Err(mismatch(
                                    Refusal::Type,
                                    "a text literal that reads as a number is \
                                     compared with a JSON number as a number in \
                                     Quarb, and no SQL extractor does that"
                                        .into(),
                                ));
                            }
                            // `json_each` names its own columns; an
                            // unqualified JSON column of one of those
                            // names would read as them inside it.
                            let shadowed = qual.is_none()
                                && JSON_EACH_COLUMNS.contains(&col.to_ascii_lowercase().as_str());
                            if dialect != Dialect::Sqlite || shadowed {
                                return Err(mismatch(
                                    Refusal::Type,
                                    "a property of a JSON value may be a list (an \
                                     array of scalars equals the literal when any \
                                     item does); only SQLite's condition carries \
                                     that branch whole; this shape rides the \
                                     partial prefilter"
                                        .into(),
                                ));
                            }
                            let lit = self.operand(kids[li], qual)?;
                            let under = self.under(qual);
                            let qcol = match &under {
                                Some(q) => format!("{q}.{col}"),
                                None => col.clone(),
                            };
                            let at = format!("'$.{}'", path.join("."));
                            let ty = format!("json_type({qcol}, {at})");
                            let ex = json_extract(dialect, under.as_deref(), &col, &path);
                            // (a key of the driving table's column:
                            // the questions are asked of that table)
                            if qual.is_none() {
                                self.note_json_key(&col, &path);
                            }
                            return Ok(json_valid_guard(
                                dialect,
                                under.as_deref(),
                                &col,
                                format!(
                                    "(({ty} = 'text' AND {ex} = {lit}) OR ({ty} = 'array' \
                                     AND EXISTS (SELECT 1 FROM json_each({qcol}, {at}) \
                                     WHERE json_each.type = 'text' AND json_each.value = {lit}) \
                                     AND NOT EXISTS (SELECT 1 FROM json_each({qcol}, {at}) \
                                     WHERE json_each.type IN ('array', 'object'))))"
                                ),
                            ));
                        }
                    }
                }
                // Any other JSON-path comparison: name the real
                // reason, not the generic flat-rows refusal — only
                // fixed-path string equality is provably identical
                // (a comparison with a number reads the other side
                // as a number, and no engine's extractor does). The
                // partial prefilter ladder covers these shapes.
                if self.dialect.is_some() {
                    for side in [kids[0], kids[1]] {
                        if self.json_path(side).is_some()
                            || self.json_path_loose(side).is_some()
                            || self.json_property_path(side).is_some()
                        {
                            return Err(mismatch(
                                Refusal::Type,
                                // (what narrows the fetch is told by
                                // its own line, where something does:
                                // the note promised "the partial
                                // prefilter" of a shape that sends
                                // none; the review of 2026-11-26, A30)
                                //
                                // (and the number's reason is given
                                // where a number is compared: `!=
                                // "Troy"` was told of a number too)
                                if [kids[0], kids[1]].iter().any(|&k| {
                                    self.kind(k) == "literal"
                                        && matches!(
                                            self.prop_s(k, "type").as_str(),
                                            "int" | "float"
                                        )
                                }) {
                                    "a JSON-path comparison pushes whole only as \
                                     fixed-path string equality (a comparison with \
                                     a number reads the other side as a number, and \
                                     no extractor does that)"
                                        .into()
                                } else {
                                    "a JSON-path comparison pushes whole only as \
                                     fixed-path string equality, '=' against a text \
                                     at a path of names"
                                        .into()
                                },
                            ));
                        }
                    }
                }
                // Quarb compares by value; SQL by the column's type.
                // A column against a numeric literal is the scan's
                // comparison only on a numeric-typed column, and
                // against a text literal only on a column that is
                // not (MySQL reads `n = 'abc'` as `n = 0`): the
                // catalog decides, so both are recorded for the
                // caller. A numeric-looking TEXT literal meets
                // numbers as a number in Quarb and compares as text
                // in SQL, on every engine, so it does not push. A
                // regex is no value: its refusal below is the
                // pattern's, whatever its text reads as.
                if self.strict && !matches!(op.as_str(), "==" | "!==") {
                    // Two values of the row compared with each other
                    // (`[::a = ::b]`, a join's `::album_id =
                    // $$0::id`, `[::n + 1 > ::m]`): the engine
                    // compares by value, so two texts that read as
                    // numbers compare as numbers ('1.0' equals '1',
                    // '10' is above '9'), and SQL compares two text
                    // columns as texts. The two agree where every
                    // column compared is numeric: the catalog
                    // decides. (They were pushed unchecked: over
                    // text columns the plan answered other rows.)
                    let value =
                        |k: NodeId| matches!(self.kind(k).as_str(), "path" | "context" | "arith");
                    if value(kids[0]) && value(kids[1]) {
                        // two plain columns are a pair, held to one
                        // class by the catalog (the rule of
                        // 2026-11-29: two texts compare as texts in
                        // the engine too); anything computed is a
                        // number or nothing
                        // Where the database compares two text
                        // columns under their collation, a pair is
                        // the scan's only as two numbers: MySQL and
                        // SQL Server fold case and accents by
                        // default under every operator, and
                        // PostgreSQL orders two texts by the
                        // database's collation (its equality is
                        // exact). The engine compares the
                        // characters. (Every pair was held to "both
                        // numeric, or both text compared exactly",
                        // and MySQL's catalog calls a text column
                        // exact for the comparison with a literal,
                        // which the plan writes over the bytes: so
                        // `[::a = ::b]` and a join by a text key
                        // were pushed plain. On MySQL 8.4 `faust`
                        // equalled `FAUST` and `eleve` equalled
                        // `élève` under the plan, and neither under
                        // the scan. In 0.76.0.)
                        let by_collation = match self.dialect {
                            Some(Dialect::MySql) | Some(Dialect::Mssql) => true,
                            Some(Dialect::Postgres) => !matches!(op.as_str(), "=" | "!="),
                            _ => false,
                        };
                        match (self.column_operand(kids[0]), self.column_operand(kids[1])) {
                            (Some(a), Some(b)) if by_collation => {
                                let held = &mut self.column_types.collated;
                                if self.strict && !held.iter().any(|p| p.0 == a && p.1 == b) {
                                    held.push((a, b));
                                }
                            }
                            (Some(a), Some(b)) => {
                                if !self.column_types.pairs.iter().any(|p| p.0 == a && p.1 == b) {
                                    self.column_types.pairs.push((a, b));
                                }
                            }
                            (a, b) => {
                                self.assume_numeric(a);
                                self.assume_numeric(b);
                            }
                        }
                        // SQLite compares a whole number with a
                        // float exactly, the engine as two floats:
                        // every two columns the comparison reads are
                        // held to one kind ([`ColumnTypes::one_kind`]).
                        if self.dialect == Some(Dialect::Sqlite) {
                            let mut columns = Vec::new();
                            for k in [kids[0], kids[1]] {
                                self.plain_columns(k, &mut columns);
                            }
                            for (i, a) in columns.iter().enumerate() {
                                for b in &columns[i + 1..] {
                                    let held = &mut self.column_types.one_kind;
                                    if !held
                                        .iter()
                                        .any(|p| (&p.0, &p.1) == (a, b) || (&p.0, &p.1) == (b, a))
                                    {
                                        held.push((a.clone(), b.clone()));
                                    }
                                }
                            }
                        }
                        self.column_types.columns_compared = true;
                    }
                    // A text literal against anything but a plain
                    // column: a computed value is a number or
                    // nothing, and SQL orders a number below any
                    // text where the engine says the two never meet.
                    for (ci, li) in [(0usize, 1usize), (1, 0)] {
                        if self.is_text_literal(kids[li]) && self.kind(kids[ci]) == "arith" {
                            return Err(mismatch(
                                Refusal::Type,
                                "a text literal compared with a computed value (SQL orders a \
                                 number below every text; to the engine the two never meet)"
                                    .into(),
                            ));
                        }
                    }
                    for (ci, li) in [(0usize, 1usize), (1, 0)] {
                        let Some(column) = self.column_operand(kids[ci]) else {
                            continue;
                        };
                        if self.kind(kids[li]) != "literal" {
                            continue;
                        }
                        let numeric = self
                            .prop(kids[li], "value")
                            .is_some_and(|v| Value::Str(v.to_string()).numeric_reading().is_some());
                        // (A text literal that writes a quantity or
                        // a span is a text to the engine as to the
                        // database, and is pushed as written: two
                        // texts compare as texts, the user's ruling
                        // of 2026-11-29. For a day it was refused
                        // here, when two such texts compared as the
                        // quantities.)
                        let text = match (self.prop_s(kids[li], "type").as_str(), numeric) {
                            ("null", _) => continue,
                            ("text", true) => {
                                return Err(mismatch(
                                    Refusal::Type,
                                    "a text literal that reads as a number is \
                                     compared with a number as a number in Quarb, \
                                     and as text in SQL"
                                        .into(),
                                ));
                            }
                            ("text", false) => true,
                            (_, true) => false,
                            // A boolean or a quantity against a
                            // column: to the engine a number never
                            // equals a boolean, and a database reads
                            // `true` as 1 (`[::flag = true]` pushed
                            // answered the rows holding 1, the scan
                            // none); a quantity has no SQL form.
                            (kind, false) if self.strict => {
                                // ("an instant literal")
                                let a = match kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
                                    true => "an",
                                    false => "a",
                                };
                                return Err(mismatch(
                                    Refusal::Type,
                                    format!(
                                        "{a} {kind} literal against a column (a database \
                                         compares it its own way)"
                                    ),
                                ));
                            }
                            (_, false) => continue,
                        };
                        if !text {
                            self.note_numeric(column);
                        } else if !self.column_types.text.contains(&column) {
                            self.column_types.text.push(column);
                        }
                    }
                }
                let l = self.operand(kids[0], qual)?;
                // Ruling #33: a pattern literal on `=` pushes as
                // LIKE — a `%` per star, each literal segment
                // escaped, in order. Anchoring matches exactly:
                // LIKE anchors both ends, a flanking star lifts
                // one. The case-folding caveat is `*=`'s; `!=`
                // with a pattern rides the scan (NOT LIKE drops
                // the NULL rows Quarb keeps).
                if self.kind(kids[1]) == "pattern" {
                    if op.as_str() != "=" {
                        // the operator as it is written beside a
                        // pattern, `==` and `!==` (the reflected one
                        // was printed, and the reader sent to `=`)
                        let written = match op.as_str() {
                            "!=" => "!==".to_string(),
                            other => other.to_string(),
                        };
                        return Err(not_pushed(
                            Refusal::Pattern,
                            format!("a pattern literal on '{written}' (only '==' pushes)"),
                        ));
                    }
                    // PostgreSQL's LIKE is case-sensitive under its
                    // deterministic collations — provably what the
                    // pattern test does — so the strict push is
                    // sound there (and a prefix pattern is
                    // index-sargable server-side). Everywhere else
                    // case folding is ambient state (SQLite pragma,
                    // MySQL/MSSQL collation), so strict refuses.
                    if self.strict && self.dialect != Some(Dialect::Postgres) {
                        return Err(mismatch(
                            Refusal::Pattern,
                            "LIKE case folding differs per engine \
                             (provably case-sensitive only on PostgreSQL)"
                                .into(),
                        ));
                    }
                    if !self.strict {
                        self.notes.push(
                            "pattern → LIKE: Quarb's pattern test is \
                             case-sensitive; LIKE folds case on \
                             SQLite/MySQL but not PostgreSQL"
                                .to_string(),
                        );
                    }
                    // LIKE is the pattern's test over a column whose
                    // text PostgreSQL compares as it stands (a
                    // `char(n)` is read without its padding there, a
                    // `citext` without its case): the catalog says
                    let column = self.column_operand(kids[0]);
                    self.assume_text(column);
                    let mut like = String::new();
                    for kid in self.arbor.children(kids[1]) {
                        match self.kind(kid).as_str() {
                            "star" => like.push('%'),
                            _ => {
                                let raw = self
                                    .prop(kid, "value")
                                    .map(|v| v.to_string())
                                    .unwrap_or_default();
                                like.push_str(
                                    &raw.replace('\\', "\\\\")
                                        .replace('%', "\\%")
                                        .replace('_', "\\_")
                                        .replace('\'', "''"),
                                );
                            }
                        }
                    }
                    return Ok(format!("{l} LIKE '{like}' ESCAPE '\\'"));
                }
                let r = self.operand(kids[1], qual)?;
                // Which sides can be NULL: every side that is no
                // literal. And whether this is a key comparison of a
                // join condition, which the engine leaves unknown for
                // a null on either side, as SQL does: there the plain
                // operators are the engine's own.
                let nullable: Vec<&str> = [(kids[0], l.as_str()), (kids[1], r.as_str())]
                    .into_iter()
                    .filter(|(k, _)| self.kind(*k) != "literal")
                    .map(|(_, sql)| sql)
                    .collect();
                let keyed = self.in_on
                    && (self.subtree_has_driver(kids[0]) || self.subtree_has_driver(kids[1]));
                // A text column against a text literal. The engine
                // compares two texts by their characters: case,
                // accents and trailing spaces all tell, and an order
                // is the order of their UTF-8 bytes. A database
                // compares under the column's collation, and what
                // that is differs by engine:
                // - MySQL and MariaDB fold case and accents and pad
                //   with spaces by default ('holst' met 'Holst',
                //   'Holst ' and 'hölst'), so the comparison is
                //   written over the UTF-8 bytes of both sides, with
                //   the collation's own equality kept beside an `=`
                //   for the index it can use;
                // - PostgreSQL's `=` is exact under its deterministic
                //   collations and its order is the collation's: an
                //   order is written under "C", the order of bytes;
                // - SQL Server folds case by default and no server
                //   stood here to hold another form against: the
                //   comparison stays with the engine there (an `=`
                //   still narrows the fetch, through the partial
                //   plan);
                // - SQLite compares bytes unless the column is
                //   declared under a collation, which its catalog
                //   reports; DuckDB compares bytes;
                // - Oracle reads the empty text as NULL: a comparison
                //   against `""` is unknown for every row there,
                //   where the engine compares two texts (and a NULL
                //   cell is not `""`). `[::name != ""]` was written
                //   `(name <> '' OR name IS NULL)`, which keeps the
                //   NULL rows alone where the engine keeps every
                //   row. No Oracle stood here to hold a form
                //   against, so the comparison stays with the engine
                //   (found by reading, at an outside review's
                //   question; lang, 2026-11-30).
                let text_pair = self.strict
                    && ((self.is_text_literal(kids[1]) && self.column_operand(kids[0]).is_some())
                        || (self.is_text_literal(kids[0])
                            && self.column_operand(kids[1]).is_some()));
                if text_pair && matches!(op.as_str(), "=" | "!=" | "<" | "<=" | ">" | ">=") {
                    match self.dialect {
                        Some(Dialect::Mssql) => {
                            return Err(mismatch(
                                Refusal::Type,
                                "a text comparison follows the database's collation on SQL \
                                 Server (case, accents and trailing spaces), where the engine \
                                 compares the characters"
                                    .into(),
                            ));
                        }
                        Some(Dialect::MySql) => {
                            let bytes = |s: &str| format!("BINARY CONVERT({s} USING utf8mb4)");
                            let (bl, br) = (bytes(&l), bytes(&r));
                            return Ok(match op.as_str() {
                                "=" => format!("({l} = {r} AND {bl} = {br})"),
                                // (a join's key comparison stays
                                // unknown for a null, as SQL's is)
                                "!=" if keyed => format!("{bl} <> {br}"),
                                "!=" => {
                                    let column = nullable.first().copied().unwrap_or(l.as_str());
                                    format!("({bl} <> {br} OR {column} IS NULL)")
                                }
                                order => format!("{bl} {order} {br}"),
                            });
                        }
                        Some(Dialect::Postgres) if !matches!(op.as_str(), "=" | "!=") => {
                            return Ok(format!("{l} {op} {r} COLLATE \"C\""));
                        }
                        Some(Dialect::Oracle) if l == "''" || r == "''" => {
                            return Err(mismatch(
                                Refusal::Type,
                                "a comparison against the empty text is unknown for every row \
                                 on Oracle, which reads '' as NULL, where the engine compares \
                                 the texts"
                                    .into(),
                            ));
                        }
                        _ => {}
                    }
                }
                // SQLite compares a whole number with a float
                // exactly, and the engine as two floats. A whole
                // literal that no float holds, against a column, is
                // therefore written twice: as it stands for the
                // values that are no floats, and as the float nearest
                // it for those that are, which is what the engine
                // compares a float with. (`[::r = 9007199254740993]`
                // over a float column found the rows of
                // 9007199254740992.0 scanned and none by the plan:
                // the review of 2026-12-17, bridges-sql B-P3.) Each
                // half keeps its own comparison on the column, so a
                // key looked up by a 64-bit id is still found by its
                // index.
                let split = match self.dialect {
                    Some(Dialect::Sqlite) => {
                        [(0usize, 1usize), (1, 0)].into_iter().find_map(|(ci, li)| {
                            self.column_operand(kids[ci])?;
                            if self.kind(kids[li]) != "literal" {
                                return None;
                            }
                            match self.prop(kids[li], "value") {
                                Some(Value::Int(n)) if (n as f64) as i128 != n as i128 => {
                                    Some((ci, n))
                                }
                                _ => None,
                            }
                        })
                    }
                    _ => None,
                };
                // (the literal's place in what is written below)
                const HOLE: &str = "\u{0}";
                let (written_l, written_r, split) = match split {
                    Some((0, n)) => (l.clone(), HOLE.to_string(), Some((l.clone(), r.clone(), n))),
                    Some((_, n)) => (HOLE.to_string(), r.clone(), Some((r.clone(), l.clone(), n))),
                    None => (l.clone(), r.clone(), None),
                };
                // (what the forms below write: `nullable` keeps the
                // two sides as they are)
                let (l, r) = (&written_l, &written_r);
                let plain = match op.as_str() {
                    // Two NULLs are equal in Quarb (`value_eq`), and
                    // SQL's `=` is UNKNOWN for them: an equality of
                    // two columns says the second case too. (It was
                    // pushed as the bare `a = b`, which dropped the
                    // row where both are NULL.)
                    // (the shown translation writes it too: ruling
                    // 2026-11-24, an exact form is the translation)
                    "=" if !keyed && nullable.len() == 2 => {
                        format!("({l} = {r} OR ({l} IS NULL AND {r} IS NULL))")
                    }
                    "=" => format!("{l} = {r}"),
                    // Quarb's `!=` holds for a NULL against a value
                    // and fails for two NULLs; SQL's `<>` is UNKNOWN
                    // for either. The plan adds the cases `<>` leaves
                    // out, in SQL every engine reads.
                    // (The shown translation kept the bare `<>` with
                    // a note of the rows it drops; it writes the
                    // exact form now, as the plan does.)
                    "!=" if !keyed => match nullable.as_slice() {
                        [] => format!("{l} <> {r}"),
                        [one] => format!("({l} <> {r} OR {one} IS NULL)"),
                        _ => format!(
                            "({l} <> {r} OR ({l} IS NULL AND {r} IS NOT NULL) OR ({l} IS NOT \
                             NULL AND {r} IS NULL))"
                        ),
                    },
                    "!=" => format!("{l} <> {r}"),
                    "<" | "<=" | ">" | ">=" => format!("{l} {op} {r}"),
                    // SQLite's instr is a substring test by bytes,
                    // case and all, as `*=` is; the column is a text
                    // one (recorded above with the literal: a number
                    // would be searched in SQLite's rendering of it,
                    // not the engine's). A NULL has no substring on
                    // either side.
                    "*=" if self.strict
                        && self.dialect == Some(Dialect::Sqlite)
                        && self.is_text_literal(kids[1])
                        && self.column_operand(kids[0]).is_some() =>
                    {
                        format!("instr({l}, {r}) > 0")
                    }
                    "*=" => {
                        // The same PostgreSQL rung as the pattern
                        // literal above: LIKE is provably
                        // case-sensitive there, so `*=` pushes
                        // strict too.
                        if self.strict && self.dialect != Some(Dialect::Postgres) {
                            return Err(mismatch(
                                Refusal::Pattern,
                                "LIKE case folding differs per engine \
                                 (a substring test is pushed on SQLite as instr and on \
                                 PostgreSQL as LIKE)"
                                    .into(),
                            ));
                        }
                        // The pattern must be a text literal: a
                        // column or computed operand holds a value,
                        // not a pattern, and SQL LIKE cannot express
                        // "contains that value" portably.
                        if !self.is_text_literal(kids[1]) {
                            return Err(not_pushed(
                                Refusal::Pattern,
                                "'*=' with a non-literal pattern".into(),
                            ));
                        }
                        self.notes.push(
                            "*= → LIKE: Quarb's substring test is case-sensitive; LIKE \
                             folds case on SQLite/MySQL but not PostgreSQL"
                                .to_string(),
                        );
                        // Escape LIKE's metacharacters, then quote.
                        // The explicit ESCAPE makes '\' the escape
                        // everywhere — SQLite, MSSQL, and Oracle
                        // have no default escape character.
                        let raw = self
                            .prop(kids[1], "value")
                            .map(|v| v.to_string())
                            .unwrap_or_default();
                        let pat = raw
                            .replace('\\', "\\\\")
                            .replace('%', "\\%")
                            .replace('_', "\\_")
                            .replace('\'', "''");
                        format!("{l} LIKE '%{pat}%' ESCAPE '\\'")
                    }
                    "==" | "!==" => {
                        return Err(mismatch(
                            Refusal::Pattern,
                            "regex matching means a different REGEXP engine per \
                             backend; regexes run engine-side"
                                .into(),
                        ));
                    }
                    other => {
                        return Err(not_pushed(
                            Refusal::Operator,
                            format!("the '{other}' comparison"),
                        ));
                    }
                };
                Ok(match split {
                    Some((column, whole, n)) => {
                        let float = Value::Float(n as f64).to_string();
                        format!(
                            "((typeof({column}) <> 'real' AND {}) OR (typeof({column}) = 'real' \
                             AND {}))",
                            plain.replace(HOLE, &whole),
                            plain.replace(HOLE, &float)
                        )
                    }
                    None => plain,
                })
            }
            // A bare truthy operand.
            _ => {
                if self.strict {
                    return Err(mismatch(
                        Refusal::Type,
                        "truthiness diverges (0 and '' are falsy in Quarb)".into(),
                    ));
                }
                self.differs(
                    d::FLAG_NOT_TRANSLATED,
                    "IS NOT NULL: a flag predicate, '[::c]', keeps a row whose value is there \
                     and truthy, where 'c IS NOT NULL' keeps a zero and an empty text as well",
                )?;
                Ok(format!("{} IS NOT NULL", self.operand(e, qual)?))
            }
        }
    }

    fn operand(&mut self, o: NodeId, qual: Option<&str>) -> Result<String, SqlError> {
        match self.kind(o).as_str() {
            "literal" => {
                let v = self.prop(o, "value").unwrap_or(Value::Null);
                match self.prop_s(o, "type").as_str() {
                    "text" => {
                        let s = v.to_string();
                        // No single escaping is portable across the
                        // pushdown's target dialects: MySQL (default
                        // sql_mode) and BigQuery read `\` as an escape
                        // while SQLite/PostgreSQL/DuckDB take it
                        // literally, and BigQuery rejects the `''`
                        // quote-doubling the others require. A literal
                        // carrying either character cannot be pushed as
                        // provably identical SQL, so refuse it and let
                        // the caller scan. (The display translation
                        // keeps its best-effort `''`-doubling.)
                        if self.strict && (s.contains('\'') || s.contains('\\')) {
                            return Err(mismatch(
                                Refusal::Name,
                                "a text literal with a quote or backslash \
                                 has no escaping portable across SQL dialects"
                                    .into(),
                            ));
                        }
                        Ok(format!("'{}'", s.replace('\'', "''")))
                    }
                    "null" => Ok("NULL".to_string()),
                    // A float at or past 2^53 holds no whole number
                    // exactly. The engine compares an integer with a
                    // float as two doubles, and a database compares
                    // them exactly: `[::n = 9223372036854775808]`
                    // found the row of 9223372036854775807 scanned
                    // and none by the plan, and `[::n =
                    // 9007199254740992.0]` two rows scanned and one
                    // by the plan (the review of 2026-12-17,
                    // bridges-sql B-P3; the JSON prefilter has had
                    // the rule). A whole number written as one is an
                    // integer on both sides, and is pushed.
                    _ if self.strict
                        && matches!(v, Value::Float(f) if f.abs() >= 9_007_199_254_740_992.0) =>
                    {
                        Err(mismatch(
                            Refusal::Type,
                            "a float at or past 2^53: the engine compares a whole number with \
                             it as two doubles, and the database compares them exactly"
                                .into(),
                        ))
                    }
                    _ => Ok(v.to_string()),
                }
            }
            "path" => {
                // the reference a semi-join is being written for:
                // the far table's column, under the far table's name
                if let Some((reference, alias)) = self.reference.clone()
                    && reference == o
                {
                    let p = self.kid(o, "projection").ok_or_else(|| {
                        not_pushed(Refusal::Operator, "an empty path operand".into())
                    })?;
                    let col = self.projection_col(p)?;
                    let col = self.column_ident(&col)?;
                    return Ok(format!("{alias}.{col}"));
                }
                if self.kid(o, "step").is_some() {
                    // A step here is either navigation (refused) or
                    // a resolution chain (refused with the reason).
                    let s = self.kids(o, "step")[0];
                    if self.prop_s(s, "axis") == "-->" {
                        // Where the caller resolves references
                        // against a catalog, the one this is was no
                        // plain comparison's: the reason says what a
                        // plan does follow. Elsewhere (the shown
                        // translation, a door that asks no catalog)
                        // the planner has the query alone.
                        let reason = if self.refs_allowed {
                            "a '-->' resolution outside what a plan follows, which is one \
                             reference of one step, compared in a condition of the query's \
                             own table (a chain, a condition on the step, arithmetic over \
                             it and two references in one comparison stay with the engine) \
                             — spell the join with '<=>' to export it"
                        } else {
                            "a '-->' resolution chain: the foreign-key targets live in \
                             the schema, not the query — spell the join with '<=>' to \
                             export it"
                        };
                        return Err(not_pushed(Refusal::Resolution, reason.into()));
                    }
                    return Err(not_pushed(
                        Refusal::Resolution,
                        "navigation inside a predicate (SQL rows are flat)".into(),
                    ));
                }
                let p = self
                    .kid(o, "projection")
                    .ok_or_else(|| not_pushed(Refusal::Operator, "an empty path operand".into()))?;
                let col = self.projection_col(p)?;
                let col = self.column_ident(&col)?;
                // a read through a mark: the row the mark names
                let (named, any) = self.mark_anchor(o);
                if any {
                    let Some(name) = named else {
                        return Err(not_pushed(
                            Refusal::State,
                            "a mark read by ordinal, or of several marks".into(),
                        ));
                    };
                    if self.join_marks.contains(&name) {
                        // `$$.al::col`: the witness, as `$$1::col`
                        if self.in_on {
                            return Err(not_pushed(
                                Refusal::Join,
                                "the joined expression's own mark inside its ON".into(),
                            ));
                        }
                        let Some(join) = self.join_sql.clone() else {
                            return Err(not_pushed(
                                Refusal::Join,
                                "a join mark outside a correlation join".into(),
                            ));
                        };
                        return Ok(format!("{join}.{col}"));
                    }
                    if self.from_marks.contains(&name) {
                        // `$$.t::col`: the driver's row, as `$$0::col`
                        // in the ON
                        return Ok(if self.join_sql.is_some() {
                            format!("{}.{col}", self.from_sql.clone())
                        } else {
                            match qual {
                                Some(q) => format!("{q}.{col}"),
                                None => self.own_column(col),
                            }
                        });
                    }
                    return Err(not_pushed(
                        Refusal::State,
                        format!("a read of the mark '.{name}' (not a row of the query's tables)"),
                    ));
                }
                Ok(match qual {
                    Some(q) => format!("{q}.{col}"),
                    None => self.own_column(col),
                })
            }
            "context" => {
                // `$$1::col` — the joined expression's witness, in
                // pipeline position: the joined table's column.
                // Anything else is outside the verified-safe set.
                let p = self
                    .kid(o, "projection")
                    .ok_or_else(|| not_pushed(Refusal::Join, "a bare '$$N' reference".into()))?;
                let col = self.projection_col(p)?;
                let col = self.column_ident(&col)?;
                if matches!(self.prop(o, "index"), Some(Value::Int(0))) {
                    // `$$0::col` — the driver, legal only inside the
                    // joined expression's ON bracket (the parser
                    // refuses it anywhere else).
                    if !self.in_on {
                        return Err(not_pushed(
                            Refusal::Join,
                            "a '$$0' reference outside the join's ON".into(),
                        ));
                    }
                    if self.kid(o, "step").is_some() {
                        return Err(not_pushed(
                            Refusal::Join,
                            "a '$$0' reference beyond a plain column ($$0::col)".into(),
                        ));
                    }
                    return Ok(format!("{}.{col}", self.from_sql.clone()));
                }
                if self.in_on {
                    return Err(not_pushed(
                        Refusal::Join,
                        "a '$$N' reference inside the ON (the driver is '$$0')".into(),
                    ));
                }
                let Some(join) = self.join_sql.clone() else {
                    return Err(not_pushed(
                        Refusal::Join,
                        "a '$$N' reference outside a correlation join".into(),
                    ));
                };
                match self.prop(o, "index") {
                    Some(Value::Int(1)) => Ok(format!("{join}.{col}")),
                    None => Err(not_pushed(Refusal::Join, "a bare '$$N' reference".into())),
                    Some(v) => Err(not_pushed(
                        Refusal::Join,
                        format!("$${v} beyond a two-branch correlation"),
                    )),
                }
            }
            "invoking" => {
                // `$$__::col` — the invoking position of an enclosing
                // query body, never the driver (that is `$$0`, a
                // context of index 0, since draft 153). SQL has no
                // enclosing body to read.
                Err(not_pushed(
                    Refusal::Join,
                    "a '$$__' reference (the driver inside the ON is '$$0')".into(),
                ))
            }
            "arith" => {
                let op = self.prop_s(o, "op");
                let kids = self.arbor.children(o);
                // The engine computes with values: a text that reads
                // as a number is one, any other text gives null. SQL
                // computes by the column's type (SQLite reads 'abc'
                // as 0, so `::a + 1 = 1` answered such rows). A
                // column computed with is a numeric one, by the
                // catalog; a text literal is not computed with.
                if self.strict {
                    for &k in &kids {
                        if self.is_text_literal(k) {
                            return Err(mismatch(
                                Refusal::Type,
                                "arithmetic with a text literal (the engine reads the number \
                                 it spells; SQL's reading differs per engine)"
                                    .into(),
                            ));
                        }
                        let column = self.column_operand(k);
                        if let Some(c) = &column
                            && self.strict
                            && !self.column_types.computed.contains(c)
                        {
                            self.column_types.computed.push(c.clone());
                        }
                        self.assume_numeric(column);
                    }
                }
                // `div` is the true division: 7 div 2 is 3.5, and a
                // division by zero answers inf or nan. SQL's `/`
                // divides two integers as integers on most engines,
                // and answers NULL or an error for a zero divisor.
                // So the plan divides only by a number written in
                // the query that is not zero, with the dividend
                // read as a float. (It was pushed as the bare `/`:
                // `::n div 4` answered 2 where the scan answers 2.5.)
                if self.strict && op == "div" {
                    let nonzero = self.kind(kids[1]) == "literal"
                        && self
                            .prop(kids[1], "value")
                            .and_then(|v| Value::Str(v.to_string()).numeric_reading())
                            .is_some_and(|n| {
                                !matches!(n, Value::Int(0))
                                    && !matches!(n, Value::Float(f) if f == 0.0)
                            });
                    if !nonzero {
                        return Err(mismatch(
                            Refusal::Operator,
                            "'div' by anything but a number other than zero (for a zero \
                             divisor the engine answers inf or nan, SQL no value or an error)"
                                .into(),
                        ));
                    }
                    let l = self.operand(kids[0], qual)?;
                    let r = self.operand(kids[1], qual)?;
                    let float = match self.dialect {
                        Some(Dialect::Sqlite) => "REAL",
                        Some(Dialect::Postgres) => "DOUBLE PRECISION",
                        Some(Dialect::Mssql) => "FLOAT",
                        Some(Dialect::Oracle) => "BINARY_DOUBLE",
                        Some(Dialect::MySql) | None => "DOUBLE",
                    };
                    return Ok(format!("(CAST({l} AS {float}) / {r})"));
                }
                // `mod` keeps a fraction (9.5 mod 3 is 0.5) and
                // answers nan for a zero divisor; SQL's `%` reads
                // integers and answers NULL or an error.
                if self.strict && op == "mod" {
                    return Err(mismatch(
                        Refusal::Operator,
                        "'mod' (SQL's % reads its operands as integers, and answers no value \
                         for a zero divisor)"
                            .into(),
                    ));
                }
                let l = self.operand(kids[0], qual)?;
                let r = self.operand(kids[1], qual)?;
                Ok(match op.as_str() {
                    "+" | "-" | "*" => format!("({l} {op} {r})"),
                    // The shown translation names no dialect, and
                    // the float type the exact form casts to is the
                    // dialect's (above): the bare `/` truncates two
                    // whole numbers in some dialects and not in
                    // others, so it is refused naming `--lenient` and
                    // written under it (lang's reading of 2026-12-18;
                    // it was written with no word, `::n / 2` 5 where
                    // the query answers 5.0 and 2.5 for 5. The review
                    // of 2026-12-17, bridges-sql B-ES1).
                    "div" => {
                        self.differs(
                            d::DIVISION_NOT_TRANSLATED,
                            "a division: SQL's '/' between two whole numbers truncates in \
                             some dialects (SQLite and PostgreSQL among them), where Quarb's \
                             answers the fraction",
                        )?;
                        format!("({l} / {r})")
                    }
                    // (a remainder is part of a division, and the
                    // code's row holds both: `5.5 mod 2` is 1.5 and
                    // `5 mod 0` nan, where SQLite's `5.5 % 2` is 1.0
                    // and `5 % 0` NULL. It was written with no word.
                    // Lang's reading of 2026-12-18.)
                    "mod" => {
                        self.differs(
                            d::DIVISION_NOT_TRANSLATED,
                            "a remainder: SQL's '%' reads its operands as whole numbers in \
                             some dialects and answers no value for a zero divisor, where \
                             Quarb's 'mod' keeps the fraction and answers nan",
                        )?;
                        format!("({l} % {r})")
                    }
                    other => {
                        return Err(not_pushed(
                            Refusal::Operator,
                            format!("'{other}' arithmetic"),
                        ));
                    }
                })
            }
            other => Err(not_pushed(
                Refusal::State,
                format!(
                    "the '{other}' operand (pushed values, topics and captures are Quarb-side state)"
                ),
            )),
        }
    }

    fn projection_col(&mut self, p: NodeId) -> Result<String, SqlError> {
        match self.prop_s(p, "kind").as_str() {
            "property" => match self.prop(p, "key") {
                Some(k) => Ok(k.to_string()),
                None => Err(not_pushed(
                    Refusal::Operator,
                    "the bare '::' projection (name the column)".into(),
                )),
            },
            other => Err(not_pushed(
                Refusal::Operator,
                format!("the {other} metadata projection"),
            )),
        }
    }

    /// The column a reducer folds: assumed numeric, and noted where
    /// the reducer is a sum or a mean over a column by its name
    /// ([`FloatSum`]).
    fn fold_column(
        &mut self,
        reducer: &str,
        name: &mut Option<String>,
        col: &mut Option<String>,
    ) -> Option<String> {
        let column = name.clone();
        if let Some(c) = &column
            && self.strict
            && !self.column_types.reduced.contains(c)
        {
            self.column_types.reduced.push(c.clone());
        }
        self.assume_numeric(name.take());
        let sql = col.take();
        if let (true, Some(column), Some(sql)) =
            (matches!(reducer, "sum" | "mean"), column, sql.as_ref())
        {
            self.sums.push((reducer == "mean", column, sql.clone()));
        }
        sql
    }

    /// A numeric reducer (`sum`, `mean`, `min`, `max`) pushed over a
    /// column is the scan's only on a numeric-typed column: the
    /// scan lifts unit text (`'18 parasang'` under a declared unit)
    /// to quantities and orders texts as texts, where SQL sums a
    /// text column by its leading digits and orders it by
    /// collation. Recorded for the caller's catalog as a
    /// comparison's assumption is.
    fn assume_numeric(&mut self, column: Option<String>) {
        if !self.strict {
            return;
        }
        if let Some(c) = column {
            self.note_numeric(c);
        }
    }

    /// A column the plan takes for numeric, counted: every construct
    /// that takes one records it here.
    fn note_numeric(&mut self, c: String) {
        *self.numeric_uses.entry(c.clone()).or_default() += 1;
        if !self.column_types.numeric.contains(&c) {
            self.column_types.numeric.push(c);
        }
    }

    /// The fold's statement for a key that is no numeric column
    /// ([`TextFold`]): on SQLite, for a fold by one column that the
    /// fold alone took for numeric (a comparison with a number or a
    /// sum over the same column holds the plan to a numeric column
    /// whatever the fold does).
    fn text_fold_of(&self, sel: &Select) -> Option<TextFold> {
        let (Refusal::Fold, column) = self.order.keyed_by.as_ref()? else {
            return None;
        };
        if self.dialect != Some(Dialect::Sqlite) || self.numeric_uses.get(column) != Some(&1) {
            return None;
        }
        let key = sel.group_by.as_ref()?;
        let mut text = sel.clone();
        text.group_by = Some(format!("{key} COLLATE BINARY"));
        let named = format!("{key} AS ");
        let (key_at, hidden) = match text
            .select
            .iter()
            .position(|c| c == key || c.starts_with(&named))
        {
            Some(at) => (at, false),
            None => {
                text.select.push(key.clone());
                (text.select.len() - 1, true)
            }
        };
        Some(TextFold {
            sql: text.render(),
            column: column.clone(),
            key_at,
            hidden,
        })
    }

    /// A column whose text the plan compares as the engine does
    /// only where the database compares it exactly: recorded for the
    /// caller's catalog, as a text literal's column is.
    fn assume_text(&mut self, column: Option<String>) {
        if !self.strict {
            return;
        }
        if let Some(c) = column
            && !self.column_types.text.contains(&c)
        {
            self.column_types.text.push(c);
        }
    }

    /// The plain columns `o` reads, itself one or a computation over
    /// some ([`Exporter::column_operand`]), each once.
    fn plain_columns(&self, o: NodeId, out: &mut Vec<String>) {
        if let Some(column) = self.column_operand(o) {
            if !out.contains(&column) {
                out.push(column);
            }
            return;
        }
        if self.kind(o) == "arith" {
            for k in self.arbor.children(o) {
                self.plain_columns(k, out);
            }
        }
    }

    /// The column a plain column operand names (`::col`, `$$1::col`):
    /// a path without a step, or a context reference, projecting a
    /// named property.
    fn column_operand(&self, o: NodeId) -> Option<String> {
        match self.kind(o).as_str() {
            "path" if self.kid(o, "step").is_none() => {}
            // (the reference a semi-join is written for is a column
            // of its far table)
            "path" if self.reference.as_ref().is_some_and(|(r, _)| *r == o) => {}
            "context" => {}
            _ => return None,
        }
        let p = self.kid(o, "projection")?;
        if self.prop_s(p, "kind") != "property" {
            return None;
        }
        self.prop(p, "key").map(|k| k.to_string())
    }

    /// Whether `o` is a text string literal (`'London'`).
    fn is_text_literal(&self, o: NodeId) -> bool {
        self.kind(o) == "literal" && self.prop_s(o, "type") == "text"
    }

    /// If `o` is the one JSON-column-path shape pushdown handles —
    /// `/col/seg/seg…::`, a plain-navigation path (every step `/`
    /// and a plain-identifier object key, no wildcards, no nested
    /// predicate), at least one segment past the column, ending in
    /// the bare `::` projection — return `(column, [json segments])`.
    /// Anything else is `None` (and falls back to the graft).
    fn json_path(&self, o: NodeId) -> Option<(String, Vec<String>)> {
        if self.kind(o) != "path" {
            return None;
        }
        let steps = self.kids(o, "step");
        if steps.len() < 2 {
            return None;
        }
        // The projection must be the bare `::` (default value of
        // the JSON leaf), not `::key` or a `:::`/`:` metadata form.
        let proj = self.kid(o, "projection")?;
        if self.prop_s(proj, "kind") != "property" || self.prop(proj, "key").is_some() {
            return None;
        }
        let mut names = self.plain_steps(&steps)?;
        let col = names.remove(0);
        Some((col, names))
    }

    /// The property form of a JSON-column path, `/col/seg…::key`:
    /// plain-navigation steps as in [`json_path`], at least the
    /// column's own, ending in the projection of a plain-identifier
    /// property. It asks for the same value as `/col/seg…/key::`
    /// where that is a scalar; on an array of scalars it is the
    /// list (see [`json_property_prefilter`]). Returns
    /// `(column, [json segments, the key last])`.
    ///
    /// [`json_path`]: Self::json_path
    /// [`json_property_prefilter`]: Self::json_property_prefilter
    fn json_property_path(&self, o: NodeId) -> Option<(String, Vec<String>)> {
        if self.kind(o) != "path" {
            return None;
        }
        let steps = self.kids(o, "step");
        if steps.is_empty() {
            return None;
        }
        let proj = self.kid(o, "projection")?;
        if self.prop_s(proj, "kind") != "property" {
            return None;
        }
        let key = self.prop(proj, "key")?.to_string();
        if !plain_key(&key) {
            return None;
        }
        let mut names = self.plain_steps(&steps)?;
        names.push(key);
        let col = names.remove(0);
        Some((col, names))
    }

    /// A safe `AS` alias: bare when it is a plain identifier and
    /// not an SQL keyword; otherwise strict mode refuses (quoting
    /// dialects disagree) and export mode double-quotes, noting it.
    fn alias(&mut self, name: &str) -> Result<String, SqlError> {
        if is_plain_ident(name) {
            return Ok(name.to_string());
        }
        if self.strict {
            return Err(not_pushed(
                Refusal::Name,
                format!(
                    "field name {name:?} needs SQL quoting \
                 (dialects disagree); rename the field"
                ),
            ));
        }
        self.notes
            .push(format!("field name {name:?} double-quoted (ANSI)"));
        Ok(format!("\"{}\"", name.replace('"', "\"\"")))
    }

    /// The database that reads a bare `name` as another, with the
    /// case it reads it in: PostgreSQL folds a bare name to lower
    /// case. The others find a bare name as it is written, or without
    /// regard to its case, which the catalog's own spelling settles
    /// where it is asked. Oracle folds a bare name to upper case, and
    /// its arbor lists a folded name in lower case (the user's ruling
    /// of 2026-12-19, L45): the bare name is the one the query means,
    /// and its door's catalog holds the names that were written in
    /// quotes off every plan. (A small letter was refused here for
    /// Oracle between fix F17 and that ruling.)
    fn bare_name_folds(&self, name: &str) -> Option<(&'static str, &'static str)> {
        match self.dialect {
            Some(Dialect::Postgres) if name.chars().any(|c| c.is_ascii_uppercase()) => {
                Some(("PostgreSQL", "lower"))
            }
            _ => None,
        }
    }

    /// A table or column name rendered into SQL. Bare when it is a
    /// plain identifier; otherwise strict mode refuses — a name
    /// like `a OR b` would silently rewrite the emitted SQL's
    /// meaning, breaking the provably-identical guarantee (and a
    /// portable quoting does not exist) — and export mode
    /// double-quotes with a note.
    fn sql_ident(&mut self, name: &str, what: &str) -> Result<String, SqlError> {
        if is_plain_ident(name) {
            // A bare name is read in another case where the database
            // folds it: a name the fold changes is another name
            // there, or none. (The statement was written all the
            // same: `SELECT Books.title FROM Books` reads `books` on
            // PostgreSQL, an error and the scan where no such table
            // is, the other table's rows where both are. Fix F17 of
            // the review of 2026-12-17.)
            if self.strict
                && let Some((database, case)) = self.bare_name_folds(name)
            {
                return Err(not_pushed(
                    Refusal::Name,
                    format!(
                        "{what} {name:?} would be written bare, and {database} reads a \
                         bare name in {case} case"
                    ),
                ));
            }
            return Ok(name.to_string());
        }
        if self.strict {
            return Err(not_pushed(
                Refusal::Name,
                format!("{what} {name:?} is not a plain SQL identifier"),
            ));
        }
        self.notes
            .push(format!("{what} {name:?} double-quoted (ANSI)"));
        Ok(format!("\"{}\"", name.replace('"', "\"\"")))
    }

    /// A column of the statement's one table, under the table's name
    /// where the plan is strict ([`Exporter::own`]).
    fn own_column(&self, col: String) -> String {
        match &self.own {
            Some(table) => format!("{table}.{col}"),
            None => col,
        }
    }

    /// Whether `sql` is the column `name` as the statement writes it,
    /// bare or under its one table's name: the database then labels
    /// it `name`, and the select list needs no alias for it.
    fn names_column(&self, sql: &str, name: &str) -> bool {
        sql == name
            || self.own.as_ref().is_some_and(|table| {
                sql.strip_prefix(table.as_str())
                    .and_then(|c| c.strip_prefix('.'))
                    == Some(name)
            })
    }

    /// The name a column is written under: the join's side where one
    /// is named, else the statement's one table.
    fn under(&self, qual: Option<&str>) -> Option<String> {
        qual.map(str::to_string).or_else(|| self.own.clone())
    }

    /// A column the query names, as the statement writes it; the
    /// name is kept ([`ColumnTypes::named`]).
    fn column_ident(&mut self, name: &str) -> Result<String, SqlError> {
        self.note_named(name);
        self.sql_ident(name, "column name")
    }

    /// A column the plan writes by its name: see
    /// [`ColumnTypes::named`].
    fn note_named(&mut self, name: &str) {
        let named = &mut self.column_types.named;
        if !named.iter().any(|c| c == name) {
            named.push(name.to_string());
        }
    }

    /// The reducer's statement reads none of what its input read (a
    /// count of the rows over a value or a record): the columns the
    /// query named are left for the catalog
    /// ([`ColumnTypes::unread`]).
    fn input_unread(&mut self) {
        if !self.strict {
            return;
        }
        for c in self.column_types.named.clone() {
            if !self.column_types.unread.contains(&c) {
                self.column_types.unread.push(c);
            }
        }
    }

    /// Split a joined-side predicate: `col = $$1::col2` equalities
    /// become the ON condition; everything else the WHERE.
    /// `ltable` and `rtable` are the tables' SQL renderings.
    fn split_join_pred(
        &mut self,
        p: NodeId,
        rtable: &str,
        on: &mut Vec<String>,
        wheres: &mut Vec<String>,
    ) -> Result<(), SqlError> {
        if self.prop_s(p, "kind") != "expr" {
            return Err(not_pushed(
                Refusal::Take,
                "an ordinal predicate on the joined side".into(),
            ));
        }
        // Flatten top-level ANDs; each conjunct routes to ON or
        // WHERE.
        fn conjuncts(ex: &Exporter, e: NodeId, out: &mut Vec<NodeId>) {
            if ex.kind(e) == "and" {
                for c in ex.arbor.children(e) {
                    conjuncts(ex, c, out);
                }
            } else {
                out.push(e);
            }
        }
        let mut parts = Vec::new();
        for c in self.arbor.children(p) {
            conjuncts(self, c, &mut parts);
        }
        for e in parts {
            let uses_driver = self.subtree_has_driver(e);
            self.in_on = true;
            let cond = self.pred_expr(e, Some(rtable));
            self.in_on = false;
            let cond = cond?;
            if uses_driver && self.kind(e) == "compare" && self.prop_s(e, "op") == "=" {
                // Record which joined-table columns the ON binds —
                // the uniqueness obligation (see
                // Pushdown::join_left). Collected from the arbor's
                // bare-column operand nodes, never from the
                // rendered SQL text, so neither a literal nor an
                // unusual column name can corrupt the obligation.
                self.collect_join_cols(e)?;
                on.push(cond);
            } else {
                wheres.push(cond);
            }
        }
        Ok(())
    }

    /// The joined-table columns the ON equality binds: every bare
    /// column operand (`::col`) in `e`'s subtree, appended to the
    /// join obligation with their raw (catalog) names.
    fn collect_join_cols(&mut self, e: NodeId) -> Result<(), SqlError> {
        // The `$$0` side is the driver — not part of the joined
        // table's obligation.
        if self.is_driver(e) {
            return Ok(());
        }
        if self.kind(e) == "path"
            && self.kid(e, "step").is_none()
            && let Some(p) = self.kid(e, "projection")
        {
            let col = self.projection_col(p)?;
            self.join_on_cols.push(col);
        }
        for c in self.arbor.children(e) {
            self.collect_join_cols(c)?;
        }
        Ok(())
    }

    /// `$$0`: a context operand of index 0 (the driver), or a read
    /// of the driver's row through its mark (`$$.t::col`).
    fn is_driver(&self, n: NodeId) -> bool {
        (self.kind(n) == "context" && matches!(self.prop(n, "index"), Some(Value::Int(0))))
            || (self.kind(n) == "path"
                && matches!(self.mark_anchor(n).0, Some(name) if self.from_marks.contains(&name)))
    }

    fn subtree_has_driver(&self, n: NodeId) -> bool {
        self.is_driver(n)
            || self
                .arbor
                .children(n)
                .into_iter()
                .any(|c| self.subtree_has_driver(c))
    }

    /// Consume the pipeline into SELECT clauses. `projected` is the
    /// driving path's own terminal projection, where it has one:
    /// the column as SQL and its name.
    ///
    /// A state machine over the topic's shape ([`Topic`]): each
    /// command is a method that names the shapes it takes. The
    /// commands that order or cut the context have two translations,
    /// the plan's (`plan_*`, under `strict`: the order is the
    /// driver's to write) and the shown one (`shown_*`: ORDER BY and
    /// LIMIT in the statement).
    fn pipeline(
        &mut self,
        q: NodeId,
        sel: &mut Select,
        join: Option<(&str, &str)>,
        projected: Option<(String, String)>,
    ) -> Result<(), SqlError> {
        let Some(pipe) = self.kid(q, "pipeline") else {
            return Ok(());
        };
        let commands: Vec<NodeId> = self.arbor.children(pipe);
        // The path's own projection is the value read from the
        // start, so the glued spelling plans as the piped one:
        // `/t/*::col @| max` is `/t/* | ::col @| max` (it was refused
        // as a reducer "over row nodes", with a hint to write the
        // piped form).
        let mut pipe = Pipe {
            join,
            topic: match projected {
                Some((sql, name)) => Topic::Column(Read {
                    sql,
                    name: Some(name),
                    live: true,
                    under_null: false,
                }),
                None => Topic::Rows,
            },
            key: None,
        };
        let mut i = 0;
        while i < commands.len() {
            let s = commands[i];
            let last = i + 1 == commands.len();
            if pipe.topic.sealed() {
                return Err(not_pushed(
                    Refusal::Fold,
                    "a command after a fold's record of several fields (the record is a plan's \
                     last word)"
                        .into(),
                ));
            }
            match self.kind(s).as_str() {
                "expr" => self.read(s, sel, &mut pipe)?,
                "cmd" => {
                    let name = self.prop_s(s, "name");
                    match name.as_str() {
                        "rec" => self.record(s, sel, &mut pipe)?,
                        // `| %` on a row node is the record of its
                        // properties, which are the row's columns in
                        // the table's order: SELECT *, a record even
                        // of one field. It is the plan a bare
                        // selection of row nodes had before the
                        // ruling of 2026-11-18 gave that one its
                        // locators. Last in the pipeline and over
                        // the rows themselves: after a projection
                        // the thread holds a value, and a joined
                        // row's record is the driver's alone.
                        "%" if self.strict
                            && pipe.join.is_none()
                            && matches!(pipe.topic, Topic::Rows)
                            && pipe.key.is_none()
                            && self.arbor.children(s).is_empty()
                            && last =>
                        {
                            sel.select = vec!["*".to_string()];
                            self.order.record = true;
                            self.order.properties = true;
                            pipe.topic = Topic::Record;
                        }
                        // A reducer on the plain pipe reduces each
                        // thread's own value. After a fold that is
                        // the one value of a group (its count is 1):
                        // the engine's. (It was taken for the fold's
                        // aggregate and replaced it: `@|{.k} count |
                        // count` answered the groups' counts again.)
                        "count" | "sum" | "mean" | "min" | "max" => {
                            return Err(not_pushed(
                                Refusal::Reducer,
                                match pipe.topic {
                                    Topic::Fold(_) | Topic::FoldRecord(_) => format!(
                                        "'| {name}' after a fold (each group is one value there)"
                                    ),
                                    _ => format!("'| {name}' outside a group (use '@| {name}')"),
                                },
                            ));
                        }
                        other => {
                            // sort/unique/top and kin are spellable
                            // in SQL but with the backend's own
                            // collation and duplicate semantics —
                            // name the divergence, not a missing
                            // feature.
                            if matches!(other, "sort" | "sort_by" | "unique" | "top" | "bottom") {
                                return Err(mismatch(
                                    if other == "unique" {
                                        Refusal::Unique
                                    } else {
                                        Refusal::Sort
                                    },
                                    format!(
                                        "'{other}' means the backend's collation and \
                                     duplicate semantics; one engine-side ordering \
                                     keeps it identical everywhere"
                                    ),
                                ));
                            }
                            return Err(not_pushed(
                                Refusal::Operator,
                                format!("the '{other}' pipeline command"),
                            ));
                        }
                    }
                }
                "push" => {
                    // An alias for the fold's aggregate: the first
                    // push after the fold, or the same name again.
                    // After `%.` the push holds the record, and a
                    // second name is a second field of it: Quarb-side
                    // state both (the alias was replaced, and `| .n |
                    // %. | .n | %.` answered the first record). A
                    // push after the record that nothing reads, the
                    // pipeline ending in pushes, changes no answer.
                    let name = self.prop_s(s, "name");
                    let unread = commands[i..].iter().all(|&c| self.kind(c) == "push");
                    match &mut pipe.topic {
                        Topic::Fold(fold) if fold.alias == fold.agg || fold.alias == name => {
                            fold.alias = name;
                        }
                        Topic::FoldRecord(_) if unread => {}
                        _ => {
                            return Err(not_pushed(
                                Refusal::State,
                                "a push (Quarb-side state)".into(),
                            ));
                        }
                    }
                }
                // `| .k(::k)` before a fold by `.k`: the GROUP BY key
                // (a projection body is a subcontext of one branch).
                // Not after a fold, and one key. After a reducer the
                // push changes nothing a plan answers, and the fold
                // by it is refused there ([`Exporter::fold`]).
                "expr-push" if !pipe.topic.folded() && pipe.key.is_none() => {
                    let kids = self.arbor.children(s);
                    let key = Key {
                        reg: self.prop_s(s, "name"),
                        sql: self.operand(kids[0], pipe.qual())?,
                        column: self.column_operand(kids[0]),
                    };
                    pipe.push_key(key);
                }
                "subcontext" if !pipe.topic.folded() && pipe.key.is_none() => {
                    let (sql, column) = self.pushed_column(s, pipe.qual())?;
                    let key = Key {
                        reg: self.prop_s(s, "name"),
                        // (the column of the statement's one table)
                        column: pipe.join.is_none().then_some(column),
                        sql,
                    };
                    pipe.push_key(key);
                }
                "filter" => {
                    // HAVING: `$_` and the aggregate's own name are
                    // the aggregate, the fold's regula the key. A
                    // second filter joins the first (it replaced it).
                    let (fold, record) = match &pipe.topic {
                        Topic::Fold(fold) => (fold, false),
                        Topic::FoldRecord(fold) => (fold, true),
                        _ => {
                            return Err(not_pushed(
                                Refusal::State,
                                "a mid-pipeline filter (put it in the row predicate)".into(),
                            ));
                        }
                    };
                    let cond = self.having_cond(s, fold, record)?;
                    sel.having = Some(match sel.having.take() {
                        Some(first) => format!("({first}) AND ({cond})"),
                        None => cond,
                    });
                }
                "recall" => {
                    // `| %.` finalizes the grouped record.
                    if self.prop_s(s, "ref") != "%." {
                        return Err(not_pushed(
                            Refusal::State,
                            "a read of a pushed value (Quarb-side state)".into(),
                        ));
                    }
                    let fold = match std::mem::replace(&mut pipe.topic, Topic::Rows) {
                        Topic::Fold(fold) | Topic::FoldRecord(fold) => fold,
                        _ => {
                            return Err(not_pushed(
                                Refusal::Fold,
                                "'%.', with nothing grouped".into(),
                            ));
                        }
                    };
                    let alias = self.alias(&fold.alias)?;
                    // The record names the key by its regula (`.a`),
                    // which need not be the column's name: the scan
                    // answers %(a = …), and so must the plan.
                    let key_field = if self.names_column(&fold.key, &fold.reg) {
                        fold.key.clone()
                    } else {
                        format!("{} AS {}", fold.key, self.alias(&fold.reg)?)
                    };
                    sel.select = vec![key_field, format!("{} AS {alias}", fold.agg)];
                    self.order.record = true;
                    pipe.topic = Topic::FoldRecord(fold);
                }
                "agg-record" if self.prop(s, "group").is_some() && !pipe.topic.sealed() => {
                    self.fold_record(s, sel, &mut pipe)?;
                }
                "agg" => {
                    let name = self.prop_s(s, "name");
                    // The plan takes its first rows last: a command
                    // over the rows a selection kept is the engine's.
                    if self.strict && self.order.limit.is_some() {
                        return Err(not_pushed(
                            Refusal::Take,
                            format!(
                                "the '{name}' command after an ordinal predicate (a plan \
                                 takes its first rows last)"
                            ),
                        ));
                    }
                    if self.prop(s, "group").is_some() {
                        self.fold(s, &name, sel, &mut pipe)?;
                    } else {
                        match name.as_str() {
                            "count" | "sum" | "mean" | "min" | "max" => {
                                self.reduce(s, &name, sel, &mut pipe)?
                            }
                            "sort_by" if self.strict => self.plan_sort(s, &pipe)?,
                            "sort_by" => self.shown_sort(s, sel, &pipe)?,
                            "reverse" if self.strict => self.plan_reverse(&pipe)?,
                            "reverse" => match &mut sel.order_by {
                                Some((_, desc)) => *desc = true,
                                None => {
                                    return Err(not_pushed(
                                        Refusal::Sort,
                                        "reverse without an ORDER BY (rows are unordered)".into(),
                                    ));
                                }
                            },
                            "top" | "bottom" if self.strict => {
                                self.plan_top(s, &name, sel, &pipe)?
                            }
                            "top" => self.shown_top(s, sel, &pipe)?,
                            "unique" if self.strict => {
                                // the count is taken with it
                                self.plan_unique_count(s, commands.get(i + 1..), sel, &mut pipe)?;
                                i += 2;
                                continue;
                            }
                            "unique" => {
                                // Quarb dedups the limited rows; SQL
                                // applies DISTINCT before LIMIT.
                                if sel.limit.is_some() {
                                    return Err(not_pushed(
                                        Refusal::Unique,
                                        "'unique' after an ordinal predicate (SQL applies \
                                         DISTINCT before LIMIT)"
                                            .into(),
                                    ));
                                }
                                // the distinct values stand in the
                                // select list from here
                                if matches!(pipe.topic, Topic::Column(_))
                                    && let Some(read) = pipe.topic.take_read(Topic::Record)
                                {
                                    sel.select = vec![read.sql];
                                }
                                sel.distinct = true;
                            }
                            other => {
                                return Err(not_pushed(
                                    Refusal::Reducer,
                                    format!("the '{other}' command after '@|'"),
                                ));
                            }
                        }
                    }
                }
                // `@| [..n]` in a plan: the first rows of the order the
                // driver writes (the plan's own sort, then the keys),
                // so the rows the scan's context begins with.
                "select" if self.strict => {
                    if self.order.limit.is_some()
                        || self.order.groups
                        || !pipe.topic.on_rows()
                        || pipe.key.is_some()
                    {
                        return Err(not_pushed(
                            Refusal::Take,
                            "an ordinal predicate after a reducer, a fold or another \
                             one"
                            .into(),
                        ));
                    }
                    self.order.limit = Some(self.first_rows(s)? as u64);
                }
                "select" => {
                    // `@| [..n]` → LIMIT.
                    if sel.limit.is_some() {
                        return Err(not_pushed(
                            Refusal::Take,
                            "a second ordinal predicate".into(),
                        ));
                    }
                    sel.limit = Some(self.first_rows(s)?.to_string());
                }
                other => {
                    return Err(not_pushed(
                        Refusal::Operator,
                        format!(
                            "the '{other}' command (windows, subcontexts and pushes are \
                         Quarb-side state)"
                        ),
                    ));
                }
            }
            i += 1;
        }
        // A value read with no aggregate after it is a one-column
        // select.
        if let Topic::Column(read) = &pipe.topic
            && sel.select.is_empty()
        {
            sel.select = vec![read.sql.clone()];
        }
        // A plan answers row nodes as their rows, where the scan
        // answers the nodes: a sorted, reversed or cut selection of
        // nodes was the scan's to answer, and stays so; with a
        // projection or a record after it, it is the plan's.
        if self.strict
            && sel.select.is_empty()
            && (self.order.sort.is_some() || self.order.reversed || self.order.limit.is_some())
        {
            let word = if self.order.limit.is_some() {
                Refusal::Take
            } else {
                Refusal::Sort
            };
            return Err(not_pushed(
                word,
                "a sorted, reversed or cut selection of row nodes (project a column or build \
                 a record after it: '| ::col', '| %(…)')"
                    .into(),
            ));
        }
        // A fold never recorded (`@|{.k} count` with no `| .n | %.`)
        // answers one value per group: the aggregate alone, grouped
        // by the key.
        if let Topic::Fold(fold) = &pipe.topic
            && sel.select.is_empty()
        {
            sel.select = vec![fold.agg.clone()];
        }
        Ok(())
    }

    /// `| expr`: a value read on each row. On the rows: after a
    /// reduction the thread holds the reduced value and stands on no
    /// row, and an expression there is the engine's. (After a fold it
    /// was dropped from the statement unread.)
    fn read(&mut self, s: NodeId, sel: &mut Select, pipe: &mut Pipe) -> Result<(), SqlError> {
        if !pipe.topic.on_rows() {
            return Err(not_pushed(
                Refusal::Reducer,
                "an expression after a reducer or a fold (the thread stands on \
                 no row there)"
                    .into(),
            ));
        }
        let kids = self.arbor.children(s);
        let read = self.operand(kids[0], pipe.qual())?;
        // a projection alone at the cursor, no step before it
        let bare = self.kind(kids[0]) == "path"
            && self.kid(kids[0], "step").is_none()
            && self.kid(kids[0], "projection").is_some();
        pipe.topic = Topic::Column(match &pipe.topic {
            // (The column was read on every row: `/t/*::grp |
            // ::name` answered the name of a row whose grp is NULL,
            // where the scan answers null.)
            Topic::Column(before) if before.live && bare => Read {
                sql: format!("CASE WHEN {} IS NULL THEN NULL ELSE {read} END", before.sql),
                name: None,
                live: true,
                under_null: true,
            },
            _ => Read {
                sql: read,
                name: self.column_operand(kids[0]),
                live: true,
                under_null: false,
            },
        });
        // The expression is the thread's value now: what was
        // selected before it, a glued projection or a record, is
        // replaced. It stayed in the select list, so `/t/*::name |
        // ::qty` answered the names and `| %(n = ::name) | ::qty` the
        // records.
        sel.select.clear();
        self.order.record = false;
        self.order.properties = false;
        Ok(())
    }

    /// `| %(…)`: a record of each row. On the rows (a record of the
    /// rows' columns after a reduction selected every row again: `@|
    /// count | %(n = ::name)` answered a record a row, where the one
    /// thread stands on no row). The record is the thread's value
    /// from here: a value read before it is gone. (It stayed pending,
    /// and a reducer after the record reduced it: `| ::qty | %(n =
    /// ::name) @| sum` answered the sum of qty, where the sum of
    /// records is null.)
    fn record(&mut self, s: NodeId, sel: &mut Select, pipe: &mut Pipe) -> Result<(), SqlError> {
        if !pipe.topic.on_rows() {
            return Err(not_pushed(
                Refusal::Reducer,
                "a record after a reducer or a fold (the thread stands \
                 on no row there)"
                    .into(),
            ));
        }
        sel.select = self.record_fields(s, pipe.join)?;
        self.order.record = true;
        pipe.topic = Topic::Record;
        Ok(())
    }

    /// The column a reducer reduces, of the value read before it.
    /// Quarb's count counts every member, nulls included: COUNT(*)
    /// whatever was read; `count(--values)` counts the values other
    /// than null, COUNT(col) over a value read.
    fn reducer_operand(
        &mut self,
        s: NodeId,
        name: &str,
        read: Option<Read>,
        over_record: bool,
    ) -> Result<Option<String>, SqlError> {
        let values = self.reducer_counts_values(s, name, read.is_some(), over_record)?;
        let Some(read) = read else {
            return Ok(None);
        };
        if read.under_null && (values || name != "count") {
            return Err(read_under_null_reduced(name));
        }
        Ok(if name == "count" {
            values.then_some(read.sql)
        } else {
            let (mut column, mut sql) = (read.name, Some(read.sql));
            self.fold_column(name, &mut column, &mut sql)
        })
    }

    /// The column a reducer names itself, `sum(--of=::col)`: the one
    /// plain column of its one option, as SQL, held to what a
    /// numeric reducer assumes of it ([`fold_column`]). `Ok(None)`
    /// where the command carries no option and no operand; the
    /// reason, where it carries anything a plan does not say.
    fn reducer_of(
        &mut self,
        command: NodeId,
        reducer: &str,
        qual: Option<&str>,
    ) -> Result<Option<String>, SqlError> {
        let written = self.arbor.children(command);
        let [option] = written[..] else {
            return match written.len() {
                0 => Ok(None),
                _ => Err(not_pushed(
                    Refusal::Reducer,
                    format!("'{reducer}' with more than '--of=::col'"),
                )),
            };
        };
        if self.kind(option) != "option"
            || !matches!(self.prop_s(option, "name").as_str(), "--of" | "-o")
        {
            return Err(not_pushed(
                Refusal::Reducer,
                format!("an operand or an option of '{reducer}' other than '--of=::col'"),
            ));
        }
        let of = self.arbor.children(option);
        let [of] = of[..] else {
            return Err(not_pushed(
                Refusal::Reducer,
                format!("'--of' of '{reducer}' reads more than one column"),
            ));
        };
        let Some(column) = self.column_operand(of) else {
            return Err(not_pushed(
                Refusal::Reducer,
                format!("'--of' of '{reducer}' reads no plain column"),
            ));
        };
        let sql = self.operand(of, qual)?;
        let (mut column, mut sql) = (Some(column), Some(sql));
        Ok(self.fold_column(reducer, &mut column, &mut sql))
    }

    /// `@|{.k} agg`: the fold by the pushed key is the grouped
    /// reduction, GROUP BY key.
    fn fold(
        &mut self,
        s: NodeId,
        name: &str,
        sel: &mut Select,
        pipe: &mut Pipe,
    ) -> Result<(), SqlError> {
        if !matches!(name, "count" | "sum" | "mean" | "min" | "max") {
            return Err(not_pushed(
                Refusal::Fold,
                format!("the '{name}' command per group (GROUP BY reduces)"),
            ));
        }
        let qual = pipe.qual();
        let (reg, key) = self.fold_key(s, name, sel, pipe)?;
        // `count(--values)` over a projected column is COUNT(col);
        // the bare count is every row
        let read_before = !matches!(pipe.topic, Topic::Rows);
        let over_record = matches!(pipe.topic, Topic::Record);
        let read = pipe.topic.take_read(Topic::Rows);
        // `@|{.k} sum(--of=::col)`: the reducer names its column
        // itself, as a field of the fold's record does, and the
        // rows' topic is not read. (The option was refused, and the
        // same reducer of the same column was a plan's inside a
        // record and a scan outside it.)
        let names_its_column = name != "count"
            && self.arbor.children(s).iter().any(|k| {
                self.kind(*k) == "option"
                    && matches!(self.prop_s(*k, "name").as_str(), "--of" | "-o")
            });
        let col = if names_its_column {
            let col = self.reducer_of(s, name, qual)?;
            if read_before {
                self.input_unread();
            }
            col
        } else {
            let col = self.reducer_operand(s, name, read, over_record)?;
            if col.is_none() && read_before {
                self.input_unread();
            }
            col
        };
        let agg = sql_agg(name, col, self.dialect, over_record)?;
        pipe.topic = Topic::Fold(Fold {
            key,
            agg: agg.clone(),
            alias: agg,
            reg,
        });
        Ok(())
    }

    /// The key of a fold, `@|{.k} …`: the pushed key the selector
    /// names, held to what a GROUP BY may answer for (one regula,
    /// the rows not reduced before, and under a plan one numeric
    /// column with the groups' order asked of the driver). The
    /// statement is grouped by it and what was selected before is
    /// gone; the caller selects the fold's answer. `what` is the
    /// fold's command as the notes name it. Answers the regula and
    /// the key as SQL.
    fn fold_key(
        &mut self,
        s: NodeId,
        what: &str,
        sel: &mut Select,
        pipe: &mut Pipe,
    ) -> Result<(String, String), SqlError> {
        let name = what;
        let selector = self.prop_s(s, "group");
        if selector.contains(';') {
            return Err(not_pushed(
                Refusal::Fold,
                "a fold by several regulae (one GROUP BY key translates)".into(),
            ));
        }
        let Key {
            reg,
            sql: key,
            column,
        } = pipe.key.take().ok_or_else(|| {
            not_pushed(
                Refusal::Fold,
                "a fold by a regula no push of a key made".into(),
            )
        })?;
        if selector != "." && selector != format!(".{reg}") {
            return Err(not_pushed(
                Refusal::Fold,
                format!("a fold by '{selector}' (the pushed key is '.{reg}')"),
            ));
        }
        // The key was pushed on the rows and a reducer came between:
        // the one thread it left is one group. (The rows were grouped
        // all the same: `| .k(::k) @| count @|{.k} count` answered a
        // count a group.)
        if !pipe.topic.on_rows() {
            return Err(not_pushed(
                Refusal::Reducer,
                format!("'@|{{{selector}}} {name}' after a reducer (a plan reduces once)"),
            ));
        }
        if self.strict {
            // SQL gives its groups in no stated order; the
            // engine gives them as each first appears. A
            // fold by one numeric column of the table is
            // pushed with that order asked of the driver
            // (the least key of each group). Numeric: a
            // text keys by its column's collation to GROUP
            // BY and as it is written to the engine (a
            // text key has its own statement, `TextFold`).
            let plain = pipe.join.is_none()
                && self.order.sort.is_none()
                && self.order.limit.is_none()
                && !self.order.reversed;
            match column {
                Some(column) if plain => {
                    self.assume_numeric(Some(column.clone()));
                    self.order.groups = true;
                    self.order.keyed_by = Some((Refusal::Fold, column));
                }
                _ => {
                    return Err(mismatch(
                        Refusal::Fold,
                        "a fold over a join, or after a sort or a selection, or by \
                         anything but one column"
                            .into(),
                    ));
                }
            }
        }
        sel.group_by = Some(key.clone());
        // the fold's answer replaces what was selected before it (a
        // record of the rows stayed in the select list beside the
        // GROUP BY)
        sel.select.clear();
        self.order.record = false;
        self.order.properties = false;
        Ok((reg, key))
    }

    /// `@|{.k} %($.k; n = count; t = sum(--of=::col))`: the fold's
    /// record, the grouped reduction with its answers named where
    /// they are made (the form the count by group is written in
    /// since 0.75; it stood wholly with the engine, a scan of the
    /// table where `@|{.k} count | .n | %.` is one GROUP BY). The
    /// fields a plan answers: the fold's own key read back, `$.k`
    /// under its name or under a key of the record's, and `count`,
    /// or `sum`, `mean`, `min`, `max` of one column,
    /// `sum(--of=::col)`. Any other field leaves the whole record
    /// with the engine, and the note names the field.
    fn fold_record(
        &mut self,
        s: NodeId,
        sel: &mut Select,
        pipe: &mut Pipe,
    ) -> Result<(), SqlError> {
        let qual = pipe.qual();
        let (reg, key) = self.fold_key(s, "%(…)", sel, pipe)?;
        // the rows' topic before the fold is read by no field: a
        // field's reducer names its column itself
        let read_before = !matches!(pipe.topic, Topic::Rows);
        let _ = pipe.topic.take_read(Topic::Rows);
        if read_before {
            self.input_unread();
        }
        let left = |field: &str, why: &str| {
            not_pushed(
                Refusal::Fold,
                format!(
                    "the field '{field}' of the fold's record ({why}; a plan answers the fold's \
                     key, 'count', and 'sum', 'mean', 'min' or 'max' of one column, \
                     'sum(--of=::col)')"
                ),
            )
        };
        let kids = self.arbor.children(s);
        let mut fields: Vec<String> = Vec::new();
        let mut aggregates: Vec<(String, String)> = Vec::new();
        let mut i = 0;
        while i < kids.len() {
            // a field's name stands before its value; the key read
            // back names itself
            let (name, value) = match self.kind(kids[i]).as_str() {
                "literal" if i + 1 < kids.len() => {
                    let name = match self.prop(kids[i], "value") {
                        Some(Value::Str(name)) => name,
                        _ => return Err(left("…", "a field's name that is no word")),
                    };
                    (Some(name), kids[i + 1])
                }
                _ => (None, kids[i]),
            };
            i += if name.is_some() { 2 } else { 1 };
            let shown = name.clone().unwrap_or_else(|| self.prop_s(value, "form"));
            match self.kind(value).as_str() {
                "recall" if self.prop_s(value, "ref") == format!("$.{reg}") => {
                    let field = name.unwrap_or_else(|| reg.clone());
                    fields.push(if self.names_column(&key, &field) {
                        key.clone()
                    } else {
                        format!("{key} AS {}", self.alias(&field)?)
                    });
                }
                "piped" => {
                    let Some(name) = name else {
                        return Err(left(&shown, "it has no name"));
                    };
                    let parts = self.arbor.children(value);
                    let [head, command] = parts[..] else {
                        return Err(left(&name, "more than one command"));
                    };
                    if !matches!(self.kind(head).as_str(), "seed" | "topic")
                        || self.kind(command) != "cmd"
                    {
                        return Err(left(&name, "no reducer of the group"));
                    }
                    let reducer = self.prop_s(command, "name");
                    if !matches!(reducer.as_str(), "count" | "sum" | "mean" | "min" | "max") {
                        return Err(left(&name, &format!("'{reducer}' per group")));
                    }
                    // `count` alone is every row of the group; the
                    // others read the one column `--of=` names
                    let written = self.arbor.children(command);
                    let column = match (reducer.as_str(), written.is_empty()) {
                        ("count", true) => None,
                        ("count", false) => {
                            return Err(left(&name, "'count' with an operand or an option"));
                        }
                        (_, true) => {
                            return Err(left(
                                &name,
                                &format!("'{reducer}' with no column: '{reducer}(--of=::col)'"),
                            ));
                        }
                        (_, false) => match self.reducer_of(command, &reducer, qual) {
                            Ok(column) => column,
                            // what the reducer's column lacks, as the
                            // field's reason
                            Err(SqlError::NotPushed { reason, .. }) => {
                                return Err(left(&name, &reason));
                            }
                            Err(other) => return Err(other),
                        },
                    };
                    let agg = sql_agg(&reducer, column, self.dialect, false)?;
                    fields.push(format!("{agg} AS {}", self.alias(&name)?));
                    aggregates.push((agg, name));
                }
                _ => return Err(left(&shown, "no key and no reducer of the group")),
            }
        }
        sel.select = fields;
        self.order.record = true;
        // One aggregate is the fold `@|{.k} agg | .name | %.` made,
        // and what follows the record reads it as that (a filter
        // after it is the HAVING). A record of several, or of the
        // key alone, is the plan's last word.
        pipe.topic = match <[(String, String); 1]>::try_from(aggregates) {
            Ok([(agg, alias)]) => Topic::FoldRecord(Fold {
                key,
                agg,
                alias,
                reg,
            }),
            Err(_) => Topic::Sealed,
        };
        Ok(())
    }

    /// `@| count`, `@| sum`, …: one value of all the rows. A reducer
    /// over what a reducer or a fold left is the engine's: a plan
    /// reduces once. (`count` needs no column, and replaced the
    /// reduction before it in the statement: `@| count @| count`
    /// pushed the count of the rows, and after a fold the counts of
    /// the groups.)
    fn reduce(
        &mut self,
        s: NodeId,
        name: &str,
        sel: &mut Select,
        pipe: &mut Pipe,
    ) -> Result<(), SqlError> {
        if !pipe.topic.on_rows() {
            return Err(not_pushed(
                Refusal::Reducer,
                format!(
                    "'@| {name}' after a reducer or a fold (a plan \
                     reduces once)"
                ),
            ));
        }
        let read_before = !matches!(pipe.topic, Topic::Rows);
        let over_record = matches!(pipe.topic, Topic::Record);
        let read = pipe.topic.take_read(Topic::Reduced);
        let col = self.reducer_operand(s, name, read, over_record)?;
        if col.is_none() && read_before {
            self.input_unread();
        }
        sel.select = vec![sql_agg(name, col, self.dialect, over_record)?];
        // (the third of SQL's tolerated differences, told as the
        // importer tells it: W-3)
        if matches!(name, "min" | "max") {
            self.note_once(
                "min, max → MIN, MAX: of a text column SQL answers by its collation; Quarb's \
                 min and max compare the values that read as numbers",
            );
        }
        self.aggregate = true;
        // the reduced value is no record, whatever the rows were made
        // into before it (`| %(n = ::name) @| count` answered
        // `%("COUNT(*)" = 8)`)
        self.order.record = false;
        self.order.properties = false;
        Ok(())
    }

    /// `@| sort_by(::n)` in a plan. A database orders text by its own
    /// collation. A sort by one numeric column of the table has one
    /// order everywhere: it is pushed, the key recorded for the
    /// catalog to confirm, a null key last and the ties in the
    /// table's order, which the driver's ORDER BY says after the
    /// plan's.
    fn plan_sort(&mut self, s: NodeId, pipe: &Pipe) -> Result<(), SqlError> {
        let kids = self.arbor.children(s);
        let column = kids.first().and_then(|&k| self.column_operand(k));
        let plain = pipe.join.is_none()
            && self.order.sort.is_none()
            && self.order.limit.is_none()
            && !self.order.reversed
            && !self.order.groups
            && pipe.topic.on_rows();
        let column = match (column, plain) {
            (Some(column), true) => column,
            // one column, and no place for its order in the plan
            (Some(_), false) => {
                return Err(not_pushed(
                    Refusal::Sort,
                    "a sort over a join, or after a selection, a fold or \
                     another sort (a plan has one order)"
                        .into(),
                ));
            }
            // a key that is no column as it stands, `sort_by(::n +
            // 1)`: a plan orders by a column. (It was told as every
            // other sort is, "ORDER BY collations differ per engine",
            // of a number computed. The review of 2026-12-17,
            // bridges-sql B-M1.)
            (None, _) if !kids.is_empty() => {
                return Err(not_pushed(
                    Refusal::Sort,
                    "a sort by a computed key (a plan orders by one column as it stands)".into(),
                ));
            }
            (None, _) => {
                return Err(mismatch(
                    Refusal::Sort,
                    "ORDER BY collations differ per engine".into(),
                ));
            }
        };
        let mut desc = false;
        for &k in &kids[1..] {
            let named = (self.kind(k) == "option").then(|| self.prop_s(k, "name"));
            match named.as_deref() {
                Some("--desc" | "-d") => desc = true,
                _ => {
                    return Err(mismatch(
                        Refusal::Sort,
                        "ORDER BY collations differ per engine".into(),
                    ));
                }
            }
        }
        let e = self.operand(kids[0], None)?;
        self.assume_numeric(Some(column.clone()));
        self.order.sort = Some((e, desc));
        self.order.keyed_by = Some((Refusal::Sort, column));
        Ok(())
    }

    /// `@| sort_by(…)` in the shown translation: ORDER BY. A sort
    /// after an ordinal predicate (or a second sort) cannot render:
    /// the fixed SELECT shape orders before LIMIT, and has one ORDER
    /// BY.
    fn shown_sort(&mut self, s: NodeId, sel: &mut Select, pipe: &Pipe) -> Result<(), SqlError> {
        if sel.limit.is_some() {
            return Err(not_pushed(
                Refusal::Sort,
                "a sort after an ordinal predicate (SQL orders \
                 before LIMIT)"
                    .into(),
            ));
        }
        if sel.order_by.is_some() {
            return Err(not_pushed(
                Refusal::Sort,
                "a second sort (SQL has a single ORDER BY)".into(),
            ));
        }
        let kids = self.arbor.children(s);
        // The options are the command's own: `--desc` is the
        // direction, a named collation (`--locale=tag`, ruling
        // 2026-11-11) is the engine's order and no backend's; a
        // second key has no place in the one ORDER BY this shape
        // holds.
        let mut desc = false;
        for &k in &kids[1..] {
            if self.kind(k) != "option" {
                return Err(not_pushed(Refusal::Sort, "a sort by several keys".into()));
            }
            match self.prop_s(k, "name").as_str() {
                "--desc" | "-d" => desc = true,
                "--locale" => {
                    return Err(mismatch(
                        Refusal::Sort,
                        "sort_by(--locale=…) names the engine's collation; \
                         a backend's differs"
                            .into(),
                    ));
                }
                // a case order is that collation's (ruling
                // 2026-11-12)
                "--upper-first" | "-u" | "--lower-first" | "-l" | "--ignore-case" | "-i" => {
                    return Err(mismatch(
                        Refusal::Sort,
                        "sort_by's case order is the engine's collation's; \
                         a backend's differs"
                            .into(),
                    ));
                }
                other => {
                    return Err(not_pushed(
                        Refusal::Sort,
                        format!("the '{other}' option of sort_by"),
                    ));
                }
            }
        }
        let e = self.operand(kids[0], pipe.qual())?;
        sel.order_by = Some((e, desc));
        self.note_null_order();
        Ok(())
    }

    /// The note of an ORDER BY in the shown translation: the place
    /// of a NULL key is one of the differences the bridge tolerates
    /// and tells (spec: the bridges, "each told in a note that names
    /// it"). The importer told it and the exporter did not:
    /// `quarb2sql '/t/* @| sort_by(::n) | ::id'` wrote `ORDER BY n`
    /// with nothing said, and SQLite answered the row of the null
    /// key first where the query answers it last (the review of
    /// 2026-12-17, bridges-sql W-3).
    fn note_null_order(&mut self) {
        self.note_once(
            "sort_by, top → ORDER BY: Quarb puts a null key last whichever way the sort runs, \
             and 'top' passes over one; SQLite and MySQL put a NULL first and PostgreSQL \
             last, each the other way under DESC",
        );
    }

    /// A note of the shown translation, said once however often its
    /// construct stands in the query.
    fn note_once(&mut self, note: &str) {
        if !self.strict && !self.notes.iter().any(|n| n == note) {
            self.notes.push(note.to_string());
        }
    }

    /// `@| reverse` in a plan. The context reversed: every term of
    /// the plan's order turned, the keys too.
    fn plan_reverse(&mut self, pipe: &Pipe) -> Result<(), SqlError> {
        if self.order.reversed
            || self.order.limit.is_some()
            || self.order.groups
            || !pipe.topic.on_rows()
        {
            return Err(not_pushed(
                Refusal::Sort,
                "reverse after an ordinal predicate, a fold or another \
                 reverse"
                    .into(),
            ));
        }
        self.order.reversed = true;
        Ok(())
    }

    /// `top(k; ::n)` and `bottom(k; ::n)` in a plan: the rows whose
    /// key is not null, by the key descending or ascending, the ties
    /// in the table's order, and the first k of them. A sort and a
    /// cut, so the sort's conditions: one numeric column of the
    /// table, nothing ordered or cut before.
    fn plan_top(
        &mut self,
        s: NodeId,
        name: &str,
        sel: &mut Select,
        pipe: &Pipe,
    ) -> Result<(), SqlError> {
        let kids = self.arbor.children(s);
        let count = kids.first().and_then(|&k| {
            (self.kind(k) == "literal")
                .then(|| self.prop(k, "value"))
                .flatten()
        });
        let column = kids.get(1).and_then(|&k| self.column_operand(k));
        let plain = kids.len() == 2
            && pipe.join.is_none()
            && self.order.sort.is_none()
            && self.order.limit.is_none()
            && !self.order.reversed
            && !self.order.groups
            && pipe.topic.on_rows();
        let (Some(Value::Int(k)), Some(column), true) = (count, column, plain) else {
            return Err(not_pushed(
                Refusal::Sort,
                "'top' and 'bottom' by anything but one column of the \
                 table, under an option, over a join, or after a sort, a \
                 selection or a fold (a plan has one order)"
                    .into(),
            ));
        };
        if k < 1 {
            return Err(not_pushed(
                Refusal::Sort,
                "'top' and 'bottom' of no rows".into(),
            ));
        }
        let e = self.operand(kids[1], None)?;
        sel.wheres.push(format!("{e} IS NOT NULL"));
        self.assume_numeric(Some(column.clone()));
        self.order.sort = Some((e, name == "top"));
        self.order.limit = Some(k as u64);
        self.order.keyed_by = Some((Refusal::Sort, column));
        Ok(())
    }

    /// `top(k; ::n)` in the shown translation: ORDER BY … DESC LIMIT.
    fn shown_top(&mut self, s: NodeId, sel: &mut Select, pipe: &Pipe) -> Result<(), SqlError> {
        if sel.limit.is_some() {
            return Err(not_pushed(
                Refusal::Sort,
                "'top' after an ordinal predicate (SQL orders \
                 before LIMIT)"
                    .into(),
            ));
        }
        if sel.order_by.is_some() {
            return Err(not_pushed(
                Refusal::Sort,
                "a second sort (SQL has a single ORDER BY)".into(),
            ));
        }
        let kids = self.arbor.children(s);
        // the options name the engine's collation and its case
        // order: no backend's (they were dropped, and the SQL ordered
        // as the backend pleased)
        if let Some(&k) = kids
            .get(2..)
            .and_then(|rest| rest.iter().find(|&&k| self.kind(k) == "option"))
        {
            return Err(mismatch(
                Refusal::Sort,
                format!(
                    "top({}) names the engine's collation; a backend's differs",
                    self.prop_s(k, "name")
                ),
            ));
        }
        let n = self.prop_s(kids[0], "value");
        let e = self.operand(kids[1], pipe.qual())?;
        sel.order_by = Some((e, true));
        sel.limit = Some(n);
        self.note_null_order();
        Ok(())
    }

    /// `@| unique` in a plan, with the command after it. A count of
    /// the distinct values asks for no order: `| ::n @| unique @|
    /// count`, the last two commands of the pipeline. COUNT(DISTINCT
    /// n) leaves the NULLs out, and a null is one value to `unique`:
    /// the plan adds it. The column is a numeric one, or a text the
    /// database compares exactly ([`Pushdown::text_unique`]): over a
    /// text under a collation DISTINCT tells two texts apart by the
    /// collation, the engine by the texts as they are written.
    fn plan_unique_count(
        &mut self,
        s: NodeId,
        after: Option<&[NodeId]>,
        sel: &mut Select,
        pipe: &mut Pipe,
    ) -> Result<(), SqlError> {
        let counted = self.arbor.children(s).is_empty()
            && matches!(after, Some(&[c]) if {
                self.kind(c) == "agg"
                    && self.prop_s(c, "name") == "count"
                    && self.prop(c, "group").is_none()
                    && self.arbor.children(c).is_empty()
            });
        match pipe.topic.take_read(Topic::Reduced) {
            Some(Read {
                sql: col,
                name: Some(name),
                ..
            }) if counted => {
                self.assume_numeric(Some(name.clone()));
                self.order.keyed_by = Some((Refusal::Unique, name));
                sel.select = vec![format!(
                    "COUNT(DISTINCT {col}) + COALESCE(MAX(CASE WHEN \
                     {col} IS NULL THEN 1 ELSE 0 END), 0)"
                )];
                self.aggregate = true;
                Ok(())
            }
            _ => Err(not_pushed(
                Refusal::Unique,
                "DISTINCT returns rows in no stated order (a count \
                 of the distinct values of a column is pushed, a \
                 numeric one or a text the database compares \
                 exactly: '/table/*::col @| unique @| count')"
                    .into(),
            )),
        }
    }

    /// The `n` of `@| [..n]`, the one ordinal predicate that
    /// translates.
    fn first_rows(&self, s: NodeId) -> Result<i64, SqlError> {
        let p = self.arbor.children(s)[0];
        match (self.prop_s(p, "kind").as_str(), self.prop(p, "to")) {
            ("range", Some(Value::Int(n))) if self.prop(p, "from").is_none() && n > 0 => Ok(n),
            _ => Err(not_pushed(
                Refusal::Take,
                "an ordinal predicate beyond '@| [..n]'".into(),
            )),
        }
    }

    /// The column a pushed projection body names, as the statement
    /// writes it and by its own name: `.k(::k)` is a subcontext whose
    /// one branch is the bare projection; any other body is
    /// Quarb-side state.
    fn pushed_column(
        &mut self,
        s: NodeId,
        qual: Option<&str>,
    ) -> Result<(String, String), SqlError> {
        let body = || {
            let q = self.kid(s, "query")?;
            let b = self.kid(q, "branch")?;
            let p = self.kid(b, "projection")?;
            let bare = self.kids(q, "branch").len() == 1
                && self.kids(q, "pipeline").is_empty()
                && self.arbor.children(b).len() == 1
                && self.prop_s(p, "kind") == "property";
            bare.then_some(p)
        };
        let p = body().ok_or_else(|| {
            not_pushed(
                Refusal::State,
                "a push whose body is more than one column (Quarb-side state)".into(),
            )
        })?;
        let name = self.projection_col(p)?;
        let col = self.column_ident(&name)?;
        let sql = match qual {
            Some(q) => format!("{q}.{col}"),
            None => self.own_column(col),
        };
        Ok((sql, name))
    }

    /// A HAVING filter after a fold: one comparison of the aggregate
    /// (`$_`, or the name it was pushed under) or of the fold's key
    /// (the regula the fold went by) with a number written in the
    /// query. `key` and `agg` are their SQL, `alias` the aggregate's
    /// name, `reg` the key's.
    ///
    /// The review of 2026-11-23 found five ways this was wrong: any
    /// recall was taken for the aggregate (`[$.g > 1]`, the key,
    /// compared the count); the right side was written raw, so a
    /// null or a boolean was compared as SQL compares them and a
    /// column was accepted; `!=` dropped the group whose aggregate
    /// is null, which the engine keeps; and the aggregate stood as a
    /// placeholder that only a following `| %.` filled in.
    fn having_cond(&mut self, s: NodeId, fold: &Fold, record: bool) -> Result<String, SqlError> {
        let (key, agg, alias, reg) = (&fold.key, &fold.agg, &fold.alias, &fold.reg);
        let kids = self.arbor.children(s);
        if kids.len() != 1 || self.kind(kids[0]) != "compare" {
            return Err(not_pushed(
                Refusal::Fold,
                "HAVING translates for a single comparison".into(),
            ));
        }
        let e = kids[0];
        let op = self.prop_s(e, "op");
        let cmp_kids = self.arbor.children(e);
        let l = match self.kind(cmp_kids[0]).as_str() {
            // after `%.` the topic is the record, which no number
            // equals (HAVING compared the aggregate: `| .n | %. |
            // [$_ > 1]` answered the groups of two rows and more)
            "topic" if record => {
                return Err(not_pushed(
                    Refusal::Fold,
                    "HAVING after '%.' compares the name the aggregate was pushed under or \
                     the fold's key ('$_' is the record there)"
                        .into(),
                ));
            }
            "topic" => agg.to_string(),
            "recall" => {
                let read = self.prop_s(cmp_kids[0], "ref");
                let name = read.strip_prefix("$.").unwrap_or("");
                if !name.is_empty() && name == alias {
                    agg.to_string()
                } else if !name.is_empty() && name == reg {
                    key.to_string()
                } else {
                    return Err(not_pushed(
                        Refusal::Fold,
                        format!(
                            "HAVING compares the aggregate ('$_' or the name it was pushed \
                             under) or the fold's key, not '{read}'"
                        ),
                    ));
                }
            }
            _ => {
                return Err(not_pushed(
                    Refusal::Fold,
                    "HAVING compares the aggregate ('$_' or the name it was pushed under) \
                     or the fold's key"
                        .into(),
                ));
            }
        };
        // the right side: a number written in the query, nothing a
        // database would read its own way
        let right = cmp_kids[1];
        if self.kind(right) != "literal"
            || !matches!(self.prop_s(right, "type").as_str(), "int" | "float")
        {
            return Err(not_pushed(
                Refusal::Fold,
                "HAVING compares with a number written in the query".into(),
            ));
        }
        let r = self.operand(right, None)?;
        Ok(match op.as_str() {
            "=" | "<" | "<=" | ">" | ">=" => format!("{l} {op} {r}"),
            // a null is unequal to every number, to the engine
            "!=" => format!("({l} IS NULL OR {l} <> {r})"),
            other => {
                return Err(not_pushed(
                    Refusal::Fold,
                    format!("HAVING with the '{other}' comparison"),
                ));
            }
        })
    }

    /// A record's fields (`%(…)`) as a select list.
    fn record_fields(
        &mut self,
        s: NodeId,
        join: Option<(&str, &str)>,
    ) -> Result<Vec<String>, SqlError> {
        let kids = self.arbor.children(s);
        let mut fields = Vec::new();
        let mut i = 0;
        while i < kids.len() {
            let k = kids[i];
            if self.kind(k) == "literal" {
                let name = self.prop_s(k, "value");
                let value = self.operand(kids[i + 1], join.map(|(l, _)| l))?;
                let name = self.alias(&name)?;
                fields.push(format!("{value} AS {name}"));
                i += 2;
            } else {
                let value = self.operand(k, join.map(|(l, _)| l))?;
                fields.push(value);
                i += 1;
            }
        }
        Ok(fields)
    }
}

impl Exporter {
    /// What a reducer's own arguments ask of the plan. A pushed
    /// reducer is the bare command: `count` is COUNT(*), `sum` is
    /// SUM(col). `count(--values)` counts the values other than
    /// null, which over a projected column is what COUNT(col)
    /// counts.
    /// Any other option, and any operand, changes what is reduced
    /// (`--nulls`, `--of=`, `--by=`), and the reducer stays with the
    /// engine. The plan took no notice of them until 0.68:
    /// `count(--values)` and `count(--nulls)` were both answered as
    /// COUNT(*), where the scan counts five and one of six.
    fn reducer_counts_values(
        &self,
        s: NodeId,
        name: &str,
        projected: bool,
        over_record: bool,
    ) -> Result<bool, SqlError> {
        let mut values = false;
        for k in self.arbor.children(s) {
            if self.kind(k) != "option" {
                return Err(not_pushed(
                    Refusal::Reducer,
                    format!("an operand of '{name}'"),
                ));
            }
            match (name, self.prop_s(k, "name").as_str()) {
                ("count", "--values" | "-v") => values = true,
                (_, option) => {
                    return Err(not_pushed(
                        Refusal::Reducer,
                        format!("the '{option}' option of '{name}'"),
                    ));
                }
            }
        }
        // a row node is no value: what the count answers there is
        // the engine's to say
        if values && !projected {
            return Err(not_pushed(
                Refusal::Reducer,
                if over_record {
                    "'count(--values)' over a record (a reducer takes one column: \
                     '/table/*::col @| count(--values)')"
                        .into()
                } else {
                    "'count(--values)' over row nodes (project a column: '/table/*::col @| \
                     count(--values)')"
                        .into()
                },
            ));
        }
        Ok(values)
    }
}

/// A reducer over a column as the statement writes it.
///
/// SQL Server's `AVG` over an integer column answers an integer, the
/// sum divided as integers are, where the engine's mean is a float:
/// the mean is asked of the column as a float there. (Found on
/// 2026-12-18 by the first run of the SQLite fixture on the four test
/// databases: `/tracks/*::secs @| mean` answered 489 on SQL Server
/// and 489.2857142857143 on the scan and on the four others.)
fn sql_agg(
    name: &str,
    col: Option<String>,
    dialect: Option<Dialect>,
    over_record: bool,
) -> Result<String, SqlError> {
    let f = match name {
        "count" => "COUNT",
        "sum" => "SUM",
        "mean" => "AVG",
        "min" => "MIN",
        "max" => "MAX",
        _ => unreachable!("checked by caller"),
    };
    match col {
        Some(c) if f == "AVG" && dialect == Some(Dialect::Mssql) => {
            Ok(format!("AVG(CAST({c} AS FLOAT))"))
        }
        Some(c) => Ok(format!("{f}({c})")),
        // Only COUNT aggregates bare rows; SUM(*) and friends are
        // not SQL.
        None if f == "COUNT" => Ok("COUNT(*)".to_string()),
        // (`| %(::id; ::n) @| sum` was told as a reducer "over row
        // nodes", where the thread holds a record)
        None if over_record => Err(not_pushed(
            Refusal::Reducer,
            format!(
                "'{name}' over a record (a reducer takes one column: '/table/*::col @| {name}')"
            ),
        )),
        None => Err(not_pushed(
            Refusal::Reducer,
            format!("'{name}' over row nodes (project a column: '/table/*::col @| {name}')"),
        )),
    }
}

#[cfg(test)]
mod null_and_literal_tests {
    use super::{
        Dialect, TableQuoting, export, head_rows_where, json_key_questions, partial_pushdown,
        partial_pushdown_resolving, pushdown, pushdown_explained, pushdown_resolving,
        top_rows_pushdown, top_rows_where,
    };

    // Grouped pipeline that never pushes, so `partial_pushdown` hinges
    // only on the leading predicate (mirrors the crate's partial gate).
    const GROUPED: &str = " | ::x | .g(::x) @|{.g} count | .n | %.";

    #[test]
    fn pattern_literal_pushes_as_like() {
        // Ruling #33: segments in order, a `%` per star, LIKE's
        // metacharacters escaped. Strict push only where LIKE is
        // provably case-sensitive (PostgreSQL); everywhere else the
        // pattern rides the scan.
        let q = "/users/*[::name == 'app-'*]::id";
        let p = pushdown(q, Some(Dialect::Postgres)).unwrap();
        assert_eq!(
            p.sql,
            "SELECT users.id FROM users WHERE users.name LIKE 'app-%' ESCAPE '\\'"
        );
        assert!(pushdown(q, Some(Dialect::Sqlite)).is_none());
        assert!(pushdown(q, Some(Dialect::MySql)).is_none());
        // contains and multi-segment shapes
        let p = pushdown("/users/*[::name == *'web'*]::id", Some(Dialect::Postgres)).unwrap();
        assert!(p.sql.contains("LIKE '%web%'"), "{}", p.sql);
        let p = pushdown(
            "/users/*[::name == *'a'*'.gz']::id",
            Some(Dialect::Postgres),
        )
        .unwrap();
        assert!(p.sql.contains("LIKE '%a%.gz'"), "{}", p.sql);
        // LIKE metacharacters in a segment are escaped
        let p = pushdown("/users/*[::name == *'50%_x'*]::id", Some(Dialect::Postgres)).unwrap();
        assert!(p.sql.contains("LIKE '%50\\%\\_x%'"), "{}", p.sql);
        // `!=` with a pattern rides the scan
        assert!(pushdown("/users/*[::name !== *'web'*]::id", Some(Dialect::Postgres)).is_none());
        // the `*=` alias gains the same PostgreSQL rung
        let p = pushdown("/users/*[::name *= 'web']::id", Some(Dialect::Postgres)).unwrap();
        assert!(p.sql.contains("LIKE '%web%'"), "{}", p.sql);
        // and on SQLite it is instr, a substring test by bytes and by
        // case as `*=` is; MySQL's INSTR folds case, and scans
        assert_eq!(
            pushdown("/users/*[::name *= 'web']::id", Some(Dialect::Sqlite))
                .unwrap()
                .sql,
            "SELECT users.id FROM users WHERE instr(users.name, 'web') > 0"
        );
        assert!(pushdown("/users/*[::name *= 'web']::id", Some(Dialect::MySql)).is_none());
        assert!(pushdown("/users/*[::name *= 'web']::id", None).is_none());
    }

    #[test]
    fn json_column_path_pushdown_per_dialect() {
        // `[/col/a/b:: = 'lit']` navigates into a JSON column; each
        // dialect extracts the fixed path to text and compares.
        // Verified live against all five engines to match the graft.
        let q = "/orders/*[/data/meta/tier:: = 'gold']::id";
        let sql = |d| pushdown(q, Some(d)).unwrap().sql;
        assert_eq!(
            sql(Dialect::Postgres),
            "SELECT orders.id FROM orders WHERE ((orders.data::jsonb #>> '{meta,tier}') = 'gold')"
        );
        assert_eq!(
            sql(Dialect::MySql),
            "SELECT orders.id FROM orders WHERE (JSON_VALID(orders.data) AND \
             JSON_UNQUOTE(JSON_EXTRACT(orders.data, '$.meta.tier')) = 'gold')"
        );
        assert_eq!(
            sql(Dialect::Sqlite),
            "SELECT orders.id FROM orders WHERE (json_valid(orders.data) AND \
             json_extract(orders.data, '$.meta.tier') = 'gold')"
        );
        assert_eq!(
            sql(Dialect::Mssql),
            "SELECT orders.id FROM orders WHERE (ISJSON(orders.data) = 1 AND \
             JSON_VALUE(orders.data, '$.meta.tier') = 'gold')"
        );
        assert_eq!(
            sql(Dialect::Oracle),
            "SELECT orders.id FROM orders WHERE (JSON_VALUE(orders.data, '$.meta.tier') = 'gold')"
        );
        // With no dialect, the JSON navigation is not pushable — it
        // falls back to the client-side graft.
        assert!(pushdown(q, None).is_none());
    }

    #[test]
    fn json_pushdown_only_string_equality() {
        // Numeric comparison, `!=`, and a wildcard step stay off the
        // pushdown path (they are not provably identical to the
        // graft), so they refuse and scan even with a dialect set.
        let d = Some(Dialect::Sqlite);
        assert!(pushdown("/o/*[/data/n:: > 2]::id", d).is_none());
        assert!(pushdown("/o/*[/data/tier:: != 'gold']::id", d).is_none());
        assert!(pushdown("/o/*[/data/items/*/sku:: = 'A1']::id", d).is_none());
    }

    #[test]
    fn json_pushdown_refuses_numeric_looking_literal() {
        // value_eq reads a text beside a number as a number ('150'
        // matches the JSON numbers 150 and 150.0); no engine's
        // extractor does, so the push would drop rows.
        let q = "/orders/*[/data/total:: = '150']::id";
        assert!(pushdown(q, Some(Dialect::Sqlite)).is_none());
        assert!(pushdown(q, Some(Dialect::Postgres)).is_none());
    }

    #[test]
    fn a_regex_names_the_literals_it_cannot_match_without() {
        let lits = |p: &str| super::required_literals(p);
        assert_eq!(lits("^Ma.*s$"), ["Ma", "s"]);
        assert_eq!(lits("(us)+$"), ["us"]);
        assert_eq!(lits("a?b"), ["b"]);
        assert_eq!(lits("(?:foo|bar)baz"), ["baz"]);
        assert_eq!(lits("fo{2,}"), ["f", "o"]);
        assert_eq!(lits(r"\d+-\d+"), ["-"]);
        assert_eq!(lits(r"\bfoo\b"), ["foo"]);
        assert_eq!(lits(r"No\.1"), ["No.1"]);
        assert_eq!(lits("na\u{ef}ve"), ["na\u{ef}ve"]);
        assert_eq!(lits("(?x) a b"), ["ab"]);
        assert_eq!(lits("(a|b)c*d"), ["d"]);
        assert_eq!(lits("x{0}y"), ["y"]);
        assert_eq!(lits("ab(ab)"), ["ab"]);
        // nothing promised: a class, an alternation, an optional
        // part, a letter under (?i), a pattern that does not parse
        for p in ["(?i)ma", "Ven|Jup", "a*", "[ab]", "(ab)?", ".*", "", "["] {
            assert!(lits(p).is_empty(), "{p}");
        }
    }

    /// SQL Server's superset of a text equality asks for a column
    /// that is no number, and for no exact comparison of its text:
    /// what the collation calls equal holds every row the engine
    /// calls equal, and the engine checks again. The note of the
    /// strict attempt that was refused, a text compared exactly, is
    /// not the statement's: with it the prefilter was declined
    /// wherever the catalog is asked, no column of that server
    /// comparing its text exactly.
    #[test]
    fn a_text_equality_on_sql_server_is_a_superset() {
        let part = |q: &str| {
            partial_pushdown(q, Some(Dialect::Mssql)).map(|p| {
                (
                    p.where_sql,
                    p.column_types.text,
                    p.column_types.text_superset,
                )
            })
        };
        assert_eq!(
            part("/t/*[::a = \"x\"]::b"),
            Some(("t.a = 'x'".to_string(), vec![], vec!["a".to_string()]))
        );
        // beside a number's comparison, which keeps its own note
        let types = partial_pushdown("/t/*[::a = \"x\" && ::n > 2]::b", Some(Dialect::Mssql))
            .unwrap()
            .column_types;
        assert_eq!(types.text, Vec::<String>::new());
        assert_eq!(types.text_superset, ["a"]);
        assert_eq!(types.numeric, ["n"]);
        // held against a catalog: a text column that compares by a
        // collation holds, a number column does not
        let fact = |name: &str, numeric: bool| (name.to_string(), numeric, false, false);
        assert!(
            types
                .unmet(&[fact("a", false), fact("n", true), fact("b", false)])
                .is_empty()
        );
        assert_eq!(
            types.unmet(&[fact("a", true), fact("n", true), fact("b", false)]),
            ["a"]
        );
        // another operator is no superset under a collation
        for q in ["/t/*[::a != \"x\"]::b", "/t/*[::a < \"x\"]::b"] {
            assert!(part(q).is_none_or(|p| p.2.is_empty()), "{q}");
        }
        // on a database that compares the text itself the strict form
        // stands, and its note with it
        assert_eq!(
            partial_pushdown("/t/*[::a = \"x\"]::b", Some(Dialect::Sqlite))
                .map(|p| (p.column_types.text, p.column_types.text_superset)),
            Some((vec!["a".to_string()], vec![]))
        );
    }

    #[test]
    fn a_regex_is_narrowed_by_its_literals() {
        let part = |q: &str, d: Dialect| {
            partial_pushdown(q, Some(d)).map(|p| (p.where_sql, p.column_types.text))
        };
        assert_eq!(
            part("/t/*[::a == (/^Ma.*s$/)]::b", Dialect::Sqlite),
            Some((
                "instr(t.a, 'Ma') > 0 AND instr(t.a, 's') > 0".to_string(),
                vec!["a".to_string()]
            ))
        );
        assert_eq!(
            part("/t/*[::a == (/50%_off/)]::b", Dialect::Postgres).map(|p| p.0),
            Some(r"t.a LIKE '%50\%\_off%' ESCAPE '\'".to_string())
        );
        // a conjunction keeps the side that translates; a
        // disjunction needs both
        assert_eq!(
            part("/t/*[::n > 2 && ::a == (/on/)]::b", Dialect::Sqlite).map(|p| p.0),
            Some("(t.n > 2 AND instr(t.a, 'on') > 0)".to_string())
        );
        assert_eq!(
            part(
                "/t/*[::a == (/(?i)x/) && ::a == (/on/)]::b",
                Dialect::Sqlite
            )
            .map(|p| p.0),
            Some("(instr(t.a, 'on') > 0)".to_string())
        );
        assert_eq!(
            part("/t/*[::a == (/Ven/) || ::a == (/Jup/)]::b", Dialect::Sqlite).map(|p| p.0),
            Some("(instr(t.a, 'Ven') > 0 OR instr(t.a, 'Jup') > 0)".to_string())
        );
        for q in [
            // one side promises nothing: the disjunction is not narrowed
            "/t/*[::a == (/Ven/) || ::a == (/(?i)jup/)]::b",
            // a negation is never narrowed, nor a non-match
            "/t/*[!(::a == (/Ven/))]::b",
            "/t/*[::a !== (/Ven/)]::b",
            // a literal a SQL string would not carry everywhere
            "/t/*[::a == (/it's/)]::b",
            // no literal at all
            "/t/*[::a == (/(?i)ven/)]::b",
            "/t/*[::a == (/Ven|Jup/)]::b",
        ] {
            assert_eq!(part(q, Dialect::Sqlite), None, "{q}");
        }
        // MySQL's instr follows the collation: it keeps every text
        // that holds the literal, and some in another case (0.71)
        assert_eq!(
            part("/t/*[::a == (/Ven/)]::b", Dialect::MySql).map(|p| p.0),
            Some("instr(t.a, 'Ven') > 0".to_string())
        );
        // under no dialect (DuckDB's, BigQuery's and Athena's doors)
        assert_eq!(
            partial_pushdown("/t/*[::a == (/^Ma.*s$/)]::b", None).map(|p| p.where_sql),
            Some("strpos(t.a, 'Ma') > 0 AND strpos(t.a, 's') > 0".to_string())
        );
        assert_eq!(
            partial_pushdown("/t/*[::n > 2 && ::a == (/on/)]::b", None).map(|p| p.where_sql),
            Some("(t.n > 2 AND strpos(t.a, 'on') > 0)".to_string())
        );
        // SQL Server and Oracle: not narrowed
        assert_eq!(part("/t/*[::a == (/Ven/)]::b", Dialect::Mssql), None);
        assert_eq!(part("/t/*[::a == (/Ven/)]::b", Dialect::Oracle), None);
    }

    #[test]
    fn partial_json_prefilters_sqlite() {
        // Exact string equality rides the strict gate.
        let p = partial_pushdown(
            "/orders/*[/payload/customer/geo/city:: = 'Lyon']::id",
            Some(Dialect::Sqlite),
        )
        .unwrap();
        assert_eq!(p.table, "orders");
        assert_eq!(
            p.where_sql,
            "(json_valid(orders.payload) AND \
             json_extract(orders.payload, '$.customer.geo.city') = 'Lyon')"
        );
        // Numeric comparison: typed compare, text values escape.
        let p = partial_pushdown(
            "/orders/*[/payload/total:: > 150]::id",
            Some(Dialect::Sqlite),
        )
        .unwrap();
        assert_eq!(
            p.where_sql,
            "(json_valid(orders.payload) AND (json_extract(orders.payload, '$.total') > 150 \
             OR json_type(orders.payload, '$.total') = 'text'))"
        );
        // Bare existence.
        let p = partial_pushdown("/orders/*[/payload/gift]::id", Some(Dialect::Sqlite)).unwrap();
        assert_eq!(
            p.where_sql,
            "(json_valid(orders.payload) AND json_type(orders.payload, '$.gift') IS NOT NULL)"
        );
        // != floors at existence.
        let p = partial_pushdown(
            "/orders/*[/payload/status:: != 'x']::id",
            Some(Dialect::Sqlite),
        )
        .unwrap();
        assert_eq!(
            p.where_sql,
            "(json_valid(orders.payload) AND json_type(orders.payload, '$.status') IS NOT NULL)"
        );
        // A flipped literal flips the operator.
        let p = partial_pushdown(
            "/orders/*[150 < /payload/total::]::id",
            Some(Dialect::Sqlite),
        )
        .unwrap();
        assert!(p.where_sql.contains("> 150"), "{}", p.where_sql);
        // Without a dialect, JSON predicates stay on the engine.
        assert!(partial_pushdown("/orders/*[/payload/gift]::id", None).is_none());
    }

    #[test]
    fn partial_json_prefilters_postgres() {
        let p = partial_pushdown(
            "/orders/*[/payload/total:: > 150]::id",
            Some(Dialect::Postgres),
        )
        .unwrap();
        assert_eq!(
            p.where_sql,
            "(CASE WHEN jsonb_typeof(orders.payload::jsonb #> '{total}') = 'number' \
             THEN ((orders.payload::jsonb #>> '{total}'))::float8 > 150 \
             WHEN jsonb_typeof(orders.payload::jsonb #> '{total}') = 'string' \
             THEN true ELSE false END)"
        );
        let p = partial_pushdown("/orders/*[/payload/gift]::id", Some(Dialect::Postgres)).unwrap();
        assert_eq!(
            p.where_sql,
            "(jsonb_typeof(orders.payload::jsonb #> '{gift}') IS NOT NULL)"
        );
    }

    #[test]
    fn a_plan_names_the_json_keys_it_tests() {
        let key = |col: &str, path: &[&str]| {
            (
                col.to_string(),
                path.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
        };
        let sqlite = Some(Dialect::Sqlite);
        // the whole plan of a comparison by a property, and the
        // prefilters that keep the rows with the key
        assert_eq!(
            pushdown("/orders/*[/payload/geo::city = 'Lyon']::id", sqlite)
                .unwrap()
                .column_types
                .json_keys,
            [key("payload", &["geo", "city"])]
        );
        for q in [
            "/orders/*[/payload::gift]::id",
            "/orders/*[/payload::gift > 3]::id",
            "/orders/*[::id > 1 && /payload::gift = '150']::id",
        ] {
            assert_eq!(
                partial_pushdown(q, sqlite).unwrap().column_types.json_keys,
                [key("payload", &["gift"])],
                "{q}"
            );
        }
        // none where the plan reads a child, which is a label and is
        // told of nowhere; none where `!=` keeps the rows without the
        // key; none without a dialect
        for q in [
            "/orders/*[/payload/gift:: = 'x']::id",
            "/orders/*[/payload/gift]::id",
            "/orders/*[/payload/geo::city != 'Lyon']::id",
        ] {
            let keys = pushdown(q, sqlite)
                .map(|p| p.column_types.json_keys)
                .or_else(|| partial_pushdown(q, sqlite).map(|p| p.column_types.json_keys))
                .unwrap_or_else(|| panic!("{q}"));
            assert!(keys.is_empty(), "{q}: {keys:?}");
        }
        assert!(
            partial_pushdown("/orders/*[::id > 1 && /payload::gift = '150']::id", None)
                .unwrap()
                .column_types
                .json_keys
                .is_empty()
        );
        // the questions: the key, and the node it is read on
        let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            json_key_questions(Dialect::Sqlite, "orders", "payload", &path(&["gift"]), None),
            Some((
                "SELECT 1 FROM orders WHERE (json_valid(orders.payload) AND \
                 json_type(orders.payload, '$.gift') IS NOT NULL) LIMIT 1"
                    .to_string(),
                "SELECT 1 FROM orders WHERE json_valid(orders.payload) LIMIT 1".to_string()
            ))
        );
        assert_eq!(
            json_key_questions(
                Dialect::Sqlite,
                "orders",
                "payload",
                &path(&["geo", "city"]),
                Some("id > 1")
            ),
            Some((
                "SELECT 1 FROM orders WHERE (id > 1) AND (json_valid(orders.payload) AND \
                 json_type(orders.payload, '$.geo.city') IS NOT NULL) LIMIT 1"
                    .to_string(),
                "SELECT 1 FROM orders WHERE (id > 1) AND (json_valid(orders.payload) AND \
                 json_type(orders.payload, '$.geo') IS NOT NULL) LIMIT 1"
                    .to_string()
            ))
        );
        // a dialect whose form is not verified asks nothing
        assert_eq!(
            json_key_questions(
                Dialect::Postgres,
                "orders",
                "payload",
                &path(&["gift"]),
                None
            ),
            None
        );
    }

    #[test]
    fn json_property_path_pushdown() {
        // `[/col/a::b = 'lit']`, the property form: the scalar's
        // question and, on an array of scalars, the list's (any item
        // equals). SQLite's condition says both whole.
        let q = "/orders/*[/payload/customer/geo::city = 'Lyon']::id";
        assert_eq!(
            pushdown(q, Some(Dialect::Sqlite)).unwrap().sql,
            "SELECT orders.id FROM orders WHERE (json_valid(orders.payload) AND \
             ((json_type(orders.payload, '$.customer.geo.city') = 'text' AND \
             json_extract(orders.payload, '$.customer.geo.city') = 'Lyon') OR \
             (json_type(orders.payload, '$.customer.geo.city') = 'array' AND \
             EXISTS (SELECT 1 FROM json_each(orders.payload, '$.customer.geo.city') \
             WHERE json_each.type = 'text' AND json_each.value = 'Lyon') AND \
             NOT EXISTS (SELECT 1 FROM json_each(orders.payload, '$.customer.geo.city') \
             WHERE json_each.type IN ('array', 'object')))))"
        );
        // a property of the column's own value
        assert!(
            pushdown(
                "/orders/*[/payload::city = 'Lyon']::id",
                Some(Dialect::Sqlite)
            )
            .unwrap()
            .sql
            .contains("json_extract(orders.payload, '$.city') = 'Lyon'")
        );
        // the other engines' array branches are not verified: no
        // whole push there, and none with no dialect
        for d in [
            Dialect::Postgres,
            Dialect::MySql,
            Dialect::Mssql,
            Dialect::Oracle,
        ] {
            assert!(pushdown(q, Some(d)).is_none(), "{d:?}");
        }
        assert!(pushdown(q, None).is_none());
        // a numeric-looking literal compares by value: no whole push
        assert!(
            pushdown(
                "/orders/*[/payload::total = '150']::id",
                Some(Dialect::Sqlite)
            )
            .is_none()
        );
        // a column named as one of json_each's own columns would be
        // read as that column inside the subquery
        assert!(
            pushdown(
                "/orders/*[/value::city = 'Lyon']::id",
                Some(Dialect::Sqlite)
            )
            .is_none()
        );
    }

    #[test]
    fn partial_json_property_prefilters() {
        let sqlite = |q: &str| partial_pushdown(q, Some(Dialect::Sqlite)).map(|p| p.where_sql);
        // a comparison lets the arrays through with the text values:
        // a list matches when any item does, and the engine decides
        assert_eq!(
            sqlite("/orders/*[/payload::total > 150]::id").unwrap(),
            "(json_valid(orders.payload) AND (json_extract(orders.payload, '$.total') > 150 \
             OR json_type(orders.payload, '$.total') IN ('text', 'array')))"
        );
        assert_eq!(
            sqlite("/orders/*[/payload/customer::tier < 'm']::id").unwrap(),
            "(json_valid(orders.payload) AND (json_extract(orders.payload, '$.customer.tier') < 'm' \
             OR json_type(orders.payload, '$.customer.tier') = 'array'))"
        );
        // a bare property: present, as the child form
        assert_eq!(
            sqlite("/orders/*[/payload::gift]::id").unwrap(),
            "(json_valid(orders.payload) AND json_type(orders.payload, '$.gift') IS NOT NULL)"
        );
        // `!=` keeps a row whose key is absent: its floor is the node
        // the property is read on, and on the column itself there is
        // none
        assert_eq!(
            sqlite("/orders/*[/payload/customer::tier != 'x']::id").unwrap(),
            "(json_valid(orders.payload) AND json_type(orders.payload, '$.customer') IS NOT NULL)"
        );
        assert!(sqlite("/orders/*[/payload::status != 'x']::id").is_none());
        // PostgreSQL: the equality as a prefilter, the arrays through
        assert_eq!(
            partial_pushdown(
                "/orders/*[/payload/customer/geo::city = 'Lyon']::id",
                Some(Dialect::Postgres)
            )
            .unwrap()
            .where_sql,
            "(CASE WHEN jsonb_typeof(orders.payload::jsonb #> '{customer,geo,city}') = 'string' \
             THEN (orders.payload::jsonb #>> '{customer,geo,city}') = 'Lyon' \
             WHEN jsonb_typeof(orders.payload::jsonb #> '{customer,geo,city}') = 'array' \
             THEN true ELSE false END)"
        );
        assert_eq!(
            partial_pushdown(
                "/orders/*[/payload::total > 150]::id",
                Some(Dialect::Postgres)
            )
            .unwrap()
            .where_sql,
            "(CASE WHEN jsonb_typeof(orders.payload::jsonb #> '{total}') = 'number' \
             THEN ((orders.payload::jsonb #>> '{total}'))::float8 > 150 \
             WHEN jsonb_typeof(orders.payload::jsonb #> '{total}') IN ('string', 'array') \
             THEN true ELSE false END)"
        );
        // no type probe, no prefilter
        assert!(
            partial_pushdown("/orders/*[/payload::total > 150]::id", Some(Dialect::MySql))
                .is_none()
        );
    }

    #[test]
    fn json_pushdown_refuses_a_container_looking_literal() {
        // An extractor answers an array or an object as its JSON
        // text, so `'[1,2]'` equalled the array itself, which has no
        // value in the graft: the whole push kept a row the scan
        // drops. It rides the prefilter (a superset, re-checked).
        for q in [
            "/orders/*[/data/a:: = '[1,2]']::id",
            "/orders/*[/data/a:: = '{\"k\":1}']::id",
        ] {
            assert!(pushdown(q, Some(Dialect::Sqlite)).is_none(), "{q}");
            assert!(pushdown(q, Some(Dialect::Postgres)).is_none(), "{q}");
        }
        assert_eq!(
            partial_pushdown("/orders/*[/data/a:: = '[1,2]']::id", Some(Dialect::Sqlite))
                .unwrap()
                .where_sql,
            "(json_valid(orders.data) AND json_extract(orders.data, '$.a') = '[1,2]')"
        );
    }

    #[test]
    fn partial_skips_untranslatable_keeps_prefix() {
        // A refused predicate no prefilter covers is skipped — the
        // shorter conjunction is still a superset (the engine
        // re-applies the original) — rather than aborting the plan.
        let p = partial_pushdown(
            "/orders/*[::status = 'shipped'][/payload/line_items/*/sku:: = 'X']::id",
            Some(Dialect::Sqlite),
        )
        .unwrap();
        assert_eq!(p.where_sql, "orders.status = 'shipped'");
    }

    #[test]
    fn null_literal_compares_use_is_null() {
        // `= null` / `!= null` are provably identical to Quarb's
        // value_eq(NULL, …) semantics, never the always-UNKNOWN
        // `x = NULL`; they translate — and push — in both modes.
        assert_eq!(
            export("/t/*[::x = null] | ::x").unwrap().query,
            "SELECT x FROM t WHERE x IS NULL"
        );
        assert_eq!(
            export("/t/*[::x != null] | ::x").unwrap().query,
            "SELECT x FROM t WHERE x IS NOT NULL"
        );
        assert_eq!(
            pushdown("/t/*[::x = null] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE t.x IS NULL"
        );
        assert_eq!(
            pushdown("/t/*[::x != null] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE t.x IS NOT NULL"
        );
    }

    #[test]
    fn ne_and_not_push_in_the_form_that_keeps_the_null_rows() {
        // `!=` against a value and `!(...)` hold for a NULL in Quarb
        // and are UNKNOWN in SQL. The plan says the cases SQL's
        // operators leave out, in SQL every engine reads (the scan's
        // answers beside the plan's: tests/sql.rs).
        assert_eq!(
            pushdown("/t/*[::x != 5] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (t.x <> 5 OR t.x IS NULL)"
        );
        assert_eq!(
            pushdown("/t/*[::x != ::y] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (t.x <> t.y OR (t.x IS NULL AND t.y IS NOT NULL) OR (t.x IS NOT NULL \
             AND t.y IS NULL))"
        );
        assert_eq!(
            pushdown("/t/*[!(::x = 5)] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (CASE WHEN (t.x = 5) THEN 0 ELSE 1 END = 1)"
        );
        // written bare, the negation takes `::x` alone (ruling
        // 2026-11-29) and the comparison is of its truth value: no
        // SQL is written for that, and the engine answers
        assert!(pushdown("/t/*[!::x = 5] | ::x", None).is_none());
        // a negated ordering is the negation of its ordering, in
        // the same form
        assert_eq!(
            pushdown("/t/*[::x !> 5] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (CASE WHEN t.x > 5 THEN 0 ELSE 1 END = 1)"
        );
        assert_eq!(
            pushdown("/t/*[::x !<= ::y] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (CASE WHEN t.x <= t.y THEN 0 ELSE 1 END = 1)"
        );
        // two NULLs are equal in Quarb: an equality of two columns
        // says so
        assert_eq!(
            pushdown("/t/*[::x = ::y] | ::x", None).unwrap().sql,
            "SELECT t.x FROM t WHERE (t.x = t.y OR (t.x IS NULL AND t.y IS NULL))"
        );
        // the prefilter takes them too
        assert_eq!(
            partial_pushdown(&format!("/t/*[::x != 5]{GROUPED}"), None)
                .unwrap()
                .where_sql,
            "(t.x <> 5 OR t.x IS NULL)"
        );
        // The shown translation writes the same exact form, and
        // says nothing (it kept `<>` with a note of the rows it
        // drops: ruling 2026-11-24, an exact form is the translation).
        let t = export("/t/*[::x != 5] | ::x").unwrap();
        assert_eq!(t.query, "SELECT x FROM t WHERE (x <> 5 OR x IS NULL)");
        assert!(!t.notes.iter().any(|n| n.contains("NULL")), "{:?}", t.notes);
    }

    #[test]
    fn unescapable_text_literal_refuses_pushdown() {
        // A backslash (MySQL/BigQuery escape) or an apostrophe
        // (BigQuery rejects '' doubling) has no portable escaping, so
        // pushdown refuses; a clean literal still pushes.
        assert!(pushdown("/files/*[::path = \"C:\\temp\"] | ::path", None).is_none());
        assert!(pushdown("/t/*[::name = \"it's\"] | ::name", None).is_none());
        assert!(partial_pushdown(&format!("/t/*[::name = \"it's\"]{GROUPED}"), None).is_none());
        assert_eq!(
            pushdown("/t/*[::name = \"rare\"] | ::name", None)
                .unwrap()
                .sql,
            "SELECT t.name FROM t WHERE t.name = 'rare'"
        );
    }

    /// The rows of a `top` or `bottom` as a condition on the table's
    /// key (`SQL-OPTIMIZATION.md`, section 7, item 3): the keys of
    /// the first k by the command's order, in each dialect's own
    /// words for the first rows of a subquery.
    #[test]
    fn the_rows_of_a_top_are_a_condition_on_the_key() {
        let rows = |q: &str, d: Dialect, quoting: TableQuoting, key: &str, nan: Option<&str>| {
            let p = top_rows_pushdown(q, Some(d), true, quoting).ok()?;
            top_rows_where(Some(d), &p, key, nan)
        };
        assert_eq!(
            rows(
                "/t/* @| top(3; ::n)",
                Dialect::Postgres,
                TableQuoting::DoubleLower,
                "\"id\"",
                None
            )
            .as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n IS NOT NULL \
                 ORDER BY t.n DESC, t.\"id\" LIMIT 3)"
            )
        );
        // `bottom` ascends, the row step's conditions stand before
        // the key's, and a float that is nan is kept out by the
        // database's own test
        assert_eq!(
            rows(
                "/t/*[::n > 2][::m < 9] @| bottom(5; ::x) | ::n",
                Dialect::Postgres,
                TableQuoting::DoubleLower,
                "\"id\"",
                Some("{} = 'NaN'")
            )
            .as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n > 2 AND t.m < 9 AND t.x IS NOT NULL \
                 AND NOT (t.x = 'NaN') ORDER BY t.x, t.\"id\" LIMIT 5)"
            )
        );
        // MySQL takes no limit in an IN subquery
        assert_eq!(
            rows(
                "/t/* @| top(3; ::n)",
                Dialect::MySql,
                TableQuoting::Backtick,
                "`id`",
                None
            )
            .as_deref(),
            Some(
                "t.`id` IN (SELECT quarb_top.k FROM (SELECT t.`id` AS k FROM t WHERE t.n IS NOT NULL \
                 ORDER BY t.n DESC, t.`id` LIMIT 3) AS quarb_top)"
            )
        );
        assert_eq!(
            rows(
                "/t/* @| top(3; ::n)",
                Dialect::Mssql,
                TableQuoting::Bracket,
                "[id]",
                None
            )
            .as_deref(),
            Some(
                "t.[id] IN (SELECT TOP (3) t.[id] FROM t WHERE t.n IS NOT NULL \
                 ORDER BY t.n DESC, t.[id])"
            )
        );
        assert_eq!(
            rows(
                "/t/* @| bottom(3; ::n)",
                Dialect::Oracle,
                TableQuoting::Double,
                "\"ID\"",
                Some("{} IS NAN")
            )
            .as_deref(),
            Some(
                "t.\"ID\" IN (SELECT t.\"ID\" FROM t WHERE t.n IS NOT NULL AND NOT (t.n IS NAN) \
                 ORDER BY t.n, t.\"ID\" FETCH FIRST 3 ROWS ONLY)"
            )
        );
        // A sorted prefix keeps a null key, last, and a nan before
        // it, after every number whichever way the numbers run: no
        // condition on the key, and the order says where they stand.
        let q = "/t/*[::m > 1] @| sort_by(::n; --desc) @| [..4] | ::m";
        assert_eq!(
            rows(
                q,
                Dialect::Postgres,
                TableQuoting::DoubleLower,
                "\"id\"",
                None
            )
            .as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.m > 1 \
                 ORDER BY t.n DESC NULLS LAST, t.\"id\" LIMIT 4)"
            )
        );
        assert_eq!(
            rows(
                q,
                Dialect::Postgres,
                TableQuoting::DoubleLower,
                "\"id\"",
                Some("{} = 'NaN'")
            )
            .as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.m > 1 ORDER BY CASE WHEN t.n IS NULL \
                 THEN 2 WHEN t.n = 'NaN' THEN 1 ELSE 0 END, t.n DESC, t.\"id\" LIMIT 4)"
            )
        );
        let q = "/t/* @| sort_by(::n) @| [..2]";
        assert_eq!(
            rows(q, Dialect::MySql, TableQuoting::Backtick, "`id`", None).as_deref(),
            Some(
                "t.`id` IN (SELECT quarb_top.k FROM (SELECT t.`id` AS k FROM t \
                 ORDER BY (t.n IS NULL), t.n, t.`id` LIMIT 2) AS quarb_top)"
            )
        );
        assert_eq!(
            rows(q, Dialect::Mssql, TableQuoting::Bracket, "[id]", None).as_deref(),
            Some(
                "t.[id] IN (SELECT TOP (2) t.[id] FROM t \
                 ORDER BY CASE WHEN t.n IS NULL THEN 1 ELSE 0 END, t.n, t.[id])"
            )
        );
        assert_eq!(
            rows(q, Dialect::Oracle, TableQuoting::Double, "\"ID\"", None).as_deref(),
            Some(
                "t.\"ID\" IN (SELECT t.\"ID\" FROM t ORDER BY t.n NULLS LAST, t.\"ID\" \
                 FETCH FIRST 2 ROWS ONLY)"
            )
        );
        // what the plan notes: the key numeric, and whether the
        // conditions take it for a number too
        let noted = |q: &str| {
            let p = top_rows_pushdown(q, None, true, TableQuoting::Double).unwrap();
            let top = p.top.unwrap();
            (
                p.column_types.numeric,
                top.column,
                top.desc,
                top.limit,
                top.compared,
            )
        };
        assert_eq!(
            noted("/t/*[::m > 1] @| top(4; ::n)"),
            (
                vec!["m".to_string(), "n".to_string()],
                "n".to_string(),
                true,
                4,
                false
            )
        );
        assert_eq!(
            noted("/t/*[::n > 1] @| bottom(2; ::n)"),
            (vec!["n".to_string()], "n".to_string(), false, 2, true)
        );
    }

    /// Where the rows of a `top` are not a condition: the command
    /// is not the pipeline's first, it orders by more than one
    /// column of the table or takes an option, it keeps no row, a
    /// sort is not cut at its first rows right after it, a
    /// condition before it is one the database does not take
    /// exactly (the first k of more rows are not the first k of the
    /// rows the query keeps), or the query is none a prefilter
    /// serves.
    #[test]
    fn the_rows_of_a_top_are_not_always_a_condition() {
        for q in [
            "/t/* @| count",
            "/t/*[::n > 1]::m",
            "/t/* @| sort_by(::m) @| top(3; ::n)",
            "/t/* @| [..5] @| top(3; ::n)",
            "/t/* | ::n @| top(3)",
            "/t/* @| top(3; ::n + 1)",
            "/t/* @| top(3; ::n; -i)",
            "/t/* @| top(0; ::n)",
            "/t/* @| top(3; /u::n)",
            "/t/* @| sort_by(::n)",
            "/t/* @| sort_by(::n) @| count",
            "/t/* @| sort_by(::n) @| reverse @| [..3]",
            "/t/* @| sort_by(::n) @| [2..3]",
            "/t/* @| sort_by(::n) @| [3]",
            "/t/* @| sort_by(::n; -i) @| [..3]",
            "/t/* @| sort_by(::n + 1) @| [..3]",
            "/t/*[2..4] @| top(3; ::n)",
            "/t/*[::n > 1][3] @| top(3; ::n)",
            "/t/*[::a -->::k = 1] @| top(3; ::n)",
            "/t/*/* @| top(3; ::n)",
            "/t/*, /u/* @| top(3; ::n)",
        ] {
            assert!(
                top_rows_pushdown(q, Some(Dialect::Sqlite), true, TableQuoting::Double).is_err(),
                "{q}"
            );
        }
        // a text equality SQL Server takes by its collation is a
        // superset there, and exact on SQLite
        let q = "/t/*[::a = \"x\"] @| top(3; ::n)";
        assert!(top_rows_pushdown(q, Some(Dialect::Mssql), true, TableQuoting::Bracket).is_err());
        assert!(top_rows_pushdown(q, Some(Dialect::Sqlite), true, TableQuoting::Double).is_ok());
    }

    /// The first or the last k of the rows the conditions keep, as
    /// a condition on the table's key (`SQL-OPTIMIZATION.md`,
    /// section 7, item 4): by the key alone, which is the table's
    /// order, in each dialect's words for the first rows of a
    /// subquery.
    #[test]
    fn a_cut_after_conditions_is_a_condition_on_the_key() {
        let rows = |q: &str, d: Dialect, quoting: TableQuoting, key: &str| {
            let p = top_rows_pushdown(q, Some(d), true, quoting).ok()?;
            assert!(p.top.is_none(), "{q}");
            head_rows_where(Some(d), &p, key)
        };
        let pg = |q: &str| rows(q, Dialect::Postgres, TableQuoting::DoubleLower, "\"id\"");
        let first = "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n > 1 ORDER BY t.\"id\" LIMIT 3)";
        // the cut at the pipeline's head, in its two spellings, and
        // the step's own
        for q in [
            "/t/*[::n > 1] @| [..3]",
            "/t/*[::n > 1] @| first(3)",
            "/t/*[::n > 1][..3]",
            "/t/*[::n > 1] @| [..3] | ::m-->::name",
            "/t/*[::n > 1][..3] @| top(2; ::m)",
        ] {
            assert_eq!(pg(q).as_deref(), Some(first), "{q}");
        }
        let last =
            "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n > 1 ORDER BY t.\"id\" DESC LIMIT 3)";
        for q in [
            "/t/*[::n > 1] @| [-3..]",
            "/t/*[::n > 1] @| last(3)",
            "/t/*[::n > 1][-3..]",
        ] {
            assert_eq!(pg(q).as_deref(), Some(last), "{q}");
        }
        // with no count, the one row
        assert_eq!(
            pg("/t/*[::n > 1][::m < 9] @| first").as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n > 1 AND t.m < 9 \
                 ORDER BY t.\"id\" LIMIT 1)"
            )
        );
        assert_eq!(
            pg("/t/*[::n > 1] @| last").as_deref(),
            Some(
                "t.\"id\" IN (SELECT t.\"id\" FROM t WHERE t.n > 1 ORDER BY t.\"id\" DESC LIMIT 1)"
            )
        );
        let q = "/t/*[::n > 1] @| first(3)";
        assert_eq!(
            rows(q, Dialect::MySql, TableQuoting::Backtick, "`id`").as_deref(),
            Some(
                "t.`id` IN (SELECT quarb_top.k FROM (SELECT t.`id` AS k FROM t WHERE t.n > 1 \
                 ORDER BY t.`id` LIMIT 3) AS quarb_top)"
            )
        );
        assert_eq!(
            rows(q, Dialect::Mssql, TableQuoting::Bracket, "[id]").as_deref(),
            Some("t.[id] IN (SELECT TOP (3) t.[id] FROM t WHERE t.n > 1 ORDER BY t.[id])")
        );
        assert_eq!(
            rows(q, Dialect::Oracle, TableQuoting::Double, "\"ID\"").as_deref(),
            Some(
                "t.\"ID\" IN (SELECT t.\"ID\" FROM t WHERE t.n > 1 ORDER BY t.\"ID\" \
                 FETCH FIRST 3 ROWS ONLY)"
            )
        );
        // Not taken: a cut with no condition before it (the engine
        // asks the source for a prefix itself), one that is neither
        // the first rows nor the last, a cut under a stride or an
        // option, a condition after the step's cut, a cut that is
        // not the pipeline's first command, and a condition the
        // database takes as a superset.
        for q in [
            "/t/* @| [..3]",
            "/t/* @| first(3)",
            "/t/*[..3]",
            "/t/*[::n > 1] @| [2..3]",
            "/t/*[::n > 1] @| [3]",
            "/t/*[::n > 1][2]",
            "/t/*[::n > 1] @| [..6;2]",
            "/t/*[::n > 1] @| first(0)",
            "/t/*[::n > 1] @| first(3; --of=::m)",
            "/t/*[::n > 1][..3][::m < 9]",
            "/t/*[::n > 1] @| count @| first",
            "/t/*[::a -->::k = 1] @| first(3)",
        ] {
            assert!(pg(q).is_none(), "{q}");
        }
        let q = "/t/*[::a = \"x\"] @| first(3)";
        assert!(rows(q, Dialect::Mssql, TableQuoting::Bracket, "[id]").is_none());
        assert!(rows(q, Dialect::Sqlite, TableQuoting::Double, "rowid").is_some());
    }

    /// A reference in a comparison of the row step, as a semi-join
    /// (`SQL-OPTIMIZATION.md`, section 7, item 5): the comparison is
    /// one of the far table's column, inside the EXISTS that joins
    /// the far key to the column that refers. A row whose reference
    /// lands on no row fails it, the `!=` too, and a negation stands
    /// outside. The far table and its key are the catalog's to name.
    #[test]
    fn a_reference_in_a_comparison_is_a_semi_join() {
        let sqlite = Some(Dialect::Sqlite);
        let target = |table: &str, column: &str| match (table, column) {
            ("books", "author_id" | "editor_id") => Some(("authors".to_string(), "id".to_string())),
            ("staff", "boss") => Some(("staff".to_string(), "id".to_string())),
            _ => None,
        };
        let plan = |q: &str| {
            let mut plan = pushdown_resolving(q, sqlite).ok()?;
            assert!(!plan.refs.is_empty(), "{q}");
            plan.resolve_refs(sqlite, &target).is_ok().then_some(plan)
        };
        let sql = |q: &str| plan(q).map(|p| p.sql);
        assert_eq!(
            sql("/books/*[::author_id-->::name = \"Tolstoy\"] | ::id").as_deref(),
            Some(
                "SELECT books.id FROM books WHERE EXISTS (SELECT 1 FROM authors quarb_r1 \
                 WHERE quarb_r1.id = books.author_id AND quarb_r1.name = 'Tolstoy')"
            )
        );
        // a null of the far column is no `Twain`, as a null of the
        // table's own is not
        assert_eq!(
            sql("/books/*[::author_id-->::name != \"Twain\"] | ::id").as_deref(),
            Some(
                "SELECT books.id FROM books WHERE EXISTS (SELECT 1 FROM authors quarb_r1 \
                 WHERE quarb_r1.id = books.author_id AND (quarb_r1.name <> 'Twain' OR \
                 quarb_r1.name IS NULL))"
            )
        );
        // a negated ordering is the negation of its ordering, and
        // the negation stands outside the EXISTS
        assert_eq!(
            sql("/books/*[::author_id-->::born !> 1800] | ::id").as_deref(),
            Some(
                "SELECT books.id FROM books WHERE (CASE WHEN EXISTS (SELECT 1 FROM authors \
                 quarb_r1 WHERE quarb_r1.id = books.author_id AND quarb_r1.born > 1800) \
                 THEN 0 ELSE 1 END = 1)"
            )
        );
        // beside a column of the table's own, and two references,
        // each under its own name
        assert_eq!(
            sql("/books/*[::author_id-->::born > ::pages] @| count").as_deref(),
            Some(
                "SELECT COUNT(*) FROM books WHERE EXISTS (SELECT 1 FROM authors quarb_r1 \
                 WHERE quarb_r1.id = books.author_id AND quarb_r1.born > books.pages)"
            )
        );
        assert_eq!(
            sql("/books/*[::author_id-->::born > 1800 && ::editor_id-->::born < 1830] | ::id")
                .as_deref(),
            Some(
                "SELECT books.id FROM books WHERE (EXISTS (SELECT 1 FROM authors quarb_r1 \
                 WHERE quarb_r1.id = books.author_id AND quarb_r1.born > 1800) AND EXISTS \
                 (SELECT 1 FROM authors quarb_r2 WHERE quarb_r2.id = books.editor_id AND \
                 quarb_r2.born < 1830))"
            )
        );
        // a table that refers to itself
        assert_eq!(
            sql("/staff/*[::boss-->::name = \"ada\"] | ::name").as_deref(),
            Some(
                "SELECT staff.name FROM staff WHERE EXISTS (SELECT 1 FROM staff quarb_r1 \
                 WHERE quarb_r1.id = staff.boss AND quarb_r1.name = 'ada')"
            )
        );
        // what the plan holds once the names are written: the far
        // table among its tables, the two keys held to numbers
        let held = plan("/books/*[::author_id-->::name = \"Tolstoy\"] | ::id").unwrap();
        assert_eq!(held.tables, ["books", "authors"]);
        assert!(held.refs.is_empty());
        for key in ["author_id", "id"] {
            assert!(held.column_types.numeric.iter().any(|c| c == key), "{key}");
            assert!(held.column_types.named.iter().any(|c| c == key), "{key}");
        }
        assert_eq!(held.column_types.text, ["name"]);
        // a column the catalog declares no one key for
        assert!(plan("/books/*[::code-->::name = \"Twain\"] | ::id").is_none());
        // a far name the database would read as another when it is
        // written bare
        let capitals = |_: &str, _: &str| Some(("Authors".to_string(), "id".to_string()));
        let q = "/books/*[::author_id-->::name = \"Tolstoy\"] | ::id";
        let mut plan = pushdown_resolving(q, Some(Dialect::Postgres)).unwrap();
        assert_eq!(
            plan.resolve_refs(Some(Dialect::Postgres), &capitals),
            Err(("books".to_string(), "author_id".to_string()))
        );
        // unasked, the reference is refused as it was
        assert!(pushdown_explained(q, sqlite).is_err());
        // The prefilter's condition is written the same way.
        let mut part = partial_pushdown_resolving(
            "/books/*[::author_id-->::name != \"Twain\"]",
            sqlite,
            true,
            TableQuoting::Double,
        )
        .unwrap();
        assert_eq!(part.refs.len(), 1);
        assert_eq!(part.resolve_refs(sqlite, &target), Ok(()));
        assert_eq!(
            part.where_sql,
            "EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND \
             (quarb_r1.name <> 'Twain' OR quarb_r1.name IS NULL))"
        );
        assert_eq!(part.far_tables, ["authors"]);
        assert!(partial_pushdown("/books/*[::author_id-->::name != \"Twain\"]", sqlite).is_none());
    }

    /// What is no reference a semi-join is written for: two in one
    /// comparison, a chain of two, a condition on the step, a
    /// reference by a label, a read with no comparison, and a
    /// reference inside arithmetic. Each is refused as before.
    #[test]
    fn a_semi_join_is_written_for_one_plain_reference() {
        for q in [
            "/books/*[::author_id-->::name = ::editor_id-->::name] | ::id",
            "/books/*[::author_id-->::agent_id-->::name = \"x\"] | ::id",
            "/books/*[::author_id-->[::born > 1]::name = \"x\"] | ::id",
            "/books/*[->author::name = \"x\"] | ::id",
            "/books/*[::author_id-->::name] | ::id",
            "/books/*[::author_id-->] | ::id",
            "/books/*[::author_id-->::born + 1 > 1800] | ::id",
            "/books/*[::author_id-->/x::y = 1] | ::id",
        ] {
            let refs = pushdown_resolving(q, Some(Dialect::Sqlite)).map(|p| p.refs.len());
            assert!(!matches!(refs, Ok(n) if n > 0), "{q}: {refs:?}");
        }
    }

    /// A float at or past 2^53 is no literal of a plan: the engine
    /// compares a whole number with it as two doubles, and a
    /// database compares them exactly, so the two answered other
    /// rows (the review of 2026-12-17, bridges-sql B-P3). A whole
    /// number written as one stays an integer on both sides.
    #[test]
    fn a_float_past_two_to_the_53_is_no_literal_of_a_plan() {
        let sqlite = Some(Dialect::Sqlite);
        for q in [
            // (a whole number no integer holds is read as a float)
            "/t/*[::n = 9223372036854775808]::id",
            "/t/*[::n < 9223372036854775808]::id",
            "/t/*[::n = 9007199254740992.0]::id",
            "/t/*[::n > -9007199254740992.0]::id",
            "/t/*[::n < 1e19]::id",
        ] {
            assert!(pushdown(q, sqlite).is_none(), "{q}");
            assert!(partial_pushdown(q, sqlite).is_none(), "{q}");
        }
        for (q, sql) in [
            // (a whole number a float holds stands as it is)
            (
                "/t/*[::n = 9007199254740994]::id",
                "SELECT t.id FROM t WHERE t.n = 9007199254740994",
            ),
            (
                "/t/*[::n = 9007199254740991.0]::id",
                "SELECT t.id FROM t WHERE t.n = 9007199254740991.0",
            ),
            (
                "/t/*[::n < 1e15]::id",
                "SELECT t.id FROM t WHERE t.n < 1000000000000000.0",
            ),
        ] {
            assert_eq!(
                pushdown(q, sqlite).map(|p| p.sql).as_deref(),
                Some(sql),
                "{q}"
            );
        }
    }

    /// SQLite compares a whole number with a float exactly, and the
    /// engine as two floats (the specification's rule). A whole
    /// literal that no float holds is written twice on SQLite, as it
    /// stands for the values that are no floats and as the float
    /// nearest it for those that are, each half with its own
    /// comparison on the column. Two columns compared as numbers are
    /// held to one kind there. The other dialects turn the whole
    /// number into a float themselves and are written plain. (The
    /// review of 2026-12-17, bridges-sql B-P3, its second half.)
    #[test]
    fn a_whole_number_past_two_to_the_53_beside_a_float_on_sqlite() {
        let sqlite = Some(Dialect::Sqlite);
        for (q, sql) in [
            (
                "/t/*[::r = 9007199254740993]::id",
                "SELECT t.id FROM t WHERE ((typeof(t.r) <> 'real' AND t.r = 9007199254740993) \
                 OR (typeof(t.r) = 'real' AND t.r = 9007199254740992.0))",
            ),
            (
                "/t/*[9007199254740993 > ::r]::id",
                "SELECT t.id FROM t WHERE ((typeof(t.r) <> 'real' AND 9007199254740993 > t.r) \
                 OR (typeof(t.r) = 'real' AND 9007199254740992.0 > t.r))",
            ),
            // (a null is no float: the first half says its case)
            (
                "/t/*[::r != 9007199254740993]::id",
                "SELECT t.id FROM t WHERE ((typeof(t.r) <> 'real' AND (t.r <> \
                 9007199254740993 OR t.r IS NULL)) OR (typeof(t.r) = 'real' AND (t.r <> \
                 9007199254740992.0 OR t.r IS NULL)))",
            ),
        ] {
            assert_eq!(
                pushdown(q, sqlite).map(|p| p.sql).as_deref(),
                Some(sql),
                "{q}"
            );
        }
        // the servers compare the two as floats, as the engine does
        for dialect in [
            Dialect::Postgres,
            Dialect::MySql,
            Dialect::Mssql,
            Dialect::Oracle,
        ] {
            assert_eq!(
                pushdown("/t/*[::r = 9007199254740993]::id", Some(dialect))
                    .map(|p| p.sql)
                    .as_deref(),
                Some("SELECT t.id FROM t WHERE t.r = 9007199254740993"),
                "{dialect:?}"
            );
        }
        // two columns compared, and the columns of a computation
        // beside one: held to one kind on SQLite, and nowhere else
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let held =
            |q: &str, dialect: Dialect| pushdown(q, Some(dialect)).unwrap().column_types.one_kind;
        assert_eq!(
            held("/t/*[::n > ::r]::id", Dialect::Sqlite),
            [pair("n", "r")]
        );
        assert_eq!(
            held("/t/*[::n + ::m > ::r]::id", Dialect::Sqlite),
            [pair("n", "m"), pair("n", "r"), pair("m", "r")]
        );
        assert_eq!(held("/t/*[::n > 1]::id", Dialect::Sqlite), []);
        assert_eq!(held("/t/*[::n > ::r]::id", Dialect::Postgres), []);
    }
}
