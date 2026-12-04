//! Fragments with parameters, run (spec: Fragments, call by name):
//! a form parameter stands where the form it binds would stand — as
//! a literal count the command reads, as a slice bound, as a group's
//! key, as a bare record field — and the run answers as the written
//! query does.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"rows":[
            {"name":"Iliad","pages":683},
            {"name":"Anna Karenina","pages":474},
            {"name":"Odyssey","pages":541}]}"#,
    )
    .unwrap()
}

fn rows(q: &str) -> Vec<String> {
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

fn one(q: &str) -> String {
    let v = rows(q);
    assert_eq!(v.len(), 1, "{q}: {v:?}");
    v.into_iter().next().unwrap()
}

#[test]
fn a_bound_literal_is_the_count_the_command_reads() {
    assert_eq!(
        one("def &top($n): @| first($n) @| count; /rows/* @| &top(2)"),
        "2"
    );
    assert_eq!(
        one("def &tail($n): @| last($n) @| count; /rows/* @| &tail(2)"),
        "2"
    );
    assert_eq!(
        rows("def &band($r): @| first($r) | ::name; /rows/* @| &band(2..3)"),
        vec!["Anna Karenina", "Odyssey"]
    );
}

#[test]
fn a_bound_integer_is_the_slice_bound() {
    assert_eq!(one("def &f($n): @| [..$n] @| count; /rows/* @| &f(2)"), "2");
    assert_eq!(one("def &f($n): @| [$n..] @| count; /rows/* @| &f(3)"), "1");
    assert_eq!(one("def &g($n): /rows/*[..$n] @| count; &g(1)"), "1");
}

#[test]
fn a_bound_form_names_a_key_and_a_field() {
    assert_eq!(
        one("def &per($key): | .k($key) @|{.k} count @| count; /rows/* | &per(::pages)"),
        "3"
    );
    assert_eq!(
        rows("def &card($extra): | %(::name; $extra) | :pages; /rows/* | &card(::pages)"),
        vec!["683", "474", "541"]
    );
}

/// A predicate fragment after a pipe is its brackets written there
/// (ruling 2026-11-22: "@| &pred should work exactly like pred's
/// actual expansion in that position"): after `@|` the thread filter
/// or the selection of threads, after `|` the filter's accepted
/// spelling; what the written brackets are refused for, the fragment
/// is refused for.
#[test]
fn a_predicate_fragment_after_a_pipe_is_its_brackets_written_there() {
    let err = |q: &str| {
        quarb::Query::parse(q, &doc())
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    // a condition is the thread filter after either pipe
    for pipe in ["@|", "|"] {
        assert_eq!(
            rows(&format!(
                "def &long: [::pages > 500]; /rows/* {pipe} &long | ::name"
            )),
            vec!["Iliad", "Odyssey"]
        );
    }
    assert_eq!(
        one("def &long: [::pages > 500]; /rows/* @| &long @| count"),
        "2"
    );
    // its parameters bound, and two brackets one filter
    assert_eq!(
        rows("def &over($col; $n): [$col > $n]; /rows/* @| &over(::pages; 600) | ::name"),
        vec!["Iliad"]
    );
    assert_eq!(
        rows("def &mid: [::pages > 500][::pages < 600]; /rows/* @| &mid | ::name"),
        vec!["Odyssey"]
    );
    // an ordinal predicate selects threads after `@|`
    assert_eq!(
        rows("def &second: [2]; /rows/* @| &second | ::name"),
        vec!["Anna Karenina"]
    );
    assert_eq!(
        rows("def &upto($n): [..$n]; /rows/* @| &upto(2) | ::name"),
        vec!["Iliad", "Anna Karenina"]
    );
    assert_eq!(
        rows("def &ends: [1; 3]; /rows/* @| &ends | ::name"),
        vec!["Iliad", "Odyssey"]
    );
    // after `|` it is refused as `| [n]` is, naming the invocation
    // that selects
    let e = err("def &second: [2]; /rows/* | &second | ::name");
    assert!(
        e.contains("the threads are selected after the aggregation pipe: '@| &second'"),
        "{e}"
    );
    // an ordinal predicate beside other brackets is refused after either pipe,
    // as `@| [cond][n]` is; at a step it refines as it did
    for pipe in ["@|", "|"] {
        let e = err(&format!(
            "def &mix: [::pages > 500][2]; /rows/* {pipe} &mix | ::name"
        ));
        assert!(
            e.contains("is an ordinal predicate beside other brackets ('[::pages > 500][2]')"),
            "{e}"
        );
    }
    assert_eq!(
        rows("def &mix: [::pages > 500][2]; /rows/*&mix::name"),
        vec!["Odyssey"]
    );
    // a macro that answers brackets follows the same rule
    assert_eq!(
        rows("macro &over($col): q([$col > 500]); /rows/* @| &over(::pages) | ::name"),
        vec!["Iliad", "Odyssey"]
    );
    assert_eq!(
        rows("macro &over($col): q([$col > 500]); /rows/* | &over(::pages) | ::name"),
        vec!["Iliad", "Odyssey"]
    );
}

/// A bracket whose parameter is bound reads as the written bracket
/// does (spec: Fragments, "a bound form stands wherever the written
/// form would stand"). Until 0.73 a lone parameter stayed a truth
/// test when bound, so `&nth(2)` kept every thread while its
/// expansion printed `[2]`.
#[test]
fn a_bound_lone_parameter_in_a_bracket_is_the_written_bracket() {
    let err = |q: &str| {
        quarb::Query::parse(q, &doc())
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    // a literal is the ordinal: in a predicate fragment at a step
    // and after `@|`, in a query fragment, in a pipeline fragment
    assert_eq!(
        rows("def &nth($n): [$n]; /rows/*&nth(2)::name"),
        vec!["Anna Karenina"]
    );
    assert_eq!(
        rows("def &nth($n): [$n]; /rows/*&nth(-1)::name"),
        vec!["Odyssey"]
    );
    assert_eq!(
        rows("def &nth($n): [$n]; /rows/* @| &nth(2) | ::name"),
        vec!["Anna Karenina"]
    );
    assert_eq!(
        rows("def &row($n): /rows/*[$n]::name; &row(3)"),
        vec!["Odyssey"]
    );
    assert_eq!(
        rows("def &f($n): @| [$n] | ::name; /rows/* @| &f(1)"),
        vec!["Iliad"]
    );
    assert_eq!(
        rows("macro &nth($n): q([$n]); /rows/* @| &nth(2) | ::name"),
        vec!["Anna Karenina"]
    );
    // a condition stays the condition
    assert_eq!(
        rows("def &nth($n): [$n]; /rows/*&nth(::pages < 500)::name"),
        vec!["Anna Karenina"]
    );
    assert_eq!(
        rows("def &f($c): | [$c] | ::name; /rows/* | &f(::pages < 500)"),
        vec!["Anna Karenina"]
    );
    // an ordinal predicate after the plain pipe is refused as the written one
    // is, in a predicate fragment and in a pipeline fragment
    let e = err("def &nth($n): [$n]; /rows/* | &nth(2) | ::name");
    assert!(
        e.contains("the threads are selected after the aggregation pipe: '@| &nth'"),
        "{e}"
    );
    let e = err("def &f($n): | [$n]; /rows/* | &f(2)");
    assert!(
        e.contains("'&f' puts an ordinal predicate after the plain pipe ('| [2]')"),
        "{e}"
    );
    // on the map pipe it is the slice the written bracket is
    assert_eq!(
        one("def &f($n): | @(10; 20; 30) $| [$n]; = 0 | &f(2)"),
        "@(20)"
    );
    assert_eq!(
        one("def &f($n): | @(10; 20; 30) $| [$n]; = 0 | &f($_ > 10)"),
        "@(20; 30)"
    );
}
