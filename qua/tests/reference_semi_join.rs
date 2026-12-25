//! A reference in a comparison, written as a semi-join.
//!
//! `/books/*[::author_id-->::name = "Tolstoy"]` compares a column of
//! the row a reference lands on. The planner refused it, since the
//! far table is the schema's to name and the plan is written from the
//! query, so the near table was read whole and the far one asked a
//! key at a time (`SQL-OPTIMIZATION.md`, section 7, item 5: 3.9 s and
//! 73 statements where the semi-join is 0.04 s). The door's catalog
//! now names the far table and its key, and the comparison goes into
//! the statement inside an EXISTS (`quarb_sql::RefUse`), in a whole
//! plan and in a prefilter alike.
//!
//! What is held here, on the two databases that are a file: the
//! answers are the scan's where the reference is null, lands on no
//! row (SQLite, with its keys not enforced) or lands on a row whose
//! column is null, under `!=`, a negation and a negated ordering;
//! the statement is the one printed; and a reference by a text key, a
//! chain, and a reference with no comparison are left to the engine,
//! each with a line that says why. The four servers are held to
//! the same answers in `live_sql_servers.rs`.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-semijoin-{}-{tag}", std::process::id()));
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

/// Five authors, one with no name and one with no year, and books
/// that refer to them by `author_id`, `editor_id` and the text
/// `code`: a book of no author, one whose author has no name.
const ROWS: &str = "
    INSERT INTO authors VALUES (1,'Tolstoy','A',1828), (2,'Twain','T',1835),
      (3,'Homer','H',NULL), (4,'Dante','D',1265), (5,NULL,'N',1900);
    INSERT INTO books VALUES (1,'Anna Karenina',1,2,'A',800), (2,'Tom Sawyer',2,NULL,'T',240),
      (3,'The Iliad',3,1,'H',300), (4,'Resurrection',1,1,'A',500),
      (5,'Huckleberry Finn',2,3,'T',360), (6,'Anonymous',NULL,NULL,NULL,10),
      (8,'Nameless',5,5,'N',30), (9,'Inferno',4,4,'D',400);
    INSERT INTO staff VALUES (1,'ada',NULL);
    INSERT INTO staff VALUES (2,'bo',1), (3,'cy',1);
    INSERT INTO staff VALUES (4,'di',2), (5,'ed',2);";

fn sqlite_fixture(tag: &str) -> PathBuf {
    let dir = scratch(tag);
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    // (the keys are declared and not enforced: the last book refers
    // to an author the table does not hold)
    db.execute_batch(&format!(
        "PRAGMA foreign_keys = OFF;
         CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT, code TEXT UNIQUE,
           born INTEGER);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT,
           author_id INTEGER REFERENCES authors(id), editor_id INTEGER REFERENCES authors,
           code TEXT REFERENCES authors(code), pages INTEGER);
         CREATE TABLE staff (id INTEGER PRIMARY KEY, name TEXT,
           boss INTEGER REFERENCES staff(id));
         {ROWS}
         INSERT INTO books VALUES (7,'Orphan',99,NULL,'Z',20);"
    ))
    .unwrap();
    dir
}

fn duckdb_fixture(tag: &str) -> PathBuf {
    let dir = scratch(tag);
    let db = duckdb::Connection::open(dir.join("lib.duckdb")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name VARCHAR, code VARCHAR UNIQUE,
           born INTEGER);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title VARCHAR,
           author_id INTEGER REFERENCES authors(id), editor_id INTEGER REFERENCES authors(id),
           code VARCHAR REFERENCES authors(code), pages INTEGER);
         CREATE TABLE staff (id INTEGER PRIMARY KEY, name VARCHAR,
           boss INTEGER REFERENCES staff(id));
         {ROWS}"
    ))
    .unwrap();
    dir
}

/// The conditions asked of `/books/*`.
const CONDITIONS: &[&str] = &[
    "::author_id-->::name = \"Tolstoy\"",
    "::author_id-->::name != \"Tolstoy\"",
    "!(::author_id-->::name = \"Tolstoy\")",
    "!(::author_id-->::name != \"Tolstoy\")",
    "::author_id-->::born > 1800",
    "::author_id-->::born !> 1800",
    "!(::author_id-->::born > 1800)",
    "::author_id-->::born <= 1800",
    "::author_id-->::born !< 1830",
    "::author_id-->::born = null",
    "::author_id-->::born != null",
    "::author_id-->::name = null",
    "::author_id-->::born > ::pages",
    "::pages < ::author_id-->::born",
    "::author_id-->::name *= \"o\"",
    "::author_id-->::born > 1800 && ::pages > 100",
    "::author_id-->::born > 1800 || ::pages < 15",
    "::author_id-->::born > 1800 && ::editor_id-->::born < 1830",
    "(::author_id-->::born > 1800 || ::editor_id-->::name = \"Tolstoy\") && ::pages != 500",
    "::author_id-->::born > 1800][::pages > 100",
    "::pages > 100][::author_id-->::name != \"Twain\"",
    // left to the engine: a text key, two references in one
    // comparison, a read with no comparison, arithmetic
    "::code-->::name = \"Twain\"",
    "::author_id-->::name = ::editor_id-->::name",
    "::author_id-->::name",
    "::author_id-->",
    "::editor_id-->::born + 1 > 1800",
];

/// Every condition answers by the plan what it answers scanned, as
/// values, as a count, as rows and under a reducer.
fn the_conditions_answer_alike(dir: &Path, target: &str, rests: &[&str]) -> usize {
    let mut asked = 0;
    for condition in CONDITIONS {
        for rest in rests {
            let q = format!("/books/*[{condition}]{rest}");
            let plan = run(dir, &[&q, target]);
            let scan = run(dir, &["--no-pushdown", &q, target]);
            assert!(scan.0, "{q}: {}", scan.2);
            assert_eq!(plan, scan, "{q}");
            asked += 1;
        }
    }
    for q in [
        "/staff/*[::boss-->::name = \"ada\"] | ::name",
        "/staff/*[::boss-->::name != \"ada\"]",
        "/staff/*[!(::boss-->::boss-->::name = \"ada\")] @| count",
    ] {
        let plan = run(dir, &[q, target]);
        let scan = run(dir, &["--no-pushdown", q, target]);
        assert!(scan.0, "{q}: {}", scan.2);
        assert_eq!(plan, scan, "{q}");
        asked += 1;
    }
    asked
}

/// The lines a run tells under --diagnostics=info, its answer being
/// the scan's.
fn told(dir: &Path, target: &str, q: &str) -> Vec<String> {
    let (ok, plan, told) = run(dir, &["--diagnostics=info", q, target]);
    assert!(ok, "{q}: {told}");
    let (ok, scan, _) = run(dir, &["--no-pushdown", q, target]);
    assert!(ok, "{q}");
    assert_eq!(plan, scan, "{q}");
    told.lines().map(str::to_string).collect()
}

#[test]
fn sqlite_answers_a_compared_reference_as_the_scan() {
    let dir = sqlite_fixture("sqlite-grid");
    let rests = [" | ::id", " @| count", "", " | ::pages @| max"];
    assert_eq!(the_conditions_answer_alike(&dir, "lib.db", &rests), 107);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duckdb_answers_a_compared_reference_as_the_scan() {
    let dir = duckdb_fixture("duckdb-grid");
    // (a run on DuckDB opens the file twice: the grid is the smaller)
    assert_eq!(
        the_conditions_answer_alike(&dir, "lib.duckdb", &[" | ::id", ""]),
        55
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sqlite_is_sent_the_semi_join() {
    let dir = sqlite_fixture("sqlite-sent");
    for (q, lines) in SQLITE_TOLD {
        assert_eq!(told(&dir, "lib.db", q), *lines, "{q}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duckdb_is_sent_the_semi_join() {
    let dir = duckdb_fixture("duckdb-sent");
    for (q, lines) in DUCKDB_TOLD {
        assert_eq!(told(&dir, "lib.duckdb", q), *lines, "{q}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What SQLite's run tells: the whole plan with the semi-join in
/// it, a negated ordering as the negation outside the EXISTS, the
/// prefilter of a query that answers rows, two references under
/// two names, a table that refers to itself; and, left to the
/// engine, a reference by a text key, whose line names the column,
/// and two references in one comparison, whose line says what a plan
/// does follow.
const SQLITE_TOLD: &[(&str, &[&str])] = &[
    (
        "/books/*[::author_id-->::name = \"Tolstoy\"] | ::id",
        &[
            "info PUSHED (query): pushdown: SELECT books.id FROM books WHERE EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND quarb_r1.name = 'Tolstoy') ORDER BY books.id",
        ],
    ),
    (
        "/books/*[::editor_id-->::born !> 1800] @| count",
        &[
            "info PUSHED (query): pushdown: SELECT COUNT(*) FROM books WHERE (CASE WHEN EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.editor_id AND quarb_r1.born > 1800) THEN 0 ELSE 1 END = 1)",
        ],
    ),
    (
        "/books/*[::author_id-->::name != \"Twain\"]",
        &[
            "info PUSHED (prefilter): partial pushdown: WHERE EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND (quarb_r1.name <> 'Twain' OR quarb_r1.name IS NULL)) on books; the rest scans the filtered set",
        ],
    ),
    (
        "/books/*[::author_id-->::born > 1800 && ::editor_id-->::born < 1830] | ::title",
        &[
            "info PUSHED (query): pushdown: SELECT books.title FROM books WHERE (EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND quarb_r1.born > 1800) AND EXISTS (SELECT 1 FROM authors quarb_r2 WHERE quarb_r2.id = books.editor_id AND quarb_r2.born < 1830)) ORDER BY books.id",
        ],
    ),
    (
        "/staff/*[::boss-->::name = \"ada\"] | ::name",
        &[
            "info PUSHED (query): pushdown: SELECT staff.name FROM staff WHERE EXISTS (SELECT 1 FROM staff quarb_r1 WHERE quarb_r1.id = staff.boss AND quarb_r1.name = 'ada') ORDER BY staff.id",
        ],
    ),
    (
        "/books/*[::code-->::name = \"Twain\"] | ::id",
        &[
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution by code of books, for which the plan has no single key of numbers declared in the database's catalog — spell the join with '<=>' to export it; scanning. Spell it another way: qua man RESOLUTION_NOT_PUSHED",
        ],
    ),
    (
        "/books/*[::author_id-->::name = ::editor_id-->::name] | ::id",
        &[
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution outside what a plan follows, which is one reference of one step, compared in a condition of the query's own table (a chain, a condition on the step, arithmetic over it and two references in one comparison stay with the engine) — spell the join with '<=>' to export it; scanning. Spell it another way: qua man RESOLUTION_NOT_PUSHED",
        ],
    ),
];

/// What DuckDB's run tells.
const DUCKDB_TOLD: &[(&str, &[&str])] = &[
    (
        "/books/*[::author_id-->::name = \"Tolstoy\"] | ::id",
        &[
            "info PUSHED (query): pushdown: SELECT books.id FROM books WHERE EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND quarb_r1.name = 'Tolstoy') ORDER BY \"books\".\"id\"",
        ],
    ),
    (
        "/books/*[::editor_id-->::born !> 1800] @| count",
        &[
            "info PUSHED (query): pushdown: SELECT COUNT(*) FROM books WHERE (CASE WHEN EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.editor_id AND quarb_r1.born > 1800) THEN 0 ELSE 1 END = 1)",
        ],
    ),
    (
        "/books/*[::author_id-->::name != \"Twain\"]",
        &[
            "info PUSHED (prefilter): partial pushdown: WHERE EXISTS (SELECT 1 FROM authors quarb_r1 WHERE quarb_r1.id = books.author_id AND (quarb_r1.name <> 'Twain' OR quarb_r1.name IS NULL)) on books; the rest scans the filtered set",
        ],
    ),
];
