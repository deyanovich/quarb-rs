//! `!*=`, text does not contain (ruling 2026-11-23: "add !*="): the
//! fused negative of `*=`, exactly `!(a *= b)`, as `!==` stands
//! beside `==` and `!<<=` beside `<<=`.
//!
//! So it holds wherever the substring test does not, a null on
//! either side among those cases; it is one test of the whole left
//! value and never "some value does not contain"; it is written with
//! a space on both sides, opens a short comparison, and chains as
//! its siblings do. Under `--expand` a literal right side prints the
//! pattern form, `!== *"x"*`, as `*=` prints `== *"x"*`.

use quarb::{Defs, QueryResult, Value};

/// Five books; the last has no year and a null author.
const BOOKS: &str = r#"{"books": [
 {"title": "Iliad", "author": "Homer", "year": -750, "tags": ["epic", "war"]},
 {"title": "Odyssey", "author": "Homer", "year": -725, "tags": ["epic", "sea"]},
 {"title": "Aeneid", "author": "Virgil", "year": -19, "tags": ["epic"]},
 {"title": "Histories", "author": "Herodotus", "year": -430, "tags": ["history"]},
 {"title": "The Epic of Gilgamesh", "author": null, "tags": []}
]}"#;

fn rows(q: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse(BOOKS).unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        other => panic!("{q}: expected values, got {other:?}"),
    }
}

fn refused(q: &str) -> String {
    let doc = quarb_json::JsonAdapter::parse(BOOKS).unwrap();
    match quarb::run(q, &doc) {
        Ok(v) => panic!("{q}: expected a refusal, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

fn expanded(q: &str) -> String {
    quarb::expand(q, &Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
}

/// The operator is the written negation, on every book.
#[test]
fn it_is_the_negation_of_the_substring_test() {
    assert_eq!(
        rows(r#"/books/*[::title !*= "d"]::title"#),
        [r#""Histories""#, r#""The Epic of Gilgamesh""#]
    );
    for (fused, written) in [
        (r#"::title !*= "i""#, r#"!(::title *= "i")"#),
        (r#"::author !*= "Hom""#, r#"!(::author *= "Hom")"#),
        (r#"::year !*= "7""#, r#"!(::year *= "7")"#),
        (r#"::title !*= ::author"#, r#"!(::title *= ::author)"#),
        (r#"::tags !*= "epic""#, r#"!(::tags *= "epic")"#),
    ] {
        assert_eq!(
            rows(&format!("/books/*[{fused}]::title")),
            rows(&format!("/books/*[{written}]::title")),
            "{fused}"
        );
    }
    // a number is searched as its text
    assert_eq!(
        rows(r#"/books/*[::year !*= "7"]::title"#),
        [
            r#""Aeneid""#,
            r#""Histories""#,
            r#""The Epic of Gilgamesh""#
        ]
    );
}

/// A null on either side: the substring test does not hold, so its
/// negative does. A missing property and a null one read alike.
#[test]
fn a_null_side_holds() {
    assert_eq!(rows(r#"= null !*= "x""#), ["true"]);
    assert_eq!(rows(r#"= "x" !*= null"#), ["true"]);
    assert_eq!(
        rows(r#"/books/*[::author !*= "o"]::title"#),
        [r#""Aeneid""#, r#""The Epic of Gilgamesh""#]
    );
    assert_eq!(
        rows(r#"/books/*[::year !*= "-"]::title"#),
        [r#""The Epic of Gilgamesh""#]
    );
    assert_eq!(rows(r#"/books/*[::nosuch !*= "x"] @| count"#), ["5"]);
}

/// In value position it is one boolean for the whole left value, as
/// `*=` is: a list is the text searched, never tested item by item.
#[test]
fn in_value_position_it_is_one_boolean() {
    assert_eq!(rows(r#"= "Iliad" !*= "x""#), ["true"]);
    assert_eq!(rows(r#"= "Iliad" !*= "lia""#), ["false"]);
    assert_eq!(rows(r#"= 1876 !*= "18""#), ["false"]);
    assert_eq!(rows(r#"= @("ab"; "cd") !*= "a""#), ["false"]);
    assert_eq!(
        rows(r#"/books/* | %(t = ::title; n = ::title !*= "d")"#),
        [
            r#"%(t = "Iliad"; n = false)"#,
            r#"%(t = "Odyssey"; n = false)"#,
            r#"%(t = "Aeneid"; n = false)"#,
            r#"%(t = "Histories"; n = true)"#,
            r#"%(t = "The Epic of Gilgamesh"; n = true)"#,
        ]
    );
}

/// The short comparison: the operator opens a bracket or a section
/// after a pipe, its left side the topic.
#[test]
fn it_opens_a_short_comparison() {
    assert_eq!(
        rows(r#"/books/*::title | [!*= "d"]"#),
        [r#""Histories""#, r#""The Epic of Gilgamesh""#]
    );
    assert_eq!(
        rows(r#"/books/*::title | !*= "d""#),
        ["false", "false", "false", "true", "true"]
    );
}

/// A chain reads link by link, as `*=` and the other negatives do.
#[test]
fn it_chains_link_by_link() {
    assert_eq!(rows(r#"= "Iliad" !*= "x" !*= "y""#), ["true"]);
    // the second link, "x" does not contain "x", fails
    assert_eq!(rows(r#"= "Iliad" !*= "x" !*= "x""#), ["false"]);
    assert_eq!(rows(r#"= "Iliad" *= "lia" !*= "x""#), ["true"]);
}

/// It is written with a space on both sides, as `*=` is.
#[test]
fn it_takes_a_space_on_both_sides() {
    for q in [
        r#"/books/*[::title!*="i"]"#,
        r#"/books/*[::title !*="i"]"#,
        r#"/books/*[::title!*= "i"]"#,
    ] {
        let e = refused(q);
        assert!(
            e.contains("'!*=' is an operator and takes a space on both sides: write ' !*= '"),
            "{q}: {e}"
        );
    }
}

/// Under `--expand` a literal right side is the pattern form, the
/// star wrap supplied; a computed one keeps the operator. The
/// printed form reads back to the same answer.
#[test]
fn a_literal_expands_to_the_pattern_form() {
    assert_eq!(
        expanded(r#"/books/*[::title !*= "i"]::title"#),
        r#"/books/*[::title !== *"i"*]::title"#
    );
    assert_eq!(
        expanded(r#"/books/*[::title !*= ::author]::title"#),
        r#"/books/*[::title !*= ::author]::title"#
    );
    assert_eq!(
        expanded(r#"/books/*::title | [!*= "i"]"#),
        r#"/books/*::title @| [$_ !== *"i"*]"#
    );
    for q in [
        r#"/books/*[::title !*= "i"]::title"#,
        r#"/books/*[::author !*= "o"]::title"#,
        r#"/books/*[::year !*= "7"]::title"#,
    ] {
        assert_eq!(rows(&expanded(q)), rows(q), "{q}");
    }
}
