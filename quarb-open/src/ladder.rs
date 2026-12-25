//! The ladder of a relational source: the whole plan where the query
//! has one and the door's checks hold, else the leading conditions
//! ahead of a scan, else the scan.
//!
//! The reference tool climbs it for a one-shot run ([`climb`]) and
//! prints what it answers. It stood in the tool itself and printed
//! as it went, so nothing but the tool could ask it; here the opener
//! has it, and every front end that mounts through the opener can
//! (`SQL-OPTIMIZATION.md`, section 7, item 6). What the ladder tells
//! of its work, the planner's account, is kept until the caller takes
//! it ([`take_account`]) and reports it in its own way.
//!
//! A session asks it a line at a time over the mount that stands
//! ([`climb_standing`], behind [`Statements`]): the same rungs, with
//! the statement sent where a one-shot run would send one and what
//! the session holds left as it was read (the user's ruling of
//! 2026-12-21 on IM104). Where a line meets the database and what
//! the session holds of it parted, it warns ([`SOURCE_CHANGED`]).

use crate::{SourceCtx, relational_refs};
use anyhow::Context;
use quarb::diagnostic::{PLAN, PUSHED};
use quarb::{ArborAdapter, NodeId, Value};
#[cfg(feature = "heavy")]
use quarb_athena::AthenaAdapter;
#[cfg(feature = "heavy")]
use quarb_bigquery::BigqueryAdapter;
#[cfg(feature = "heavy")]
use quarb_duckdb::DuckdbAdapter;
#[cfg(feature = "heavy")]
use quarb_mssql::MssqlAdapter;
#[cfg(feature = "heavy")]
use quarb_mysql::MysqlAdapter;
#[cfg(feature = "heavy")]
use quarb_oracle::OracleAdapter;
use quarb_postgres::PostgresAdapter;
use quarb_sqlite::SqliteAdapter;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the caller's options make of a run, as the ladder reads them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    /// What keeps the run from pushing anything to its source, as the
    /// user wrote it: the option a refusal names (`OPTION_NOT_PUSHED`).
    /// `None` where pushdown applies. Under `--kaiv` and `--prov` the
    /// query is not pushed whole and a filter of the store may still
    /// go ahead.
    pub off: Option<&'static str>,
    /// The target's grafts read JSON under the property reading
    /// (`?graft=json2`).
    pub grafts_json2: bool,
    /// Debug notes are raised: the level asked for them (spec:
    /// Diagnostics, the debug licence).
    pub debug: bool,
}

thread_local! {
    /// The planner's account of the run under way: what was pushed to
    /// the source, and under the word of its reason what stayed with
    /// the engine. The caller takes it and reports it.
    static ACCOUNT: std::cell::RefCell<Vec<quarb::Diagnostic>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Whether debug notes are raised ([`Opts::debug`]), for the
    /// length of a climb.
    static DEBUG_NOTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the line under way was told already that the catalog
    /// has moved ([`note_catalog_moved`]), from its climb to the end
    /// of its run ([`stand_down`]): told once a line.
    static CATALOG_TOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The tables that a plan's statement handed rows of to the line
    /// under way, over a source that is asked after its reads
    /// ([`SqlSource::ASKED_AFTER_READS`]): from the climb to the end
    /// of the run ([`stand_down`]).
    static PLAN_READ: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The account the ladder has kept since it was last taken, in
/// raising order.
pub fn take_account() -> Vec<quarb::Diagnostic> {
    ACCOUNT.with(|n| std::mem::take(&mut *n.borrow_mut()))
}

fn note_info(code: &str, site: impl Into<String>, message: impl Into<String>) {
    ACCOUNT.with(|n| {
        n.borrow_mut()
            .push(quarb::Diagnostic::info(code, site, message))
    });
}

/// A debug note, its message built only when the level asks.
fn note_debug(code: &str, site: impl Into<String>, message: impl FnOnce() -> String) {
    if DEBUG_NOTES.with(|d| d.get()) {
        ACCOUNT.with(|n| {
            n.borrow_mut().push(quarb::Diagnostic::new(
                quarb::Severity::Debug,
                code,
                site,
                message(),
            ))
        });
    }
}

/// What a source answered where the ladder opens it: one that could
/// not be opened is told under its code, the mount named as the
/// caller writes it ([`crate::not_opened`]).
fn opened<T>(written: &str, answered: anyhow::Result<T>) -> anyhow::Result<T> {
    answered.map_err(|e| crate::not_opened(written, e))
}

/// What the ladder made of a query.
pub enum Climbed<S: SqlSource> {
    /// A whole plan answered: its values, as the engine would answer
    /// them, and what is told once they are out (what a plan keyed
    /// by a text cannot say).
    Answered {
        values: Vec<Value>,
        told_after: Vec<quarb::Diagnostic>,
    },
    /// The engine answers over this adapter: one table's listing
    /// under the query's leading conditions where the database took
    /// them, the mount's `crosslinks=` held.
    Scan(S::Adapter),
}

/// Take back the note that told of a prefilter, where the prefilter
/// is then not the one that runs: the account says one thing.
fn take_back_prefilter_note() {
    ACCOUNT.with(|n| {
        let mut n = n.borrow_mut();
        if n.last()
            .is_some_and(|d| d.code == PUSHED && d.site == "prefilter")
        {
            n.pop();
        }
    });
}

/// Whether every name a plan writes is one a statement of the
/// database can write bare. A name the arbor lists and the database
/// reads as another when it is written bare (on Oracle, a name that
/// was written in quotes) is told by its own reason under
/// NAME_NOT_PUSHED, and the query scans. A door that cannot be asked
/// says so where the column types are held.
fn written_bare(site: &str, unwritable: anyhow::Result<Vec<String>>) -> bool {
    let Ok(reasons) = unwritable else {
        return true;
    };
    let Some(reason) = reasons.first() else {
        return true;
    };
    if site == "prefilter" {
        take_back_prefilter_note();
    }
    note_info(
        quarb::diagnostic::NAME_NOT_PUSHED,
        site,
        format!("{reason}; scanning"),
    );
    false
}

/// Whether the database would compare every two columns a plan
/// compares as numbers as the engine does
/// ([`SqlSource::of_two_kinds`]). A pair of a whole column that
/// holds a number past 2^53 and a float column is told by its reason
/// under TYPE_NOT_PUSHED, and the query scans. A door that cannot be asked says so where the column
/// types are held.
fn of_one_kind(site: &str, parted: anyhow::Result<Vec<String>>) -> bool {
    let Ok(reasons) = parted else {
        return true;
    };
    if reasons.is_empty() {
        return true;
    }
    if site == "prefilter" {
        take_back_prefilter_note();
    }
    for reason in reasons {
        note_info(
            quarb::diagnostic::TYPE_NOT_PUSHED,
            site,
            format!("{reason}; scanning"),
        );
    }
    false
}

/// Whether a plan's column-type assumptions hold in the driver's
/// catalog. SQLite and MySQL coerce a mixed comparison by rules of
/// their own, Quarb compares by value: a plan that compares a
/// column with a number is the scan's only on a numeric column,
/// and one that compares it with text only on a column that is
/// not. A catalog that cannot be read answers no, and the query
/// scans.
///
/// The names are held here too, for every plan: a table and a
/// column the plan writes are the scan's only where the catalog
/// lists them in the query's own spelling (the review of
/// 2026-12-17, bridges B-P2). A plan that assumes nothing of a type
/// still names its table, so the catalog is read for each.
fn column_types_hold(
    site: &str,
    types: &quarb_sql::ColumnTypes,
    keyed_by: Option<&(quarb_sql::Refusal, String)>,
    catalog: impl FnOnce() -> anyhow::Result<Vec<quarb_sql::ColumnFact>>,
) -> bool {
    // A table the catalog does not list under the query's spelling,
    // and a catalog that could not be read (it was told as a type
    // that does not hold, "the comparison on a would follow the
    // column's type", of a server that had refused the connection).
    let catalog = match catalog() {
        Ok(catalog) => catalog,
        Err(e) => {
            if site == "prefilter" {
                take_back_prefilter_note();
            }
            let why = match e.downcast_ref::<NoSuchTable>() {
                Some(NoSuchTable(table)) => format!(
                    "the query names the table {table}, which the catalog does not list \
                     under that spelling: the database would find it its own way, where \
                     the scan finds what is listed"
                ),
                None => format!("the column types could not be read ({e:#})"),
            };
            note_info(
                quarb::diagnostic::STATEMENT_NOT_PUSHED,
                site,
                format!("{why}; scanning"),
            );
            return false;
        }
    };
    // A column the query names and no table read has under that
    // spelling. Under a count whose statement reads no column the
    // database would answer the count and say nothing of the name,
    // where the scan tells of it (`/employees/*::nosuch @| count`
    // was `SELECT COUNT(*) FROM employees`, 7 and no word). In a
    // statement that reads it the database resolves the name its own
    // way: without regard to case (`[::N = 10]` on the column `n`),
    // and `rowid` on a table of SQLite that has no such column.
    let unlisted = types.unlisted(&catalog);
    if !unlisted.is_empty() {
        if site == "prefilter" {
            take_back_prefilter_note();
        }
        let unread = unlisted.iter().all(|c| types.unread.contains(c));
        let why = if unread {
            "which the catalog does not list and the count's statement would not read"
        } else {
            "which the catalog does not list under that spelling: the database would \
             resolve the name its own way, where the scan finds no such property"
        };
        note_info(
            quarb::diagnostic::STATEMENT_NOT_PUSHED,
            site,
            format!("the query names {}, {why}; scanning", unlisted.join(", ")),
        );
        return false;
    }
    let unmet = types.unmet(&catalog);
    if !unmet.is_empty() {
        // a prefilter the types decline is not used: the note that
        // told of it is taken back, so the account says one thing
        if site == "prefilter" {
            take_back_prefilter_note();
        }
        // A sort, a fold or a distinct count by a column that is not
        // numeric is told under its own word: the database would run
        // it, by its collation. To the engine a text keys as it is
        // written (the rule of 2026-11-29), so what differs is the
        // collation alone. (The lines said that two texts that read
        // as one number are one key to the engine, which they were
        // until that rule.)
        match keyed_by.filter(|(_, column)| unmet.contains(column)) {
            Some((word, column)) => {
                let reason = match word {
                    quarb_sql::Refusal::Sort => "ORDER BY collations differ per engine".to_string(),
                    quarb_sql::Refusal::Fold => format!(
                        "a fold by {column}, which is no numeric column: GROUP BY keys a \
                         text by the column's collation, the engine by the text as it is \
                         written"
                    ),
                    _ => format!(
                        "a count of the distinct values of {column}, which is no numeric \
                         column: DISTINCT tells two texts apart by the column's collation, \
                         the engine by the texts as they are written"
                    ),
                };
                if let Some(code) = word.code() {
                    note_info(code, site, format!("{reason}; scanning"));
                }
            }
            None => {
                // Two text columns compared where the database would
                // compare them under their collation are told as
                // that. (They were told as "would follow the column's
                // type where the scan follows the value", which is
                // said of a number read from a text column.)
                let collated = types.collated_texts(&catalog);
                for (a, b) in &collated {
                    note_info(
                        quarb::diagnostic::TYPE_NOT_PUSHED,
                        site,
                        format!(
                            "a comparison of {a} with {b}, two text columns: the database \
                             compares them by their collation, which has its own order and \
                             may fold case and accents, the engine by the texts as they are \
                             written; scanning"
                        ),
                    );
                }
                let unmet: Vec<String> = unmet
                    .iter()
                    .filter(|c| !collated.iter().any(|(a, b)| a == *c || b == *c))
                    .cloned()
                    .collect();
                if unmet.is_empty() {
                    return false;
                }
                // named by what the query holds: a column no
                // computation and no reducer assumed was compared
                let among = |list: &[String]| unmet.iter().any(|c| list.contains(c));
                let (computed, reduced) = (among(&types.computed), among(&types.reduced));
                let compared = unmet
                    .iter()
                    .any(|c| !types.computed.contains(c) && !types.reduced.contains(c));
                let mut words: Vec<&str> = Vec::new();
                if compared || !(computed || reduced) {
                    words.push("comparison");
                }
                if computed {
                    words.push("computation");
                }
                if reduced {
                    words.push("reducer");
                }
                let constructs = match words.as_slice() {
                    [a] => a.to_string(),
                    [a, b] => format!("{a} or {b}"),
                    _ => "comparison, computation or reducer".to_string(),
                };
                note_info(
                    quarb::diagnostic::TYPE_NOT_PUSHED,
                    site,
                    format!(
                        "the {constructs} on {} would follow the column's type where the \
                         scan follows the value; scanning",
                        unmet.join(", ")
                    ),
                )
            }
        }
    }
    unmet.is_empty()
}

/// A mount's `crosslinks=` names references by their labels, and a
/// label no reference carries is refused where the adapter holds
/// them. A query pushed whole opens no adapter, so its labels were
/// not looked at and a misspelled one passed in silence
/// (`shop.db?crosslinks=ordr` with a count answered the count).
/// Where the option is given and a whole plan is about to answer,
/// the labels are held against the catalog first: `hold` opens the
/// source and holds them, and its refusal ends the run as the
/// scan's would.
fn crosslinks_named(
    ctx: &SourceCtx,
    shown: &str,
    hold: impl FnOnce() -> anyhow::Result<Result<(), String>>,
) -> anyhow::Result<()> {
    if ctx.crosslinks().is_empty() {
        return Ok(());
    }
    hold()?.map_err(|e| anyhow::anyhow!("{shown}: {e}"))
}

/// Whether a plan compares two columns for a source whose catalog is
/// not asked, and so cannot be used; told once, under
/// TYPE_NOT_PUSHED. The engine compares two values by what they
/// read as and SQL by their types, which agree where both columns
/// are numeric: a typed database runs two text columns against each
/// other without complaint, so nothing but the catalog can say.
/// Whether a plan reduces a column by `min` or `max` on a door that
/// asks no catalog, told as the plan's decline. "A numeric reducer
/// is delegated only where the catalog types the column numeric"
/// (spec: Pushdown). A sum or a mean over a text column is the typed
/// database's to refuse, which sends the query to the scan; `MIN` and
/// `MAX` answer over a text column, where the engine's reducer reads
/// numbers and leaves a text out. Nothing stood between that plan
/// and SQL Server, Oracle, BigQuery and Athena: `/artists/*::name @|
/// max` answered `Satie` on the first two, where the scan and the
/// four checked databases answer null and tell NOT_NUMERIC. (The
/// review of 2026-12-17, bridges-sql B-D3, read then and run on
/// 2026-12-18 on the test databases.)
fn ordered_reducer_unchecked(site: &str, plan: &quarb_sql::Pushdown) -> bool {
    let Some(column) = plan
        .column_types
        .reduced
        .iter()
        .find(|c| !plan.sums.iter().any(|s| &s.column == *c))
    else {
        return false;
    };
    note_info(
        quarb::diagnostic::TYPE_NOT_PUSHED,
        site,
        format!(
            "'min' and 'max' over {column} are pushed where the column is numeric, and this \
             source's column types are not checked before a plan runs (SQLite's, MySQL's, \
             PostgreSQL's, DuckDB's, SQL Server's and Oracle's are); scanning"
        ),
    );
    true
}

fn columns_compared_unchecked(site: &str, types: &quarb_sql::ColumnTypes) -> bool {
    if !types.columns_compared {
        return false;
    }
    if site == "prefilter" {
        ACCOUNT.with(|n| {
            let mut n = n.borrow_mut();
            if n.last()
                .is_some_and(|d| d.code == PUSHED && d.site == "prefilter")
            {
                n.pop();
            }
        });
    }
    note_info(
        quarb::diagnostic::TYPE_NOT_PUSHED,
        site,
        "a comparison of two columns is pushed where both are numeric, and this source's \
         column types are not checked before a plan runs (SQLite's, MySQL's, PostgreSQL's, \
         DuckDB's, SQL Server's and Oracle's are); scanning"
            .to_string(),
    );
    true
}

/// The partial-pushdown plan (a WHERE for one table's fetch), with
/// --diagnostics=info commentary. Tried only after full pushdown
/// refused. `keyed_steps` for an adapter that reads steps by key,
/// where crosslinks and resolutions keep the prefilter.
fn partial_plan_with(
    opts: &Opts,
    query: &str,
    dialect: Option<quarb_sql::Dialect>,
    keyed_steps: bool,
    quoting: quarb_sql::TableQuoting,
    refs: &dyn Fn(&str, &str) -> Option<(String, String)>,
    held_whole: &dyn Fn(&str) -> bool,
) -> Option<quarb_sql::Partial> {
    // Where provenance is asked (`--kaiv`, `--prov`) the whole plan
    // does not run: its rows come back with no node behind them. The
    // prefilter does, on every store: its rows come back as nodes,
    // and every value read from them keeps its origin (the user's
    // ruling D17: "a pushed filter needs no sentence"). An entry
    // names a row as the plain run names it. On a store that reads
    // steps by key that is the scan's name: SQLite names a row by
    // its own row id, and the stores built on
    // `RelationalModel::lazy_where` (DuckDB, PostgreSQL, MySQL, SQL
    // Server, Oracle) filter the listing of a table whose rows a
    // single-column key names and read any other table whole
    // (`note_read_whole`). On BigQuery and Athena, whose one fetch
    // of a table is the filtered one, a row of a table with no
    // single key column is named by its place among the rows the
    // filter kept, under the layer as in the plain run (the user's
    // rulings AS120 (a) and AS137: the layer keeps the plan and
    // prints the name the plain run prints, and nothing is read
    // that the plain run does not read). Until 0.78 `--kaiv` turned
    // the prefilter off with the plan, and the export read the
    // whole table; the two warehouses read the whole table under
    // the layer until AS137.
    if !matches!(opts.off, None | Some("--kaiv" | "--prov")) {
        return None;
    }
    // (a reference in a leading comparison goes ahead as a semi-join
    // where the door names its target: `pushdown_plan`)
    let plan = match quarb_sql::partial_pushdown_resolving(query, dialect, keyed_steps, quoting) {
        Ok(mut plan) if !plan.refs.is_empty() => match plan.resolve_refs(dialect, refs) {
            Ok(()) => Ok(plan),
            Err(_) => quarb_sql::partial_pushdown_under(query, dialect, keyed_steps, quoting),
        },
        plan => plan,
    };
    match plan {
        // (a table a session holds whole is listed from what is
        // held: nothing goes ahead for it, and nothing is said of it)
        Ok(p) if held_whole(&p.table) => None,
        Ok(p) => {
            note_info(
                PUSHED,
                "prefilter",
                format!(
                    "partial pushdown: WHERE {} on {}; the rest scans the filtered set",
                    p.where_sql, p.table
                ),
            );
            Some(p)
        }
        Err(e) => {
            note_not_pushed("prefilter", &e, None);
            None
        }
    }
}

/// The account of a prefilter the adapter declined: a table whose
/// rows are named by their place in the whole table (it declares no
/// key, or a key of several columns) is read whole on a store whose
/// filtered listing would number the rows it kept, so that a row has
/// one name whichever way it was fetched. The note that told of the
/// prefilter is taken back, and the reason stands under the code of
/// a condition whose filtering what follows would see, in a plain
/// run and where provenance is asked alike. Until 0.78 the account
/// said "partial pushdown: WHERE …; the rest scans the filtered set"
/// of such a table.
fn note_read_whole(table: &str, key_columns: usize) {
    ACCOUNT.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(i) = n
            .iter()
            .rposition(|d| d.code == PUSHED && d.site == "prefilter")
        {
            n.remove(i);
        }
    });
    let key = if key_columns == 0 {
        format!("{table} has no key")
    } else {
        format!("the key of {table} has {key_columns} columns")
    };
    note_info(
        quarb::diagnostic::CONDITION_NOT_PUSHED,
        "prefilter",
        format!(
            "the condition on {table} is not sent ahead: {key}, so its rows are named by \
             their place in the whole table; scanning"
        ),
    );
}

/// The planner's account of a part it did not hand to the source:
/// the reason under its word's code (`SORT_NOT_PUSHED`; ruling
/// 2026-11-17, one word per reason). Three refusals tell nothing: a
/// partial plan with no leading condition (nothing was there to
/// push), a partial plan refused for the reason the whole plan was
/// just told under, and a query the planner could not parse (it
/// reads with the engine's own parser, and the engine's error says
/// it once).
///
/// A line closes on what the run does instead. Where the query keeps
/// a head of the context right after its last step (`head`, the
/// engine's own account: [`quarb::kept_prefix`]) the engine answers
/// it and asks the source for that many rows with the step, and the
/// line says so: it said "scanning" of `/rows/* @| [..3]`, which
/// reads three rows of the table and no more (lang's finding, the
/// manual's review).
fn note_not_pushed(site: &str, e: &quarb_sql::SqlError, head: Option<usize>) {
    let closing = match head {
        Some(1) => "the engine answers it, asking the source for the first row".to_string(),
        Some(n) => format!("the engine answers it, asking the source for the first {n} rows"),
        None => "scanning".to_string(),
    };
    match e.not_pushed() {
        Some((word, reason)) => {
            if let Some(code) = word.code() {
                let message = format!("{reason}; {closing}");
                // the partial plan refused for the whole plan's own
                // reason says nothing new
                let said = ACCOUNT.with(|n| {
                    n.borrow()
                        .last()
                        .is_some_and(|d| d.code == code && d.message == message)
                });
                if !said {
                    note_info(code, site, message);
                }
            }
        }
        None if matches!(
            e,
            quarb_sql::SqlError::Syntax(_) | quarb_sql::SqlError::Query(_)
        ) => {}
        None => note_info(
            quarb::diagnostic::OPERATOR_NOT_PUSHED,
            site,
            format!("{e}; {closing}"),
        ),
    }
}

/// One relational source as `execute` drives it (the review of
/// 2026-11-23, front ends R5: the eight doors were written out one
/// after another, some seventy lines each and alike, so a change to
/// the ladder was made eight times and a door left out of one was not
/// seen for six weeks). The ladder is one, [`climb`]; a
/// source says what differs: its adapter, the dialect its plans are
/// written in, what it checks before a plan runs, and how a plan is
/// run.
pub trait SqlSource {
    type Adapter: ArborAdapter;
    /// The connection a plan's questions go over, held for the length
    /// of the plan (a `PlanDoor`); `()` for a source that is asked
    /// nothing but its statement.
    type Plan;

    /// What the door does with a plan beyond running its statement.
    const KIND: Door;
    /// The dialect a plan is written in.
    const DIALECT: Option<quarb_sql::Dialect>;
    /// The adapter reads steps by key, so crosslinks and resolutions
    /// are safe beside a prefilter (`partial_plan_with`'s `keyed`).
    const KEYED: bool;
    /// How the door's fetch writes a table's name in its FROM: a
    /// prefilter's condition writes each column under that name.
    const QUOTING: quarb_sql::TableQuoting;
    /// The source as a message names it: "the database", or a file's
    /// path.
    fn shown(&self) -> String;
    /// What must hold before a scan is opened, checked ahead of the
    /// prefilter's account (the declared references' file).
    fn scan_ready(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter>;
    /// The adapter with one table's fetch filtered by a WHERE clause.
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter>;
    fn hold_crosslinks(adapter: &mut Self::Adapter, labels: &[String]) -> Result<(), String>;
    fn prefetch(adapter: &Self::Adapter, table: &str) -> Result<(), String>;
    /// Whether the adapter declines the filter set for `table` and
    /// reads the table whole, with the number of columns of the
    /// table's declared key (`RelationalModel::declines_filter`).
    fn declines_filter(adapter: &Self::Adapter, table: &str) -> Option<usize>;
    fn locator(adapter: &Self::Adapter, node: NodeId) -> String;

    /// Open the connection a plan's questions go over.
    fn open_plan(&self) -> anyhow::Result<Self::Plan>;
    /// The catalog a plan's column types are held against, where the
    /// door checks them ([`Door::catalog`]).
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>>;
    /// The names of a plan that the arbor lists and no statement of
    /// this database can write bare, each as its reason reads: none
    /// where a bare name is the listed one, which is every database
    /// but Oracle, whose names written in quotes a plan cannot name.
    fn not_written_bare(
        _door: &Self::Plan,
        _tables: &[&str],
        _columns: &[String],
    ) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// The pairs of columns a plan compares as numbers that the
    /// database would compare otherwise than the engine does, each
    /// as its reason reads: none on every database but SQLite, which
    /// compares a whole number with a float exactly where the engine
    /// compares two floats ([`quarb_sql::ColumnTypes::one_kind`]).
    fn of_two_kinds(
        _door: &Self::Plan,
        _tables: &[&str],
        _pairs: &[(String, String)],
    ) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// Whether the door asks its catalog's slow questions beside the
    /// plan's statement: a plan is then held against
    /// [`column_catalog_ahead`](Self::column_catalog_ahead) before
    /// its statement runs and against the whole catalog after it,
    /// before its rows are used. (SQLite: whether a numeric column
    /// holds a text is a read of the table.)
    const ASKS_AHEAD: bool = false;
    /// The catalog as the door has it before its slow questions are
    /// answered, each taken as answered well; the whole catalog where
    /// the door has no such question.
    fn column_catalog_ahead(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Self::column_catalog(door, tables, numeric)
    }
    /// The catalog of a plan's tables, each held to the door's own
    /// listing: the columns of every table the plan reads, or the
    /// refusal that names the one the catalog does not list under
    /// the query's spelling ([`NoSuchTable`]). A database finds a
    /// table its own way (SQLite and MySQL without regard to case, a
    /// view, the catalog's own tables), and the scan finds what the
    /// arbor lists, by the name as it is written. `ahead` asks the
    /// catalog as it stands before its slow questions
    /// ([`column_catalog_ahead`](Self::column_catalog_ahead)).
    fn catalog_of(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
        ahead: bool,
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        let mut all = Vec::new();
        for table in tables {
            let one = [*table];
            let facts = if ahead {
                Self::column_catalog_ahead(door, &one, numeric)?
            } else {
                Self::column_catalog(door, &one, numeric)?
            };
            if facts.is_empty() {
                return Err(NoSuchTable((*table).to_string()).into());
            }
            all.extend(facts);
        }
        Ok(all)
    }
    /// Whether a statement answers a row: a question a plan's door is
    /// asked before the plan runs ([`json_keys_found`]). `None` for a
    /// door that is asked nothing but its statement.
    fn any_row(_door: &Self::Plan, _sql: &str) -> Option<anyhow::Result<bool>> {
        None
    }
    /// Run a whole plan: its rows, or why its answer is not taken.
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran>;
    /// Have the door read the schema's whole catalog now, where the
    /// run is known to need it: a plan in a table's key order, a plan
    /// with a float sum, a run that will end in the adapter. Its
    /// later questions are then lookups in what it holds
    /// (`SQL-OPTIMIZATION.md`, section 7, item 2). Nothing for a door
    /// that holds no catalog.
    fn hold_catalog(_door: &Self::Plan) -> anyhow::Result<()> {
        Ok(())
    }
    /// The table and the key column a column of `table` refers to,
    /// by the one foreign key the door's catalog declares for it:
    /// for a plan that follows the reference in its statement
    /// (`quarb_sql::RefUse`). None by default, and for a door that
    /// cannot say.
    fn reference_target(
        &self,
        _door: &Self::Plan,
        _table: &str,
        _column: &str,
    ) -> Option<(String, String)> {
        None
    }
    /// For the prefilter of a `top` or `bottom` that answers rows
    /// ([`top_rows_prefilter`]): the key column of `table` as the
    /// door's statements write it, quoted, where a single column is
    /// its key and the scan reads `column` as a number, with the
    /// database's test that such a number is nan where the column
    /// may hold one. None by default, and for a door that cannot
    /// say.
    fn top_rows_key(
        _door: &Self::Plan,
        _table: &str,
        _column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        None
    }
    /// The adapter for the scan, over the connection and the catalog
    /// of the plan's door where the source hands them on: a run whose
    /// plan was declined asked the door and then connected a second
    /// time, and read the catalog again. By default the door is shut
    /// before the adapter opens its own, as a file under a lock needs
    /// it.
    fn connect_from(&self, door: Option<Self::Plan>) -> anyhow::Result<Self::Adapter> {
        drop(door);
        self.connect()
    }
    /// [`connect_from`](Self::connect_from), one table's listing
    /// under a prefilter.
    fn connect_filtered_from(
        &self,
        door: Option<Self::Plan>,
        table: &str,
        where_sql: &str,
    ) -> anyhow::Result<Self::Adapter> {
        drop(door);
        self.connect_filtered(table, where_sql)
    }

    /// The relational model the adapter stands on, where a session
    /// sends statements for the source ([`climb_standing`]): a
    /// line's prefilter is set on it for the run, and it says what
    /// the run met of rows the session holds. None by default: such
    /// a source's session scans, as it did.
    fn model(_adapter: &Self::Adapter) -> Option<&quarb_relational::RelationalModel> {
        None
    }
    /// The door of a session's line, over the adapter that stands:
    /// everything it asks of the catalog is answered by the catalog
    /// the adapter read at the mount, whatever the kind of the
    /// source, so that a plan names only what the session holds (the
    /// user's ruling of 2026-12-23, L119; spec: The session's
    /// sources). On a server it is the adapter's own connection too,
    /// and a line's plan costs no statement but its own. By default a
    /// door of the source's own, opened for the line: a source whose
    /// session sends statements gives the one over its adapter.
    fn door_over(&self, _adapter: &Self::Adapter) -> anyhow::Result<Self::Plan> {
        self.open_plan()
    }
    /// Whether the source answers for a table's columns at no cost to
    /// speak of: a file, asked in the process, where a server is
    /// asked over its connection. Such a source is asked after every
    /// table a line's run read rows of ([`stand_down`]); a server
    /// only after a statement or a read that it refused.
    const ASKED_AFTER_READS: bool = false;
    /// The columns of `table` as the database lists them now, read
    /// as the adapter read its own; none where it lists no such
    /// table. A server is asked anew, over the adapter's connection
    /// (its whole catalog: a few statements), and so is a file, of
    /// itself. Refused by default.
    fn columns_now(
        _door: &Self::Plan,
        _adapter: &Self::Adapter,
        _table: &str,
    ) -> anyhow::Result<Vec<String>> {
        anyhow::bail!("this source's catalog is not asked anew")
    }
}

/// A table a plan names that its door's catalog does not list under
/// that spelling ([`SqlSource::catalog_of`]): the plan is not run,
/// and the scan answers what the arbor holds under the name.
#[derive(Debug)]
pub struct NoSuchTable(String);

impl std::fmt::Display for NoSuchTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the catalog lists no table '{}'", self.0)
    }
}

impl std::error::Error for NoSuchTable {}

/// What a whole plan answered.
pub enum Ran {
    /// The column names and the rows.
    Rows(Vec<String>, Vec<Vec<Value>>),
    /// The statement ran and its answer is the scan's to give: the
    /// note's text.
    NotTaken(String),
}

/// A plan's connection, opened at the first question asked of it
/// and held for the rest (the review of 2026-11-23, adapters R4): the
/// catalog the plan's column types are held against, the forms of
/// its float sums, the statement itself, and the prefilter's catalog
/// where the plan did not run. (Each question connected again: three
/// connections and two reads of the whole catalog for one pushed sum
/// on PostgreSQL.) A door that could not be opened is tried again by
/// the next question, which tells the error as its own.
pub struct PlanOf<'a, S: SqlSource + ?Sized> {
    source: &'a S,
    /// The adapter that stands, for a session's line: the door is
    /// then the source's over it ([`SqlSource::door_over`]).
    stood: Option<&'a S::Adapter>,
    door: std::cell::OnceCell<S::Plan>,
}

impl<'a, S: SqlSource + ?Sized> PlanOf<'a, S> {
    fn new(source: &'a S) -> Self {
        PlanOf {
            source,
            stood: None,
            door: std::cell::OnceCell::new(),
        }
    }

    /// The door of a session's line, over the adapter that stands.
    fn over(source: &'a S, adapter: &'a S::Adapter) -> Self {
        PlanOf {
            source,
            stood: Some(adapter),
            door: std::cell::OnceCell::new(),
        }
    }

    fn get(&self) -> anyhow::Result<&S::Plan> {
        if self.door.get().is_none() {
            let opened = match self.stood {
                Some(adapter) => self.source.door_over(adapter)?,
                None => self.source.open_plan()?,
            };
            let _ = self.door.set(opened);
        }
        Ok(self.door.get().expect("the door was just opened"))
    }

    /// The door itself, where one was opened: for the adapter that
    /// takes its connection ([`SqlSource::connect_from`]).
    fn into_door(self) -> Option<S::Plan> {
        self.door.into_inner()
    }
}

/// A pushed answer's columns under the names the query writes
/// ([`quarb_sql::Pushdown::fields`]), where the plan has one for each;
/// the database's own labels otherwise (every column of a table, `*`,
/// which a door answers under the arbor's names). A record of the
/// rows is so named as the scan names it, whatever the database made
/// of the label: PostgreSQL returns `Title` as `title`, Oracle every
/// bare name in capitals.
fn plan_fields(plan: &quarb_sql::Pushdown, cols: Vec<String>) -> Vec<String> {
    if plan.fields.len() == cols.len() {
        plan.fields.clone()
    } else {
        cols
    }
}

/// The table and the columns a plan's JOIN binds the joined side by,
/// as the doors take them.
fn join_of(plan: &quarb_sql::Pushdown) -> Option<(&str, &[String])> {
    plan.join_left
        .as_ref()
        .map(|(t, c)| (t.as_str(), c.as_slice()))
}

/// A plan's fold in its text form, where the catalog says the fold's
/// key, and nothing else the plan assumes, is no numeric column: the
/// statement grouped under the binary collation with the key among
/// its columns, and the plan held to its other assumptions alone.
/// `None` where the plan has no such fold, where the key is numeric
/// (the plan runs as it is), and where another assumption fails (the
/// plan is told of as it always was).
fn text_fold_plan(
    plan: &quarb_sql::Pushdown,
    catalog: impl FnOnce(&[&str], &[String]) -> anyhow::Result<Vec<quarb_sql::ColumnFact>>,
) -> Option<(quarb_sql::Pushdown, quarb_sql::TextFold)> {
    let fold = plan.text_fold.as_ref()?;
    let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
    let facts = catalog(&tables, &plan.column_types.asked()).ok()?;
    if plan.column_types.unmet(&facts) != [fold.column.clone()] {
        return None;
    }
    let mut text = plan.clone();
    text.sql = fold.sql.clone();
    text.column_types.numeric.retain(|c| *c != fold.column);
    text.keyed_by = None;
    text.text_fold = None;
    Some((text, fold.clone()))
}

/// A plan's count of distinct values held to a text column: where
/// the catalog says the count's column, and nothing else the plan
/// assumes, is no numeric column and is a text the database compares
/// exactly, the same statement answers what the scan answers, a text
/// being told apart by what is written on both sides. `None` where
/// the plan has no such count, where the column is numeric (the plan
/// runs as it is), where the database compares its text by a
/// collation, and where another assumption fails (the plan is told
/// of as it always was).
fn text_unique_plan(
    plan: &quarb_sql::Pushdown,
    catalog: impl FnOnce(&[&str], &[String]) -> anyhow::Result<Vec<quarb_sql::ColumnFact>>,
) -> Option<(quarb_sql::Pushdown, String)> {
    let column = plan.text_unique.as_ref()?;
    let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
    let facts = catalog(&tables, &plan.column_types.asked()).ok()?;
    if plan.column_types.unmet(&facts) != [column.clone()] {
        return None;
    }
    let mut text = plan.clone();
    text.column_types.numeric.retain(|c| c != column);
    text.column_types.text.push(column.clone());
    if !text.column_types.unmet(&facts).is_empty() {
        return None;
    }
    text.keyed_by = None;
    text.text_unique = None;
    Some((text, column.clone()))
}

/// What a plan keyed by a text column cannot say (the user's ruling
/// of 2026-11-29, relayed by lang: push, and say so): the engine
/// tells where the texts a command tells apart write numbers
/// (NUMBERS_AS_TEXT), and a statement the database answered read no
/// value to judge. One line, beside the statement's own.
fn text_key_note(column: &str) -> quarb::Diagnostic {
    quarb::Diagnostic::info(
        PUSHED,
        "query",
        format!(
            "the plan is keyed by {column}, which is no numeric column, and reads no value: \
             where its texts write numbers the scan says so (NUMBERS_AS_TEXT) and a plan \
             cannot; '--no-pushdown' scans"
        ),
    )
}

/// Whether every JSON key a plan tests as a property is in some row
/// the plan would read; where one is in none the plan is not the
/// scan's, and the reason is told under CONDITION_NOT_PUSHED.
///
/// A JSON value declares nothing, so its names are judged by the run:
/// a property that no node read has is told when the run ends
/// (UNKNOWN_PROPERTY; spec: Names that are not there). A statement
/// reads no node. A condition on a misspelled key that the database
/// answered whole found nothing and said nothing
/// (`/orders/*[/payload::citty = "Lyon"]` on SQLite, where
/// `--no-pushdown` told of the name: the articles' review of
/// 2026-11-26, A24), and a prefilter that keeps the rows with the key
/// left the scan no row to judge it by (`[/payload::citty]`).
///
/// So the door is asked first, one row at most a question
/// ([`quarb_sql::json_key_questions`]): is the key in any row, of
/// those the query's other leading conditions keep? Where it is in
/// none and some row has the node the key is read on, the conditions
/// on JSON stay with the engine (the caller plans again with no
/// dialect): it reads the rows under the other conditions and tells
/// the name with its count and its list, as the scan does. Where no
/// row has that node either, nothing is read on either road and
/// nothing is to tell: the plan runs. A door that cannot be asked,
/// and a question that fails, leave the plan as it was.
fn json_keys_found<S: SqlSource>(
    door: &PlanOf<'_, S>,
    query: &str,
    site: &str,
    table: &str,
    keys: &[(String, Vec<String>)],
) -> bool {
    let Some(dialect) = S::DIALECT else {
        return true;
    };
    if keys.is_empty() {
        return true;
    }
    // the rows the scan reads where the database takes no condition
    // on JSON: those its other leading conditions keep
    let narrowed = if S::KEYED {
        quarb_sql::partial_pushdown_keyed(query, None)
    } else {
        quarb_sql::partial_pushdown_explained(query, None)
    }
    .ok()
    .filter(|p| p.table == table)
    .map(|p| p.where_sql);
    for (column, path) in keys {
        let Some((has_key, has_node)) =
            quarb_sql::json_key_questions(dialect, table, column, path, narrowed.as_deref())
        else {
            continue;
        };
        let Ok(door) = door.get() else {
            return true;
        };
        let ask = |sql: &str| S::any_row(door, sql).and_then(Result::ok);
        if ask(&has_key) != Some(false) || ask(&has_node) != Some(true) {
            continue;
        }
        let Some((key, owner)) = path.split_last() else {
            continue;
        };
        let at: Vec<&str> = std::iter::once(column.as_str())
            .chain(owner.iter().map(String::as_str))
            .collect();
        // the prefilter that was just told of is not the one that runs
        if site == "prefilter" {
            ACCOUNT.with(|n| {
                let mut n = n.borrow_mut();
                if n.last()
                    .is_some_and(|d| d.code == PUSHED && d.site == "prefilter")
                {
                    n.pop();
                }
            });
        }
        note_info(
            quarb::diagnostic::CONDITION_NOT_PUSHED,
            site,
            format!(
                "no row the plan would read has the key '{key}' under /{}, and a name that is \
                 nowhere is the run's to tell: the conditions on JSON stay with the engine; \
                 scanning",
                at.join("/")
            ),
        );
        return false;
    }
    true
}

/// Whether a plan over the columns that its steps read as JSON by
/// their own word (`[/raw<json>/k:: = 2]`) tells what the scan
/// tells: no row it would read holds a text there that is not
/// written in JSON ([`quarb_sql::json_text_question`]). The scan
/// tells of each such text (NOT_IN_NOTATION), and a statement keeps
/// those rows out before any is read, so the warning was the scan's
/// alone (the review of 2026-12-17, bridges-sql W-9).
///
/// Where a row holds one, the conditions on JSON stay with the
/// engine, as where a key is in no row ([`json_keys_found`]): the
/// caller plans again with no dialect, and the engine reads the rows
/// under the query's other conditions and tells of the texts. A door
/// that cannot be asked, and a question that fails, leave the plan
/// as it was.
fn json_texts_written<S: SqlSource>(
    door: &PlanOf<'_, S>,
    query: &str,
    site: &str,
    table: &str,
    asserted: &[String],
) -> bool {
    let Some(dialect) = S::DIALECT else {
        return true;
    };
    if asserted.is_empty() {
        return true;
    }
    // (the rows the scan reads where the database takes no condition
    // on JSON: those its other leading conditions keep)
    let narrowed = if S::KEYED {
        quarb_sql::partial_pushdown_keyed(query, None)
    } else {
        quarb_sql::partial_pushdown_explained(query, None)
    }
    .ok()
    .filter(|p| p.table == table)
    .map(|p| p.where_sql);
    for column in asserted {
        let Some(question) =
            quarb_sql::json_text_question(dialect, table, column, narrowed.as_deref())
        else {
            continue;
        };
        let Ok(door) = door.get() else {
            return true;
        };
        if S::any_row(door, &question).and_then(Result::ok) != Some(true) {
            continue;
        }
        // the prefilter that was just told of is not the one that runs
        if site == "prefilter" {
            ACCOUNT.with(|n| {
                let mut n = n.borrow_mut();
                if n.last()
                    .is_some_and(|d| d.code == PUSHED && d.site == "prefilter")
                {
                    n.pop();
                }
            });
        }
        note_info(
            quarb::diagnostic::CONDITION_NOT_PUSHED,
            site,
            format!(
                "a row the plan would read holds a text under /{column}<json> that is not \
                 written in json, and such a text is the run's to tell: the conditions on JSON \
                 stay with the engine; scanning"
            ),
        );
        return false;
    }
    true
}

/// The prefilter of a `top` or `bottom` that answers rows
/// (`SQL-OPTIMIZATION.md`, section 7, item 3): the rows whose key is
/// among the first k by the command's order, under the row step's
/// conditions (`quarb_sql::top_rows_pushdown`, `top_rows_where`). The
/// command answers rows, so no statement answers for it, and the
/// table was read whole and sorted by the engine. The engine now
/// runs the query over the k rows, and its own `top` keeps and
/// orders them.
///
/// And of a cut of the first or the last rows after the conditions
/// (item 4, `quarb_sql::head_rows_where`): `/t/*[cond] @| [..k]`,
/// `@| first(k)`, `[cond][..k]` and the same of the last. The plain
/// prefilter sent the conditions with no limit, and every row they
/// keep was read for the k the query takes.
///
/// Taken where the door holds a catalog and says the table's key: the
/// names are ones a statement may write, the column types hold
/// (the key numeric, as a plan's sort has it), a single column is
/// the table's key, and the scan reads the command's column as a
/// number, so that the database's order of it is the engine's
/// (`SqlSource::top_rows_key`: a decimal is read as its text on the
/// servers, and the command orders a text as a text). Anything else
/// leaves the query to the plain prefilter and the scan, with
/// nothing said of this attempt.
///
/// The rows that come back are looked at once more
/// ([`top_rows_ordered_alike`]).
fn top_rows_prefilter<S: SqlSource>(
    opts: &Opts,
    query: &str,
    dialect: Option<quarb_sql::Dialect>,
    door: &PlanOf<'_, S>,
    held_whole: &dyn Fn(&str) -> bool,
) -> Option<quarb_sql::Partial> {
    if !S::KIND.catalog || !matches!(opts.off, None | Some("--kaiv" | "--prov")) {
        return None;
    }
    let mut pl = quarb_sql::top_rows_pushdown(query, dialect, S::KEYED, S::QUOTING).ok()?;
    // (a table a session holds whole: the command runs over what is
    // held)
    if held_whole(&pl.table) {
        return None;
    }
    let door = door.get().ok()?;
    S::hold_catalog(door).ok()?;
    let table = [pl.table.as_str()];
    let types = &pl.column_types;
    if !S::not_written_bare(door, &table, &types.named)
        .ok()?
        .is_empty()
        || !S::of_two_kinds(door, &table, &types.one_kind)
            .ok()?
            .is_empty()
    {
        return None;
    }
    // (a cut of the first or the last rows orders by the key alone)
    let ordered_by = pl.top.as_ref().map(|top| top.column.as_str());
    let (key, is_nan) = S::top_rows_key(door, &pl.table, ordered_by)?;
    // The statement keeps a nan out of the command's order itself,
    // so the door is not asked whether the column holds one where
    // nothing else of the statement takes it for a number.
    let spared = pl
        .top
        .as_ref()
        .filter(|top| !top.compared && is_nan.is_some())
        .map(|top| top.column.as_str());
    let asked: Vec<String> = types
        .asked()
        .into_iter()
        .filter(|c| spared != Some(c.as_str()))
        .collect();
    let catalog = S::catalog_of(door, &table, &asked, false).ok()?;
    if !types.unlisted(&catalog).is_empty()
        || !types.unmet(&catalog).is_empty()
        || !types.collated_texts(&catalog).is_empty()
    {
        return None;
    }
    pl.where_sql = match &pl.top {
        Some(_) => quarb_sql::top_rows_where(S::DIALECT, &pl, &key, is_nan)?,
        None => quarb_sql::head_rows_where(S::DIALECT, &pl, &key)?,
    };
    note_info(
        PUSHED,
        "prefilter",
        format!(
            "partial pushdown: WHERE {} on {}; the rest scans the filtered set",
            pl.where_sql, pl.table
        ),
    );
    Some(pl)
}

/// Whether the rows fetched for a `top`, a `bottom` or a sorted
/// prefix are ones the database ordered as the engine does: the key
/// of each a number the scan read, and none of them nan (a sorted
/// prefix keeps a nan and a null, in their places). The door says so of the
/// column before the statement goes ([`SqlSource::top_rows_key`]);
/// this holds the rows themselves to it, whatever a driver reads a
/// type as. Where it fails the table is read whole, which changes
/// no answer: the engine's own `top` runs over what was read.
fn top_rows_ordered_alike<A: ArborAdapter>(
    adapter: &A,
    table: &str,
    top: &quarb_sql::TopRows,
) -> bool {
    let listed = adapter
        .children(adapter.root())
        .into_iter()
        .find(|t| adapter.name(*t).as_deref() == Some(table));
    let Some(listed) = listed else {
        return false;
    };
    // (a sorted prefix keeps a null key and a nan, which its
    // statement orders after the numbers as the engine does)
    adapter
        .children(listed)
        .into_iter()
        .all(|row| match adapter.property(row, &top.column) {
            Some(Value::Int(_)) => true,
            Some(Value::Float(f)) => top.nulls_last || !f.is_nan(),
            None | Some(Value::Null) => top.nulls_last,
            _ => false,
        })
}

/// What the ladder's first rungs made of a query.
enum Rungs {
    /// A whole plan answered: its values, and what is told once they
    /// are out.
    Answered {
        values: Vec<Value>,
        told_after: Vec<quarb::Diagnostic>,
    },
    /// The engine answers, over one table's listing under these
    /// conditions where some go ahead of it.
    Scan(Option<quarb_sql::Partial>),
}

/// The first rungs: the whole plan where the query has one and the
/// door's checks hold, else the leading conditions the database can
/// take, held against the catalog and the rows' JSON.
///
/// `one_shot` is a one-shot run's source boundary and its mount as
/// the command line writes it, a mount yet to be opened: the labels
/// of its `crosslinks=` are held against the catalog before a whole
/// plan answers, and what a scan needs is checked before a prefilter
/// is told of. A session's line has none: its mount stands, and both
/// were checked when it was opened. `stood` is the adapter a
/// session's line stands over: a table it holds whole takes no
/// prefilter, and where a statement shows the session's catalog
/// stale the account warns ([`catalog_moved`]).
fn rungs<S: SqlSource>(
    source: &S,
    door: &PlanOf<'_, S>,
    opts: &Opts,
    query: &str,
    one_shot: Option<(&SourceCtx, &str)>,
    stood: Option<&S::Adapter>,
) -> anyhow::Result<Rungs> {
    let held_whole = |table: &str| {
        stood
            .and_then(S::model)
            .is_some_and(|model| model.holds_whole(table))
    };
    // A session's line: the catalog as the database has it now, held
    // against the session's for these tables, where a statement over
    // them was refused.
    let catalog_stands = |tables: &[&str]| {
        // (a one-shot run holds no catalog but its door's, and its
        // door is asked nothing here)
        let Some(adapter) = stood else {
            return;
        };
        if let Ok(d) = door.get()
            && let Some(moved) = catalog_moved::<S>(d, adapter, tables)
        {
            note_catalog_moved(&moved);
        }
    };
    // A plan's column types against the door's catalog: the one the
    // door has before its slow questions are answered (`ahead`), or
    // the whole of it.
    let types_hold = |plan: &quarb_sql::Pushdown, ahead: bool| {
        if !S::KIND.catalog {
            return !ordered_reducer_unchecked("query", plan);
        }
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        // (a plan in a table's key order, and one with a float sum,
        // read the whole catalog for the key: read first, it answers
        // the questions of the names and of the column types too)
        if (plan.order_table.is_some() || !plan.sums.is_empty())
            && let Ok(d) = door.get()
        {
            let _ = S::hold_catalog(d);
        }
        let unwritable = door
            .get()
            .and_then(|d| S::not_written_bare(d, &tables, &plan.column_types.named));
        if !written_bare("query", unwritable) {
            return false;
        }
        let parted = door
            .get()
            .and_then(|d| S::of_two_kinds(d, &tables, &plan.column_types.one_kind));
        if !of_one_kind("query", parted) {
            return false;
        }
        column_types_hold("query", &plan.column_types, plan.keyed_by.as_ref(), || {
            let numeric = &plan.column_types.asked();
            S::catalog_of(door.get()?, &tables, numeric, ahead)
        })
    };
    // The dialect the plans are written in: the source's, until a
    // JSON key that a plan tests is found in no row the plan would
    // read ([`json_keys_found`]); from there none, and the conditions
    // on JSON stay with the engine.
    let dialect = std::cell::Cell::new(S::DIALECT);
    // A fold by a key the catalog says is no numeric column runs in
    // its text form, and its keys are held apart when the rows are
    // in ([`quarb_sql::TextFold`]).
    // A count of the distinct values of a text the database compares
    // exactly runs as it is, the column held to that
    // ([`text_unique_plan`]). `text_key` is the column either form
    // is keyed by, for the line that says what such a plan cannot.
    let text_key = std::cell::RefCell::new(None::<String>);
    // What a column refers to, for a plan that follows a reference
    // in its statement: the door's catalog says.
    let refs = |table: &str, column: &str| {
        let d = door.get().ok()?;
        S::hold_catalog(d).ok()?;
        let (far, key) = source.reference_target(d, table, column)?;
        // The statement joins the two keys as the database compares
        // them, and the engine follows a reference by the key's
        // value: the two agree for certain where both are numbers.
        // A reference by a text key is left to the engine, with the
        // account it always had.
        let numeric = |table: &str, column: &str| {
            let facts = S::catalog_of(d, &[table], &[], false).ok()?;
            facts.iter().find(|f| f.0 == column).map(|f| f.1)
        };
        (numeric(table, column)? && numeric(&far, &key)?).then_some((far, key))
    };
    let planned = pushdown_plan(opts, query, dialect.get(), S::KIND, &refs).map(|plan| {
        let text = S::KIND
            .catalog
            .then(|| {
                text_fold_plan(&plan, |tables, numeric| {
                    S::catalog_of(door.get()?, tables, numeric, true)
                })
            })
            .flatten();
        if let Some((text_plan, fold)) = text {
            *text_key.borrow_mut() = Some(fold.column.clone());
            return (text_plan, Some(fold));
        }
        let counted = S::KIND
            .catalog
            .then(|| {
                text_unique_plan(&plan, |tables, numeric| {
                    S::catalog_of(door.get()?, tables, numeric, true)
                })
            })
            .flatten();
        match counted {
            Some((text_plan, column)) => {
                *text_key.borrow_mut() = Some(column);
                (text_plan, None)
            }
            None => (plan, None),
        }
    });
    // What the plan takes of its columns is held against the catalog,
    // and then a JSON key it tests against the rows.
    let held = planned
        .filter(|(plan, _)| types_hold(plan, S::ASKS_AHEAD))
        .filter(|(plan, _)| {
            let found = json_keys_found(
                door,
                query,
                "query",
                &plan.tables[0],
                &plan.column_types.json_keys,
            ) && json_texts_written(
                door,
                query,
                "query",
                &plan.tables[0],
                &plan.column_types.json_asserted,
            );
            if !found {
                dialect.set(None);
            }
            found
        });
    if let Some((plan, text_fold)) = held {
        if let Some((ctx, written)) = one_shot {
            crosslinks_named(ctx, &source.shown(), || {
                let mut a = opened(written, source.connect())?;
                Ok(S::hold_crosslinks(&mut a, &ctx.crosslinks()))
            })?;
        }
        let ran = source.run_plan(door, &plan);
        // (a session's line over a file: the statement read rows of
        // the plan's tables, which are asked after when the run ends,
        // as the tables the engine reads are)
        if stood.is_some() && S::ASKED_AFTER_READS && matches!(ran, Ok(Ran::Rows(..))) {
            PLAN_READ.with(|p| p.borrow_mut().extend(plan.tables.iter().cloned()));
        }
        match ran {
            // A fold by a text key: every group is a group of the
            // scan's where no two of the keys that came back are one
            // key to the engine. Where two are, the rows are dropped
            // and the query scans.
            Ok(Ran::Rows(mut cols, mut rows))
                if text_fold.is_some() && (!S::ASKS_AHEAD || types_hold(&plan, false)) =>
            {
                let fold = text_fold.as_ref().expect("checked by the guard");
                match quarb::Value::first_keys_that_meet(
                    rows.iter().filter_map(|row| row.get(fold.key_at)),
                ) {
                    Some((a, b)) => {
                        // the statement that ran is not the answer's
                        quarb_relational::take_executed();
                        note_info(
                            quarb::diagnostic::FOLD_NOT_PUSHED,
                            "query",
                            format!(
                                "a fold by {}: the keys {} and {} are one key to the engine \
                                 and two to GROUP BY; scanning",
                                fold.column,
                                rows[a][fold.key_at].to_quarb(),
                                rows[b][fold.key_at].to_quarb(),
                            ),
                        );
                    }
                    None => {
                        if fold.hidden {
                            cols.remove(fold.key_at);
                            for row in &mut rows {
                                row.remove(fold.key_at);
                            }
                        }
                        let cols = plan_fields(&plan, cols);
                        return Ok(Rungs::Answered {
                            values: answered(&cols, rows, plan.record, plan.properties),
                            told_after: vec![text_key_note(&fold.column)],
                        });
                    }
                }
            }
            // A door that asked beside the statement has its answers
            // now, and the plan is held against the whole catalog
            // before its rows are used: what was held before the
            // statement ran, where the door asks first. A column that
            // does hold a text is told as it always was, the rows are
            // dropped and the query scans.
            Ok(Ran::Rows(cols, rows)) if !S::ASKS_AHEAD || types_hold(&plan, false) => {
                let cols = plan_fields(&plan, cols);
                let told_after = text_key
                    .borrow()
                    .as_deref()
                    .map(text_key_note)
                    .into_iter()
                    .collect();
                return Ok(Rungs::Answered {
                    values: answered(&cols, rows, plan.record, plan.properties),
                    told_after,
                });
            }
            Ok(Ran::Rows(..)) => {}
            Ok(Ran::NotTaken(why)) => {
                note_info(quarb::diagnostic::STATEMENT_NOT_PUSHED, "query", why);
            }
            Err(e) => {
                // The plan can fail catalog-side checks (e.g. the
                // witness-JOIN uniqueness obligation): fall back to
                // the scan, but never silently under --diagnostics=info.
                note_info(
                    quarb::diagnostic::STATEMENT_NOT_PUSHED,
                    "query",
                    format!(
                        "the plan was not executed ({e}); scanning — the plan: {}",
                        plan.sql
                    ),
                );
                // (a session's line: the plan stood by the catalog,
                // and the database refused its statement)
                let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
                catalog_stands(&tables);
            }
        }
    }
    if one_shot.is_some() {
        source.scan_ready()?;
    }
    // The leading conditions the database can take go ahead of the
    // scan. A door that checks its catalog holds the prefilter's
    // column types against it; one that does not takes no prefilter
    // that compares two columns.
    let prefilter_holds = |pl: &quarb_sql::Partial| {
        if S::KIND.catalog {
            // (the run ends in the adapter, which is made of the
            // whole catalog: read now, it answers the prefilter's
            // questions too)
            if let Ok(d) = door.get() {
                let _ = S::hold_catalog(d);
            }
            // (the table, and the far tables of the references its
            // condition follows)
            let mut tables = vec![pl.table.as_str()];
            tables.extend(pl.far_tables.iter().map(String::as_str));
            let unwritable = door
                .get()
                .and_then(|d| S::not_written_bare(d, &tables, &pl.column_types.named));
            if !written_bare("prefilter", unwritable) {
                return false;
            }
            let parted = door
                .get()
                .and_then(|d| S::of_two_kinds(d, &tables, &pl.column_types.one_kind));
            if !of_one_kind("prefilter", parted) {
                return false;
            }
            column_types_hold("prefilter", &pl.column_types, None, || {
                S::catalog_of(door.get()?, &tables, &pl.column_types.asked(), false)
            })
        } else {
            !columns_compared_unchecked("prefilter", &pl.column_types)
        }
    };
    // The leading conditions as a prefilter, held against the
    // catalog and the rows' JSON.
    let plain_prefilter = || {
        partial_plan_with(
            opts,
            query,
            dialect.get(),
            S::KEYED,
            S::QUOTING,
            &refs,
            &held_whole,
        )
        .filter(|pl| prefilter_holds(pl))
        .and_then(|pl| {
            // a prefilter that keeps the rows with a key no row has
            // gives way to the one of the query's other conditions
            if json_keys_found(
                door,
                query,
                "prefilter",
                &pl.table,
                &pl.column_types.json_keys,
            ) && json_texts_written(
                door,
                query,
                "prefilter",
                &pl.table,
                &pl.column_types.json_asserted,
            ) {
                Some(pl)
            } else {
                partial_plan_with(opts, query, None, S::KEYED, S::QUOTING, &refs, &held_whole)
                    .filter(|pl| prefilter_holds(pl))
            }
        })
    };
    // A `top` or `bottom` that answers rows: the rows it keeps are
    // fetched alone, where the door can say the table's key.
    let top_rows = top_rows_prefilter::<S>(opts, query, dialect.get(), door, &held_whole);
    Ok(Rungs::Scan(match top_rows {
        Some(pl) => Some(pl),
        None => plain_prefilter(),
    }))
}

/// Hold a prefilter that is set on the scan's adapter to what its
/// rows say: the table's listing is read under it now, so that a
/// statement the database refuses is told here, and the caller reads
/// the table as it would with no prefilter (`Err`, the refusal as the
/// account has told it). Where the adapter declines the filter the
/// account says the table is read whole; where the rows fetched for a
/// `top` hold a key the engine orders otherwise, `whole` is asked to
/// give the table whole.
fn prefilter_stands<S: SqlSource>(
    a: &S::Adapter,
    pl: &quarb_sql::Partial,
    whole: impl FnOnce(&S::Adapter),
) -> Result<(), ()> {
    match S::prefetch(a, &pl.table) {
        Ok(()) => {
            if let Some(key_columns) = S::declines_filter(a, &pl.table) {
                note_read_whole(&pl.table, key_columns);
            } else if let Some(top) = &pl.top
                && !top_rows_ordered_alike(a, &pl.table, top)
            {
                // the database ordered a key the engine
                // orders otherwise: the whole table, and the
                // engine's own order
                take_back_prefilter_note();
                note_info(
                    quarb::diagnostic::SORT_NOT_PUSHED,
                    "prefilter",
                    format!(
                        "the rows of the first '{}' of {} are not fetched alone (a key \
                         among them is no number the scan read); scanning",
                        top.column, pl.table
                    ),
                );
                whole(a);
            }
            Ok(())
        }
        Err(e) => {
            note_info(
                quarb::diagnostic::STATEMENT_NOT_PUSHED,
                "prefilter",
                format!("the prefilter was rejected ({e}); scanning"),
            );
            Err(())
        }
    }
}

/// The ladder of a relational source for a one-shot run: the whole
/// plan where the query has one and the door's checks hold, else the
/// leading conditions ahead of a scan, else the scan. What it tells
/// of its work is the caller's to take ([`take_account`]).
pub fn climb<S: SqlSource>(
    source: &S,
    opts: &Opts,
    query: &str,
    ctx: &SourceCtx,
    written: &str,
) -> anyhow::Result<Climbed<S>> {
    DEBUG_NOTES.with(|d| d.set(opts.debug));
    let door = PlanOf::new(source);
    let prefilter = match rungs(source, &door, opts, query, Some((ctx, written)), None)? {
        Rungs::Answered { values, told_after } => {
            return Ok(Climbed::Answered { values, told_after });
        }
        Rungs::Scan(prefilter) => prefilter,
    };
    // The scan's adapter takes the door's connection and catalog
    // where the source hands them on; elsewhere the plan's door is
    // shut before the scan opens its own.
    let door = door.into_door();
    let adapter = match prefilter {
        Some(pl) => {
            let a = opened(
                written,
                source.connect_filtered_from(door, &pl.table, &pl.where_sql),
            )?;
            match prefilter_stands::<S>(&a, &pl, |a| a.whole_listings()) {
                Ok(()) => a,
                Err(()) => opened(written, source.connect())?,
            }
        }
        None => opened(written, source.connect_from(door))?,
    };
    // the mount's `crosslinks=`, written in the target's query
    // string: the references of these labels held in memory
    let mut adapter = adapter;
    S::hold_crosslinks(&mut adapter, &ctx.crosslinks())
        .map_err(|e| anyhow::anyhow!("{}: {e}", source.shown()))?;
    Ok(Climbed::Scan(adapter))
}

/// What a line of a session meets where the database and what the
/// session holds of it have parted (the user's ruling of 2026-12-21
/// on IM104: "if an inconsistency is detected, a warning should be
/// issued suggesting to remount the db as the catalog might be
/// stale"). The engine's code, under the name the documents gave it.
pub use quarb::diagnostic::SOURCE_CHANGED;

/// What every warning of a database that has moved under the session
/// closes on. How the session reads its sources again (spec: The
/// session's sources) is the lead of the code's row, which the line
/// ends with: "Remount to read it again".
const READ_AGAIN: &str =
    "what the session holds of the database may be stale, its catalog included";

/// The same advice in words, for a line that has no tail: a refusal
/// that carries the warning's words after its own.
pub const REMOUNT_SAID: &str = "'remount' reads the database again";

/// The warning of a catalog that is no longer the one the session
/// read, in the account: told once a line, whichever statement met
/// it first.
fn note_catalog_moved(moved: &str) {
    let told = ACCOUNT.with(|n| n.borrow().iter().any(|d| d.code == SOURCE_CHANGED));
    if !told {
        let warning = catalog_moved_warning(moved);
        ACCOUNT.with(|n| n.borrow_mut().push(warning));
        CATALOG_TOLD.with(|t| t.set(true));
    }
}

/// The warning of a catalog that has moved: `moved` says of which
/// table, and how ([`catalog_moved`]).
fn catalog_moved_warning(moved: &str) -> quarb::Diagnostic {
    quarb::Diagnostic::warning(
        SOURCE_CHANGED,
        "mount",
        format!(
            "the database's catalog is no longer the one this session read at the mount: \
             {moved}; {READ_AGAIN}"
        ),
    )
}

/// The cheapest test that a session's catalog is stale: the columns
/// of each of `tables` as the database lists them now
/// ([`SqlSource::columns_now`]) beside the columns the session's
/// catalog holds for it. The first table whose two lists differ is
/// told of, in the words a warning carries; `None` where they agree,
/// and where the database could not be asked. Asked where a line has
/// a reason to: a statement of its own that the database refused, a
/// read that it refused, and of a file the rows a line read
/// ([`SqlSource::ASKED_AFTER_READS`]). A session looks for no change
/// otherwise: a plan is made of the catalog the session holds.
fn catalog_moved<S: SqlSource>(
    door: &S::Plan,
    adapter: &S::Adapter,
    tables: &[&str],
) -> Option<String> {
    let model = S::model(adapter)?;
    for table in tables {
        let Ok(now) = S::columns_now(door, adapter, table) else {
            continue;
        };
        let held = model.columns_of(table).unwrap_or_default();
        if now.as_slice() == held {
            continue;
        }
        return Some(match (now.is_empty(), held.is_empty()) {
            (true, _) => format!("it lists no table '{table}', which the session holds"),
            (_, true) => {
                format!("it lists a table '{table}', which the session does not hold")
            }
            _ => format!(
                "the table '{table}' has the columns {}, where the session holds {}",
                now.join(", "),
                held.join(", ")
            ),
        });
    }
    None
}

/// What the ladder made of a line of a session.
pub enum Stood {
    /// A whole plan answered: its values, as the engine would answer
    /// them, and what is told once they are out. Nothing of the mount
    /// was read.
    Answered {
        values: Vec<Value>,
        told_after: Vec<quarb::Diagnostic>,
    },
    /// The engine answers over the mount as it stands. Where the
    /// line's leading conditions went ahead, the listing of their
    /// table is set under them for this run, and the end of the run
    /// lifts it ([`stand_down`]).
    Scan,
}

/// The ladder for a line of a session, over the adapter that stands
/// (`SQL-OPTIMIZATION.md`, section 7, item 6; the user's ruling of
/// 2026-12-21 on IM104: "(a)", a session sends statements as a
/// one-shot run does, and the rows it holds stay as they were read).
///
/// The rungs are the one-shot run's. Where that run would send a
/// whole plan, the line sends it, whatever the session holds of the
/// plan's tables: the answer is the database's as it stands at the
/// line. Where it would send the leading conditions ahead of a scan,
/// the line reads the table's listing under them into the mount that
/// stands, for this run alone: a row the session holds already stays
/// as it was read, the rows that are new to it are held from here on,
/// and the table is not thereby held whole. A table that is held
/// whole is listed from what is held, and nothing is sent ahead for
/// it. Everything else is the engine's over the mount, as it was.
///
/// The door a plan asks is the source's over the adapter
/// ([`SqlSource::door_over`]): the catalog the session read at the
/// mount, so a table or a column made in the source since is unknown
/// to a plan as it is to the session's tree; and on a server the
/// session's own connection, so a line's plan costs no statement but
/// its own.
pub fn climb_standing<S: SqlSource>(
    source: &S,
    adapter: &S::Adapter,
    opts: &Opts,
    query: &str,
) -> Stood {
    DEBUG_NOTES.with(|d| d.set(opts.debug));
    CATALOG_TOLD.with(|t| t.set(false));
    PLAN_READ.with(|p| p.borrow_mut().clear());
    let Some(model) = S::model(adapter) else {
        return Stood::Scan;
    };
    let door = PlanOf::over(source, adapter);
    let prefilter = match rungs(source, &door, opts, query, None, Some(adapter)) {
        Ok(Rungs::Answered { values, told_after }) => {
            return Stood::Answered { values, told_after };
        }
        Ok(Rungs::Scan(prefilter)) => prefilter,
        // (a refusal of the rungs is a one-shot run's, of a mount yet
        // to be opened: this one stands, and is read as it stands)
        Err(_) => None,
    };
    if let Some(pl) = prefilter {
        if !model.filter_listing(&pl.table, &pl.where_sql) {
            // (nothing is set, and the account says nothing was sent)
            take_back_prefilter_note();
        } else if prefilter_stands::<S>(adapter, &pl, |_| model.unfilter_listing()).is_err() {
            model.unfilter_listing();
            // (the database refused a condition over names the
            // session's catalog lists)
            let mut tables = vec![pl.table.as_str()];
            tables.extend(pl.far_tables.iter().map(String::as_str));
            if let Ok(d) = door.get()
                && let Some(moved) = catalog_moved::<S>(d, adapter, &tables)
            {
                note_catalog_moved(&moved);
            }
        }
    }
    Stood::Scan
}

/// The end of a line's run over the mount: the prefilter
/// [`climb_standing`] set for it is lifted, and what the run met of
/// a database that has moved under the session is answered as the
/// line's warnings ([`SOURCE_CHANGED`]).
///
/// A row that a statement of the run read with other cells than the
/// session holds under its name: the session keeps the row as it
/// first read it, and says so. A whole read that the database
/// refused, where it no longer lists the table's columns as the
/// session's catalog does: the catalog is stale.
///
/// Where the source answers for a table's columns at no cost to
/// speak of ([`SqlSource::ASKED_AFTER_READS`], a file), the tables
/// the run read rows of are asked after too, by the engine's reads
/// or by the statement of the line's plan: it is where a line of a
/// file's session sees that the catalog has moved, its plans being
/// made of the catalog the session holds (L119). A read names the
/// columns the session's catalog lists, and SQLite answers a
/// double-quoted name that is no column as a text: over a file whose
/// column `city` had been renamed under the session,
/// `/authors/*[1]::city`, a line with no plan and so no door,
/// answered `city` and was told nothing. The value stays what was
/// read until the database is read again, and the line is told. A
/// line that the climb told already is told once.
pub fn stand_down<S: SqlSource>(source: &S, adapter: &S::Adapter) -> Vec<quarb::Diagnostic> {
    let Some(model) = S::model(adapter) else {
        return Vec::new();
    };
    model.unfilter_listing();
    let met = model.take_met();
    let mut told = Vec::new();
    let mut tables: Vec<&str> = met.refused.iter().map(String::as_str).collect();
    let plan_read = PLAN_READ.with(|p| std::mem::take(&mut *p.borrow_mut()));
    if S::ASKED_AFTER_READS {
        tables.extend(met.read.iter().map(String::as_str));
        tables.extend(plan_read.iter().map(String::as_str));
    }
    // (a read that the database refused is asked after whatever the
    // climb told: the refusal's own words take the answer)
    let told_already = CATALOG_TOLD.with(|t| t.replace(false));
    if !tables.is_empty() && (!told_already || !met.refused.is_empty()) {
        let door = PlanOf::over(source, adapter);
        if let Ok(d) = door.get()
            && let Some(moved) = catalog_moved::<S>(d, adapter, &tables)
        {
            told.push(catalog_moved_warning(&moved));
        }
    }
    for rows in met.rows {
        // (the row as a line of the session reaches it: the door
        // stands over a source mounted alone, whose tables are the
        // root's children)
        let row = format!(
            "/{}/{}",
            quarb::step_name(&rows.table),
            quarb::step_name(&rows.key)
        );
        let which = match rows.rows {
            1 => format!(
                "a row of the table '{}' is in the database with other values than this \
                 session holds ({row}, column '{}')",
                rows.table, rows.column
            ),
            n => format!(
                "{n} rows of the table '{}' are in the database with other values than this \
                 session holds (the first of them {row}, column '{}')",
                rows.table, rows.column
            ),
        };
        told.push(quarb::Diagnostic::warning(
            SOURCE_CHANGED,
            "mount",
            format!("{which}, and the session keeps what it first read; {READ_AGAIN}"),
        ));
    }
    told
}

/// A relational mount's statements door, as a session asks it a line
/// at a time: the ladder over the mount that stands
/// ([`climb_standing`]), behind the mount's own type. A mount has one
/// where the one-shot run of the same target climbs the ladder over a
/// source whose rows the relational model reads by key: a SQLite or
/// DuckDB file, a PostgreSQL, MySQL, SQL Server or Oracle database,
/// mounted alone and as it is.
pub trait Statements {
    /// The ladder for one line. What the ladder tells of its work is
    /// the caller's to take ([`take_account`]). Where the engine
    /// answers ([`Stood::Scan`]), a prefilter may now be set on the
    /// mount for the run: [`done`](Self::done) lifts it.
    fn ask(&self, query: &str, opts: &Opts) -> Stood;
    /// The end of the line's run over the mount: what the run met of
    /// a database that has moved under the session, as warnings
    /// ([`stand_down`]).
    fn done(&self) -> Vec<quarb::Diagnostic>;
}

/// The adapter a statements door stands over, as the mount holds it:
/// bare, or under the composing layer.
pub(crate) enum Held<A: ArborAdapter> {
    Bare(Rc<A>),
    Composed(Rc<quarb_compose::ComposeAdapter<A>>),
}

impl<A: ArborAdapter> Held<A> {
    fn get(&self) -> &A {
        match self {
            Held::Bare(a) => a,
            Held::Composed(a) => a.outer(),
        }
    }
}

/// A line's ladder over the adapter of a mount, and the end of its
/// run, each made of the mount's own address.
type Climb<A> = Box<dyn Fn(&A, &str, &Opts) -> Stood>;
type Down<A> = Box<dyn Fn(&A) -> Vec<quarb::Diagnostic>>;

/// [`Statements`] over one mount: the adapter that stands, what the
/// mount's own options make of a plan, and the source's ladder.
struct Standing<A: ArborAdapter> {
    held: Held<A>,
    /// `?graft=json2` on the mount ([`Opts::grafts_json2`]).
    grafts_json2: bool,
    climb: Climb<A>,
    down: Down<A>,
}

impl<A: ArborAdapter> Statements for Standing<A> {
    fn ask(&self, query: &str, opts: &Opts) -> Stood {
        let opts = Opts {
            grafts_json2: self.grafts_json2,
            ..*opts
        };
        (self.climb)(self.held.get(), query, &opts)
    }
    fn done(&self) -> Vec<quarb::Diagnostic> {
        (self.down)(self.held.get())
    }
}

/// The statements door of a SQLite file's mount: the model under the
/// adapter stands for a session from here on
/// ([`quarb_relational::RelationalModel::stand`]).
pub(crate) fn stand_sqlite(
    path: &Path,
    refs: &Option<PathBuf>,
    held: Held<SqliteAdapter>,
    grafts_json2: bool,
) -> Rc<dyn Statements> {
    held.get().model().stand();
    // (the catalog as the adapter has just read it, for the doors of
    // the session's lines; a catalog that cannot be held is tried
    // again by the first door, which tells the failure as its own)
    let _ = held.get().hold_catalog();
    let (path, refs) = (path.to_path_buf(), refs.clone());
    let (path2, refs2) = (path.clone(), refs.clone());
    Rc::new(Standing {
        held,
        grafts_json2,
        climb: Box::new(move |a, query, opts| {
            let source = SqliteSource {
                path: &path,
                refs: &refs,
            };
            climb_standing(&source, a, opts, query)
        }),
        down: Box::new(move |a| {
            let source = SqliteSource {
                path: &path2,
                refs: &refs2,
            };
            stand_down(&source, a)
        }),
    })
}

/// The statements door of a DuckDB file's mount, as SQLite's.
#[cfg(feature = "heavy")]
pub(crate) fn stand_duckdb(
    path: &Path,
    schema: Option<String>,
    held: Held<DuckdbAdapter>,
    grafts_json2: bool,
) -> Rc<dyn Statements> {
    held.get().model().stand();
    // (as for a SQLite file)
    let _ = held.get().hold_catalog();
    let path = path.to_path_buf();
    let (path2, schema2) = (path.clone(), schema.clone());
    Rc::new(Standing {
        held,
        grafts_json2,
        climb: Box::new(move |a, query, opts| {
            let source = DuckdbSource {
                path: &path,
                schema: schema.clone(),
            };
            climb_standing(&source, a, opts, query)
        }),
        down: Box::new(move |a| {
            let source = DuckdbSource {
                path: &path2,
                schema: schema2.clone(),
            };
            stand_down(&source, a)
        }),
    })
}

/// The statements door of a server's mount: the address kept, the
/// source made of it for each line.
macro_rules! stand_server {
    ($name:ident, $source:ident, $adapter:ty) => {
        pub(crate) fn $name(
            address: &str,
            held: Held<$adapter>,
            grafts_json2: bool,
        ) -> Rc<dyn Statements> {
            held.get().model().stand();
            let address = address.to_string();
            let address2 = address.clone();
            Rc::new(Standing {
                held,
                grafts_json2,
                climb: Box::new(move |a, query, opts| {
                    climb_standing(&$source(&address), a, opts, query)
                }),
                down: Box::new(move |a| stand_down(&$source(&address2), a)),
            })
        }
    };
}

stand_server!(stand_postgres, PostgresSource, PostgresAdapter);
#[cfg(feature = "heavy")]
stand_server!(stand_mysql, MysqlSource, MysqlAdapter);
#[cfg(feature = "heavy")]
stand_server!(stand_mssql, MssqlSource, MssqlAdapter);
#[cfg(feature = "heavy")]
stand_server!(stand_oracle, OracleSource, OracleAdapter);

/// The three things every relational adapter does under its own
/// name.
macro_rules! sql_adapter_methods {
    () => {
        fn hold_crosslinks(adapter: &mut Self::Adapter, labels: &[String]) -> Result<(), String> {
            adapter.hold_crosslinks(labels)
        }
        fn prefetch(adapter: &Self::Adapter, table: &str) -> Result<(), String> {
            adapter.prefetch(table)
        }
        fn declines_filter(adapter: &Self::Adapter, table: &str) -> Option<usize> {
            adapter.declines_filter(table)
        }
        fn locator(adapter: &Self::Adapter, node: NodeId) -> String {
            adapter.locator(node)
        }
    };
}

/// What a source a session sends statements for says beside them:
/// the model its adapter stands on ([`SqlSource::model`]).
macro_rules! sql_standing_methods {
    () => {
        fn model(adapter: &Self::Adapter) -> Option<&quarb_relational::RelationalModel> {
            Some(adapter.model())
        }
    };
}

/// A server under a session: the door of a line over the adapter's
/// own connection and the catalog it read at the mount, and the
/// columns of a table asked anew over that connection, where the
/// session asks whether its catalog is stale.
macro_rules! server_standing_methods {
    () => {
        sql_standing_methods!();
        fn door_over(&self, adapter: &Self::Adapter) -> anyhow::Result<Self::Plan> {
            Ok(adapter.door())
        }
        fn columns_now(
            _door: &Self::Plan,
            adapter: &Self::Adapter,
            table: &str,
        ) -> anyhow::Result<Vec<String>> {
            Ok(adapter.door_anew().columns_listed(table)?)
        }
    };
}

/// A server that is asked nothing before its statement
/// ([`Door::PLAIN`]): the plan's statement with the FROM table's key
/// for its order, and no connection held between questions.
#[cfg(feature = "heavy")]
macro_rules! plain_sql_source {
    ($source:ident, $adapter:ty, $krate:ident, $dialect:expr, $keyed:expr, $quoting:expr, $connecting:literal) => {
        pub struct $source<'a>(pub &'a str);

        impl SqlSource for $source<'_> {
            type Adapter = $adapter;
            type Plan = ();
            const KIND: Door = Door::PLAIN;
            const DIALECT: Option<quarb_sql::Dialect> = $dialect;
            const KEYED: bool = $keyed;
            const QUOTING: quarb_sql::TableQuoting = $quoting;
            fn shown(&self) -> String {
                "the database".to_string()
            }
            fn connect(&self) -> anyhow::Result<Self::Adapter> {
                <$adapter>::connect(self.0).context($connecting)
            }
            fn connect_filtered(
                &self,
                table: &str,
                where_sql: &str,
            ) -> anyhow::Result<Self::Adapter> {
                <$adapter>::connect_filtered(self.0, table, where_sql).context($connecting)
            }
            sql_adapter_methods!();
            fn open_plan(&self) -> anyhow::Result<()> {
                Ok(())
            }
            fn column_catalog(
                _door: &(),
                _tables: &[&str],
                _numeric: &[String],
            ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
                // (never asked: the door checks no catalog)
                Ok(Vec::new())
            }
            fn run_plan(
                &self,
                _door: &PlanOf<'_, Self>,
                plan: &quarb_sql::Pushdown,
            ) -> anyhow::Result<Ran> {
                let (cols, rows) = $krate::raw_query(
                    self.0,
                    &plan.sql,
                    plan.order_table.as_deref(),
                    join_of(plan),
                )?;
                Ok(Ran::Rows(cols, rows))
            }
        }
    };
}

/// SQL Server: the plan's tables, columns and column types held
/// against the catalog before it runs, over one connection with the
/// statement; the order is the FROM table's key, written by the
/// driver. (It was asked nothing before a statement: the server
/// found a column the query spells in another case, where the scan
/// finds no such property, and compared a number with a text column
/// its own way. Its partial plans are keyed.)
#[cfg(feature = "heavy")]
pub struct MssqlSource<'a>(pub &'a str);

#[cfg(feature = "heavy")]
impl SqlSource for MssqlSource<'_> {
    type Adapter = MssqlAdapter;
    type Plan = quarb_mssql::PlanDoor;
    const KIND: Door = Door::CATALOG;
    const DIALECT: Option<quarb_sql::Dialect> = Some(quarb_sql::Dialect::Mssql);
    const KEYED: bool = true;
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::Bracket;
    fn shown(&self) -> String {
        "the database".to_string()
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        MssqlAdapter::connect(self.0).context("connecting to SQL Server")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        MssqlAdapter::connect_filtered(self.0, table, where_sql).context("connecting to SQL Server")
    }
    sql_adapter_methods!();
    server_standing_methods!();
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_mssql::PlanDoor::connect(self.0)?)
    }
    fn hold_catalog(door: &Self::Plan) -> anyhow::Result<()> {
        Ok(door.hold_catalog()?)
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table, column).ok().flatten()
    }
    fn connect_from(&self, door: Option<Self::Plan>) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => MssqlAdapter::from_door(door, None).context("connecting to SQL Server"),
            None => self.connect(),
        }
    }
    fn connect_filtered_from(
        &self,
        door: Option<Self::Plan>,
        table: &str,
        where_sql: &str,
    ) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => {
                MssqlAdapter::from_door(door, Some((table.to_string(), where_sql.to_string())))
                    .context("connecting to SQL Server")
            }
            None => self.connect_filtered(table, where_sql),
        }
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        _numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog(tables)?)
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        let (cols, rows) =
            door.get()?
                .raw_query(&plan.sql, plan.order_table.as_deref(), join_of(plan))?;
        Ok(Ran::Rows(cols, rows))
    }
}

/// Oracle: the plan's tables, columns and column types held against
/// the dictionary before it runs, over one connection with the
/// statement; the order is the FROM table's key, written by the
/// driver. Its partial plans are keyed. The arbor lists a name the
/// server folded in lower case (the user's ruling of 2026-12-19,
/// L45), and a statement writes it bare.
#[cfg(feature = "heavy")]
pub struct OracleSource<'a>(pub &'a str);

#[cfg(feature = "heavy")]
impl SqlSource for OracleSource<'_> {
    type Adapter = OracleAdapter;
    type Plan = quarb_oracle::PlanDoor;
    const KIND: Door = Door::CATALOG;
    const DIALECT: Option<quarb_sql::Dialect> = Some(quarb_sql::Dialect::Oracle);
    const KEYED: bool = true;
    // (a name the server folded is listed in lower case and written
    // bare, which the server reads back in capitals; a name that was
    // written in quotes is not in the door's catalog, and no
    // statement is made over it)
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::Double;
    fn shown(&self) -> String {
        "the database".to_string()
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        OracleAdapter::connect(self.0).context("connecting to Oracle")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        OracleAdapter::connect_filtered(self.0, table, where_sql).context("connecting to Oracle")
    }
    sql_adapter_methods!();
    server_standing_methods!();
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_oracle::PlanDoor::connect(self.0)?)
    }
    fn hold_catalog(door: &Self::Plan) -> anyhow::Result<()> {
        Ok(door.hold_catalog()?)
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table, column).ok().flatten()
    }
    fn connect_from(&self, door: Option<Self::Plan>) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => OracleAdapter::from_door(door, None).context("connecting to Oracle"),
            None => self.connect(),
        }
    }
    fn connect_filtered_from(
        &self,
        door: Option<Self::Plan>,
        table: &str,
        where_sql: &str,
    ) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => {
                OracleAdapter::from_door(door, Some((table.to_string(), where_sql.to_string())))
                    .context("connecting to Oracle")
            }
            None => self.connect_filtered(table, where_sql),
        }
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog_asked(tables, numeric)?)
    }
    fn not_written_bare(
        door: &Self::Plan,
        tables: &[&str],
        columns: &[String],
    ) -> anyhow::Result<Vec<String>> {
        Ok(door
            .not_written_bare(tables, columns)?
            .into_iter()
            .map(|(what, name, refused)| match refused {
                // (a listed comment or level: the word itself)
                Some(word) => format!(
                    "{what} {name:?} would be written bare, and Oracle takes {word} as a \
                     name only in quotes"
                ),
                None => format!(
                    "{what} {name:?} would be written bare, and Oracle reads a bare name in \
                     upper case"
                ),
            })
            .collect())
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        let (cols, rows) =
            door.get()?
                .raw_query(&plan.sql, plan.order_table.as_deref(), join_of(plan))?;
        Ok(Ran::Rows(cols, rows))
    }
}

// BigQuery and Athena: no catalog is asked and no key is assumed.
#[cfg(feature = "heavy")]
plain_sql_source!(
    BigquerySource,
    BigqueryAdapter,
    quarb_bigquery,
    None,
    false,
    quarb_sql::TableQuoting::Backtick,
    "connecting to BigQuery"
);
#[cfg(feature = "heavy")]
plain_sql_source!(
    AthenaSource,
    AthenaAdapter,
    quarb_athena,
    None,
    false,
    quarb_sql::TableQuoting::Double,
    "connecting to Athena"
);

/// MySQL and MariaDB: the plan's column types held against the
/// catalog, the order composed by the driver; no form of its own for
/// a float sum.
#[cfg(feature = "heavy")]
pub struct MysqlSource<'a>(pub &'a str);

#[cfg(feature = "heavy")]
impl SqlSource for MysqlSource<'_> {
    type Adapter = MysqlAdapter;
    type Plan = quarb_mysql::PlanDoor;
    const KIND: Door = Door::CHECKED;
    const DIALECT: Option<quarb_sql::Dialect> = Some(quarb_sql::Dialect::MySql);
    const KEYED: bool = true;
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::Backtick;
    fn shown(&self) -> String {
        "the database".to_string()
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        MysqlAdapter::connect(self.0).context("connecting to MySQL")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        MysqlAdapter::connect_filtered(self.0, table, where_sql).context("connecting to MySQL")
    }
    sql_adapter_methods!();
    server_standing_methods!();
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_mysql::PlanDoor::connect(self.0)?)
    }
    fn hold_catalog(door: &Self::Plan) -> anyhow::Result<()> {
        Ok(door.hold_catalog()?)
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table, column).ok().flatten()
    }
    fn connect_from(&self, door: Option<Self::Plan>) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => MysqlAdapter::from_door(door, None).context("connecting to MySQL"),
            None => self.connect(),
        }
    }
    fn connect_filtered_from(
        &self,
        door: Option<Self::Plan>,
        table: &str,
        where_sql: &str,
    ) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => {
                MysqlAdapter::from_door(door, Some((table.to_string(), where_sql.to_string())))
                    .context("connecting to MySQL")
            }
            None => self.connect_filtered(table, where_sql),
        }
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        _numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog(tables)?)
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        let (cols, rows) = door
            .get()?
            .raw_query(&plan.sql, &plan_order(plan), join_of(plan))?;
        Ok(Ran::Rows(cols, rows))
    }
}

/// PostgreSQL: as MySQL, and a float sum in the form that adds in key
/// order.
pub struct PostgresSource<'a>(pub &'a str);

impl SqlSource for PostgresSource<'_> {
    type Adapter = PostgresAdapter;
    type Plan = quarb_postgres::PlanDoor;
    const KIND: Door = Door::CHECKED;
    const DIALECT: Option<quarb_sql::Dialect> = Some(quarb_sql::Dialect::Postgres);
    const KEYED: bool = true;
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::DoubleLower;
    fn shown(&self) -> String {
        "the database".to_string()
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        PostgresAdapter::connect(self.0).context("connecting to PostgreSQL")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        PostgresAdapter::connect_filtered(self.0, table, where_sql)
            .context("connecting to PostgreSQL")
    }
    sql_adapter_methods!();
    server_standing_methods!();
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_postgres::PlanDoor::connect(self.0)?)
    }
    fn hold_catalog(door: &Self::Plan) -> anyhow::Result<()> {
        Ok(door.hold_catalog()?)
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table, column).ok().flatten()
    }
    fn connect_from(&self, door: Option<Self::Plan>) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => {
                PostgresAdapter::from_door(door, None).context("connecting to PostgreSQL")
            }
            None => self.connect(),
        }
    }
    fn connect_filtered_from(
        &self,
        door: Option<Self::Plan>,
        table: &str,
        where_sql: &str,
    ) -> anyhow::Result<Self::Adapter> {
        match door {
            Some(door) => {
                PostgresAdapter::from_door(door, Some((table.to_string(), where_sql.to_string())))
                    .context("connecting to PostgreSQL")
            }
            None => self.connect_filtered(table, where_sql),
        }
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog_asked(tables, numeric)?)
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        let sql = with_ordered_sums(plan, |sums| door.get().ok()?.float_sum_forms(sums).ok());
        let (cols, rows) = door
            .get()?
            .raw_query(&sql, &plan_order(plan), join_of(plan))?;
        Ok(Ran::Rows(cols, rows))
    }
}

/// A DuckDB file: as PostgreSQL. No dialect: the conditions are the
/// portable ones, and a regex narrows by `strpos`.
#[cfg(feature = "heavy")]
pub struct DuckdbSource<'a> {
    pub path: &'a Path,
    /// The schema the mount names (`?schema=`), the adapter's and a
    /// plan's alike.
    pub schema: Option<String>,
}

#[cfg(feature = "heavy")]
impl SqlSource for DuckdbSource<'_> {
    type Adapter = DuckdbAdapter;
    type Plan = quarb_duckdb::PlanDoor;
    const KIND: Door = Door::CHECKED;
    const DIALECT: Option<quarb_sql::Dialect> = None;
    const KEYED: bool = true;
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::Double;
    fn shown(&self) -> String {
        self.path.display().to_string()
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        DuckdbAdapter::open_in(self.path, self.schema.as_deref()).context("opening DuckDB database")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        DuckdbAdapter::open_filtered_in(self.path, self.schema.as_deref(), table, where_sql)
            .context("opening DuckDB database")
    }
    sql_adapter_methods!();
    sql_standing_methods!();
    const ASKED_AFTER_READS: bool = true;
    // (the catalog the adapter read at the mount, over a connection
    // cloned from the adapter's: a door of the source's own would
    // open the file a second time in the process)
    fn door_over(&self, adapter: &Self::Adapter) -> anyhow::Result<Self::Plan> {
        Ok(adapter.door()?)
    }
    // (the database is asked itself, in one statement)
    fn columns_now(
        door: &Self::Plan,
        _adapter: &Self::Adapter,
        table: &str,
    ) -> anyhow::Result<Vec<String>> {
        Ok(door.columns_now(table)?)
    }
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_duckdb::PlanDoor::open_in(
            self.path,
            self.schema.as_deref(),
        )?)
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog_asked(tables, numeric)?)
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table, column).ok().flatten()
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        let sql = with_ordered_sums(plan, |sums| door.get().ok()?.float_sum_forms(sums).ok());
        let (cols, rows) = door
            .get()?
            .raw_query(&sql, &plan_order(plan), join_of(plan))?;
        Ok(Ran::Rows(cols, rows))
    }
}

/// A SQLite file, with the references declared beside it (`--refs`).
pub struct SqliteSource<'a> {
    pub path: &'a Path,
    pub refs: &'a Option<PathBuf>,
}

impl SqlSource for SqliteSource<'_> {
    type Adapter = SqliteAdapter;
    type Plan = quarb_sqlite::PlanDoor;
    const KIND: Door = Door::CHECKED;
    const DIALECT: Option<quarb_sql::Dialect> = Some(quarb_sql::Dialect::Sqlite);
    const KEYED: bool = true;
    const QUOTING: quarb_sql::TableQuoting = quarb_sql::TableQuoting::Double;
    const ASKS_AHEAD: bool = true;
    fn shown(&self) -> String {
        self.path.display().to_string()
    }
    fn scan_ready(&self) -> anyhow::Result<()> {
        relational_refs(self.refs).map(|_| ())
    }
    fn connect(&self) -> anyhow::Result<Self::Adapter> {
        SqliteAdapter::open_with_refs(self.path, &relational_refs(self.refs)?)
            .context("opening SQLite database")
    }
    fn connect_filtered(&self, table: &str, where_sql: &str) -> anyhow::Result<Self::Adapter> {
        SqliteAdapter::open_filtered_with_refs(
            self.path,
            table,
            where_sql,
            &relational_refs(self.refs)?,
        )
        .context("opening SQLite database")
    }
    sql_adapter_methods!();
    sql_standing_methods!();
    const ASKED_AFTER_READS: bool = true;
    // (the catalog the adapter read at the mount, and a connection of
    // the door's own to the file)
    fn door_over(&self, adapter: &Self::Adapter) -> anyhow::Result<Self::Plan> {
        Ok(adapter.door()?)
    }
    // (the door's own connection is the file as it stands)
    fn columns_now(
        door: &Self::Plan,
        _adapter: &Self::Adapter,
        table: &str,
    ) -> anyhow::Result<Vec<String>> {
        Ok(door.columns_listed(table)?)
    }
    fn open_plan(&self) -> anyhow::Result<Self::Plan> {
        Ok(quarb_sqlite::PlanDoor::open(self.path)?)
    }
    fn column_catalog(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog(tables, numeric)?)
    }
    fn of_two_kinds(
        door: &Self::Plan,
        tables: &[&str],
        pairs: &[(String, String)],
    ) -> anyhow::Result<Vec<String>> {
        Ok(door
            .of_two_kinds(tables, pairs)?
            .into_iter()
            .map(|(whole, float)| {
                format!(
                    "a comparison of {whole}, a whole column that holds a number past 2^53, \
                     with {float}, a float column: SQLite compares a whole number with a \
                     float exactly, the engine as two floats"
                )
            })
            .collect())
    }
    fn column_catalog_ahead(
        door: &Self::Plan,
        tables: &[&str],
        numeric: &[String],
    ) -> anyhow::Result<Vec<quarb_sql::ColumnFact>> {
        Ok(door.column_catalog_ahead(tables, numeric)?)
    }
    fn any_row(door: &Self::Plan, sql: &str) -> Option<anyhow::Result<bool>> {
        Some(door.any_row(sql).map_err(Into::into))
    }
    fn reference_target(
        &self,
        door: &Self::Plan,
        table: &str,
        column: &str,
    ) -> Option<(String, String)> {
        // (the references declared beside the file are none of the
        // catalog's: the engine follows them)
        if self.refs.is_some() {
            return None;
        }
        door.reference_target(table, column).ok().flatten()
    }
    fn top_rows_key(
        door: &Self::Plan,
        table: &str,
        _column: Option<&str>,
    ) -> Option<(String, Option<&'static str>)> {
        door.top_rows_key(table).ok().flatten()
    }
    fn run_plan(&self, door: &PlanOf<'_, Self>, plan: &quarb_sql::Pushdown) -> anyhow::Result<Ran> {
        // A sum is the engine's on SQLite from 3.43, which adds
        // floats by the careful sum; a build linked against an
        // older library would get that library's plain total,
        // so such a plan is not run there.
        if let Some(refusal) = quarb_sqlite::plain_sum_refusal().filter(|_| !plan.sums.is_empty()) {
            return Err(refusal.into());
        }
        // whether a numeric column holds a text is asked beside the
        // statement, and answered when the plan's rows are in
        let door = door.get()?;
        door.ask_ahead();
        let (cols, rows) = door.raw_query(&plan.sql, &plan_order(plan), join_of(plan))?;
        // SQLite has no nan: its sum of +inf and -inf is NULL,
        // which is also its answer for no number at all. A sum
        // that came back NULL is the scan's to answer (it was
        // printed: `/t/*::f @| sum` answered null for nan).
        let sums: Vec<&str> = plan.sums.iter().map(|s| s.text.as_str()).collect();
        if quarb_sqlite::sum_answered_null(&plan.sql, &sums, &rows) {
            return Ok(Ran::NotTaken(format!(
                "the plan's result was not taken (a sum came back NULL, which is \
                 SQLite's answer for no number and for the sum of +inf and -inf \
                 alike); scanning — the plan: {}",
                plan.sql
            )));
        }
        Ok(Ran::Rows(cols, rows))
    }
}

/// What a database's door does with a plan beyond running its
/// statement.
#[derive(Clone, Copy)]
pub struct Door {
    /// The driver composes the plan's whole order (a join's second
    /// key, a sort, a reverse, a fold's groups, a LIMIT).
    orders: bool,
    /// The plan's column types are held against the catalog before
    /// it runs.
    catalog: bool,
}

impl Door {
    /// SQLite, MySQL, PostgreSQL and DuckDB: the order composed,
    /// and every assumption a plan makes of a column's type held
    /// against the catalog before it runs ([`column_types_hold`]).
    const CHECKED: Door = Door {
        orders: true,
        catalog: true,
    };
    /// SQL Server and Oracle: the catalog held as the checked doors
    /// hold it, and the FROM table's key alone for the order.
    #[cfg(feature = "heavy")]
    const CATALOG: Door = Door {
        orders: false,
        catalog: true,
    };
    /// The other drivers: the FROM table's key alone.
    #[cfg(feature = "heavy")]
    const PLAIN: Door = Door {
        orders: false,
        catalog: false,
    };
}

/// A plan's statement with its float sums in the source's ordered
/// form (`quarb_sql::FloatSum`): the door's driver says the form
/// for each sum, from its catalog, or nothing for a sum that stays
/// as written. A catalog that cannot be asked leaves the plan as it
/// is.
fn with_ordered_sums(
    plan: &quarb_sql::Pushdown,
    forms: impl FnOnce(&[quarb_relational::FloatSum<'_>]) -> Option<Vec<Option<String>>>,
) -> String {
    if plan.sums.is_empty() {
        return plan.sql.clone();
    }
    let asked: Vec<quarb_relational::FloatSum<'_>> = plan
        .sums
        .iter()
        .map(|s| quarb_relational::FloatSum {
            mean: s.mean,
            table: &s.table,
            column: &s.column,
            column_sql: &s.column_sql,
            order: s
                .order
                .iter()
                .map(|(t, n)| (t.as_str(), n.as_str()))
                .collect(),
        })
        .collect();
    let Some(forms) = forms(&asked) else {
        return plan.sql.clone();
    };
    let mut sql = plan.sql.clone();
    for (s, form) in plan.sums.iter().zip(forms) {
        if let Some(form) = form {
            sql = sql.replace(&s.text, &form);
        }
    }
    sql
}

/// The order a plan owes, as its driver takes it.
fn plan_order(plan: &quarb_sql::Pushdown) -> quarb_relational::PlanOrder<'_> {
    quarb_relational::PlanOrder {
        table: plan.order_table.as_deref(),
        then: plan.order_then.as_deref(),
        then_as: plan.order_then_as.as_deref(),
        first: plan.order_first.as_deref(),
        desc: plan.order_desc,
        groups: plan.order_groups,
        limit: plan.limit,
    }
}

/// The pushdown plan for a database input, with --diagnostics=info
/// commentary on stderr either way.
fn pushdown_plan(
    opts: &Opts,
    query: &str,
    dialect: Option<quarb_sql::Dialect>,
    door: Door,
    refs: &dyn Fn(&str, &str) -> Option<(String, String)>,
) -> Option<quarb_sql::Pushdown> {
    if let Some(option) = opts.off {
        // Where provenance is asked the query is not pushed WHOLE,
        // and the store's filter may stay on (`partial_plan_with`,
        // which tells of it where it does): the line said "nothing
        // is pushed … scanning" in front of the filter's own.
        let told = match option {
            "--kaiv" | "--prov" => format!(
                "the query is not pushed whole under {option}: its rows would have no node behind them. A filter of the store may still be pushed"
            ),
            _ => format!("nothing is pushed under {option}; scanning"),
        };
        note_info(quarb::diagnostic::OPTION_NOT_PUSHED, "query", told);
        return None;
    }
    // A reference in a comparison is written as a semi-join where
    // the door names the one key its column refers to; where it
    // names none, the reference is the engine's, and the account
    // names the column. (A door that asks no catalog has the query
    // alone to plan from.)
    let planned = match door.catalog {
        true => quarb_sql::pushdown_resolving(query, dialect),
        false => quarb_sql::pushdown_explained(query, dialect),
    };
    let planned = match planned {
        Ok(mut plan) if !plan.refs.is_empty() => match plan.resolve_refs(dialect, refs) {
            Ok(()) => Ok(plan),
            Err((table, column)) => {
                note_info(
                    quarb::diagnostic::RESOLUTION_NOT_PUSHED,
                    "query",
                    format!(
                        "a '-->' resolution by {column} of {table}, for which the plan has \
                         no single key of numbers declared in the database's catalog — \
                         spell the join with '<=>' to export it; scanning"
                    ),
                );
                return None;
            }
        },
        planned => planned,
    };
    match planned {
        Ok(plan) => {
            // The plan as exported; what actually ran is reported
            // after execution (`answered`: the driver resolves the
            // ORDER BY key from the catalog), and the plan itself
            // is named where it does not run — the refusal branches.
            note_debug(PLAN, "query", || format!("pushdown plan: {}", plan.sql));
            // A plan that reads a JSON value as a child node of its
            // column (`/col/key::`) answers by the default reading's
            // spelling; under `?graft=json2` the scan lists no scalar
            // as a child and answers nothing there, so the plan is
            // not the scan's. (A prefilter is checked again by the
            // scan and stays.)
            if plan.column_types.json_children && opts.grafts_json2 {
                note_info(
                    quarb::diagnostic::GRAFT_NOT_PUSHED,
                    "query",
                    format!(
                        "the plan reads a JSON value as a child node of its column, and under \
                         ?graft=json2 a scalar is a property: write /col::key; scanning — the \
                         plan: {}",
                        plan.sql
                    ),
                );
                return None;
            }
            // A plan owes its rows in the scan's order. Beyond the
            // FROM table's key, which every driver appends, that is
            // the driver's to compose (`quarb_relational::
            // order_clause`): an every-witness JOIN's second key, a
            // sort's own terms, the keys turned for a reverse, the
            // least key of each group of a fold, a LIMIT after them.
            // A driver that appends the one key alone scans.
            if !door.orders {
                let owed = if plan.order_then.is_some() {
                    Some((
                        quarb::diagnostic::JOIN_NOT_PUSHED,
                        "an every-witness JOIN ('<=>*')",
                    ))
                } else if plan.order_first.is_some() || plan.order_desc {
                    Some((quarb::diagnostic::SORT_NOT_PUSHED, "a sort or a reverse"))
                } else if plan.order_groups {
                    Some((quarb::diagnostic::FOLD_NOT_PUSHED, "a fold"))
                } else if plan.limit.is_some() {
                    Some((quarb::diagnostic::TAKE_NOT_PUSHED, "a selection by ordinal"))
                } else {
                    None
                };
                if let Some((code, what)) = owed {
                    note_info(
                        code,
                        "query",
                        format!(
                            "{what} is pushed where the driver keeps the plan's order \
                             (SQLite, DuckDB, PostgreSQL, MySQL), and this one does not; \
                             scanning — the plan: {}",
                            plan.sql
                        ),
                    );
                    return None;
                }
            }
            // A sort, a fold or a distinct count reads a numeric
            // column, and over a text one the database would run the
            // plan and answer another order or other groups: the
            // catalog must confirm the type first, and a source whose
            // catalog is not asked scans.
            if !door.catalog && columns_compared_unchecked("query", &plan.column_types) {
                return None;
            }
            if plan.keyed_by.is_some() && !door.catalog {
                note_info(
                    quarb::diagnostic::TYPE_NOT_PUSHED,
                    "query",
                    format!(
                        "a sort, a fold or a distinct count by {} is pushed where the column \
                         is numeric, and this source's column types are not checked before a \
                         plan runs (SQLite's, MySQL's, PostgreSQL's, DuckDB's, SQL Server's \
                         and Oracle's are); scanning — the plan: {}",
                        plan.keyed_by
                            .as_ref()
                            .map_or("a column", |(_, c)| c.as_str()),
                        plan.sql
                    ),
                );
                return None;
            }
            Some(plan)
        }
        Err(e) => {
            note_not_pushed("query", &e, quarb::kept_prefix(query));
            None
        }
    }
}

/// A whole plan's answer taken: the statement the driver executed is
/// told in the account, verbatim, ORDER BY and all (recorded at
/// execution because the key is a per-adapter catalog lookup), and
/// the rows are the values the engine would answer
/// ([`plan_values`]).
fn answered(cols: &[String], rows: Vec<Vec<Value>>, record: bool, properties: bool) -> Vec<Value> {
    if let Some(sql) = quarb_relational::take_executed() {
        note_info(PUSHED, "query", format!("pushdown: {sql}"));
    }
    plan_values(cols, rows, record, properties)
}

/// A pushed-down result as the values the engine would answer: the
/// bare value of a one-column projection, a record where the query
/// built records (`record`: `| %(::title)` is a record of one field,
/// which was printed as the bare value) or the row has several
/// columns; under `properties` (`| %`) a row's record holds its cells
/// that are not NULL, as the node's own record does.
pub fn plan_values(
    cols: &[String],
    rows: Vec<Vec<Value>>,
    record: bool,
    properties: bool,
) -> Vec<Value> {
    rows.into_iter()
        .flat_map(|row| {
            if cols.len() <= 1 && !record {
                row
            } else {
                // `| %` is the record of a row's properties, and a
                // NULL cell is no property of its row
                vec![Value::Record(
                    cols.iter()
                        .cloned()
                        .zip(row)
                        .filter(|(_, v)| !(properties && matches!(v, Value::Null)))
                        .collect(),
                )]
            }
        })
        .collect()
}
