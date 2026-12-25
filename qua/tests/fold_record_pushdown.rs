//! The fold's record is a plan's: `@|{.k} %($.k; n = count)`, the
//! form the count by group is written in since 0.75, is the GROUP BY
//! that `@|{.k} count | .n | %.` is. (It stood wholly with the
//! engine, a scan of the table: about 7 s over a million rows where
//! the old spelling's plan takes 0.4 s.) The fields a plan answers
//! are the fold's own key read back and `count`, or `sum`, `mean`,
//! `min`, `max` of one column, `sum(--of=::col)`; any other field
//! leaves the whole record with the engine, and the note names it.
//! Every query here is run planned and with --no-pushdown, and the
//! two answers held equal.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-foldrec-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, order_id INTEGER, product TEXT,
           qty INTEGER, unit_price REAL);
         INSERT INTO items VALUES (1, 10, 'pen', 2, 1.5), (2, 11, 'ink', 1, 4.0),
           (3, 10, 'pad', 3, 2.0), (4, 12, 'pen', 5, 1.5), (5, 11, 'pad', 1, 2.0),
           (6, 10, 'ink', 1, 4.0);",
    )
    .unwrap();
    dir
}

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
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

/// The planned answer, which must be the scan's, and the plan's
/// notes.
fn agreed(dir: &Path, query: &str) -> (String, String) {
    let (ok, planned, notes) = run(dir, &["--diagnostics=info", query, "t.db"]);
    assert!(ok, "{query}: {notes}");
    let (ok, scanned, e) = run(dir, &["--no-pushdown", query, "t.db"]);
    assert!(ok, "{query}: {e}");
    assert_eq!(planned, scanned, "{query}\n{notes}");
    (planned, notes)
}

/// What a pushed plan keyed by a text column says beside its
/// statement (the user's ruling of 2026-11-29, relayed by lang:
/// push, and say so): the scan tells where the texts a command tells
/// apart write numbers, and a statement reads no value to judge.
fn keyed_by_text(column: &str) -> String {
    format!(
        "info PUSHED (query): the plan is keyed by {column}, which is no numeric column, and \
         reads no value: where its texts write numbers the scan says so (NUMBERS_AS_TEXT) \
         and a plan cannot; '--no-pushdown' scans"
    )
}

#[test]
fn the_folds_record_is_one_statement() {
    let d = fixture("pushed");
    // the count by group, in the long push and the property push
    for q in [
        "/items/* | .order_id(::order_id) @|{.order_id} %($.order_id; n = count)",
        "/items/* | .::order_id @|{.order_id} %($.order_id; n = count)",
    ] {
        let (out, notes) = agreed(&d, q);
        assert_eq!(
            out, "%(order_id = 10; n = 3) %(order_id = 11; n = 2) %(order_id = 12; n = 1)",
            "{q}"
        );
        assert_eq!(
            notes,
            "info PUSHED (query): pushdown: SELECT items.order_id, COUNT(*) AS n FROM items GROUP \
             BY items.order_id ORDER BY MIN(items.id)",
            "{q}"
        );
    }
    // the statement of the old spelling, word for word
    let (_, old) = agreed(&d, "/items/* | .::order_id @|{.order_id} count | .n | %.");
    assert_eq!(
        old,
        "info PUSHED (query): pushdown: SELECT items.order_id, COUNT(*) AS n FROM items GROUP BY \
         items.order_id ORDER BY MIN(items.id)"
    );
    // several reducers, each of one column
    let (out, notes) = agreed(
        &d,
        "/items/* | .::order_id @|{.order_id} %($.order_id; n = count; total = sum(--of=::qty); \
         dear = max(--of=::unit_price); avg = mean(--of=::qty); low = min(--of=::qty))",
    );
    assert_eq!(
        out,
        "%(order_id = 10; n = 3; total = 6; dear = 4.0; avg = 2.0; low = 1) \
         %(order_id = 11; n = 2; total = 2; dear = 4.0; avg = 1.0; low = 1) \
         %(order_id = 12; n = 1; total = 5; dear = 1.5; avg = 5.0; low = 5)"
    );
    assert_eq!(
        notes,
        "info PUSHED (query): pushdown: SELECT items.order_id, COUNT(*) AS n, SUM(items.qty) AS total, \
         MAX(items.unit_price) AS dear, AVG(items.qty) AS avg, MIN(items.qty) AS low FROM items GROUP BY \
         items.order_id ORDER BY MIN(items.id)"
    );
    // the key under a name of the record's, the key alone, a
    // reducer alone
    let (out, notes) = agreed(
        &d,
        "/items/* | .o(::order_id) @|{.o} %(of = $.o; n = count)",
    );
    assert_eq!(out, "%(of = 10; n = 3) %(of = 11; n = 2) %(of = 12; n = 1)");
    assert!(
        notes.contains(
            "SELECT items.order_id AS of, COUNT(*) AS n FROM items GROUP BY items.order_id"
        ),
        "{notes}"
    );
    assert!(
        agreed(&d, "/items/* | .::order_id @|{.order_id} %($.order_id)")
            .1
            .contains("info PUSHED (query)")
    );
    assert_eq!(
        agreed(&d, "/items/* | .::order_id @|{.order_id} %(n = count)").0,
        "%(n = 3) %(n = 2) %(n = 1)"
    );
    // the selector's property push is its long form to a plan
    let (out, notes) = agreed(&d, "/items/* @|{.::order_id} %($.order_id; n = count)");
    assert_eq!(
        out,
        "%(order_id = 10; n = 3) %(order_id = 11; n = 2) %(order_id = 12; n = 1)"
    );
    assert_eq!(
        notes,
        "info PUSHED (query): pushdown: SELECT items.order_id, COUNT(*) AS n FROM items GROUP BY \
         items.order_id ORDER BY MIN(items.id)"
    );
}

/// The bare fold that names its column, `@|{.k} sum(--of=::col)`, is
/// the plan the projected `/t/*::col @|{.k} sum` is. (It was left
/// with the engine: "the '--of' option of 'sum'".)
#[test]
fn the_bare_fold_that_names_its_column_is_one_statement() {
    let d = fixture("bare");
    for (reducer, sql, col, out) in [
        ("sum", "SUM", "qty", "6 2 5"),
        ("mean", "AVG", "unit_price", "2.5 3.0 1.5"),
        ("max", "MAX", "qty", "3 1 5"),
        ("min", "MIN", "qty", "1 1 5"),
    ] {
        for key in [
            "@|{.::order_id}",
            "| .::order_id @|{.order_id}",
            "| .o(::order_id) @|{.o}",
        ] {
            let q = format!("/items/* {key} {reducer}(--of=::{col})");
            let (answer, notes) = agreed(&d, &q);
            assert_eq!(answer, out, "{q}");
            assert_eq!(
                notes,
                format!(
                    "info PUSHED (query): pushdown: SELECT {sql}(items.{col}) FROM items GROUP BY \
                     items.order_id ORDER BY MIN(items.id)"
                ),
                "{q}"
            );
        }
    }
    // the projected spelling's statement, word for word
    let (answer, notes) = agreed(&d, "/items/*::qty @|{.::order_id} sum");
    assert_eq!(answer, "6 2 5");
    assert_eq!(
        notes,
        "info PUSHED (query): pushdown: SELECT SUM(items.qty) FROM items GROUP BY items.order_id ORDER BY \
         MIN(items.id)"
    );
    // with the key beside it, by the push of the figure
    let (answer, notes) = agreed(&d, "/items/* @|{.::order_id} sum(--of=::qty) | .t | %.");
    assert_eq!(
        answer,
        "%(order_id = 10; t = 6) %(order_id = 11; t = 2) %(order_id = 12; t = 5)"
    );
    assert_eq!(
        notes,
        "info PUSHED (query): pushdown: SELECT items.order_id, SUM(items.qty) AS t FROM items GROUP BY \
         items.order_id ORDER BY MIN(items.id)"
    );
    // what a plan does not say stays with the engine, and is named
    for (q, why) in [
        (
            "/items/* @|{.::order_id} sum(--of=::qty * 2)",
            "info REDUCER_NOT_PUSHED (query): '--of' of 'sum' reads no plain column; scanning.",
        ),
        (
            "/items/* @|{.::order_id} count(--of=::qty)",
            "info REDUCER_NOT_PUSHED (query): the '--of' option of 'count'; scanning.",
        ),
    ] {
        let (_, notes) = agreed(&d, q);
        assert!(!notes.contains("info PUSHED (query)"), "{q}: {notes}");
        assert!(notes.contains(why), "{q}: {notes}");
    }
}

#[test]
fn a_field_the_plan_cannot_say_leaves_the_record_with_the_engine() {
    let d = fixture("left");
    let told = "a plan answers the fold's key, 'count', and 'sum', 'mean', 'min' or 'max' of one \
                column, 'sum(--of=::col)'); scanning";
    for (q, field) in [
        (
            r#"/items/* | .::order_id @|{.order_id} %($.order_id; n = count; names = join($_; "+"))"#,
            "the field 'names' of the fold's record ('join' per group; ",
        ),
        (
            "/items/* | .::order_id @|{.order_id} %($.order_id; s = sum)",
            "the field 's' of the fold's record ('sum' with no column: 'sum(--of=::col)'; ",
        ),
        (
            "/items/* | .::order_id @|{.order_id} %($.order_id; t = sum(--of=::qty * ::unit_price))",
            "the field 't' of the fold's record ('--of' of 'sum' reads no plain column; ",
        ),
    ] {
        let (_, notes) = agreed(&d, q);
        assert!(!notes.contains("info PUSHED (query)"), "{q}: {notes}");
        assert!(
            notes.contains(&format!("info FOLD_NOT_PUSHED (query): {field}{told}")),
            "{q}: {notes}"
        );
    }
}

/// A fold by a key that is no numeric column (the user's word of
/// 2026-11-26): the statement groups under the binary collation and
/// gives its keys back, and the plan is used where no two of them
/// are one key to the engine. (It stayed with the engine whatever
/// the keys: "a fold by product, which is no numeric column".)
#[test]
fn a_fold_by_a_text_key_is_a_plan_where_its_keys_stay_apart() {
    let d = std::env::temp_dir().join(format!("quarb-foldrec-{}-text", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let db = rusqlite::Connection::open(d.join("t.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, order_id INTEGER, product TEXT, code TEXT,
           len TEXT, at TEXT, nc TEXT COLLATE NOCASE, any, qty INTEGER);
         INSERT INTO items VALUES
           (1, 10, 'pen', '1',   '1 km',   '1872-10-02',           'Pen', 'x',  2),
           (2, 11, 'ink', '1.0', '1000 m', '1872-10-02T00:00:00Z', 'pen', 1,    1),
           (3, 10, 'pad', '2',   '2 km',   '1872-10-09',           'PAD', '1',  3),
           (4, 12, 'pen', '1',   '1 km',   '1872-10-02',           'ink', 1.0,  5),
           (5, 11, 'pad', '3',   NULL,     NULL,                   'pad', NULL, 1),
           (6, 10, 'ink', '2',   '5 mi',   '1872-10-09',           'Ink', 'y',  1);",
    )
    .unwrap();
    drop(db);
    // plain texts: one statement, the record's, the bare fold's (the
    // key a column of the statement's own, dropped from the answer)
    // and the old spelling's
    let (out, notes) = agreed(&d, "/items/* @|{.::product} %($.product; n = count)");
    assert_eq!(
        out,
        r#"%(product = "pen"; n = 2) %(product = "ink"; n = 2) %(product = "pad"; n = 2)"#
    );
    assert_eq!(
        notes,
        format!(
            "info PUSHED (query): pushdown: SELECT items.product, COUNT(*) AS n FROM items GROUP BY \
             items.product COLLATE BINARY ORDER BY MIN(items.id)\n{}",
            keyed_by_text("product")
        )
    );
    let (out, notes) = agreed(&d, "/items/* @|{.::product} sum(--of=::qty)");
    assert_eq!(out, "7 2 4");
    assert_eq!(
        notes,
        format!(
            "info PUSHED (query): pushdown: SELECT SUM(items.qty), items.product FROM items GROUP BY \
             items.product COLLATE BINARY ORDER BY MIN(items.id)\n{}",
            keyed_by_text("product")
        )
    );
    let (out, notes) = agreed(
        &d,
        "/items/*[::qty > 1] | .p(::product) @|{.p} %(of = $.p; n = count; total = sum(--of=::qty))",
    );
    assert_eq!(
        out,
        r#"%(of = "pen"; n = 2; total = 7) %(of = "pad"; n = 1; total = 3)"#
    );
    assert_eq!(
        notes,
        format!(
            "info PUSHED (query): pushdown: SELECT items.product AS of, COUNT(*) AS n, SUM(items.qty) AS \
             total FROM items WHERE items.qty > 1 GROUP BY items.product COLLATE BINARY ORDER BY \
             MIN(items.id)\n{}",
            keyed_by_text("product")
        )
    );
    assert!(
        agreed(&d, "/items/* | .::product @|{.product} count | .n | %.")
            .1
            .contains("GROUP BY items.product COLLATE BINARY")
    );
    // a null key is one group, in both
    let (out, notes) = agreed(&d, "/items/*[::id > 4] @|{.::len} %($.len; n = count)");
    assert_eq!(out, r#"%(len = null; n = 1) %(len = "5 mi"; n = 1)"#);
    assert!(notes.contains("info PUSHED (query)"), "{notes}");
    // a column under a collation of its own: the engine keeps the
    // cases apart, and so does the statement
    let (out, notes) = agreed(&d, "/items/* @|{.::nc} count");
    assert_eq!(out, "1 1 1 1 1 1");
    assert!(
        notes.contains("GROUP BY items.nc COLLATE BINARY"),
        "{notes}"
    );
    // two keys that write one number, one quantity, one instant, and
    // a number beside its text in a column of no type: two keys to
    // the engine, as they are to GROUP BY under the binary collation
    // (the rule of 2026-11-29: a text is a text to a fold's key), so
    // the plan is used. (They were one key to the engine, which read
    // a text as what it writes: the rows that came back were dropped
    // and the query scanned, FOLD_NOT_PUSHED.)
    for (column, out) in [
        (
            "code",
            r#"%(code = "1"; n = 2) %(code = "1.0"; n = 1) %(code = "2"; n = 2) %(code = "3"; n = 1)"#,
        ),
        (
            "len",
            r#"%(len = "1 km"; n = 2) %(len = "1000 m"; n = 1) %(len = "2 km"; n = 1) %(len = null; n = 1) %(len = "5 mi"; n = 1)"#,
        ),
        (
            "at",
            r#"%(at = "1872-10-02"; n = 2) %(at = "1872-10-02T00:00:00Z"; n = 1) %(at = "1872-10-09"; n = 2) %(at = null; n = 1)"#,
        ),
        (
            "any",
            r#"%(any = "x"; n = 1) %(any = 1; n = 2) %(any = "1"; n = 1) %(any = null; n = 1) %(any = "y"; n = 1)"#,
        ),
    ] {
        let q = format!("/items/* @|{{.::{column}}} %($.{column}; n = count)");
        let (answer, notes) = agreed(&d, &q);
        assert_eq!(answer, out, "{q}");
        assert_eq!(
            notes,
            format!(
                "info PUSHED (query): pushdown: SELECT items.{column}, COUNT(*) AS n FROM items \
                 GROUP BY items.{column} COLLATE BINARY ORDER BY MIN(items.id)\n{}",
                keyed_by_text(column)
            ),
            "{q}"
        );
    }
    // the key held to a number by something else in the plan stays
    // a numeric column's question
    let (_, notes) = agreed(&d, "/items/*[::code > 1] @|{.::code} count");
    assert!(!notes.contains("info PUSHED (query)"), "{notes}");
    let _ = std::fs::remove_dir_all(&d);
}
