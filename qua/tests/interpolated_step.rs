//! A step named by an interpolated text (spec: Escaping, "double
//! quotes are interpolated"; the user's rulings of 2026-11-29,
//! relayed by lang: "agreed, steps as well", and of the first cut
//! "If there is a quick fix ... let's make it work even if it
//! doesn't cover all cases for now"). `/"${$.k}"/1` was a parse
//! error. It is read as any node on the axis whose name is that
//! text, `/*[:name = "${$.k}"]`: nothing new walks, the text is read
//! for each thread from its regulae, the printer shows the condition,
//! and such a step is no name a plan could look up.

use quarb::{Defs, QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"books":[{"title":"Anna Karenina","tags":["novel"]},
                     {"title":"Iliad","tags":["epic","verse"]}],
            "shelf":{"a":1}}"#,
    )
    .unwrap()
}

fn answers(q: &str) -> Vec<String> {
    match quarb::run(q, &doc()).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

#[test]
fn a_step_takes_its_name_from_a_regula() {
    assert_eq!(
        answers(r#"^ | "books" | .k | /"${$.k}"/1/title::"#),
        ["Anna Karenina"]
    );
    assert_eq!(answers(r#"^ | "books" | .k | /"${$.k}"/* @| count"#), ["2"]);
    assert_eq!(answers(r#"^ | "shelf" | .k | /"${$.k}"/a::"#), ["1"]);
    // a part of the name, a later step, the descendant axis
    assert_eq!(
        answers(r#"^ | "tit" | .k | /books/*/"${$.k}le"::"#),
        ["Anna Karenina", "Iliad"]
    );
    assert_eq!(answers(r#"^ | "books" | .k | //"${$.k}" @| count"#), ["1"]);
    // inside a predicate's path
    assert_eq!(
        answers(r#"^ | "tags" | .k | /books/*[/"${$.k}"/*:: = "epic"]/title::"#),
        ["Iliad"]
    );
    // a name that names nothing answers nothing
    assert_eq!(
        answers(r#"^ | "none" | .k | /"${$.k}"/1/title:: @| count"#),
        ["0"]
    );
    // a quoted name with nothing to expand is the name it was
    assert_eq!(answers(r#"/"books"/1/title::"#), ["Anna Karenina"]);
}

#[test]
fn the_printer_shows_the_condition() {
    assert_eq!(
        quarb::expand(r#"= "books" | .k | /"${$.k}"/1/title::"#, &Defs::default()).unwrap(),
        r#"= "books" | .k | /*[:name = "$.k"]/1/title::"#
    );
}
