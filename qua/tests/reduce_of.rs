//! `--of=expr` / `-o=expr` on every reducing aggregate (spec:
//! Aggregating Pipe, draft 164): the expression is read on each
//! item of the input in turn, as a key is, and the reduction runs
//! over the results. A key written as the one operand more than the
//! reducer takes is read as the option from 0.79 (the count, AS201:
//! `@| sum(::x)` is `@| sum(--of=::x)`), where it was refused with
//! the synopsis, and `sum(:n)` inside an expression stays `(:n |
//! sum)`.

use quarb::{QueryResult, Value};

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"rows":[{"k":"a","x":1,"p":2,"q":3},{"k":"b","x":3,"p":1,"q":1},{"k":"a","x":5,"p":2,"q":2}]}"#,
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
    let out = run(q).unwrap_or_else(|e| panic!("{q}: {e}"));
    assert_eq!(out.len(), 1, "{q}: {out:?}");
    out.into_iter().next().unwrap()
}

fn refuse(q: &str) -> String {
    match run(q) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} passed: {out:?}"),
    }
}

#[test]
fn the_option_reads_an_expression_on_each_item_over_the_context() {
    assert_eq!(one("/rows/* @| sum(--of=::x)"), "9");
    assert_eq!(one("/rows/* @| sum(-o=::x)"), "9");
    assert_eq!(one("/rows/* @| count(--of=::x)"), "3");
    assert_eq!(one("/rows/* @| max(--of=::x)"), "5");
    assert_eq!(one("/rows/* @| mean(--of=::x * ::p)"), "5.0");
    // an ordering reduction keeps the context, the results its topics
    assert_eq!(
        run("/rows/* @| sort(--of=::x * 2)").unwrap(),
        vec!["2", "6", "10"]
    );
    // with the listed operands, the options last
    assert_eq!(one("/rows/* @| percentile(50; --of=::x)"), "3");
    assert_eq!(
        run("/rows/* @| first(2; --of=::x)").unwrap(),
        vec!["1", "3"]
    );
    assert_eq!(one("/rows/* @| variance(--sample --of=::x)"), "4.0");
    // the position stays in reach: a node's own property
    assert_eq!(one("/rows/* | ::k @| join(\", \"; --of=$$_::x)"), "1, 3, 5");
    // a null result is a missing value
    assert_eq!(one("/rows/* @| sum(--of=::missing)"), "null");
}

#[test]
fn after_group_the_option_reads_each_member() {
    assert_eq!(
        run("/rows/* | %(::k; ::x) | .k(::k) @|{.k} sum(--of=:x)").unwrap(),
        vec!["6", "3"]
    );
    assert_eq!(
        run("/rows/* | %(::k; ::x; ::p) | .k(::k) @|{.k} mean(-o=:x * :p)").unwrap(),
        vec!["6.0", "3.0"]
    );
    // the spec's own example
    assert_eq!(
        run("/rows/* | %(::k; n = ::x) | .k(::k) @|{.k} sum(--of=:n) | %($.k; total = $_)")
            .unwrap(),
        vec!["%(k = \"a\"; total = 6)", "%(k = \"b\"; total = 3)"]
    );
    // a list topic without members: each item as the topic
    assert_eq!(one("= @(%(x = 1); %(x = 2)) | sum(--of=:x * 10)"), "30");
}

#[test]
fn a_numeric_reducer_over_lists_says_so() {
    let e = refuse("= @(@(1; 2; 3); @(10; 20)) | ... @| sum");
    assert!(
        e.contains("sum: the input holds lists, not numbers") && e.contains("'| ... @| sum'"),
        "{e}"
    );
    let e = refuse("= @(@(1; 2); @(3)) | ... @| mean");
    assert!(e.contains("mean: the input holds lists"), "{e}");
    // the two spellings it points at
    assert_eq!(
        run("= @(@(1; 2; 3); @(10; 20)) | ... | sum").unwrap(),
        vec!["6", "30"]
    );
    assert_eq!(one("= @(@(1; 2; 3); @(10; 20)) | ... | ... @| sum"), "36");
    // a list among numbers still reduces the numbers
    assert_eq!(one("= @(1; @(2); 3) | ... @| sum"), "4");
}

#[test]
fn a_reducer_in_a_body_over_a_group_takes_the_members_together() {
    assert_eq!(
        run(
            "/rows/* | %(::k; ::x) | .k(::k) @|{.k} %(k = $.k; n = count; s = ($_ | sum(--of=:x)))"
        )
        .unwrap(),
        [r#"%(k = "a"; n = 2; s = 6)"#, r#"%(k = "b"; n = 1; s = 3)"#]
    );
    assert_eq!(
        run("/rows/* | %(::k; ::x) | .k(::k) @|{.k} %(n = ($_ | count))").unwrap(),
        ["%(n = 2)", "%(n = 1)"]
    );
    // a navigation body still runs per member
    assert_eq!(
        run("/rows/* | %(::k; ::x) | .k(::k) @|{.k} %(xs = ($_ | :x | join(\",\")))").unwrap(),
        [r#"%(xs = "1,5")"#, r#"%(xs = "3")"#]
    );
}

#[test]
fn a_key_written_as_the_one_operand_is_read_as_the_option() {
    // The count (0.79; the user's ruling of 2026-12-09, AS201): a
    // reducer written with one operand over the most it takes reads
    // that operand on each member, as `--of` reads its key. Until
    // then it was refused with the signature.
    assert_eq!(one("/rows/* @| sum(::x)"), "9");
    assert_eq!(
        run("/rows/* | %(::k; ::x) | .k(::k) @|{.k} sum(:x)").unwrap(),
        vec!["6", "3"]
    );
    assert_eq!(one("/rows/* @| percentile(::x; 50)"), "3");
    assert_eq!(one("/rows/* @| variance(::x; --sample)"), "4.0");
    // two operands, and one beside the option, are refused
    let e = refuse("/rows/* @| sum(::x; ::p)");
    assert!(
        e.contains("'sum' takes no operand, 2 given") && e.contains("signature"),
        "{e}"
    );
    let e = refuse("/rows/* @| sum(::x; --of=::p)");
    assert!(e.contains("'sum' takes no operand, 1 given"), "{e}");
    // the positional word is retired with the pointer to the switch
    let e = refuse("/rows/* @| variance(sample)");
    assert!(
        e.contains("'sample' is an option: write var(--sample)"),
        "{e}"
    );
    let e = refuse("/rows/* | ::x @| zscore(sample; ::k)");
    assert!(
        e.contains("'sample' is an option: write zscore(--sample)"),
        "{e}"
    );
    // nested, the first argument is the input: `(:x | sum)`
    assert_eq!(
        run("/rows/* | %(::k; ::x) | .k(::k) @|{.k} %($.k; total = sum(:x))").unwrap(),
        vec!["%(k = \"a\"; total = 6)", "%(k = \"b\"; total = 3)"]
    );
    // the option needs its expression; an unknown option refuses
    let e = refuse("/rows/* @| sum(--of)");
    assert!(
        e.contains("option '--of' of 'sum' takes a value ('--of=expr')"),
        "{e}"
    );
    let e = refuse("/rows/* @| sum(--foo=1)");
    assert!(
        e.contains(
            "'sum' has no option '--foo'; the signature: sum{stream}(-o|--of=expr? -b|--by=col…)"
        ),
        "{e}"
    );
    // a keyed aggregate keeps its key operand
    assert_eq!(
        run("/rows/* | ::x @| sort_by($_) | ::x")
            .unwrap_or_default()
            .len(),
        3
    );
}

#[test]
fn the_option_round_trips_through_unparse() {
    for q in [
        "/rows/* @| sum(--of=::x)",
        "/rows/* @| mean(--of=::x * ::p)",
        "/rows/* | %(::k; ::x) | .k(::k) @|{.k} variance(--sample --of=:x)",
    ] {
        let printed = quarb::Query::parse(q, &doc()).unwrap().canonical();
        let again = quarb::Query::parse(&printed, &doc()).unwrap().canonical();
        assert_eq!(printed, again, "{q}");
    }
}

/// `min` and `max` over lists and nothing they compare are refused as
/// the numeric reducers are (ruling 2026-11-22: "refuse min and max
/// there as sum, mean and median are refused"); the answer was a null
/// without a word.
#[test]
fn the_least_and_the_greatest_over_lists_say_so() {
    let e = refuse("= @(@(1; 2; 3); @(10; 20)) | ... @| max");
    assert!(
        e.contains("max: the input holds lists, not values it compares")
            && e.contains("'| max' reduces each list")
            && e.contains("'| ... @| max' reduces all their items"),
        "{e}"
    );
    let e = refuse("= @(@(1; 2); @(3)) | ... @| min");
    assert!(e.contains("min: the input holds lists"), "{e}");
    // the two spellings it points at
    assert_eq!(
        run("= @(@(1; 2; 3); @(10; 20)) | ... | max").unwrap(),
        vec!["3", "20"]
    );
    assert_eq!(one("= @(@(1; 2; 3); @(10; 20)) | ... | ... @| max"), "20");
    // a list among values still reduces the values
    assert_eq!(one("= @(1; @(2); 3) | ... @| max"), "3");
}

/// In a body fed its context a read inside the body's parentheses is
/// every member's, after either pipe (ruling 2026-11-22). The
/// aggregation pipe meets one thread there, so its `--of=` read is the
/// members' list and a numeric reducer refuses it; it answered from
/// the first member's node alone. The plain pipe reduces the members.
#[test]
fn a_read_after_the_aggregation_pipe_in_a_body_is_every_members() {
    // what the body itself reads, and the plain pipe's reduction
    assert_eq!(
        run("/rows/* | .k(::k) @|{.k} %(s = ($_ | sum(--of=::x)); x = ::x)").unwrap(),
        ["%(s = 6; x = @(1; 5))", "%(s = 3; x = @(3))"]
    );
    assert_eq!(
        run("/rows/* | .k(::k) @|{.k} %(m = ($_ | max(--of=::x)))").unwrap(),
        ["%(m = 5)", "%(m = 3)"]
    );
    // the aggregation pipe: one thread, the read a list, refused
    let e = refuse("/rows/* | .k(::k) @|{.k} %(s = ($_ @| sum(--of=::x)))");
    assert!(e.contains("sum: the input holds lists, not numbers"), "{e}");
    let e = refuse("/rows/* | .k(::k) @|{.k} %(m = ($_ @| max(--of=::x)))");
    assert!(e.contains("max: the input holds lists"), "{e}");
    let e = refuse("/rows/* @| %(s = ($_ @| sum(--of=::x)))");
    assert!(e.contains("sum: the input holds lists"), "{e}");
    // the spread hands it the members as threads
    assert_eq!(
        one("/rows/* @| %(s = (@@_ | ... @| sum(--of=::x)))"),
        "%(s = 9)"
    );
}

/// Lists beside the values a reducer or an association takes are
/// skipped, the answer being that of the rest, and the run says so
/// (LISTS_SKIPPED, ruling 2026-11-22: "cover the warning as well"):
/// one warning per command when the run ends, with their count and
/// the first of them. Where nothing is taken the command is refused
/// instead, and nothing is said where no list is skipped.
#[test]
fn lists_skipped_beside_values_are_told_once_per_command() {
    let doc = quarb_json::JsonAdapter::parse(
        r#"{"rows":[{"k":"a","m":1,"y":2},{"k":"a","m":2,"y":4},{"k":"b","m":[4,5],"y":6},
                    {"k":"b","m":[7],"y":8},{"k":"a","m":3,"y":7}]}"#,
    )
    .unwrap();
    let outcome = |q: &str| {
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
    };
    // a numeric reducer after the aggregation pipe: threads hold the lists
    let (values, told) = outcome("/rows/*::m @| sum");
    assert_eq!(values, ["6"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("warning LISTS_SKIPPED")
            && told[0].contains(
                "sum: 2 values are lists (the first: @(4; 5)) and were skipped beside the numbers"
            )
            && told[0].contains("'| ... @| sum' where threads hold them")
            && told[0].contains("'| flatten | sum' inside one list"),
        "{told:?}"
    );
    // the least and the greatest
    let (values, told) = outcome("/rows/*::m @| max");
    assert_eq!(values, ["3"]);
    assert!(
        told.len() == 1
            && told[0].contains("max: 2 values are lists")
            && told[0].contains("skipped beside the values it compares"),
        "{told:?}"
    );
    // a list inside the one list, on the plain pipe
    let (values, told) = outcome("= @(1; @(2); 3) | sum");
    assert_eq!(values, ["4"]);
    assert!(
        told.len() == 1 && told[0].contains("sum: 1 value is a list (@(2)) and was skipped"),
        "{told:?}"
    );
    // the two spellings it names take every item, and nothing is told
    assert_eq!(
        outcome("= @(1; @(2); 3) | flatten | sum"),
        (vec!["6".to_string()], vec![])
    );
    assert_eq!(
        outcome("/rows/*::m | ... @| sum"),
        (vec!["22".to_string()], vec![])
    );
    // an association: the threads whose read is a list
    let (values, told) = outcome("/rows/* @| corr(::m; ::y) | round(4)");
    assert_eq!(values, ["0.9934"]);
    assert!(
        told.len() == 1
            && told[0].contains(
                "corr: 2 threads read a list (the first: @(4; 5)) and were skipped beside the pairs"
            ),
        "{told:?}"
    );
    // one line for a command however many partitions it ran over,
    // and one per command
    let (values, told) = outcome("/rows/* | .k($THREAD mod 2) @|{.k} sum(--of=::m)");
    assert_eq!(values, ["4", "2"]);
    assert!(
        told.len() == 1 && told[0].contains("sum: 2 values are lists"),
        "{told:?}"
    );
    let (values, told) = outcome(
        "/rows/* | .k($THREAD mod 2) @|{.k} %(s = ($_ | sum(--of=::m)); t = ($_ | max(--of=::m)))",
    );
    assert_eq!(values, ["%(s = 4; t = 3)", "%(s = 2; t = 2)"]);
    assert_eq!(told.len(), 2, "{told:?}");
    // nothing skipped, nothing told; `count` takes a list as a value
    assert_eq!(
        outcome("/rows/*::y @| sum"),
        (vec!["27".to_string()], vec![])
    );
    assert_eq!(
        outcome("/rows/*::m @| count"),
        (vec!["5".to_string()], vec![])
    );
    // nothing taken: the refusal, and no warning beside it
    let run = quarb::Run::ambient();
    let e = quarb::Query::parse(r#"/rows/*[::k = "b"]::m @| sum"#, &doc)
        .unwrap()
        .run(&doc, &run)
        .unwrap_err()
        .to_string();
    assert!(e.contains("sum: the input holds lists, not numbers"), "{e}");
}
