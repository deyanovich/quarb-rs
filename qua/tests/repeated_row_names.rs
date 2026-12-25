//! Two rows of a table under one name are told apart by their
//! ordinal (spec: Data Provenance, a node's path writes its name
//! "with its ordinal among the siblings of that name wherever the
//! name repeats", and the source and the path "name one node"; the
//! review of 2026-12-17, bridges-sql B-R1).
//!
//! A table's rows are named by their key, which does not repeat. Two
//! cases repeat a name all the same: a view of one column, which
//! names its rows by that column, and a NULL in a declared key that
//! is no row id, which SQLite permits in any number of rows. Two
//! rows answered one path there (`/v2/a` twice), the NULL rows one
//! identifier (`nk/""`), and the step `/nk/""` found neither where
//! its count found both.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the spec's sentences before it was kept.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-row-names-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("e.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, g TEXT);
         INSERT INTO t VALUES (1, 'a'), (2, 'a'), (3, 'b'), (4, 'b');
         CREATE VIEW v2 AS SELECT g FROM t;
         CREATE TABLE nk (k TEXT PRIMARY KEY, v INTEGER);
         INSERT INTO nk VALUES (NULL, 1), (NULL, 2), ('a', 3);
         CREATE TABLE nk2 (k TEXT PRIMARY KEY, v INTEGER);
         INSERT INTO nk2 VALUES (NULL, 1), (NULL, 2), ('', 3), ('a', 4);",
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// A view of one column names its rows by that column: the rows of
/// one name take their ordinals in a path, by the step and by the
/// listing, pushed or scanned.
#[test]
fn a_views_rows_of_one_name_are_told_apart() {
    let d = fixture("a-views-rows-of-one-name-are-told-apart");
    held(&d, &["/v2/a | :path", "e.db"], WANT_VIEW_STEP, "", true);
    held(&d, &["/v2/* | :path", "e.db"], WANT_VIEW_LISTING, "", true);
    held(
        &d,
        &["--no-pushdown", "/v2/* | :path", "e.db"],
        WANT_VIEW_LISTING,
        "",
        true,
    );
    // the path a row answers finds the row again
    held(&d, &["/v2/a[2] | :path", "e.db"], "/v2/a[2]", "", true);
    // a table whose keys do not repeat is not listed for a path
    held(&d, &["/t/2 | :path", "e.db"], "/t/2", "", true);
    held(
        &d,
        &["/t/* | :path", "e.db"],
        "/t/1\n/t/2\n/t/3\n/t/4",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A NULL in a declared key: the rows are told apart in their paths,
/// a key that holds a NULL identifies no row, and the step by the
/// empty name finds what its count finds.
#[test]
fn rows_whose_key_is_null() {
    let d = fixture("rows-whose-key-is-null");
    held(
        &d,
        &["/nk/* | %(p = :path; d = :dpid; ::v)", "e.db"],
        WANT_NULL_KEYS,
        "",
        true,
    );
    held(&d, &["/nk/\"\" | ::v", "e.db"], "1\n2", "", true);
    held(&d, &["/nk/\"\" @| count", "e.db"], "2", "", true);
    held(&d, &["/nk/\"\"[2] | ::v", "e.db"], "2", "", true);
    held(
        &d,
        &["/nk/a | %(p = :path; d = :dpid)", "e.db"],
        WANT_KEYED,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A row whose key is the empty text beside the rows whose key is
/// NULL (lang's case of 2026-12-19): it shares their name, takes its
/// ordinal among the three, and keeps its identifier, since its key
/// does identify it.
#[test]
fn an_empty_key_beside_null_keys() {
    let d = fixture("an-empty-key-beside-null-keys");
    held(
        &d,
        &["/nk2/* | %(p = :path; d = :dpid; ::v)", "e.db"],
        WANT_EMPTY_KEY,
        "",
        true,
    );
    held(&d, &["/nk2/\"\" | ::v", "e.db"], "1\n2\n3", "", true);
    held(
        &d,
        &["/nk2/\"\"[3] | %(d = :dpid; ::v)", "e.db"],
        r#"%(d = "nk2/\"\""; v = 3)"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_EMPTY_KEY: &str = r#"%(p = "/nk2/\"\"[1]"; d = null; v = 1)
%(p = "/nk2/\"\"[2]"; d = null; v = 2)
%(p = "/nk2/\"\"[3]"; d = "nk2/\"\""; v = 3)
%(p = "/nk2/a"; d = "nk2/a"; v = 4)"#;
const WANT_VIEW_STEP: &str = "/v2/a[1]\n/v2/a[2]";
const WANT_VIEW_LISTING: &str = "/v2/a[1]\n/v2/a[2]\n/v2/b[1]\n/v2/b[2]";
const WANT_NULL_KEYS: &str = r#"%(p = "/nk/\"\"[1]"; d = null; v = 1)
%(p = "/nk/\"\"[2]"; d = null; v = 2)
%(p = "/nk/a"; d = "nk/a"; v = 3)"#;
const WANT_KEYED: &str = r#"%(p = "/nk/a"; d = "nk/a")"#;
