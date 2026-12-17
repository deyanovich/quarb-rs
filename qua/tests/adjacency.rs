//! The adjacency rule (spec: Pipelines, "Stdin"; draft 163): a
//! built-in after a pipe reads its input from the pipe and never
//! names it. One operand more than it takes is the nested form, the
//! first of them its input (the count rule, 0.79); two more are
//! refused with the synopsis. Inside an expression the first
//! operand is the input and the rest is held to the same bound.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(r#"{"rows":[{"k":"a","x":1},{"k":"b","x":3},{"k":"a","x":5}]}"#)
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
    let v = run(q).unwrap();
    assert_eq!(v.len(), 1, "{q}: {v:?}");
    v.into_iter().next().unwrap()
}

fn refuse(q: &str) -> String {
    run(q).unwrap_err().to_string()
}

#[test]
fn a_command_after_a_pipe_reads_its_input_from_the_pipe() {
    assert_eq!(one("= \"abc\" | upper"), "abc".to_uppercase());
    assert_eq!(one("= 3.14159 | round(2)"), "3.14");
    assert_eq!(one("= @(1; 2) | sum"), "3");
    assert_eq!(one("= 5 | + 1"), "6");
    // After a pipe the pipe fills the stdin slot and the operands
    // fill the parameters that remain (spec: The stdin slot, ruling
    // 2026-11-02). One operand more than the command takes is the
    // nested form, the first operand the input in the pipe's place
    // (the count rule, 0.79; the user's ruling of 2026-12-08: "yes,
    // every value"). Until 0.79 each of these was refused, `$_`
    // there with a pointer to the pipe.
    assert_eq!(one("= 3.14159 | round($_; 2)"), "3.14");
    assert_eq!(one("= \"a\" | upper(\"b\")"), "B");
    assert_eq!(one("= \"a\" | upper($_)"), "A");
    assert_eq!(one("= 1 | date(2013-01-01) + 1_d"), "2013-01-02");
    assert_eq!(one("= 3.14159 | round(2; 3)"), "2.0");
    // a null topic changes nothing of it
    assert_eq!(one("= null | mi(22; 355; 690; 71275) | round(2)"), "2.68");
    assert_eq!(one("= 5 | mi(22; 355; 690; 71275) | round(2)"), "2.68");
    // ... and at the head of an expression the first operand is
    // the slot, so the full form stands.
    assert_eq!(one("= mi(22; 355; 690; 71275) | round(2)"), "2.68");
    assert_eq!(one("= 5 | mi(22; 355; 690) | round(2)"), "-1.18");
    // two operands more are refused with the synopsis
    let e = refuse("= 5 | mi(22; 355; 690; 71275; 1)");
    assert!(
        e.contains("'mi' takes 3 operands at most, 5 given; the signature: mi{f_xy}(f_x; f_y; n)"),
        "{e}"
    );
    let e = refuse("= 3.14159 | round(2; 3; 4)");
    assert!(
        e.contains(
            "'round' takes 1 operand at most, 3 given; the signature: round{number}(places?)"
        ),
        "{e}"
    );
    let e = refuse("= \"a\" | upper(\"b\"; \"c\")");
    assert!(e.contains("'upper' takes no operand, 2 given"), "{e}");
    // a reducer has the count as well (the user's ruling of
    // 2026-12-09, AS201): after the plain pipe the nested form,
    // after the aggregation pipe the operand read on each member,
    // as `--of` reads its key. Each was refused until 0.79, `$_`
    // with a pointer to the pipe.
    assert_eq!(one("= @(1; 2) | sum($_)"), "3");
    assert_eq!(one("/rows/* | ::x @| count($_)"), "3");
    assert_eq!(one("/rows/* @| sum(::x)"), "9");
    // a surplus `$_` keeps that pointer where the call without it
    // is one the command takes
    let e = refuse("= @(1; 2) | sum($_; $_)");
    assert!(
        e.contains("sum reads its input from the pipe: write | sum"),
        "{e}"
    );
}

#[test]
fn inside_an_expression_the_first_argument_is_the_input() {
    assert_eq!(one("= upper(\"abc\")"), "ABC");
    assert_eq!(one("= round(3.14159; 2)"), "3.14");
    assert_eq!(one("= sum(@(1; 2))"), "3");
    assert_eq!(one("= @(1; 2) | (0 + sum($_))"), "3");
    let e = refuse("= sum(1; 2)");
    assert!(
        e.contains("'sum' inside an expression takes its input and no operand after it, 1 given"),
        "{e}"
    );
    let e = refuse("= count(@(1); 2)");
    assert!(
        e.contains("'count' inside an expression takes its input"),
        "{e}"
    );
}

#[test]
fn a_reduction_reads_its_field_through_of_and_a_keyed_aggregate_takes_the_topic_as_a_key() {
    // draft 164: the field to reduce is the `--of` option. A key
    // written as the one operand is read as that option from 0.79
    // (the count, AS201; refused until then)
    assert_eq!(
        run("/rows/* | %(k = ::k; x = ::x) | .k($_:k) @|{.k} sum(--of=:x)").unwrap(),
        vec!["6", "3"]
    );
    assert_eq!(
        run("/rows/* | %(k = ::k; x = ::x) | .k($_:k) @|{.k} variance(--sample -o=:x)").unwrap(),
        vec!["8.0", "null"]
    );
    assert_eq!(
        run("/rows/* | %(k = ::k; x = ::x) | .k($_:k) @|{.k} sum(:x)").unwrap(),
        vec!["6", "3"]
    );
    let e = run("/rows/* | %(k = ::k; x = ::x) | .k($_:k) @|{.k} sum(:x; :k)").unwrap_err();
    assert!(
        e.to_string().contains("'sum' takes no operand, 2 given"),
        "{e}"
    );
    // `$_` is a key of a keyed aggregate, so a surplus there is a
    // count, never the misplaced input
    assert_eq!(
        run("/rows/* | %(k = ::k; x = ::x) @| unique_by($_:k; $_:x) @| count").unwrap(),
        vec!["3"]
    );
    let e = refuse("/rows/* | ::x @| top(1; $_; ::x)");
    assert!(e.contains("'top' takes 2 operands at most, 3 given"), "{e}");
}

#[test]
fn a_distance_after_a_pipe_takes_the_other_text_or_the_pair() {
    // The inventory pairs `levenshtein(a; other)` with
    // `levenshtein(other)`: the head form's first operand is the
    // input, and after a pipe the pipe's text is.
    assert_eq!(one(r#"= levenshtein("kitten"; "sitting")"#), "3");
    assert_eq!(one(r#"= "kitten" | levenshtein("sitting")"#), "3");
    // The pair written in full after a pipe is the nested form, the
    // pipe's text unread (the count rule, 0.79; refused until then).
    assert_eq!(one(r#"= "kitten" | levenshtein("sitting"; "x")"#), "7");
    assert_eq!(one(r#"= "kitten" | jaro_winkler("sitting"; "x")"#), "0.0");
    // a third text is refused
    let e = refuse(r#"= "kitten" | levenshtein("sitting"; "x"; "y")"#);
    assert!(
        e.contains("'levenshtein' takes 1 operand at most, 3 given"),
        "{e}"
    );
    let e = refuse(r#"= "kitten" | jaro_winkler("sitting"; "x"; "y")"#);
    assert!(
        e.contains("'jaro_winkler' takes 1 operand at most, 3 given"),
        "{e}"
    );
}
