//! The list view `| @` (its name `| rows`) and the gather `@| @`
//! always answer a list (ruling 2026-11-22: "| @ and @| @ should
//! always return a list"). Until 0.73 a list of one item, a lone
//! value and a lone thread came back bare, so the shape of the answer
//! followed the data.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"[{"title":"Anna Karenina","year":1877,"genre":"novel"},
            {"title":"Resurrection","year":1899,"genre":"novel"},
            {"title":"Iliad","year":-750,"genre":"epic"}]"#,
    )
    .unwrap()
}

/// The values a query answers and the diagnostics the run raised.
fn outcome(q: &str) -> (Vec<String>, Vec<String>) {
    let doc = doc();
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&doc, &run)
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let values: Vec<String> = match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    };
    let told: Vec<String> = out.diagnostics.iter().map(|d| d.to_string()).collect();
    (values, told)
}

fn values(q: &str) -> Vec<String> {
    outcome(q).0
}

fn refusal(q: &str) -> String {
    let doc = doc();
    let run = quarb::Run::ambient();
    match quarb::Query::parse(q, &doc).and_then(|p| p.run(&doc, &run)) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("{q} passed"),
    }
}

#[test]
fn the_list_view_of_a_value_is_a_list() {
    for (q, answer) in [
        // a list is itself, of one item as of several and of none
        ("= @(5) | @", "@(5)"),
        ("= @(5; 6) | @", "@(5; 6)"),
        ("= @() | @", "@()"),
        ("= @(@(5)) | @", "@(@(5))"),
        // a value that is no list is the list of that one value
        ("= 5 | @", "@(5)"),
        ("= 5_km | @", "@(5_km)"),
        ("/*[1]::title | @", r#"@("Anna Karenina")"#),
        // `rows` is its name
        ("= @(5) | rows", "@(5)"),
        (r#"= "x" | rows"#, r#"@("x")"#),
        // so the kind and the count no longer follow the data
        ("= @(5) | @ | type", "list"),
        ("= 5 | @ | count", "1"),
        // inside parentheses and under the map pipe alike
        ("= 5 | ($_ | @)", "@(5)"),
        ("= @(5; 6) $| @", "@(@(5); @(6))"),
    ] {
        assert_eq!(values(q), [answer], "{q}");
    }
    // null stays null
    assert_eq!(values("= null | @"), ["null"]);
}

/// A list of one structure is that list: its one item was opened in
/// its place, so a list of one record was refused and a list of one
/// table answered the table's rows.
#[test]
fn a_list_of_one_structure_is_not_opened() {
    assert_eq!(values("= @(%(a = 1)) | @"), ["@(%(a = 1))"]);
    assert_eq!(values("= @(%(a = @(1; 2))) | @"), ["@(%(a = @(1; 2)))"]);
    assert_eq!(values("= @(#(@(a; b); %(1; 2))) | @ | type"), ["list"]);
    assert_eq!(values("= @(#(@(a; b); %(1; 2))) | @ | count"), ["1"]);
}

/// The rows of a table and of a record of columns are a list, of one
/// row too; a record that is no columns is the list of that one
/// record (spec, Lists: "a value that is no list is the list of that
/// one value"; it was refused until the review of 2026-11-23).
#[test]
fn the_rows_of_a_structure_are_a_list_of_one_row_too() {
    assert_eq!(values("= #(@(a; b); %(1; 2)) | @"), ["@(%(a = 1; b = 2))"]);
    assert_eq!(
        values("= %(a = @(1); b = @(3)) | @"),
        ["@(%(a = 1; b = 3))"]
    );
    assert_eq!(values("= %(a = @(1; 2); b = @(3; 4)) | @ | count"), ["2"]);
    assert_eq!(values("= %(a = 1; b = 2) | @"), ["@(%(a = 1; b = 2))"]);
    assert!(refusal("/*[1] | @").contains("a node has no row reading"));
}

#[test]
fn the_gather_of_one_thread_is_a_list() {
    assert_eq!(values("/*[1]::title @| @"), [r#"@("Anna Karenina")"#]);
    assert_eq!(values("/*[1]::title @| rows"), [r#"@("Anna Karenina")"#]);
    assert_eq!(values("/*[1]::title @| @ | type"), ["list"]);
    assert_eq!(
        values("/*::title @| @"),
        [r#"@("Anna Karenina"; "Resurrection"; "Iliad")"#]
    );
    // in a record, a partition of one member as of two
    assert_eq!(
        values("/* | .g(::genre) @|{.g} %($.g; l = (/year:: @| @))"),
        [
            r#"%(g = "novel"; l = @(1877; 1899))"#,
            r#"%(g = "epic"; l = @(-750))"#
        ]
    );
}

/// The gather is one item per thread at its edges too (ruling
/// 2026-11-22: "first three ok, keep the rest"): one thread holding a
/// list, one thread holding a record that is no columns, and no
/// thread. They answered the list itself, a refusal, and no thread.
#[test]
fn the_gather_is_one_item_per_thread() {
    // one thread holding a list
    assert_eq!(values("= @(5; 6) @| @"), ["@(@(5; 6))"]);
    assert_eq!(values("= @(5; 6) @| rows"), ["@(@(5; 6))"]);
    assert_eq!(values("= @() @| @"), ["@(@())"]);
    // one thread holding a record, as three hold theirs
    assert_eq!(
        values("/*[1] | %(t = ::title) @| @"),
        [r#"@(%(t = "Anna Karenina"))"#]
    );
    assert_eq!(values("/* | %(t = ::title) @| @ | count"), ["3"]);
    assert_eq!(values("= %() @| @"), ["@(%())"]);
    assert_eq!(
        values("= %(a = @(1; 2); b = 3) @| @"),
        ["@(%(a = @(1; 2); b = 3))"]
    );
    // no thread: the empty list, as `@| count` answers 0 there
    assert_eq!(values("/*[::year > 5000]::title @| @"), ["@()"]);
    assert_eq!(values("/*[::year > 5000]::title @| rows"), ["@()"]);
    assert_eq!(
        values("^ | 1 | %(l = (^/*[::year > 5000]::title @| @))"),
        ["%(l = @())"]
    );
}

/// Inside parentheses the gather of one thread holding a list is the
/// list of that one list, and LONE_LIST says so as of any command of
/// the aggregation pipe there: the list itself is the plain pipe's.
#[test]
fn the_gather_of_a_lone_list_in_parentheses_is_told() {
    let (out, told) = outcome("/* @| %(l = (::title @| @))");
    assert_eq!(
        out,
        [r#"%(l = @(@("Anna Karenina"; "Resurrection"; "Iliad")))"#]
    );
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("warning LONE_LIST")
            && told[0].contains("'@| @' inside parentheses was handed one thread holding a list")
            && told[0].contains("'| @' reads the list"),
        "{told:?}"
    );
    let (out, told) = outcome("/* @| %(l = (::title | @))");
    assert_eq!(
        out,
        [r#"%(l = @("Anna Karenina"; "Resurrection"; "Iliad"))"#]
    );
    assert!(told.is_empty(), "{told:?}");
}

/// What the gather answered before and still does: a null topic stays
/// null, and one thread holding a table or a record of columns is
/// opened into its rows as threads, the spelling that makes row
/// threads of a table.
#[test]
fn what_the_gather_leaves_as_it_was() {
    assert_eq!(values("= null @| @"), ["null"]);
    assert_eq!(
        values("= #(@(a; b); %(1; 2); %(3; 4)) @| @"),
        ["%(a = 1; b = 2)", "%(a = 3; b = 4)"]
    );
    assert_eq!(
        values("= #(@(a; b); %(1; 2); %(3; 4)) @| @ @| count"),
        ["2"]
    );
    assert_eq!(
        values("= %(a = @(1; 2); b = @(3; 4)) @| @"),
        ["%(a = 1; b = 3)", "%(a = 2; b = 4)"]
    );
}
