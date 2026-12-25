//! A table without a rowid whose key is of several columns, and a
//! view, are read by every column, in the order declared, and a
//! pushed plan keeps that order. The plan named `rowid` there, a
//! column they lack: SQLite refused the statement ("no such column:
//! legs.rowid") and the run scanned, told as STATEMENT_NOT_PUSHED
//! (the review of 2026-12-17, bridges-sql W-4; lang's finding of
//! 2026-12-19, fix F52).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-norowid-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("sea.db")).unwrap();
    // The rows are written in no order of the key. `back` declares
    // its key in another order than its columns, so the key's own
    // index lists its rows otherwise than the scan reads them.
    db.execute_batch(
        "CREATE TABLE legs (src TEXT, dst TEXT, km INTEGER, PRIMARY KEY (src, dst)) WITHOUT ROWID;
         INSERT INTO legs VALUES
           ('Troy', 'Ismarus', 310), ('Ithaca', 'Pylos', 190), ('Aeaea', 'Ithaca', 980),
           ('Ismarus', 'Aeaea', 1400), ('Aeaea', 'Hades', 700);
         CREATE TABLE back (src TEXT, dst TEXT, km INTEGER, PRIMARY KEY (dst, src)) WITHOUT ROWID;
         INSERT INTO back VALUES
           ('Troy', 'Ismarus', 310), ('Ithaca', 'Pylos', 190), ('Aeaea', 'Ithaca', 980),
           ('Ismarus', 'Aeaea', 1400), ('Aeaea', 'Hades', 700);
         CREATE VIEW far AS SELECT src, dst FROM legs WHERE km > 500;",
    )
    .unwrap();
    dir
}

/// stdout, and what `--diagnostics=info` said on stderr.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .arg("--diagnostics=info")
        .args(args)
        .arg("sea.db")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    (
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        err,
    )
}

/// The plan runs, and answers as the scan does.
#[test]
fn the_plan_orders_by_every_column_as_the_scan_does() {
    let dir = fixture("order");
    for query in [
        "/legs/*::dst",
        "/legs/*[::km > 300]::dst",
        "/back/*::dst",
        "/back/*[::km > 300]::src",
        "/far/*::dst",
    ] {
        let (pushed, err) = qua(&dir, &[query]);
        let (scanned, _) = qua(&dir, &["--no-pushdown", query]);
        assert_eq!(pushed, scanned, "{query}");
        assert!(!err.contains("STATEMENT_NOT_PUSHED"), "{query}: {err}");
        assert!(err.contains("pushdown: SELECT"), "{query}: {err}");
    }
    let (out, err) = qua(&dir, &["/legs/*::dst"]);
    assert_eq!(out, WANT_LEGS);
    assert!(err.contains(WANT_STATEMENT), "{err}");
    // the key's own index would list `back` by `dst` first
    let (out, _) = qua(&dir, &["/back/*::dst"]);
    assert_eq!(out, WANT_LEGS);
    let (out, _) = qua(&dir, &["/far/*::dst"]);
    assert_eq!(out, "Hades\nIthaca\nAeaea");
    let _ = std::fs::remove_dir_all(&dir);
}

const WANT_LEGS: &str = "Hades\nIthaca\nAeaea\nPylos\nIsmarus";
const WANT_STATEMENT: &str =
    "pushdown: SELECT legs.dst FROM legs ORDER BY legs.\"src\", legs.\"dst\", legs.\"km\"";

/// Groups come by the first row of each, which a key of several
/// columns does not name in one column: the plan is declined, and
/// the scan answers.
#[test]
fn a_grouped_plan_is_left_to_the_scan() {
    let dir = fixture("groups");
    let query = "/legs/* @|{.::src} %($.src; n = count)";
    let (pushed, _) = qua(&dir, &[query]);
    let (scanned, _) = qua(&dir, &["--no-pushdown", query]);
    assert_eq!(pushed, scanned);
    assert_eq!(pushed, WANT_GROUPS);
    let _ = std::fs::remove_dir_all(&dir);
}

const WANT_GROUPS: &str = "%(src = \"Aeaea\"; n = 2)\n\
     %(src = \"Ismarus\"; n = 1)\n\
     %(src = \"Ithaca\"; n = 1)\n\
     %(src = \"Troy\"; n = 1)";
