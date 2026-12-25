//! A plan answers what the scan answers (the review of 2026-11-23,
//! the adapters' findings B1 to B6 and R1). Each query runs twice over one
//! SQLite file, planned and with `--no-pushdown`, and the two must
//! agree; the queries are the review's, where the plan answered
//! other rows, other values or another shape than the scan.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-pdreview-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, qty INTEGER,
           price REAL, owner_id INTEGER, grp TEXT, flag BOOLEAN, d DATE);
         INSERT INTO items VALUES
           (1, 'alpha', 10, 1.5, 1, 'a', 1, '2026-01-02'),
           (2, 'beta', NULL, 2.5, 2, 'b', 0, '2026-01-03'),
           (3, 'gamma', 0, NULL, NULL, 'a', NULL, NULL),
           (4, 'delta', 5, 0.1, 1, NULL, 1, '2025-12-31'),
           (5, 'epsilon', 3, 0.2, 3, 'b', 0, '2026-01-02'),
           (6, 'zeta', -2, 0.3, 9, 'a', 1, 'x'),
           (7, 'eta', 7, 0.7, 2, NULL, 1, '2026-01-02'),
           (8, 'theta', 10, 0.1, 2, 'c', 1, '2026-01-02');
         -- a column of numeric affinity that holds texts
         CREATE TABLE loose (id INTEGER PRIMARY KEY, qty INTEGER);
         INSERT INTO loose VALUES (1, 10), (2, 'abc'), (3, 1), (4, ''), (5, 5);
         -- a rowid table whose primary key is a text: the whole read
         -- goes by the rowid, not by the key
         CREATE TABLE ports (code TEXT PRIMARY KEY, city TEXT);
         INSERT INTO ports VALUES
           ('TRS', 'Trieste'), ('ATH', 'Athens'), ('NAP', 'Naples'), ('ALX', 'Alexandria');",
    )
    .unwrap();
    dir
}

/// Whether the run succeeded, stdout, and stderr.
fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

/// The planned answer, which must be the scan's; and whether the
/// plan was pushed.
fn agreed(dir: &Path, query: &str) -> (String, bool) {
    let (ok, planned, err) = run(dir, &["--diagnostics=info", query, "t.db"]);
    assert!(ok, "{query}: {err}");
    let (ok, scanned, e) = run(dir, &["--no-pushdown", query, "t.db"]);
    assert!(ok, "{query}: {e}");
    assert_eq!(planned, scanned, "{query}\n{err}");
    (planned, err.contains("info PUSHED (query)"))
}

/// A reducer, a record or an expression after a reduction is the
/// engine's: a plan reduces once, and the thread stands on no row
/// after it. `count` replaced the reduction before it in the
/// statement, and a record of the rows' columns selected every row.
#[test]
fn nothing_is_planned_over_a_reduced_context() {
    let d = fixture("reduced");
    for (q, answer) in [
        ("/items/* | .g(::owner_id) @|{.g} count @| count", "5"),
        ("/items/*::qty @| sum @| count", "1"),
        ("/items/* @| count @| count", "1"),
        ("/items/* @| count | %(n = ::name)", "%(n = null)"),
    ] {
        let (out, pushed) = agreed(&d, q);
        assert_eq!(out, answer, "{q}");
        assert!(!pushed, "{q}");
    }
    // the reductions themselves are still the database's
    for q in [
        "/items/* @| count",
        "/items/*::qty @| sum",
        "/items/*::qty @| max",
    ] {
        assert!(agreed(&d, q).1, "{q}");
    }
}

/// An expression after a projection or a record is the thread's
/// value: what stood in the select list before it is replaced. The
/// plan answered the names for `::name | ::qty`, and the records for
/// `%(n = ::name) | ::qty`; a count over records answered a record.
#[test]
fn an_expression_replaces_what_was_selected() {
    let d = fixture("replaced");
    let quantities = "10\nnull\n0\n5\n3\n-2\n7\n10";
    assert_eq!(agreed(&d, "/items/*::name | ::qty").0, quantities);
    assert_eq!(agreed(&d, "/items/* | %(n = ::name) | ::qty").0, quantities);
    assert_eq!(agreed(&d, "/items/* | %(n = ::name) @| count").0, "8");
}

/// HAVING is built from the aggregate and the key themselves. A
/// second filter joins the first; the fold's regula is the key and
/// not the aggregate; `!=` keeps the group whose aggregate is null,
/// as the engine does; a null, a boolean or a column on the right is
/// the engine's to compare; and the statement needs no `| %.` after
/// it to be whole.
#[test]
fn having_compares_what_the_query_names() {
    let d = fixture("having");
    let fold = "/items/* | .g(::owner_id) @|{.g} count | .n";
    for tail in [
        "@| [$_ > 1] @| [$_ < 3] | %.",
        "@| [$.g > 1] | %.",
        "@| [$_ > 1] | %.",
        "@| [$.n > 1] | %.",
        "@| [$_ = true] | %.",
        "@| [$_ > ::qty] | %.",
        "@| [$_ = null] | %.",
    ] {
        agreed(&d, &format!("{fold} {tail}"));
    }
    agreed(
        &d,
        "/items/*::price | .g(::owner_id) @|{.g} sum | .n @| [$_ != 0.2] | %.",
    );
    // the plain forms are still the database's, the unrecorded one
    // too (its statement held a placeholder, and was sent)
    for q in [
        format!("{fold} @| [$_ > 1] | %."),
        format!("{fold} @| [$.g > 1] | %."),
        "/items/* | .g(::owner_id) @|{.g} count @| [$_ > 1]".to_string(),
    ] {
        assert!(agreed(&d, &q).1, "{q}");
    }
}

/// A boolean against a column is the engine's to compare: to the
/// engine a number never equals a boolean, and a database reads
/// `true` as 1.
#[test]
fn a_boolean_is_not_planned_against_a_column() {
    let d = fixture("boolean");
    for (q, answer) in [
        ("/items/*[::flag = true]::id", ""),
        ("/items/*[::flag != true]::id", "1\n2\n3\n4\n5\n6\n7\n8"),
        ("/items/*[::qty = false]::id", ""),
    ] {
        let (out, pushed) = agreed(&d, q);
        assert_eq!(out, answer, "{q}");
        assert!(!pushed, "{q}");
    }
    assert!(agreed(&d, "/items/*[::qty = 10]::name").1);
}

/// A column of numeric affinity is numeric to a plan only where the
/// table holds no text in it: SQLite keeps a text it cannot convert,
/// and orders every text above every number. A column that holds
/// none is still planned.
#[test]
fn a_numeric_affinity_is_checked_against_the_table() {
    let d = fixture("affinity");
    for q in [
        "/loose/*[::qty > 2]::id",
        "/loose/*::qty @| max",
        "/items/*[::d > 2025]::id",
    ] {
        let (_, pushed) = agreed(&d, q);
        assert!(!pushed, "{q}");
    }
    assert_eq!(agreed(&d, "/loose/*[::qty > 2]::id").0, "1\n5");
    for q in ["/items/*[::qty > 2]::id", "/items/*[::price > 0.2]::name"] {
        assert!(agreed(&d, q).1, "{q}");
    }
}

/// A plan orders a table by the key its whole read goes by: the
/// rowid of every table that has one. On a rowid table whose primary
/// key is a text the plan went by the key, and a planned cut
/// answered other rows than the scan's.
#[test]
fn a_plans_order_is_the_whole_reads() {
    let d = fixture("order");
    assert_eq!(agreed(&d, "/ports/* @| [..2] | ::code").0, "TRS\nATH");
    assert_eq!(
        agreed(&d, "/ports/* @| reverse @| [..2] | ::code").0,
        "ALX\nNAP"
    );
    assert_eq!(agreed(&d, "/ports/*::code").0, "TRS\nATH\nNAP\nALX");
    assert!(agreed(&d, "/ports/* @| [..2] | ::code").1);
}

/// A command is planned where the thread holds what it takes, and
/// nowhere else (the review's adapters R1: the exporter's pipeline is
/// a state machine over what stands in the thread). Each of these
/// was written into the statement in a state it had no plan for, and
/// the plan answered otherwise than the scan: a reducer after a
/// record reduced the column read before the record; a fold by a key
/// after a reducer grouped the rows again; a reducer on the plain
/// pipe after a fold answered the fold's own value; and after `%.` a
/// filter on `$_` compared the aggregate where the topic is the
/// record, and a push renamed the aggregate where it holds the
/// record. A second name pushed after a fold is a second field of the
/// record, which the statement has no place for.
#[test]
fn a_command_is_planned_where_the_thread_holds_what_it_takes() {
    let d = fixture("shapes");
    let fold = "/items/* | .g(::owner_id) @|{.g} count";
    for (q, answer) in [
        // (the record of the sums, a column with no number null: the
        // threads' records reduce column by column since the ruling
        // of 2026-11-29; the reduction answered null)
        (
            "/items/* | ::qty | %(n = ::name) @| sum".to_string(),
            "%(n = null)",
        ),
        (
            "/items/* | ::qty | %(n = ::name) @| count(--values)".to_string(),
            "8",
        ),
        (
            "/items/* @| count | .g(::owner_id) @|{.g} count".to_string(),
            "1",
        ),
        (
            "/items/* | .g(::owner_id) @| count @|{.g} count".to_string(),
            "1",
        ),
        (format!("{fold} | count"), "1\n1\n1\n1\n1"),
        (format!("{fold} | .n | %. | [$_ > 1]"), ""),
        (
            format!("{fold} | .n | %. | .m | %."),
            "%(g = 1; n = 2; m = %(g = 1; n = 2))\n\
             %(g = 2; n = 3; m = %(g = 2; n = 3))\n\
             %(g = null; n = 1; m = %(g = null; n = 1))\n\
             %(g = 3; n = 1; m = %(g = 3; n = 1))\n\
             %(g = 9; n = 1; m = %(g = 9; n = 1))",
        ),
        (
            format!("{fold} | .n | .m | %."),
            "%(g = 1; n = 2; m = 2)\n%(g = 2; n = 3; m = 3)\n%(g = null; n = 1; m = 1)\n\
             %(g = 3; n = 1; m = 1)\n%(g = 9; n = 1; m = 1)",
        ),
    ] {
        let (out, pushed) = agreed(&d, &q);
        assert_eq!(out, answer, "{q}");
        assert!(!pushed, "{q}");
    }
    // what the statement does say is still the database's: the fold
    // and its record, a filter after the record on the name the
    // aggregate was pushed under, the same name pushed again, and a
    // push that nothing reads, after a reducer or after the record
    for q in [
        fold.to_string(),
        format!("{fold} | .n | %."),
        format!("{fold} | .n | %. | [$.n > 1]"),
        format!("{fold} | .n | .n | %."),
        format!("{fold} | .n | %. | .m"),
        "/items/* @| count | .g(::owner_id)".to_string(),
        "/items/* | %(n = ::name) @| count".to_string(),
    ] {
        assert!(agreed(&d, &q).1, "{q}");
    }
}

/// A prefilter fetches the rows its conditions keep, and the query
/// runs over them: it is the scan's only where nothing the query
/// reads tells of the rows left out (the review of 2026-12-17,
/// bridges B-P6). Each of these read the filtered table a second
/// way, and answered among the four rows fetched where the scan
/// answers among the eight.
#[test]
fn a_prefilter_does_not_show_in_what_is_answered() {
    let d = fixture("prefilter");
    for q in [
        "/items/*[::qty > 4] | :index",
        "/items/*[::qty > 4] | :n-siblings",
        "/items/*[::qty > 4] | :is-first-child",
        "/items/*[::qty > 4] | :index-path",
        "/items/*[::qty > 4][:index = 4]::name",
        "/items/*[::qty > 4]/name | :parent-index",
        "/items/*[::qty > 4] | .r | %(::id; i = $.r:index)",
        "/items/*[::qty > 4] | %(::id; sib = (\\/* @| count))",
        "/items/*[::qty > 4] | ::id | [(>>* @| count) > 3]",
        "/items/*[::qty > 4] | %(::id; all = (*//name @| count))",
        "/items/*[::qty > 4] | %(::id; all = (^/*/* @| count))",
        "/items/*[::qty > 4] | %(::id; all = (^//name @| count))",
        "/items/*[::qty > 4] | %(::id; all = (^/(items || loose)/* @| count))",
        // a thread that stands on no node reads from the root
        "/items/*[::qty > 4] @| count | %(c = $_; all = (/*/* @| count))",
    ] {
        let (answer, _) = agreed(&d, q);
        assert!(!answer.is_empty(), "{q}");
        let (_, _, err) = run(&d, &["--diagnostics=info", q, "t.db"]);
        assert!(!err.contains("info PUSHED (prefilter)"), "{q}\n{err}");
    }
    // the rows' own content is fetched ahead as it was
    for q in [
        "/items/*[::qty > 4] | :name",
        "/items/*[::qty > 4] | %(::id; ports = (^/ports/* @| count))",
        "/items/*[::qty > 4] | %(::id; n = (/name::))",
    ] {
        let (answer, _) = agreed(&d, q);
        assert!(!answer.is_empty(), "{q}");
        let (_, _, err) = run(&d, &["--diagnostics=info", q, "t.db"]);
        assert!(err.contains("info PUSHED (prefilter)"), "{q}\n{err}");
    }
}

/// A trait is a filter on its step, and a plan has no word for one
/// (the review of 2026-12-17, bridges B-P5): the count was the
/// table's, 8, where no row holds the trait.
#[test]
fn a_trait_on_a_step_is_not_planned() {
    let d = fixture("trait");
    for (q, answer) in [
        ("/items/*<nosuch> @| count", "0"),
        ("/items<nosuch>/* @| count", "0"),
        ("/items<nosuch>/*[::id < 3]::id", ""),
        ("/items/*<row> @| count", "8"),
    ] {
        assert_eq!(agreed(&d, q), (answer.to_string(), false), "{q}");
    }
}

/// A name is the scan's exactly (the review of 2026-12-17, bridges
/// B-P2). SQLite finds a table and a column whatever the case of the
/// name, `rowid` and `oid` on any table that has a rowid, and its own
/// catalog by a name the arbor does not list. A plan over such a
/// name answered the database's reading, where the scan finds no
/// such table and no such property.
#[test]
fn a_plan_meets_a_name_as_the_scan_does() {
    let d = fixture("names");
    for q in [
        "/items/*[::QTY = 10]::id",
        "/items/* @| [..2] | %(::ID; ::qty)",
        "/items/* | ::QTY @| max",
        "/items/* @| sort_by(::QTY) @| [..2] | ::id",
        "/items/* | ::QTY @| count",
        "/items/* | ::rowid",
        "/items/* @| [..2] | ::oid",
        "/items/* | ::current_timestamp",
        "/ITEMS/* @| count",
        "/ITEMS/*[::qty > 4]::id",
        "/sqlite_master/* | ::name",
    ] {
        let (_, pushed) = agreed(&d, q);
        assert!(!pushed, "{q}");
        // nor is a prefilter fetched by such a name
        let (_, _, err) = run(&d, &["--diagnostics=info", q, "t.db"]);
        assert!(!err.contains("info PUSHED"), "{q}\n{err}");
    }
    assert_eq!(agreed(&d, "/ITEMS/* @| count").0, "0");
    assert_eq!(agreed(&d, "/items/*[::QTY = 10]::id").0, "");
    // the name the count did not read is told, as the scan tells it
    let (_, counted, err) = run(&d, &["/items/* | ::QTY @| count", "t.db"]);
    assert_eq!(counted, "8");
    assert!(err.contains("UNKNOWN_PROPERTY"), "{err}");
    // the names as the catalog has them are planned as they were
    for (q, answer) in [
        ("/items/*[::qty = 10]::id", "1\n8"),
        ("/items/* @| count", "8"),
        ("/items/* | ::qty @| max", "10"),
    ] {
        assert_eq!(agreed(&d, q), (answer.to_string(), true), "{q}");
    }
}

/// A column under a word the database reads as a value with no
/// parentheses (the review of 2026-12-17, bridges B-P1). A plan
/// wrote the column bare, `SELECT current_date FROM log`, and
/// SQLite answered today's date for every row. Each column of a
/// plan's one table is written under the table's name now
/// (`log.current_date`), in a statement and in a prefilter's
/// condition, and the word is the column.
#[test]
fn a_column_named_as_a_value_of_the_database_is_the_column() {
    let d = fixture("values");
    rusqlite::Connection::open(d.join("t.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE log (id INTEGER PRIMARY KEY, \"current_date\" TEXT,
               \"current_time\" TEXT, \"current_timestamp\" TEXT, qty INTEGER);
             INSERT INTO log VALUES
               (1, '1321-09-14', 'noon', 'x', 3), (2, '1832-03-22', 'dusk', 'y', 5);",
        )
        .unwrap();
    for (q, answer) in [
        ("/log/* | ::current_date", "1321-09-14\n1832-03-22"),
        ("/log/*[::current_date = \"1321-09-14\"]::id", "1"),
        (
            "/log/* | %(::id; ::current_time)",
            "%(id = 1; current_time = \"noon\")\n%(id = 2; current_time = \"dusk\")",
        ),
        ("/log/*[::current_timestamp = \"y\"]::qty @| sum", "5"),
    ] {
        assert_eq!(agreed(&d, q), (answer.to_string(), true), "{q}");
    }
    // the statement, and the prefilter's condition
    let (_, _, err) = run(
        &d,
        &["--diagnostics=info", "/log/* | ::current_date", "t.db"],
    );
    assert!(err.contains("SELECT log.current_date FROM log"), "{err}");
    let q = "/log/*[::current_date = \"1321-09-14\"] | :name";
    assert_eq!(agreed(&d, q).0, "1");
    let (_, _, err) = run(&d, &["--diagnostics=info", q, "t.db"]);
    assert!(
        err.contains("partial pushdown: WHERE log.current_date = '1321-09-14' on log"),
        "{err}"
    );
}

/// The door is asked whether any row has a JSON key before a
/// prefilter with a condition on it runs, since a key no row has is
/// the run's to tell (UNKNOWN_PROPERTY) and a prefilter reads no row
/// that lacks it. The question wrote its table bare, `SELECT 1 FROM
/// order WHERE …`, a statement SQLite refuses for a table named by
/// one of its own words, and the refusal was taken for a yes: the
/// prefilter ran and the name was told nowhere. The question writes
/// the table as the fetch does now (the review of 2026-12-17, fix
/// F18).
#[test]
fn a_json_key_is_asked_of_a_table_named_by_a_word_of_the_database() {
    let d = fixture("keyword-table");
    rusqlite::Connection::open(d.join("t.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE \"order\" (id INTEGER PRIMARY KEY, n INTEGER, payload JSON);
             INSERT INTO \"order\" VALUES
               (1, 1, '{\"city\":\"Troy\"}'), (2, 5, '{\"city\":\"Argos\"}'),
               (3, 9, '{\"city\":\"Troy\"}');",
        )
        .unwrap();
    let nowhere = "warning UNKNOWN_PROPERTY (::town): none of the 3 nodes read has the property \
                   'town'; their properties: city. Spell it another way: qua man \
                   UNKNOWN_PROPERTY";
    let q = "/order/*[/payload::town = \"Troy\"] | :name";
    let planned = run(&d, &[q, "t.db"]);
    assert_eq!(planned, (true, String::new(), nowhere.to_string()));
    assert_eq!(run(&d, &["--no-pushdown", q, "t.db"]), planned);
    let (_, _, said) = run(&d, &["--diagnostics=info", q, "t.db"]);
    assert!(
        said.contains("no row the plan would read has the key 'town' under /payload"),
        "{said}"
    );
    // a key that is there goes ahead of the scan, under the other
    // condition too
    let q = "/order/*[::n > 1][/payload::city = \"Troy\"] | :name";
    assert_eq!(agreed(&d, q).0, "3");
    let (_, _, said) = run(&d, &["--diagnostics=info", q, "t.db"]);
    assert!(
        said.contains("partial pushdown: WHERE \"order\".n > 1 AND")
            && !said.contains("UNKNOWN_PROPERTY"),
        "{said}"
    );
}
