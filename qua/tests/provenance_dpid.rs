//! A row's data-point identifier (spec: Data Provenance; the user's
//! rulings of 2026-12-05, D22 and AS109): the identifier the source
//! itself gives the datum. For a row of a table that declares a
//! primary key it is the key with the table's name, written as
//! steps, `books/2`, the parts of a key of several columns in the
//! key's order, `seats/A/2`. A row of a table that declares no key
//! has none: its place in the path is an ordinal, which another
//! reading may give to another row. Until 0.78 a relational row
//! answered no identifier.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-dpid-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT,
                             author_id INTEGER REFERENCES authors(id));
         CREATE TABLE seats (hall TEXT, n INTEGER, taken INTEGER, PRIMARY KEY (hall, n));
         CREATE TABLE notes (body TEXT);
         CREATE TABLE \"reading room\" (name TEXT PRIMARY KEY, seats INTEGER);
         CREATE VIEW titles AS SELECT DISTINCT title FROM books;
         INSERT INTO authors VALUES (1, 'Homer'), (2, 'Voltaire');
         INSERT INTO books VALUES (1, 'The Iliad', 1), (2, 'Candide', 2), (3, 'The Odyssey', 1);
         INSERT INTO seats VALUES ('A', 1, 0), ('A', 2, 1), ('B', 1, 0);
         INSERT INTO notes VALUES ('first'), ('second');
         INSERT INTO \"reading room\" VALUES ('east wing', 12), ('west', 8);",
    )
    .unwrap();
    dir
}

/// Standard output trimmed, with nothing on standard error. The scan
/// answers: a run that asks for provenance is evaluated directly.
fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--reproducible", "--no-pushdown", query, "lib=lib.db"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_row_is_identified_by_its_tables_declared_key() {
    let d = fixture("row");
    for (query, answer) in [
        // a key of one column: the table and the key
        ("/lib/books/2:dpid", "books/2"),
        ("/lib/books/2:provenance", "?lib:/books/2#books/2"),
        // a key of several columns: a step for each, in the key's
        // order, where the row's place in the path is an ordinal
        ("/lib/seats/*:dpid", "seats/A/1\nseats/A/2\nseats/B/1"),
        ("/lib/seats/*:path", "/seats/1\n/seats/2\n/seats/3"),
        // no declared key: no identifier
        ("/lib/notes/*:dpid", "null\nnull"),
        (
            "/lib/notes/*:provenance",
            "?lib:/notes/1\n\
             ?lib:/notes/2",
        ),
        // a view declares none, though its one column names its rows
        ("/lib/titles/* @| count", "3"),
        ("/lib/titles/*:dpid @| unique", "null"),
        // names a bare step does not spell are written in quotes
        (
            r#"/lib/"reading room"/*:dpid"#,
            "\"reading room\"/\"east wing\"\n\"reading room\"/west",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_value_read_from_a_row_names_the_row() {
    let d = fixture("value");
    for (query, answer) in [
        (
            "/lib/books/2::title | :%provenance:text",
            "?lib:/books/2::title#books/2",
        ),
        ("/lib/books/2::title | :%provenance:dpid", "books/2"),
        // a value read across a reference is the other table's row
        (
            "/lib/books/2 | %(t = ::title; a = ::author_id-->::name) | :a:%provenance:text",
            "?lib:/authors/2::name#authors/2",
        ),
        (
            "/lib/books/*::title @| @ | :%provenance:text",
            "?lib:/books/1::title#books/1;\
             lib:/books/2::title#books/2;\
             lib:/books/3::title#books/3",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
