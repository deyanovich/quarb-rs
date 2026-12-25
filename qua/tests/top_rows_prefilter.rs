//! `top`, `bottom`, a sorted prefix and a cut after conditions that
//! answer rows, with the rows fetched alone.
//!
//! `/t/* @| top(k; ::n)` answers rows, and so does `/t/* @|
//! sort_by(::n) @| [..k]`: no statement answers for either, and the
//! table was read whole and sorted by the engine. The
//! door now sends a condition ahead that keeps the rows the command
//! keeps (`quarb_sql::top_rows_pushdown`): the rows whose key is
//! among the first k by the command's order, under the row step's
//! conditions. The engine runs the query over those rows, so the
//! answer is the scan's by its own `top`.
//!
//! A cut of the first or the last rows after conditions
//! (`/t/*[cond] @| first(k)`, `@| [..k]`, `[cond][..k]`, and the
//! same of the last) is fetched the same way, by the key alone: the
//! conditions went ahead with no limit, and every row they keep was
//! read for the k the query takes.
//!
//! What is held here, on the two databases that are a file: the
//! answers are the scan's over ties, null keys, a count past the
//! table's rows and conditions before the command; the condition is
//! the one each database is sent; and the rows are not fetched alone
//! where the database's order of the key is not the engine's (a
//! text in a numeric column, a float that is nan, a decimal of more
//! digits than a float holds) or the table's rows have no one key
//! to be named by. The four servers are held to the same answers in
//! `live_sql_servers.rs`.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-toprows-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Whether the run succeeded, stdout, and stderr.
fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8(out.stderr).unwrap().trim().to_string(),
    )
}

/// Forty rows of `events (id, n, x, g)`, written in an order that is
/// not the key's: `n` and `x` hold ties and nulls. `nan` is the
/// literal of a float that is no number, where the database keeps
/// one.
fn events(nan: Option<&str>) -> String {
    let ns = ["NULL", "1", "2", "2", "3", "3", "3", "5", "8", "-4", "0"];
    let xs = ["NULL", "0.5", "1.25", "1.25", "-2.0", "7.75", "0.0"];
    let mut rows: Vec<(usize, String)> = (1..=40usize)
        .map(|i| {
            let id = i * 3 % 41 + 1;
            let x = match nan {
                Some(nan) if i % 9 == 4 => nan,
                _ => xs[i * 5 % 7],
            };
            let g = ["a", "b", "c"][i % 3];
            (id, format!("({id}, {}, {x}, '{g}')", ns[i * 7 % 11]))
        })
        .collect();
    rows.sort_by_key(|(id, _)| id * 7 % 13);
    let rows: Vec<String> = rows.into_iter().map(|(_, row)| row).collect();
    format!("INSERT INTO events VALUES {};", rows.join(", "))
}

/// Every query of the grid answers by the plan what it answers
/// scanned: `top`, `bottom` and a sorted prefix either way, by each
/// column, for each count and each run of conditions, the rows
/// themselves and a record read from them. The number of queries
/// asked.
fn the_grid_answers_alike(
    dir: &Path,
    target: &str,
    columns: &[&str],
    counts: &[u32],
    conditions: &[&str],
) -> u32 {
    let mut asked = 0;
    for column in columns {
        for k in counts {
            let commands = [
                format!("top({k}; ::{column})"),
                format!("bottom({k}; ::{column})"),
                format!("sort_by(::{column}) @| [..{k}]"),
                format!("sort_by(::{column}; --desc) @| [..{k}]"),
            ];
            for command in &commands {
                for conditions in conditions {
                    for rest in ["", " | %(::id; ::n; ::x)"] {
                        let q = format!("/events/*{conditions} @| {command}{rest}");
                        let plan = run(dir, &[&q, target]);
                        let scan = run(dir, &["--no-pushdown", &q, target]);
                        assert!(scan.0, "{q}: {}", scan.2);
                        assert_eq!(plan, scan, "{q}");
                        asked += 1;
                    }
                }
            }
        }
    }
    asked
}

/// Every cut of the first or the last rows after conditions
/// answers by the plan what it answers scanned: at the pipeline's
/// head in its spellings and as the step's own, for each count and
/// each run of conditions, the rows, a record read from them, and
/// a command over them. The number of queries asked.
fn the_cuts_answer_alike(dir: &Path, target: &str, counts: &[u32], conditions: &[&str]) -> u32 {
    let mut asked = 0;
    for conditions in conditions {
        for k in counts {
            let cuts = [
                format!(" @| [..{k}]"),
                format!(" @| [-{k}..]"),
                format!(" @| first({k})"),
                format!(" @| last({k})"),
                format!("[..{k}]"),
                format!("[-{k}..]"),
                " @| first".to_string(),
                " @| last".to_string(),
            ];
            for cut in &cuts {
                for rest in ["", " | %(::id; ::n; ::x)", " @| top(2; ::n)"] {
                    let q = format!("/events/*{conditions}{cut}{rest}");
                    let plan = run(dir, &[&q, target]);
                    let scan = run(dir, &["--no-pushdown", &q, target]);
                    assert!(scan.0, "{q}: {}", scan.2);
                    assert_eq!(plan, scan, "{q}");
                    asked += 1;
                }
            }
        }
    }
    asked
}

/// The conditions a grid puts before the command.
const CONDITIONS: [&str; 3] = ["", "[::g = \"a\"]", "[::n > 1 && ::g != \"c\"]"];

/// The prefilter's line of a run, where it told of one.
fn sent_ahead(dir: &Path, target: &str, q: &str) -> Option<String> {
    let (ok, plan, told) = run(dir, &["--diagnostics=info", q, target]);
    assert!(ok, "{q}: {told}");
    let (ok, scan, _) = run(dir, &["--no-pushdown", q, target]);
    assert!(ok, "{q}");
    assert_eq!(plan, scan, "{q}");
    told.lines()
        .find(|l| l.starts_with("info PUSHED (prefilter): "))
        .map(|l| l["info PUSHED (prefilter): ".len()..].to_string())
}

fn sqlite_fixture(tag: &str) -> PathBuf {
    let dir = scratch(tag);
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE events (id INTEGER PRIMARY KEY, n INTEGER, x REAL, g TEXT);
         {}
         CREATE TABLE mixed (id INTEGER PRIMARY KEY, n INTEGER, d DECIMAL(8,2), t TEXT);
         INSERT INTO mixed VALUES (1, 5, 1.50, 'a'), (2, 'seven', 2.25, 'b'), (3, 9, 10.00, 'c'),
           (4, 1, 9.99, 'd'), (5, NULL, 100.10, 'e'), (6, 9, 0, 'f');
         CREATE TABLE coded (code TEXT PRIMARY KEY, n INTEGER);
         INSERT INTO coded VALUES ('b', 2), ('a', 5), ('c', 5), ('d', 1), ('e', 5);
         CREATE TABLE keyed (code TEXT PRIMARY KEY, n INTEGER) WITHOUT ROWID;
         INSERT INTO keyed VALUES ('b', 2), ('a', 5), ('c', 5), ('d', 1);
         CREATE VIEW seen AS SELECT id, n, x FROM events;",
        events(None)
    ))
    .unwrap();
    dir
}

fn duckdb_fixture(tag: &str) -> PathBuf {
    let dir = scratch(tag);
    let db = duckdb::Connection::open(dir.join("lib.duckdb")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE events (id INTEGER PRIMARY KEY, n INTEGER, x DOUBLE, g VARCHAR);
         {}
         CREATE TABLE priced (id INTEGER PRIMARY KEY, d DECIMAL(8,2), w DECIMAL(30,4),
           t VARCHAR);
         INSERT INTO priced VALUES (1, 1.50, 1.5, 'a'), (2, 2.25, 2.25, 'b'), (3, 10.00, 10, 'c'),
           (4, 9.99, 9.99, 'd'), (5, 100.10, 100.1, 'e'), (6, 0, 0, 'f'), (7, NULL, NULL, 'g');
         CREATE TABLE loose (id INTEGER, n INTEGER);
         INSERT INTO loose VALUES (3, 2), (1, 5), (2, 5), (4, 1);",
        events(Some("'NaN'::DOUBLE"))
    ))
    .unwrap();
    dir
}

#[test]
fn sqlite_answers_the_rows_the_scan_answers() {
    let dir = sqlite_fixture("sqlite-grid");
    let asked = the_grid_answers_alike(&dir, "lib.db", &["n", "x", "id"], &[1, 7, 60], &CONDITIONS);
    assert_eq!(asked, 216);
    let asked = the_cuts_answer_alike(&dir, "lib.db", &[1, 3, 60], &CONDITIONS[1..]);
    assert_eq!(asked, 144);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duckdb_answers_the_rows_the_scan_answers() {
    let dir = duckdb_fixture("duckdb-grid");
    // (a run on DuckDB opens the file twice: the grid is the smaller)
    let asked = the_grid_answers_alike(&dir, "lib.duckdb", &["n", "x"], &[4, 60], &CONDITIONS[..2]);
    assert_eq!(asked, 64);
    let asked = the_cuts_answer_alike(&dir, "lib.duckdb", &[3], &CONDITIONS[2..]);
    assert_eq!(asked, 24);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sqlite_fetches_the_rows_alone() {
    let dir = sqlite_fixture("sqlite-sent");
    let sent = |q: &str| sent_ahead(&dir, "lib.db", q);
    for (q, line) in SQLITE_SENT {
        assert_eq!(sent(q).as_deref(), Some(*line), "{q}");
    }
    // The leading conditions alone go ahead where the rows of the
    // command do not: a text among the keys (any text is greater
    // than any number to SQLite), an order by a text.
    for (q, line) in SQLITE_CONDITIONS {
        assert_eq!(sent(q).as_deref(), Some(*line), "{q}");
    }
    // Nothing is sent ahead: a text among the keys, a text key, a
    // table read by the columns of its key, a view, a command that
    // is not the pipeline's first, an option.
    for q in [
        "/mixed/* @| top(3; ::n)",
        "/mixed/* @| top(2; ::t)",
        "/keyed/* @| top(2; ::n)",
        "/seen/* @| top(2; ::n)",
        "/events/* @| sort_by(::id) @| top(3; ::n)",
        "/events/* @| top(3; ::n; -i)",
        "/events/* @| top(3; ::n + 1)",
        // a sort under another option, turned round, cut elsewhere
        // than at its first rows, by a text, over a text among the
        // keys
        "/events/* @| sort_by(::n; -i) @| [..3]",
        "/events/* @| sort_by(::n) @| reverse @| [..3]",
        "/events/* @| sort_by(::n) @| [2..3]",
        "/events/* @| sort_by(::g) @| [..3]",
        "/mixed/* @| sort_by(::n) @| [..3]",
    ] {
        assert_eq!(sent(q), None, "{q}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duckdb_fetches_the_rows_alone() {
    let dir = duckdb_fixture("duckdb-sent");
    let sent = |q: &str| sent_ahead(&dir, "lib.duckdb", q);
    for (q, line) in DUCKDB_SENT.iter().chain(DUCKDB_CONDITIONS) {
        assert_eq!(sent(q).as_deref(), Some(*line), "{q}");
    }
    // Nothing is sent ahead: a decimal of more digits than a float
    // holds, a text key, a table with no key (its rows are named by
    // their place in the whole table), and a condition that takes a
    // column holding a nan for a number (the database's `>` holds of
    // a nan, the engine's does not).
    for q in [
        "/priced/* @| top(3; ::w)",
        "/priced/* @| sort_by(::w) @| [..3]",
        "/priced/* @| top(2; ::t)",
        "/loose/* @| top(2; ::n)",
        "/events/*[::x > 1] @| top(3; ::x)",
        "/events/*[::x > 1] @| top(3; ::n)",
    ] {
        assert_eq!(sent(q), None, "{q}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What SQLite is sent for the rows of a `top`, a `bottom` or a
/// sorted prefix: the row ids of the first k, by the key and then by
/// the row id, which is the order of the whole read. A table whose
/// declared key is a text is read in its row ids' order too. A sort
/// keeps a null key, last.
const SQLITE_SENT: &[(&str, &str)] = &[
    (
        "/events/* @| top(3; ::n)",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE events.n IS NOT NULL ORDER BY events.n DESC, events.rowid LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::n > 1 && ::g != \"c\"] @| bottom(60; ::id) @| count",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE (events.n > 1 AND (events.g <> 'c' OR events.g IS NULL)) AND events.id IS NOT NULL ORDER BY events.id, events.rowid LIMIT 60) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::g = \"a\" || ::n > 5][::id > 3] @| top(3; ::x)",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE (events.g = 'a' OR events.n > 5) AND events.id > 3 AND events.x IS NOT NULL ORDER BY events.x DESC, events.rowid LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/coded/* @| top(2; ::n)",
        "partial pushdown: WHERE coded.rowid IN (SELECT coded.rowid FROM coded WHERE coded.n IS NOT NULL ORDER BY coded.n DESC, coded.rowid LIMIT 2) on coded; the rest scans the filtered set",
    ),
    (
        "/mixed/* @| bottom(3; ::d)",
        "partial pushdown: WHERE mixed.rowid IN (SELECT mixed.rowid FROM mixed WHERE mixed.d IS NOT NULL ORDER BY mixed.d, mixed.rowid LIMIT 3) on mixed; the rest scans the filtered set",
    ),
    (
        "/events/* @| sort_by(::n) @| [..3]",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events ORDER BY events.n NULLS LAST, events.rowid LIMIT 3) on events; the rest scans the filtered set",
    ),
    // a cut of the first or the last rows after conditions: by the
    // row id alone
    (
        "/events/*[::g = \"a\"] @| first(3)",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE events.g = 'a' ORDER BY events.rowid LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::g = \"a\"][-2..] | ::n",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE events.g = 'a' ORDER BY events.rowid DESC LIMIT 2) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::n > 1] @| last",
        "partial pushdown: WHERE events.rowid IN (SELECT events.rowid FROM events WHERE events.n > 1 ORDER BY events.rowid DESC LIMIT 1) on events; the rest scans the filtered set",
    ),
];

/// What SQLite is sent where the rows of the command are not fetched
/// alone and the query has conditions before it.
const SQLITE_CONDITIONS: &[(&str, &str)] = &[
    (
        "/mixed/*[::t != \"a\"] @| top(3; ::n)",
        "partial pushdown: WHERE (mixed.t <> 'a' OR mixed.t IS NULL) on mixed; the rest scans the filtered set",
    ),
    (
        "/events/*[::g = \"b\"] @| top(2; ::g)",
        "partial pushdown: WHERE events.g = 'b' on events; the rest scans the filtered set",
    ),
];

/// What DuckDB is sent for the rows of a `top`, a `bottom` or a
/// sorted prefix: the keys of the first k, by the command's key and
/// then by the table's. A float that is nan is kept out of the order
/// of a `top`, as the command passes over it, and stands after the
/// numbers and before a null in a sort's, whichever way it runs.
const DUCKDB_SENT: &[(&str, &str)] = &[
    (
        "/events/* @| top(3; ::n)",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.n IS NOT NULL ORDER BY events.n DESC, events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/* @| top(3; ::x)",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.x IS NOT NULL AND NOT (isnan(events.x)) ORDER BY events.x DESC, events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::g = \"a\"] @| bottom(2; ::x) | %(::id; ::x)",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.g = 'a' AND events.x IS NOT NULL AND NOT (isnan(events.x)) ORDER BY events.x, events.\"id\" LIMIT 2) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::n > 1] @| top(3; ::x)",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.n > 1 AND events.x IS NOT NULL AND NOT (isnan(events.x)) ORDER BY events.x DESC, events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/priced/* @| bottom(3; ::d)",
        "partial pushdown: WHERE priced.\"id\" IN (SELECT priced.\"id\" FROM priced WHERE priced.d IS NOT NULL ORDER BY priced.d, priced.\"id\" LIMIT 3) on priced; the rest scans the filtered set",
    ),
    (
        "/events/* @| sort_by(::n) @| [..3]",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events ORDER BY (events.n IS NULL), events.n, events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/* @| sort_by(::x; --desc) @| [..3]",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events ORDER BY CASE WHEN events.x IS NULL THEN 2 WHEN isnan(events.x) THEN 1 ELSE 0 END, events.x DESC, events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::g = \"a\"] @| sort_by(::x) @| [..60] @| count",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.g = 'a' ORDER BY CASE WHEN events.x IS NULL THEN 2 WHEN isnan(events.x) THEN 1 ELSE 0 END, events.x, events.\"id\" LIMIT 60) on events; the rest scans the filtered set",
    ),
    // a cut of the first or the last rows after conditions: by the
    // key alone
    (
        "/events/*[::g = \"a\"] @| first(3)",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.g = 'a' ORDER BY events.\"id\" LIMIT 3) on events; the rest scans the filtered set",
    ),
    (
        "/events/*[::n > 1][-2..]",
        "partial pushdown: WHERE events.\"id\" IN (SELECT events.\"id\" FROM events WHERE events.n > 1 ORDER BY events.\"id\" DESC LIMIT 2) on events; the rest scans the filtered set",
    ),
];

/// What DuckDB is sent where the rows of the command are not fetched
/// alone and the query has conditions before it.
const DUCKDB_CONDITIONS: &[(&str, &str)] = &[(
    "/priced/*[::t != \"a\"] @| top(3; ::w)",
    "partial pushdown: WHERE (priced.t <> 'a' OR priced.t IS NULL) on priced; the rest scans the filtered set",
)];
