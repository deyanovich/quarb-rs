//! Lists of ordinals in brackets (spec: Ordinal Predicates): `[2; 4;
//! 5]`, `[1; 3..4; -1]` on a step, on the aggregate pipe and glued
//! to a value; brackets that look at no node (`[@(2; 4)]`, `[$.pos]`,
//! `[$.n]`) read as ordinals at run time; two ordinals joined by
//! `||` / `&&` are refused with the list spelling.
//!
//! A list answers each of its ordinals in turn, in the order written
//! and as often as written (rulings 2026-11-24: "The selector should
//! respect the order of ordinals: $_[3;1] should return @($_[3];
//! $_[1])", "[1; 1] should return a list of two"); an ordinal that
//! names nothing answers nothing. Until then a list answered in the
//! candidates' order, each once.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"rows":[
            {"name":"Iliad","pages":683},
            {"name":"Anna Karenina","pages":474},
            {"name":"Hamlet","pages":342},
            {"name":"Odyssey","pages":541}]}"#,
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

fn names(q: &str) -> Vec<String> {
    run(q).unwrap()
}

#[test]
fn a_list_of_ordinals_at_a_step_answers_in_the_order_written() {
    assert_eq!(names("/rows/*[1; 3] | ::name"), ["Iliad", "Hamlet"]);
    assert_eq!(names("/rows/*[3; 1] | ::name"), ["Hamlet", "Iliad"]);
    assert_eq!(
        names("/rows/*[1; 2..3; -1] | ::name"),
        ["Iliad", "Anna Karenina", "Hamlet", "Odyssey"]
    );
    // a node named twice arrives twice at one node, and the step's
    // own merge makes the two arrivals one thread (the same day:
    // "at a step the two arrivals merge by the step's own rule")
    assert_eq!(names("/rows/*[2; 2] | ::name"), ["Anna Karenina"]);
    assert_eq!(names("/rows/*[2; 2] @| count"), ["1"]);
    // an ordinal that names nothing answers nothing
    assert_eq!(names("/rows/*[9; 2] | ::name"), ["Anna Karenina"]);
    // a list after the step's filtering, as `[n]` is
    assert_eq!(
        names("/rows/*[::pages > 400][1; -1] | ::name"),
        ["Iliad", "Odyssey"]
    );
    assert_eq!(
        names("/rows/*[::pages > 400][-1; 1] | ::name"),
        ["Odyssey", "Iliad"]
    );
    for q in ["/rows/*[2 || 3] | ::name", "/rows/*[2 && 3] | ::name"] {
        let e = run(q).unwrap_err().to_string();
        assert!(e.contains("write '[2; 3]'"), "{q}: {e}");
    }
}

#[test]
fn brackets_that_look_at_no_node_are_positional_at_run_time() {
    assert_eq!(names("/rows/*[@(1; 3)] | ::name"), ["Iliad", "Hamlet"]);
    assert_eq!(names("/rows/*[@(3; 1)] | ::name"), ["Hamlet", "Iliad"]);
    assert_eq!(names("/rows/*[1 + 1] | ::name"), ["Anna Karenina"]);
    assert_eq!(
        names("^ | @(1; 3) | .pos | /rows/*[$.pos] | ::name"),
        ["Iliad", "Hamlet"]
    );
    assert_eq!(
        names("^ | 2 | .n | /rows/*[$.n] | ::name"),
        ["Anna Karenina"]
    );
    // an expression that reads the node stays a condition
    assert_eq!(names("/rows/*[::pages] | ::name").len(), 4);
}

#[test]
fn the_same_brackets_on_the_pipes_and_on_values() {
    assert_eq!(names("/rows/* | ::name @| [1; 3]"), ["Iliad", "Hamlet"]);
    assert_eq!(names("/rows/* | ::name @| [@(3; 1)]"), ["Hamlet", "Iliad"]);
    // a thread named twice is two threads alike, which stay two
    assert_eq!(names("/rows/* | ::name @| [1; 1]"), ["Iliad", "Iliad"]);
    assert_eq!(
        names("^ | @(1; 3) | .p | /rows/* | ::name @| [$.p]"),
        ["Iliad", "Hamlet"]
    );
    // a list value on the pipe and glued
    assert_eq!(
        names("/rows/* | ::name @| @[1; 3]"),
        ["@(\"Iliad\"; \"Hamlet\")"]
    );
    assert_eq!(
        names("/rows/* | ::name @| @[@(3; 1)]"),
        ["@(\"Hamlet\"; \"Iliad\")"]
    );
    assert_eq!(
        names("/rows/* | ::name @| @ | $_[3; 1; 1]"),
        ["@(\"Hamlet\"; \"Iliad\"; \"Iliad\")"]
    );
    assert_eq!(
        names("/rows/* | ::name @| @ | $_[1; 3]"),
        ["@(\"Iliad\"; \"Hamlet\")"]
    );
    assert_eq!(
        names("^ | @(1; 3) | .p | /rows/* | ::name @| @ | $_[$.p]"),
        ["@(\"Iliad\"; \"Hamlet\")"]
    );
    // a table: the listed rows on the pipe; glued, two coordinates
    // stay the cell, and a list form in either coordinate selects
    let t = "/rows/* | %(::name; ::pages) @| #";
    let two = "#(@(name; pages);\n  %(\"Iliad\"; 683);\n  %(\"Hamlet\"; 342))";
    // (an ordinal list piped onto the table is retired, ruling
    // 2026-11-21: on the value it is written as the list of ordinals)
    let e = run(&format!("{t} | [1; 3]")).unwrap_err().to_string();
    assert!(
        e.contains("'| [1; 3]' is retired")
            && e.contains("'#[@(1; 3)]'")
            && e.contains("'@| [1; 3]'"),
        "{e}"
    );
    // three written coordinates on a table are refused: it has two
    let e = run(&format!("{t} | $_[1; 2; 3]")).unwrap_err().to_string();
    assert!(e.contains("two coordinates"), "{e}");
    // a table's rows in the order written, as often as written
    assert_eq!(
        names(&format!("{t} | $_[@(3; 1)]")),
        ["#(@(name; pages);\n  %(\"Hamlet\"; 342);\n  %(\"Iliad\"; 683))"]
    );
    assert_eq!(names(&format!("{t} | $_[@(1; 3)]")), [two]);
    assert_eq!(
        names(&format!("{t} | $_[@(1; 1)]")),
        ["#(@(name; pages);\n  %(\"Iliad\"; 683);\n  %(\"Iliad\"; 683))"]
    );
    assert_eq!(names(&format!("{t} | $_[2; 1]")), ["Anna Karenina"]);
    assert_eq!(names(&format!("{t} | $_[@(1; 3); 2]")), ["@(683; 342)"]);
    assert_eq!(names(&format!("{t} | $_[@(3; 1); 2]")), ["@(342; 683)"]);
    assert_eq!(
        names(&format!("{t} | $_[2; @(1; 2)]")),
        ["%(name = \"Anna Karenina\"; pages = 474)"]
    );
    // its columns in the order written; a column named twice is
    // refused: a table has one column of a name, a record one field
    assert_eq!(
        names(&format!("{t} | $_[2; @(2; 1)]")),
        ["%(pages = 474; name = \"Anna Karenina\")"]
    );
    let e = run(&format!("{t} | $_[2; @(2; 2)]"))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("the index names the column 'pages' twice: every column has a name of its own"),
        "{e}"
    );
    assert_eq!(
        names(&format!("{t} | $_[..2; 2..1]")),
        ["#(@(pages; name);\n  %(683; \"Iliad\");\n  %(474; \"Anna Karenina\"))"]
    );
    assert_eq!(
        names(&format!("{t} | $_[..2; @(2)]")),
        ["#(@(pages);\n  %(683);\n  %(474))"]
    );
    // a register holding no ordinal is the condition it always
    // was: null keeps no row (a name no push made refuses at parse
    // time, ruling 2026-11-04, so the null is pushed)
    assert_eq!(
        names(&format!("{t} | .nope(null) | $_[$.nope]")),
        ["#(@(name; pages))"]
    );
}
