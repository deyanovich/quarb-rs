//! A whole number past 2^53 beside a float, on SQLite (the review of
//! 2026-12-17, bridges-sql B-P3, its second half). The engine
//! compares a whole number with a float as two floats, which is the
//! specification's rule, and SQLite compares the two exactly, so a
//! plan and the scan answered other rows: over `r`
//! 9007199254740992.0 the scan finds `[::r = 9007199254740993]` and
//! the plan found nothing, and over `n` 9007199254740993 beside it
//! the plan found `[::n > ::r]` where the scan finds `[::n = ::r]`.
//!
//! A whole literal that no float holds is written for both kinds of
//! value and stays a plan. A pair of a whole column and a float
//! column is left to the scan, with its reason, where the whole
//! column holds a number past 2^53: up to there a whole number is a
//! float exactly, and the pair is the plan's.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-whole-float-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("e.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, n INTEGER, r REAL, m INTEGER);
         INSERT INTO t VALUES (1, 5, 1.5, 5), (2, 2, 2.0, 3), (3, 10, 9.5, 10),
                              (7, 9223372036854775807, 1.0, 7),
                              (11, 9007199254740993, 9007199254740992.0, 9007199254740993),
                              (12, 9007199254740992, 9007199254740992.0, 1),
                              (9007199254740993, 1, 1.0, 1);
         CREATE TABLE s (id INTEGER PRIMARY KEY, n INTEGER, r REAL);
         INSERT INTO s VALUES (1, 5, 1.5), (2, 2, 2.0), (3, 9, 9.5);",
    )
    .unwrap();
    dir
}

/// The answer on one line and what the run said beside it.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(args)
        .arg("e.db")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        err,
    )
}

#[test]
fn a_plan_answers_what_the_scan_answers() {
    let d = fixture("same");
    for (query, answer) in [
        ("/t/*[::r = 9007199254740993]::id", "11 12"),
        ("/t/*[::n = 9007199254740993]::id", "11"),
        (
            "/t/*[::r < 9007199254740993]::id",
            "1 2 3 7 9007199254740993",
        ),
        (
            "/t/*[::r != 9007199254740993]::id",
            "1 2 3 7 9007199254740993",
        ),
        (
            "/t/*[9007199254740993 > ::r]::id",
            "1 2 3 7 9007199254740993",
        ),
        ("/t/*[::n > ::r]::id", "1 3 7"),
        ("/t/*[::n = ::r]::id", "2 11 12 9007199254740993"),
        ("/t/*[::n + 1 > ::r]::id", "1 2 3 7 11 9007199254740993"),
        ("/t/*[::n = ::m]::id", "1 3 11 9007199254740993"),
        ("/t/*[::id = 9007199254740993]::n", "1"),
    ] {
        assert_eq!(qua(&d, &[query]).0, answer, "{query}");
        assert_eq!(
            qua(&d, &["--no-pushdown", query]).0,
            answer,
            "scanned: {query}"
        );
    }
}

#[test]
fn the_literal_stays_a_plan_and_the_pair_is_left_to_the_scan() {
    let d = fixture("account");
    // the literal, written for both kinds of value
    let (_, said) = qua(&d, &["--info", "/t/*[::r = 9007199254740993]::id"]);
    assert_eq!(
        said,
        "info PUSHED (query): pushdown: SELECT t.id FROM t WHERE ((typeof(t.r) <> 'real' AND \
         t.r = 9007199254740993) OR (typeof(t.r) = 'real' AND t.r = 9007199254740992.0)) \
         ORDER BY t.id"
    );
    // a pair of one kind is a plan as it was
    let (_, said) = qua(&d, &["--info", "/t/*[::n = ::m]::id"]);
    assert_eq!(
        said,
        "info PUSHED (query): pushdown: SELECT t.id FROM t WHERE (t.n = t.m OR (t.n IS NULL \
         AND t.m IS NULL)) ORDER BY t.id"
    );
    // a pair of the two kinds is a plan while the whole column
    // holds no number past 2^53
    let (answer, said) = qua(&d, &["--info", "/s/*[::n > ::r]::id"]);
    assert_eq!(answer, "1");
    assert_eq!(
        said,
        "info PUSHED (query): pushdown: SELECT s.id FROM s WHERE s.n > s.r ORDER BY s.id"
    );
    // and the scan's where it holds one, and says why
    let why = |site: &str| {
        format!(
            "info TYPE_NOT_PUSHED ({site}): a comparison of n, a whole column that holds a \
             number past 2^53, with r, a float column: SQLite compares a whole number with a \
             float exactly, the engine as two floats; scanning"
        )
    };
    let (_, said) = qua(&d, &["--info", "/t/*[::n > ::r]::id"]);
    assert_eq!(said, format!("{}\n{}", why("query"), why("prefilter")));
}
