//! Containment in the general sense, and the overlap comparison
//! (the user's rulings of 2026-12-09, by lang's relay: "<<= is
//! containment in a general sense, "subset of" or "element of",
//! depending on whether the left side is a scalar or a list";
//! AS222, "intersection means overlap. if there is a single value
//! that is contained on both sides, that is true"; AS223, both for
//! 0.79).
//!
//! `a <<= b` holds where every item of `a` lies within `b`, one
//! value standing as a list of one, and `>>=` is its mirror. Until
//! 0.79 a list on the item side was looked for among the container's
//! items as one value: `@(2; 3) <<= @(1; 2; 3)` was false and
//! `@(1; 2) <<= @(@(1; 2); @(3))` true. `a ><= b` holds where the
//! two share a value; `!><=` negates it. The three characters lexed
//! as nothing before.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"rows":[
            {"id":1,"tags":["a","b"]},
            {"id":2,"tags":["c"]},
            {"id":3,"tags":[]},
            {"id":4,"tags":["a"]}]}"#,
    )
    .unwrap()
}

fn run(q: &str) -> quarb::Result<Vec<String>> {
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc())?.run(&doc(), &run)?;
    Ok(match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    })
}

fn one(q: &str) -> String {
    let v = run(q).unwrap_or_else(|e| panic!("{q}: {e}"));
    assert_eq!(v.len(), 1, "{q}: {v:?}");
    v.into_iter().next().unwrap()
}

fn ids(pred: &str) -> String {
    run(&format!("/rows/*[{pred}]::id")).unwrap().join(" ")
}

fn holds(q: &str) -> bool {
    match one(&format!("= ({q})")).as_str() {
        "true" => true,
        "false" => false,
        other => panic!("{q}: {other}"),
    }
}

#[test]
fn a_list_lies_within_what_all_its_items_lie_within() {
    // subset and superset
    assert!(holds("@(2; 3) <<= @(1; 2; 3)"));
    assert!(!holds("@(2; 4) <<= @(1; 2; 3)"));
    assert!(holds("@(1; 2; 3) >>= @(2; 3)"));
    assert!(!holds("@(1; 2; 3) >>= @(2; 4)"));
    // one value on either side is a list of one, as it was
    assert!(holds("2 <<= @(1; 2; 3)"));
    assert!(holds("@(1; 2; 3) >>= 2"));
    assert!(holds("@(3) <<= 3"));
    assert!(holds("3 <<= 3"));
    // the empty list lies within everything but null
    assert!(holds("@() <<= @(1; 2; 3)"));
    assert!(holds("@() <<= @()"));
    assert!(holds("@(1; 2; 3) >>= @()"));
    assert!(!holds("@() <<= null"));
    // null lies in nothing, among a list's items too
    assert!(!holds("@(1; null) <<= @(1; 2)"));
    assert!(!holds("null <<= @(1; 2)"));
    // a list as an item of a list of lists has no spelling of its
    // own now: its items are asked
    assert!(!holds("@(1; 2) <<= @(@(1; 2); @(3))"));
    // the negations negate the whole
    assert!(holds("@(2; 4) !<<= @(1; 2; 3)"));
    assert!(!holds("@(1; 2; 3) !>>= @(2; 3)"));
}

#[test]
fn a_range_is_its_list_on_either_side() {
    assert!(holds("@(3; 5) <<= 1..10"));
    assert!(holds("3..5 <<= 1..10"));
    // every number of the range is asked, where some one sufficed
    assert!(!holds("20..25 <<= 1..21"));
    assert!(holds("1..10 >>= 3..5"));
    assert!(!holds("1..21 >>= 20..25"));
}

#[test]
fn a_list_lies_within_a_period_where_each_item_does() {
    assert!(holds("@(2024-01-15; 2024-01-20) <<= 2024-01"));
    assert!(!holds("@(2024-01-15; 2024-02-01) <<= 2024-01"));
    assert!(holds("2024-01 >>= @(2024-01-15; 2024-01-20)"));
}

#[test]
fn a_property_that_is_a_list_is_asked_as_a_set() {
    assert_eq!(ids(r#"::tags >>= @("a")"#), "1 4");
    assert_eq!(ids(r#"::tags >>= @("a"; "b")"#), "1");
    assert_eq!(ids(r#"::tags >>= "c""#), "2");
    // the row with no tag lies within every list
    assert_eq!(ids(r#"::tags <<= @("a"; "b"; "c")"#), "1 2 3 4");
    assert_eq!(ids(r#"::tags <<= @("a"; "b")"#), "1 3 4");
    assert_eq!(ids(r#"::tags !<<= @("a"; "b")"#), "2");
}

#[test]
fn two_sides_overlap_where_they_share_a_value() {
    assert!(holds("@(1; 2) ><= @(2; 3)"));
    assert!(!holds("@(1; 2) ><= @(3; 4)"));
    // one value is a list of one
    assert!(holds("2 ><= @(1; 2)"));
    assert!(holds("@(1; 2) ><= 2"));
    assert!(holds("2 ><= 2"));
    assert!(!holds("2 ><= 3"));
    // the empty list and null meet nothing
    assert!(!holds("@() ><= @(1)"));
    assert!(!holds("@() ><= @()"));
    assert!(!holds("null ><= @(1)"));
    assert!(!holds("@(null) ><= @(null)"));
    // ranges by the lists they spread to
    assert!(holds("1..5 ><= 4..9"));
    assert!(!holds("1..3 ><= 4..9"));
    // the negation negates the whole, a null side among its cases
    assert!(holds("@(1; 2) !><= @(3; 4)"));
    assert!(!holds("@(1; 2) !><= @(2; 3)"));
    assert!(holds("null !><= @(1)"));
    // on a property
    assert_eq!(ids(r#"::tags ><= @("a"; "c")"#), "1 2 4");
    assert_eq!(ids(r#"::tags !><= @("a"; "c")"#), "3");
}

#[test]
fn two_periods_overlap_where_their_spans_share_an_instant() {
    assert!(holds("2024-01 ><= 2024-01-15"));
    assert!(holds("2024-01-15 ><= 2024-01"));
    // (a year is written with its dash: the integer 2024 is no year)
    assert!(holds("2024- ><= 2024-03"));
    assert!(!holds("2024 ><= 2024-03"));
    assert!(!holds("2023- ><= 2024-03"));
    // a month and the next share none
    assert!(!holds("2024-01 ><= 2024-02"));
    assert!(!holds("2024-01-31 ><= 2024-02"));
    // a list beside a period: some item lies within it
    assert!(holds("@(2024-01-15; 2024-03-01) ><= 2024-01"));
    assert!(!holds("@(2024-02-15; 2024-03-01) ><= 2024-01"));
}

#[test]
fn the_operator_takes_a_space_on_both_sides_and_prints_as_written() {
    for q in ["= 1><= 2", "= 1 ><=2", "= 1!><= 2"] {
        let e = run(q).unwrap_err().to_string();
        assert!(
            e.contains("is an operator and takes a space on both sides"),
            "{q}: {e}"
        );
    }
    for q in [
        r#"/rows/*[::tags ><= @("a"; "c")]::id"#,
        r#"/rows/*[::tags !><= @("a")]::id"#,
    ] {
        assert_eq!(quarb::expand(q, &quarb::Defs::default()).unwrap(), q);
    }
}
