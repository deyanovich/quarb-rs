//! LONE_LIST (ruling 2026-11-22: "yes inside parentheses"). Inside a
//! parenthesized pipeline a list held in one thread is one thread
//! since 0.73, and a command of the aggregation pipe reads that
//! thread: `(v @| count)` is 1 where the list was opened and counted
//! until then. The answer is given and the run warns, once per
//! command when it ends, with the times and the first list. Where the
//! command refuses the list the refusal stands alone, and at the top
//! level, where a list in one thread was always one thread, nothing
//! is said.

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

#[test]
fn a_command_of_the_aggregation_pipe_handed_one_list_says_so() {
    let (values, told) = outcome("= @(12; 30; 8) | ($_ @| count)");
    assert_eq!(values, ["1"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("warning LONE_LIST")
            && told[0].contains(
                "'@| count' inside parentheses was handed one thread holding a list \
                 (@(12; 30; 8)) and read the thread, not the list's items"
            )
            && told[0].contains("'| count' reads the list")
            && told[0].contains("'| ... @| count' opens it into threads first"),
        "{told:?}"
    );
    // the list itself is what a thread command hands on
    let (values, told) = outcome("= @(12; 30; 8) | ($_ @| first)");
    assert_eq!(values, ["@(12; 30; 8)"]);
    assert!(
        told.len() == 1 && told[0].contains("'@| first' inside parentheses"),
        "{told:?}"
    );
    // a command with its arguments is named as it is written; a long
    // list is shown by its opening and its length
    let (values, told) = outcome(r#"= @(12; 30; 8; 4; 5) | ($_ @| join(" "))"#);
    assert_eq!(values, ["12, 30, 8, 4, 5"]);
    assert!(
        told.len() == 1
            && told[0].contains("(@(12; 30; 8; …), 5 items)")
            && told[0].contains(r#"'| join(" ")' reads the list"#),
        "{told:?}"
    );
    // a list of one item is a list
    let (values, told) = outcome("= @(5) | ($_ @| count)");
    assert_eq!(values, ["1"]);
    assert!(told.len() == 1 && told[0].contains("(@(5))"), "{told:?}");
}

#[test]
fn a_selection_handed_one_list_names_the_bracket_on_the_value() {
    let (values, told) = outcome("= @(12; 30; 8) | ($_ @| [1..2])");
    assert_eq!(values, ["@(12; 30; 8)"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(
            "'@| [1..2]' inside parentheses was handed one thread holding a list \
             (@(12; 30; 8)) and selected among the threads, not the list's items"
        ) && told[0].contains("the bracket on the value reads the list ('v[1..2]')")
            && told[0].contains("'| ... @| [1..2]' opens it into threads first"),
        "{told:?}"
    );
    // the thread filter judges the one thread
    let (values, told) = outcome("= @(12; 30; 8) | ($_ @| [$_ > 10])");
    assert_eq!(values, ["@(12; 30; 8)"]);
    assert!(
        told.len() == 1 && told[0].contains("('v[$_ > 10]')"),
        "{told:?}"
    );
    // each command of a chain is told for itself
    let (values, told) = outcome("= @(12; 30; 8) | ($_ @| sort @| [1..2])");
    assert_eq!(values, ["@(12; 30; 8)"]);
    assert!(
        told.len() == 2 && told[0].contains("'@| sort'") && told[1].contains("'@| [1..2]'"),
        "{told:?}"
    );
}

/// A fold runs its body once per partition: one line for the command,
/// with the times. This is the member read of a body fed its context
/// (ruling 2026-11-20): the head is the members' list in one thread.
#[test]
fn a_fold_is_told_once_with_the_times() {
    let (values, told) = outcome("/* | .g(::genre) @|{.g} %($.g; t = (::title @| first))");
    assert_eq!(
        values,
        [
            r#"%(g = "novel"; t = @("Anna Karenina"; "Resurrection"))"#,
            r#"%(g = "epic"; t = @("Iliad"))"#
        ]
    );
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(
            r#"was handed one thread holding a list 2 times (the first: @("Anna Karenina"; "Resurrection"))"#
        ),
        "{told:?}"
    );
    // the plain pipe takes one member, and says nothing
    let (values, told) = outcome("/* | .g(::genre) @|{.g} %($.g; t = (::title | first))");
    assert_eq!(
        values,
        [
            r#"%(g = "novel"; t = "Anna Karenina")"#,
            r#"%(g = "epic"; t = "Iliad")"#
        ]
    );
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn the_written_forms_and_the_top_level_are_quiet() {
    for (q, answer) in [
        // the list reduced on the plain pipe, and opened by the spread
        ("= @(12; 30; 8) | ($_ | count)", "3"),
        ("= @(12; 30; 8) | ($_ | ... @| count)", "3"),
        (
            "= @(12; 30; 8) | ($_ | ... @| sort @| [1..2] @| join(\" \"))",
            "8 12",
        ),
        // threads handed to the pipe
        ("^ | 1 | (^/*::title @| count)", "3"),
        // one thread that holds no list
        ("= 7 | ($_ @| count)", "1"),
        // the top level: a list in one thread was always one thread
        ("= @(12; 30; 8) @| count", "1"),
    ] {
        let (values, told) = outcome(q);
        assert_eq!(values, [answer], "{q}");
        assert!(told.is_empty(), "{q}: {told:?}");
    }
}

/// Where the command refuses the list the run has its error, which
/// names both spellings, and no warning beside it.
#[test]
fn a_refusal_stands_alone() {
    let doc = doc();
    let run = quarb::Run::ambient();
    let err = quarb::Query::parse("= @(12; 30; 8) | ($_ @| sum)", &doc)
        .unwrap()
        .run(&doc, &run)
        .expect_err("a sum over one list is refused");
    let text = err.to_string();
    assert!(
        text.contains("sum: the input holds lists, not numbers") && !text.contains("LONE_LIST"),
        "{text}"
    );
}
