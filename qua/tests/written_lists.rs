//! A command of the aggregation pipe right after a list the text
//! writes, inside parentheses, is refused when the query is parsed
//! (ruling 2026-11-22: "yes for the guard"). Such a head is one
//! thread holding a list whatever the data, and `@|` reads threads:
//! nothing useful is spelled so, and the form written for the opened
//! list of 0.72 grows without end in an open push. The message names
//! the head as written, the plain pipe and the written spread. A head
//! whose value the data decides is the run's, and LONE_LIST's.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"r":{"a":{"c":{"e":1},"d":2},"b":{"f":3}},
            "books":[{"title":"Anna Karenina","year":1877},{"title":"Iliad","year":-750}]}"#,
    )
    .unwrap()
}

/// The parse error of a query the guard refuses.
fn refused(q: &str) -> String {
    match quarb::Query::parse(q, &doc()) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("{q} parsed"),
    }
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

#[test]
fn a_command_after_a_written_list_is_refused_at_the_parse() {
    let e = refused("= 1 | (@(3; 1; 2) @| sort)");
    assert!(
        e.contains(
            "'(@(3; …) @| sort)': a list written there is one thread, and '@|' reads \
             threads; '| sort' reads the list, '| ... @| sort' opens it into threads first"
        ),
        "{e}"
    );
    // each head the text writes as a list, named as it is written
    for (q, head) in [
        ("= 1 | (@(7) @| count)", "'(@(7) @| count)'"),
        ("= 1 | (@() @| count)", "'(@() @| count)'"),
        ("/books/*::year | (@_ @| count)", "'(@_ @| count)'"),
        ("/books/* @| (@@_ @| count)", "'(@@_ @| count)'"),
        ("/books/* @| (@@_::year @| first)", "'(@@_::year @| first)'"),
        (
            "/books/* @| (@@_[::year > 1800] @| count)",
            "'(@@_[::year > 1800] @| count)'",
        ),
        (
            "/books/* @| (@@_[::year > 0]::title @| count)",
            "'(@@_[::year > 0]::title @| count)'",
        ),
        (
            "/books/*::year | .a($_) @| (@. @| count)",
            "'(@. @| count)'",
        ),
        (
            "/books/* | %(t = ::title) @| (@_:t @| count)",
            "'(@_:t @| count)'",
        ),
        // the gather too, and a command with its arguments
        ("= 1 | (@(5; 6) @| @)", "'(@(5; …) @| @)'"),
        (
            r#"= 1 | (@("a"; "b") @| join(" "))"#,
            r#"'(@("a"; …) @| join(" "))'"#,
        ),
        // wherever the parenthesis stands
        ("= 1 | %(n = (@(1; 2) @| count))", "'(@(1; …) @| count)'"),
    ] {
        let e = refused(q);
        assert!(
            e.contains(head) && e.contains("a list written there is one thread"),
            "{q}: {e}"
        );
    }
}

#[test]
fn a_selection_is_told_the_bracket_on_the_list() {
    let e = refused("= 1 | (@(3; 1; 2) @| [1..2])");
    assert!(
        e.contains(
            "'(@(3; …) @| [1..2])': a list written there is one thread, and '@|' selects \
             among threads; the bracket on the list reads it, '@(3; …)[1..2]', and \
             '| ... @| [1..2]' opens it into threads first"
        ),
        "{e}"
    );
    let e = refused("/books/*::year @| (@_ @| [$_ > 0])");
    assert!(e.contains("'@_[$_ > 0]'"), "{e}");
}

/// The label propagation as it was written for 0.72: its body's head
/// is a list constructor. It took the list whole each round and ran
/// without end; it is refused before a round runs.
#[test]
fn the_open_push_written_for_the_opened_list_is_refused() {
    let e = refused("//* | .:c(:name) | .:c(@($.c; (/*):.c) @| sort @| first){1;} | $.c");
    assert!(
        e.contains("'(@($.c; …) @| sort)'") && e.contains("'| sort' reads the list"),
        "{e}"
    );
    // the plain pipe reads the list, and the push settles
    let (values, told) = outcome("/r | .:c(:name) | .:c(@($.c; (/*):.c) | sort | first){1;} | $.c");
    assert_eq!(values, ["r"]);
    assert!(told.is_empty(), "{told:?}");
}

/// A definition is judged where it is invoked, its parameter bound.
#[test]
fn a_definition_is_refused_where_a_list_is_written_into_it() {
    let def = "def &n($x): | ($x @| count); ";
    let e = refused(&format!("{def}= 1 | &n(@(1; 2))"));
    assert!(e.contains("'(@(1; …) @| count)'"), "{e}");
    let (values, _) = outcome(&format!("{def}= 1 | &n($_)"));
    assert_eq!(values, ["1"]);
}

/// What the text does not decide stays the run's: it answers, and
/// LONE_LIST tells where one thread held a list.
#[test]
fn what_the_data_decides_is_left_to_the_run() {
    for (q, answer, warned) in [
        // threads handed by a path
        ("^ | 1 | (^/books/*::year @| sum)", "1127", false),
        // an ordinal names an item
        ("/books/* @| (@@_[1] @| count)", "1", false),
        // the top level, outside parentheses
        ("= @(3; 1; 2) @| count", "1", false),
        // the plain pipe and the written spread
        ("= 1 | (@(3; 1; 2) | sort)", "@(1; 2; 3)", false),
        (
            r#"= 1 | (@(3; 1; 2) | ... @| sort @| [1..2] @| join(" "))"#,
            "1 2",
            false,
        ),
        ("/books/* @| (@@_ | count)", "2", false),
        // a held value, a later command, a range, a record array:
        // the run's, told by the warning
        ("= 1 | .c(@(1; 2)) | ($.c @| count)", "1", true),
        ("= 1 | (@(3; 1; 2) | sort @| first)", "@(1; 2; 3)", true),
        ("= 1 | (@(3; 1; 2)[1..2] @| count)", "1", true),
        ("= 1 | (@%(@(a); %(1); %(2)) @| count)", "1", true),
    ] {
        let (values, told) = outcome(q);
        assert_eq!(values, [answer], "{q}");
        assert_eq!(
            told.iter().any(|t| t.starts_with("warning LONE_LIST")),
            warned,
            "{q}: {told:?}"
        );
    }
}
