//! A literal written bare that glues a magnitude to a built-in unit
//! is the value it writes, where it is written (spec: Glued
//! literals; the user's ruling of 2026-11-29, relayed by lang:
//! "agreed on both. Note that the first one applies only on built in
//! units, not custom units. Custom units should not be parsed in
//! text").
//!
//! The bare word was a text, which arithmetic read and which a
//! comparison beside another text read too. With two texts compared
//! as texts, `[::took > 2h]` compared two texts; the literal now says
//! what it is, and keeps its glued spelling as its text.

use quarb::{QueryResult, Value};

fn answers_over(q: &str, json: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse(json).unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

fn answer(q: &str) -> String {
    answers_over(q, "{}").join(" ")
}

#[test]
fn the_literal_is_the_value_and_prints_as_written() {
    for (q, a) in [
        // one unit: the value, printed glued
        ("= 2h", "2h"),
        ("= 90min", "90min"),
        ("= 1500m", "1500m"),
        ("= -2h", "-2h"),
        // the magnitude as a number prints
        ("= 1.50kg", "1.5kg"),
        // a span of several units has no one unit to stay glued to
        ("= 5d3h", "5d 3h"),
        ("= 1h30min", "1h 30min"),
        // its kind
        ("= 2h | type", "duration"),
        ("= 3kg | type", "quantity"),
        ("= 5d3h | type", "duration"),
        // inside a structure
        ("= %(a = 2h; b = 1500m)", "%(a = 2h; b = 1500m)"),
    ] {
        assert_eq!(answer(q), a, "{q}");
    }
}

#[test]
fn it_computes_and_a_computed_value_prints_canonically() {
    for (q, a) in [
        ("= 2h + 30min", "2.5_h"),
        ("= 2h - 30min", "1.5_h"),
        ("= 1500m + 2km", "3500_m"),
        ("= 2km + 500m", "2.5_km"),
        ("= 2h * 3", "6_h"),
        ("= 2h | convert(min)", "120_min"),
        ("= 2h | magnitude", "2"),
        ("= 1900-01-01 + 12d", "1900-01-13"),
    ] {
        assert_eq!(answer(q), a, "{q}");
    }
    // the no-guess rule stands: a bare number does not lift into a
    // sum beside a span
    let doc = quarb_json::JsonAdapter::parse("{}").unwrap();
    let e = quarb::run("= 12d + 300", &doc).unwrap_err().to_string();
    assert!(
        e.contains("the sum of a quantity and a number without a unit"),
        "{e}"
    );
}

#[test]
fn it_compares_and_orders_as_the_value() {
    for (q, a) in [
        ("= 2h = 2_h", "true"),
        ("= 2h = 120min", "true"),
        ("= 2h < 150min", "true"),
        ("= 1500m > 1km", "true"),
        // a text beside it is read as its kind
        (r#"= "PT2H" = 2h"#, "true"),
        (r#"= "90min" < 2h"#, "true"),
        // the keyed commands take it as the value: one order, one
        // class for the three writings of two hours
        ("= @(2h; 90min; 10min) | sort", "@(10min; 90min; 2h)"),
        ("= @(2km; 1500m; 3mi) | sort", "@(1500m; 2km; 3mi)"),
        ("= @(2h; 2_h; 120min) | unique", "@(2h)"),
    ] {
        assert_eq!(answer(q), a, "{q}");
    }
    // the comparison a filter writes: the property's text is read as
    // a span because the literal beside it is one
    assert_eq!(
        answers_over(
            "/*[::took > 2h]::id",
            r#"[{"id":1,"took":"3h"},{"id":2,"took":"45min"},{"id":3,"took":"PT4H"}]"#
        ),
        ["1", "3"]
    );
}

#[test]
fn its_text_is_the_glued_spelling() {
    for (q, a) in [
        // the concatenation, on either side
        (r#"= 2h ++ "x""#, "2hx"),
        (r#"= "x" ++ 2h"#, "x2h"),
        // a command that takes texts, a pattern
        ("= 2h | upper", "2H"),
        ("= 2h == (/^2/)", "true"),
    ] {
        assert_eq!(answer(q), a, "{q}");
    }
    // the canonical spelling is no text on the left of `++`, as it
    // was not
    let doc = quarb_json::JsonAdapter::parse("{}").unwrap();
    let e = quarb::run(r#"= 2_h ++ "x""#, &doc).unwrap_err().to_string();
    assert!(e.contains("a duration takes no concatenation"), "{e}");
}

#[test]
fn a_word_that_names_no_built_in_unit_stays_a_text() {
    for q in [
        "= 2nd | type",
        "= 3rd | type",
        "= 10k | type",
        "= 2x | type",
        "= 4x4 | type",
        "= 1080p | type",
        // a unit only a source could declare: never read out of a
        // bare word, its quantity is written `3_U`
        "= 3U | type",
        // a quoted literal is a text, whatever it writes
        r#"= "2h" | type"#,
    ] {
        assert_eq!(answer(q), "text", "{q}");
    }
    // and a number stays a number
    assert_eq!(answer("= 1E3 | type"), "float");
    assert_eq!(answer("= 12 | type"), "int");
    // the calendar's units make a literal too, a calendar offset,
    // which is no span; a fraction glued to one is the quantity as
    // well since 0.80 (the user's ruling of 2026-12-22, L96)
    assert_eq!(answer("= 1y | type"), "quantity");
    assert_eq!(answer("= 18mo | type"), "quantity");
    assert_eq!(answer("= 1.5y | type"), "quantity");
}
