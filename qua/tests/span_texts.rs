//! A text that writes a span meets the span beside a TYPED value
//! (spec: The durational coercion: a value has it "when it is a
//! duration, unit text in a time unit, an ISO-8601 duration, or span
//! text"): a duration the query writes, or a read under a unit.
//! Two texts are two texts, whatever they write (the user's ruling
//! of 2026-11-29): `"PT1H" = "1h"` is false, and a join on two text
//! keys meets the same spelling alone; the unit on one side of the
//! condition reads the other. (For two days two span texts compared
//! as spans, my 8dd243ef; the rule ends that.)

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"a":[{"id":1,"span":"PT1H"},{"id":2,"span":"2h"},{"id":3,"span":"x"}],
            "b":[{"k":"60min","label":"hour"},{"k":"PT2H","label":"two"},
                 {"k":"y","label":"none"}]}"#,
    )
    .unwrap()
}

fn run(q: &str) -> Vec<String> {
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc())
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&doc(), &run)
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

#[test]
fn a_span_text_meets_a_typed_span_whatever_writes_it() {
    for (q, answer) in [
        (r#"= "PT1H" = 1_h"#, "true"),
        (r#"= "PT1H" = 60_min"#, "true"),
        (r#"= "PT1H" != 1_h"#, "false"),
        (r#"= "P1D" = 24_h"#, "true"),
        // span text of several parts
        (r#"= "1h30min" = 90_min"#, "true"),
        (r#"= "1h 30min" = 90_min"#, "true"),
        // and they order as spans
        (r#"= "PT1H" < 90_min"#, "true"),
        (r#"= "PT1H" > 90_min"#, "false"),
        (r#"= "PT1H" = 2_h"#, "false"),
        // a designation that carries its own count (Arabic's one day)
        (r#"= "يوم" = 1_d"#, "true"),
        // a unit with no number is a word
        (r#"= "week" = 7_d"#, "false"),
        // unit text, as it was
        (r#"= "1h" = 60_min"#, "true"),
        (r#"= "5 km" = 5000_m"#, "true"),
        // two texts are two texts
        (r#"= "PT1H" = "1h""#, "false"),
        (r#"= "1h30min" = "90min""#, "false"),
        (r#"= "PT1H" < "90min""#, "false"),
        (r#"= "PT1H" = "PT1H""#, "true"),
    ] {
        assert_eq!(run(q), [answer], "{q}");
    }
}

#[test]
fn a_predicate_and_a_join_find_the_span_beside_a_typed_side() {
    assert_eq!(run(r#"/a/*[::span = 1_h]::id"#), ["1"]);
    assert_eq!(run(r#"/a/*[::span < 90_min]::id"#), ["1"]);
    assert_eq!(run(r#"/a/*[::span<_h> = 1_h]::id"#), ["1"]);
    assert_eq!(run(r#"/b/*[::k = 1_h]::label"#), ["hour"]);
    // against a quoted text the read is a text
    assert_eq!(run(r#"/a/*[::span = "1h"]::id"#), Vec::<String>::new());
    // a correlation, which files its keys: two text keys meet by
    // their spelling, and the unit on one side reads the other
    assert_eq!(
        run("/a/* <=> /b/*[::k = $$0::span] | ::id"),
        Vec::<String>::new()
    );
    assert_eq!(
        run("/a/* <=> /b/*[::k<_min> = $$0::span] | ::id"),
        ["1", "2"]
    );
    assert_eq!(
        run("/a/* .A | ^/b/*[::k<_min> = $$.A::span] | %(id = $$.A::id; ::label)"),
        [
            r#"%(id = 1; label = "hour")"#,
            r#"%(id = 2; label = "two")"#
        ]
    );
}
