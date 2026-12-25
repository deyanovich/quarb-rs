//! A table with a column named `rowid` is read as any other: SQLite
//! gives the row id three names so that a table may use one of them
//! for a column of its own ("If a table contains a user defined
//! column named 'rowid', 'oid' or '_rowid_', then that name always
//! refers the explicitly declared column").
//!
//! The statements asked for `rowid` alone. A text column of that
//! name refused the scan ("Invalid column type Text at index: 0,
//! name: rowid"); an integer one was taken for the rows' identity,
//! so two rows that hold one value stood under one path and the rows
//! came in the column's order (the review of 2026-12-17, bridges-sql
//! B-P4).

use quarb::{ArborAdapter, QueryResult};
use quarb_sqlite::SqliteAdapter;
use rusqlite::Connection;

fn values<A: ArborAdapter>(a: &A, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| a.name(*n).unwrap_or_default()).collect(),
    }
}

fn db(sql: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    Connection::open(&path).unwrap().execute_batch(sql).unwrap();
    (dir, path)
}

#[test]
fn a_text_column_named_rowid_is_a_column() {
    let (_dir, path) = db("CREATE TABLE sh(rowid TEXT, v INTEGER);
         INSERT INTO sh VALUES ('z', 1), ('a', 2), ('m', 3);");
    let a = SqliteAdapter::open(&path).unwrap();
    assert_eq!(values(&a, "/sh/*::v"), ["1", "2", "3"]);
    assert_eq!(values(&a, "/sh/*::rowid"), ["z", "a", "m"]);
    // the rows are named by the table's own row id
    assert_eq!(values(&a, "/sh/*"), ["1", "2", "3"]);
}

#[test]
fn an_integer_column_named_rowid_is_no_rows_identity() {
    let (_dir, path) = db("CREATE TABLE q(rowid INTEGER, v TEXT);
         INSERT INTO q VALUES (30, 'c'), (10, 'a'), (20, 'b'), (10, 'a2');");
    let a = SqliteAdapter::open(&path).unwrap();
    // the table's own order, four rows under four names
    assert_eq!(values(&a, "/q/*::v"), ["c", "a", "b", "a2"]);
    assert_eq!(values(&a, "/q/*"), ["1", "2", "3", "4"]);
    assert_eq!(values(&a, "/q/*::rowid"), ["30", "10", "20", "10"]);
}

/// The three names taken, the row id has none left to be asked
/// under: the rows are named by their place, as a table without a
/// row id names them.
#[test]
fn a_table_that_takes_the_three_names_is_read_by_place() {
    let (_dir, path) = db("CREATE TABLE all3(rowid TEXT, _rowid_ TEXT, oid TEXT);
         INSERT INTO all3 VALUES ('b', 'x', 'p'), ('a', 'y', 'q');");
    let a = SqliteAdapter::open(&path).unwrap();
    assert_eq!(values(&a, "/all3/* @| count"), ["2"]);
    assert_eq!(values(&a, "/all3/*::oid @| sort"), ["p", "q"]);
}

/// A column named `oid` alone leaves the first name free.
#[test]
fn a_column_named_oid_does_no_harm() {
    let (_dir, path) = db("CREATE TABLE o(oid TEXT, v INTEGER);
         INSERT INTO o VALUES ('z', 1), ('a', 2);");
    let a = SqliteAdapter::open(&path).unwrap();
    assert_eq!(values(&a, "/o/*::v"), ["1", "2"]);
    assert_eq!(values(&a, "/o/*::oid"), ["z", "a"]);
}
