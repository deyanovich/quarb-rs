//! Tables under a fold and back into one (rulings 2026-11-22: "Yes to
//! all, into 0.73", and of disjoint headers "append the columns
//! instead").
//!
//! A table read as rows is the list of its rows, of one row as of
//! several. `#` over values that each hold a table is the fold of `++`
//! over them. In a body fed its context the items of `#(…)` are the
//! table's columns, a single value repeated down its column. And a
//! row's value written without a name takes the next column no name
//! of the row has taken.

use quarb::{QueryResult, Value};

fn books() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"books":[
            {"title":"Iliad","genre":"epic","year":-750},
            {"title":"Odyssey","genre":"epic","year":-725},
            {"title":"Emma","genre":"novel","year":1815},
            {"title":"Hamlet","genre":"tragedy","year":1603}]}"#,
    )
    .unwrap()
}

fn run(q: &str) -> quarb::Result<Vec<String>> {
    let doc = books();
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc)?.run(&doc, &run)?;
    Ok(match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    })
}

fn rows(q: &str) -> Vec<String> {
    run(q).unwrap_or_else(|e| panic!("{q}: {e}"))
}

fn refused(q: &str) -> String {
    match run(q) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} passed: {out:?}"),
    }
}

const ALL: &str = "#(@(title; year); %(\"Iliad\"; -750); %(\"Odyssey\"; -725); %(\"Emma\"; 1815); \
                   %(\"Hamlet\"; 1603))";

/// One row came back as its bare record, so the shape followed the
/// data and `| rows | count` counted the record's fields.
#[test]
fn a_table_read_as_rows_is_the_list_of_its_rows() {
    assert_eq!(rows("= #(@(a; b); %(1; 2)) | rows"), ["@(%(a = 1; b = 2))"]);
    assert_eq!(rows("= #(@(a; b); %(1; 2)) | @"), ["@(%(a = 1; b = 2))"]);
    assert_eq!(rows("= #(@(a; b); %(1; 2)) | rows | type"), [r#""list""#]);
    assert_eq!(
        rows("= #(@(a; b); %(1; 2); %(3; 4)) | rows | type"),
        [r#""list""#]
    );
    assert_eq!(rows("= #(@(a; b); %(1; 2)) | rows | count"), ["1"]);
    assert_eq!(rows("= #(@(a; b); %(1; 2); %(3; 4)) | rows | count"), ["2"]);
    assert_eq!(
        rows("= #(@(a; b); %(1; 2)) | rows | first"),
        ["%(a = 1; b = 2)"]
    );
    // per partition under a fold, a one-row partition among them
    assert_eq!(
        rows(
            "/books/* | .g(::genre) | %(::title; ::year) @|{.g} # \
             | %(g = $.g; n = ($_ | count); via = ($_ | rows | count))"
        ),
        [
            r#"%(g = "epic"; n = 2; via = 2)"#,
            r#"%(g = "novel"; n = 1; via = 1)"#,
            r#"%(g = "tragedy"; n = 1; via = 1)"#
        ]
    );
    // after the aggregation pipe the rows are threads, as before
    assert_eq!(rows("= #(@(a; b); %(1; 2)) @| rows @| count"), ["1"]);
    // a plain list of one is itself (the ruling of the same day that
    // the list view always answers a list; tests/list_view.rs)
    assert_eq!(rows("= @(5) | @"), ["@(5)"]);
}

/// `@| #` over threads that each hold a table, and `@(t; u) | #`, is
/// the fold of `++` over them: one header appends rows, disjoint
/// headers append columns, headers that share a name without being
/// the same are refused in `++`'s words.
#[test]
fn several_tables_read_as_one_are_bound_as_concatenation_binds_them() {
    assert_eq!(
        rows("/books/* | .g(::genre) | %(::title; ::year) @|{.g} # @| #"),
        [ALL]
    );
    assert_eq!(
        rows("= @(#(@(a; b); %(1; 2)); #(@(a; b); %(3; 4))) | #"),
        ["#(@(a; b); %(1; 2); %(3; 4))"]
    );
    // one header whatever the order of its names
    assert_eq!(
        rows("= @(#(@(a; b); %(1; 2)); #(@(b; a); %(4; 3)); #(@(a; b); %(5; 6))) | #"),
        ["#(@(a; b); %(1; 2); %(3; 4); %(5; 6))"]
    );
    // disjoint headers append columns, as `++` does
    assert_eq!(
        rows("= @(#(@(a; b); %(1; 2)); #(@(c; d); %(3; 4))) | #"),
        ["#(@(a; b; c; d); %(1; 2; 3; 4))"]
    );
    // a shared name under different headers: `++`'s refusal
    let e = refused("= @(#(@(a; b); %(1; 2)); #(@(a; c); %(3; 4))) | #");
    assert!(
        e.contains("#: the headers share 'a' but are not the same")
            && e.contains("one header appends rows, disjoint headers append columns"),
        "{e}"
    );
}

/// After the aggregation pipe the constructor is one expression over
/// the context and its items read every member: they are the table's
/// columns, as `%(…) | #` builds it from the same reads. Until 0.73
/// the first member alone made a table of one row; then the member
/// read made each cell a list, which a flat table refuses.
#[test]
fn the_items_of_a_table_built_from_a_context_are_its_columns() {
    assert_eq!(rows("/books/* @| #(::title; ::year)"), [ALL]);
    assert_eq!(rows("/books/* @| %(::title; ::year) | #"), [ALL]);
    // a single value beside lists is repeated down its column: the
    // fold's key, a named item standing first
    assert_eq!(
        rows("/books/* | .g(::genre) @|{.g} #(genre = $.g; ::title; ::year)"),
        [
            r#"#(@(genre; title; year); %("epic"; "Iliad"; -750); %("epic"; "Odyssey"; -725))"#,
            r#"#(@(genre; title; year); %("novel"; "Emma"; 1815))"#,
            r#"#(@(genre; title; year); %("tragedy"; "Hamlet"; 1603))"#
        ]
    );
    // and the partitions' tables bound back into one
    assert_eq!(
        rows("/books/* | .g(::genre) @|{.g} #(genre = $.g; ::title) @| #"),
        [
            r#"#(@(genre; title); %("epic"; "Iliad"); %("epic"; "Odyssey"); %("novel"; "Emma"); %("tragedy"; "Hamlet"))"#
        ]
    );
    // no list among the items: one row, of reductions
    assert_eq!(
        rows("/books/* @| #(n = count; s = sum(--of=::year))"),
        ["#(@(n; s); %(4; 1943))"]
    );
    // no member: the header and no row
    assert_eq!(
        rows("/books/*[::year > 5000] @| #(::title; ::year)"),
        ["#(@(title; year))"]
    );
    // columns of different lengths are refused
    let e = refused("/books/* @| #(::title; y = (::year | first(2)))");
    assert!(
        e.contains("#: the columns differ in length: item 1 reads 4 values, item 2 reads 2"),
        "{e}"
    );
    // on one thread the items are one row's cells, as before
    assert_eq!(
        rows("/books/* | (#(::title; ::year)) @| [1]"),
        [r#"#(@(title; year); %("Iliad"; -750))"#]
    );
}

/// A row's value written without a name takes the next column no name
/// of the row has taken. It took the next position whatever stood
/// there, so a named item before it was written over (0.72.0 too).
#[test]
fn an_unnamed_value_takes_the_next_column_no_name_has_taken() {
    assert_eq!(
        rows(r#"= #(@(name; age); %(name = "X"; 30))"#),
        [r#"#(@(name; age); %("X"; 30))"#]
    );
    assert_eq!(
        rows(r#"= #(@(name; age); %(age = 22; "Braund"))"#),
        [r#"#(@(name; age); %("Braund"; 22))"#]
    );
    assert_eq!(
        rows("/books/* | (#(t = ::title; ::year)) @| [1]"),
        [r#"#(@(t; year); %("Iliad"; -750))"#]
    );
    assert_eq!(
        rows("/books/* | (#(t = ::title; y = ::year; ::genre)) @| [1]"),
        [r#"#(@(t; y; genre); %("Iliad"; -750; "epic"))"#]
    );
    // more values than columns left is refused, as before
    let e = refused(r#"= #(@(name; age); %(name = "X"; 30; 40))"#);
    assert!(
        e.contains("row 1 has 3 values, the header 2 columns"),
        "{e}"
    );
}

/// A window of records under the plain pipe hands its rows on as
/// before (lang's two article gates lean on it): a field read and an
/// aggregation over the rows, the first window holding one record.
#[test]
fn a_windows_rows_are_read_as_before() {
    assert_eq!(
        rows(
            "/books/* | %(::title; ::year) @| window(2) \
             | %(from = ($_ | :title @| first); to = ($_ | :title @| last); n = ($_ | count))"
        ),
        [
            r#"%(from = "Iliad"; to = "Iliad"; n = 1)"#,
            r#"%(from = "Iliad"; to = "Odyssey"; n = 2)"#,
            r#"%(from = "Odyssey"; to = "Emma"; n = 2)"#,
            r#"%(from = "Emma"; to = "Hamlet"; n = 2)"#
        ]
    );
}
