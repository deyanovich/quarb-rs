//! A quantifier's facts by their own words (rulings 2026-11-21).
//!
//! `$iter` is the repetition a quantifier is making, of a quantified
//! walk and of a quantified push alike, one for the first; `$iter2`
//! the quantifier around it, and so on outward, the numbers counting
//! the quantifiers that enclose the read, nearest first. A walk's
//! steps and total are `$steps` and `$total`, and the totals under
//! every brace the list `@total`, with the same numbers (a `$` word
//! is one value, the `@` word a list). `$STEPS` is the steps a
//! thread has taken since the query began, and `$ORD` its ordinal:
//! the globals of the language are in capitals. Until 0.73 a walk's
//! four were read off the edge accessor (`$-:round`, `$-:steps`,
//! `$-:total`, `$-:costs`), the round read the step count, a push
//! had no counter, and the ordinal was `$ord`.

use quarb::{QueryResult, Value};

/// A chain seven deep under the root: a, b, c, d, e, f, g.
const CHAIN: &str = r#"{"a": {"b": {"c": {"d": {"e": {"f": {"g": 1}}}}}}}"#;
/// A list of three and a chain five deep.
const MIXED: &str = r#"{"list": [5, 7, 9], "a": {"b": {"c": {"d": {"e": 1}}}}}"#;

fn rows_of(doc: &str, q: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse(doc).unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        other => panic!("{q}: expected values, got {other:?}"),
    }
}

fn rows(q: &str) -> Vec<String> {
    rows_of(CHAIN, q)
}

fn refused_of(doc: &str, q: &str) -> String {
    let doc = quarb_json::JsonAdapter::parse(doc).unwrap();
    match quarb::run(q, &doc) {
        Ok(v) => panic!("{q}: expected a refusal, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

fn refused(q: &str) -> String {
    refused_of(CHAIN, q)
}

const FACTS: &str = "%(:name; i = $iter; s = $steps)";

#[test]
fn a_group_of_one_step_has_as_many_rounds_as_steps() {
    assert_eq!(
        rows(&format!("/a(/*){{1;3}} | {FACTS}")),
        [
            r#"%(name = "b"; i = 1; s = 1)"#,
            r#"%(name = "c"; i = 2; s = 2)"#,
            r#"%(name = "d"; i = 3; s = 3)"#,
        ]
    );
    // a constructor names the fields by the words
    assert_eq!(
        rows("/a(/*){1;2} | %($iter; $steps)"),
        ["%(iter = 1; steps = 1)", "%(iter = 2; steps = 2)"]
    );
}

#[test]
fn a_group_of_several_steps_counts_its_repetitions() {
    let open = [
        r#"%(name = "c"; i = 1; s = 2)"#,
        r#"%(name = "e"; i = 2; s = 4)"#,
        r#"%(name = "g"; i = 3; s = 6)"#,
    ];
    assert_eq!(rows(&format!("/a(/*/*){{1;3}} | {FACTS}")), open);
    assert_eq!(rows(&format!("/a(/*/*)+ | {FACTS}")), open);
    assert_eq!(
        rows(&format!("/a(/*/*){{2}} | {FACTS}")),
        [r#"%(name = "e"; i = 2; s = 4)"#]
    );
    assert_eq!(
        rows(&format!("/a(/*/*){{1;3}}? | {FACTS}")),
        [r#"%(name = "c"; i = 1; s = 2)"#]
    );
    // a second walk in one path counts from one
    assert_eq!(
        rows(&format!("/a(/*){{1;2}}(/*/*){{1;2}} | {FACTS}")),
        [
            r#"%(name = "d"; i = 1; s = 2)"#,
            r#"%(name = "f"; i = 2; s = 4)"#,
            r#"%(name = "e"; i = 1; s = 2)"#,
            r#"%(name = "g"; i = 2; s = 4)"#,
        ]
    );
}

/// The start of a walk that admits no repetition has made none and
/// taken no step: zero, where it read null. No budget stands there,
/// so the total is null; the count brace's cost is the steps.
#[test]
fn the_start_under_a_floor_of_zero_reads_zero() {
    assert_eq!(
        rows("/a(/*/*){0;2} | %(:name; i = $iter; s = $steps; t = $total; c = @total)"),
        [
            r#"%(name = "a"; i = 0; s = 0; t = null; c = @(0))"#,
            r#"%(name = "c"; i = 1; s = 2; t = null; c = @(2))"#,
            r#"%(name = "e"; i = 2; s = 4; t = null; c = @(4))"#,
        ]
    );
}

/// The guard of a walk that admits no repetition is asked of the
/// start as of every later arrival: round zero and no step there.
/// 0.73.0 asked it before the start's round was set and refused the
/// read ("none encloses it here") under `*`, `{;n}` and `{0;n}`,
/// where a floor of one answered and where 0.72's `[$-:steps = 1]`
/// had answered.
#[test]
fn the_guard_reads_the_start_under_a_floor_of_zero() {
    assert_eq!(rows("/a(/*){;2}[$steps = 1] | :name"), [r#""b""#]);
    assert_eq!(rows("/a(/*){0;2}[$steps = 1] | :name"), [r#""b""#]);
    assert_eq!(rows("/a(/*)*[$steps = 2] | :name"), [r#""c""#]);
    // the start itself: round zero, no step, no total
    assert_eq!(rows("/a(/*){;2}[$iter = 0] | :name"), [r#""a""#]);
    assert_eq!(rows("/a(/*){;2}[$steps = 0] | :name"), [r#""a""#]);
    assert_eq!(
        rows("/a(/*){;2}[$steps >= 0] | :name"),
        [r#""a""#, r#""b""#, r#""c""#]
    );
    // the guard and the test after the pipe read the same facts
    assert_eq!(
        rows("/a(/*){;2}[$steps = 1] | :name"),
        rows("/a(/*){;2} | [$steps = 1] | :name")
    );
    // a floor of one, as it was
    assert_eq!(rows("/a(/*){1;2}[$steps = 1] | :name"), [r#""b""#]);
}

/// A group nested in a group has facts of its own: inside it `$iter`
/// and `$steps` are its own and `$iter2`, `$steps2` the outer
/// walk's; where the outer repetition ends they are the outer
/// walk's again. And the round is no part of a walk's identity: `c`
/// is reached by one sequence of edges whether the inner group takes
/// two steps in the outer's first round or one in each of two, and
/// it answers once, at the first.
#[test]
fn a_nested_group_has_facts_of_its_own() {
    assert_eq!(
        rows(&format!("/a((/*){{2}}){{1;3}} | {FACTS}")),
        [
            r#"%(name = "c"; i = 1; s = 2)"#,
            r#"%(name = "e"; i = 2; s = 4)"#,
            r#"%(name = "g"; i = 3; s = 6)"#,
        ]
    );
    assert_eq!(
        rows(&format!("/a((/*/*){{1}}/*){{1;2}} | {FACTS}")),
        [
            r#"%(name = "d"; i = 1; s = 3)"#,
            r#"%(name = "g"; i = 2; s = 6)"#,
        ]
    );
    assert_eq!(
        rows(&format!("/a((/*){{1;2}}){{1;2}} | {FACTS}")),
        [
            r#"%(name = "b"; i = 1; s = 1)"#,
            r#"%(name = "c"; i = 1; s = 2)"#,
            r#"%(name = "d"; i = 2; s = 3)"#,
            r#"%(name = "e"; i = 2; s = 4)"#,
        ]
    );
    // the inner guard reads the inner walk and, numbered, the outer
    assert_eq!(
        rows("/a((/*){2}[$iter = 2 && $iter2 = 1]){1;3} | :name"),
        [r#""c""#]
    );
    assert_eq!(
        rows("/a((/*){2}[$iter = 2]){1;3} | :name"),
        [r#""c""#, r#""e""#, r#""g""#]
    );
    // the outer guard reads the outer walk
    assert_eq!(rows("/a((/*){2}){1;3}[$iter = 2] | :name"), [r#""e""#]);
}

/// A step's own predicate inside the group reads the repetition
/// being walked and the steps with the step being taken (it read no
/// fact of the walk until 0.73). The total and the costs are read in
/// the guard, once the leg is counted.
#[test]
fn a_step_s_own_predicate_reads_the_walk() {
    assert_eq!(
        rows(&format!("/a(/*[$iter < 3]){{1;5}} | {FACTS}")),
        [
            r#"%(name = "b"; i = 1; s = 1)"#,
            r#"%(name = "c"; i = 2; s = 2)"#,
        ]
    );
    let e = refused("/a(/*/*[$total = 1]){1;3} | :name");
    assert!(
        e.contains("'$total' in a step's own predicate")
            && e.contains("test it in the group's guard, after the braces"),
        "{e}"
    );
}

/// A quantified push counts its rounds, and the numbers count
/// pushes and walks together by their nesting.
#[test]
fn a_quantified_push_has_an_iteration() {
    assert_eq!(rows("= 1 | .v(0) | .v($iter){3} | @."), ["@(0; 1; 2; 3)"]);
    assert_eq!(
        rows("= 1 | .v(0) | .v($.v + $iter){3} | @."),
        ["@(0; 1; 3; 6)"]
    );
    // a walk in the push's body: the walk is nearest in its guard
    assert_eq!(
        rows("= 1 | .v(0) | .v((^/a(/*){1;4}[$iter = $iter2] | :name)){3} | @."),
        [r#"@(0; "b"; "c"; "d")"#]
    );
    // a push inside that: its own round, then the outer push's
    assert_eq!(
        rows(
            "= 1 | .v(0) | .v(^/a(/*){1;4}[$iter = $iter2] | .w(0) | .w($iter * 10 + $iter2){2} \
             | $.w){2} | @."
        ),
        ["@(0; 21; 22)"]
    );
    // a push takes no steps
    let e = refused("= 1 | .v(0) | .v($steps){2} | @.");
    assert!(
        e.contains("'$steps' reads a walk")
            && e.contains("a quantified push, which takes no steps: its rounds are '$iter'"),
        "{e}"
    );
}

/// A walk is in scope in the one command after its group, nested
/// expressions included; past it, and where no quantifier stands,
/// the read is refused when the query is parsed. A quarq is run
/// elsewhere, so its read is refused, if at all, when it runs.
#[test]
fn a_read_with_no_quantifier_around_it_is_refused() {
    assert_eq!(
        rows("/a(/*){1;3} | %(:name; n = (^/a/b | $iter))"),
        [
            r#"%(name = "b"; n = 1)"#,
            r#"%(name = "c"; n = 2)"#,
            r#"%(name = "d"; n = 3)"#,
        ]
    );
    for q in ["/a/b | $iter", "/a(/*){1;3} | :name | $iter"] {
        let e = refused(q);
        assert!(
            e.contains("parse error")
                && e.contains("'$iter' reads a quantifier around it, and none encloses it here"),
            "{q}: {e}"
        );
    }
    let e = refused("/a(/*){1;3} | $iter2");
    assert!(
        e.contains("parse error")
            && e.contains(
                "'$iter2' counts 2 quantifiers outward, and one encloses it here: '$iter'"
            ),
        "{e}"
    );
    assert_eq!(rows("= q($iter) | .f | ^/a(/*){1;2} | &$.f"), ["1", "2"]);
    let e = refused("= q($iter) | .f | ^/a/b | &$.f");
    assert!(
        !e.contains("parse error") && e.contains("none encloses it here"),
        "{e}"
    );
}

/// The spellings of before name the new ones.
#[test]
fn the_edge_no_longer_carries_the_walk_s_facts() {
    for (old, new) in [
        (
            "$-:round",
            "the repetition a quantifier is making is '$iter'",
        ),
        ("$-:steps", "the steps a walk took are '$steps'"),
        ("$-:total", "the weight a walk has folded is '$total'"),
        ("$-:costs", "a walk's totals under its braces are '@total'"),
    ] {
        let e = refused(&format!("/a(/*){{1;3}} | {old}"));
        assert!(
            e.contains(&format!("'{old}' is retired: {new}")),
            "{old}: {e}"
        );
    }
    let e = refused("/a(/*){1;3} | $iter1");
    assert!(
        e.contains("'$iter1': the nearest quantifier is '$iter', the one around it '$iter2'"),
        "{e}"
    );
    // the edge keeps what is an edge's
    assert_eq!(
        rows("/a(/*){1;2} | $-:label"),
        [r#""[child]""#, r#""[child]""#]
    );
}

/// `$STEPS`: every step counts one, a deep step too, and a
/// quantified walk adds its steps; the count runs from the start of
/// the query, across pipes and into a parenthesis; it is 0 before
/// any step; after an aggregation the thread stands for many paths
/// and the read is refused.
#[test]
fn the_steps_a_thread_has_taken() {
    assert_eq!(rows("= $STEPS"), ["0"]);
    assert_eq!(rows("/a | $STEPS"), ["1"]);
    assert_eq!(rows("/a/b/c | $STEPS"), ["3"]);
    assert_eq!(rows("//g | $STEPS"), ["1"]);
    assert_eq!(rows("/a/b | /c/d | $STEPS"), ["4"]);
    assert_eq!(rows("/a/b | .x | /c | $STEPS"), ["3"]);
    assert_eq!(
        rows("/a(/*){1;3} | %(:name; g = $STEPS; w = $steps)"),
        [
            r#"%(name = "b"; g = 2; w = 1)"#,
            r#"%(name = "c"; g = 3; w = 2)"#,
            r#"%(name = "d"; g = 4; w = 3)"#,
        ]
    );
    assert_eq!(
        rows("/a/b(/*/*){1;2} | %(:name; g = $STEPS; w = $steps; i = $iter)"),
        [
            r#"%(name = "d"; g = 4; w = 2; i = 1)"#,
            r#"%(name = "f"; g = 6; w = 4; i = 2)"#,
        ]
    );
    // a step's own predicate reads the count with the step
    assert_eq!(rows("/a/b[$STEPS = 2] | :name"), [r#""b""#]);
    assert!(rows("/a/b/c[$STEPS = 2] | :name").is_empty());
    for q in [
        "/a/*/* @| count | $STEPS",
        "/a/* @| sort_by(:name) | $STEPS",
    ] {
        let e = refused(q);
        assert!(
            e.contains("'$STEPS' after an aggregation")
                && e.contains("has no count of steps of its own"),
            "{q}: {e}"
        );
    }
}

/// A path in a parenthesis goes on from its thread's count, and the
/// thread itself stands where it stood.
#[test]
fn a_parenthesis_continues_its_thread_s_count() {
    let m = |q: &str| rows_of(MIXED, q);
    assert_eq!(m("/a/b | (/c/d | $STEPS)"), ["4"]);
    assert_eq!(m("/a/b | .n((/c/d | $STEPS)) | $.n"), ["4"]);
    assert_eq!(
        m("/a/b | %(n = (/c/d | $STEPS); here = $STEPS)"),
        ["%(n = 4; here = 2)"]
    );
    assert_eq!(
        m("/a/b | %(n = (^/a/b/c | $STEPS); here = $STEPS)"),
        ["%(n = 5; here = 2)"]
    );
    assert_eq!(
        m("/a/b | %(n = (/c(/*){1;2} | $STEPS))"),
        ["%(n = @(4; 5))"]
    );
}

/// `$ORD` is the thread's ordinal; the earlier spellings name it.
#[test]
fn the_ordinal_is_in_capitals() {
    assert_eq!(rows_of(MIXED, "/list/* | $ORD"), ["1", "2", "3"]);
    for old in ["$ord", "$ordinal"] {
        let e = refused(&format!("/a/b | {old}"));
        assert!(
            e.contains(&format!(
                "'{old}' is retired: the thread's ordinal is '$ORD'"
            )),
            "{old}: {e}"
        );
    }
}

/// An arithmetic expression in the brackets glued to a value is a
/// position, and a lone accessor too; a comparison or a boolean is a
/// condition, as it was. Position 0 and a position past the end are
/// null. Until 0.73 `[$.k + 1]` was read as a condition, true of
/// every item, and answered the whole list.
#[test]
fn arithmetic_in_a_value_s_brackets_is_a_position() {
    let l = "= @(10; 20; 30) | .k(2) | $_";
    assert_eq!(rows(&format!("{l}[$.k]")), ["20"]);
    assert_eq!(rows(&format!("{l}[$.k + 1]")), ["30"]);
    assert_eq!(rows(&format!("{l}[$.k - 2]")), ["null"]);
    assert_eq!(rows(&format!("{l}[$.k + 5]")), ["null"]);
    assert_eq!(rows(&format!("{l}[1 + 1]")), ["20"]);
    // the forms of before
    assert_eq!(rows(&format!("{l}[2]")), ["20"]);
    assert_eq!(rows(&format!("{l}[-1]")), ["30"]);
    assert_eq!(rows(&format!("{l}[2..3]")), ["@(20; 30)"]);
    assert_eq!(rows(&format!("{l}[@(1; 3)]")), ["@(10; 30)"]);
    assert_eq!(rows(&format!("{l}[$_ > 15]")), ["@(20; 30)"]);
    // the thread beside this one
    assert_eq!(
        rows_of(
            MIXED,
            "/list/*:: | %(p = $_; prev = @_[$ORD - 1]; next = @_[$ORD + 1]; me = @_[$ORD])"
        ),
        [
            "%(p = 5; prev = null; next = 7; me = 5)",
            "%(p = 7; prev = 5; next = 9; me = 7)",
            "%(p = 9; prev = 7; next = null; me = 9)",
        ]
    );
    assert_eq!(
        rows_of(
            MIXED,
            "/list/* | .x(::) | %(p = $.x; prev = #.:x[$ORD - 1])"
        ),
        [
            "%(p = 5; prev = null)",
            "%(p = 7; prev = 5)",
            "%(p = 9; prev = 7)",
        ]
    );
    assert_eq!(
        rows_of(MIXED, "/list/* | %(p = ::; prev = @@_[$ORD - 1]:name)"),
        [
            "%(p = 5; prev = null)",
            r#"%(p = 7; prev = "1")"#,
            r#"%(p = 9; prev = "2")"#,
        ]
    );
}

/// `-.`, the monus: the difference where it is zero or more, and
/// zero where it would be negative, a quantity's zero in its unit;
/// null where a side is null. A position computed with it stops at
/// the edge, position 0 being null.
#[test]
fn the_monus_stops_at_zero() {
    assert_eq!(rows("= 2 -. 5"), ["0"]);
    assert_eq!(rows("= 5 -. 2"), ["3"]);
    assert_eq!(rows("= 2.5 -. 5"), ["0.0"]);
    assert_eq!(rows("= 3_km -. 5_km"), ["0_km"]);
    assert_eq!(rows("= 5_km -. 3_km"), ["2_km"]);
    assert_eq!(rows("= null -. 1"), ["null"]);
    assert_eq!(rows("= @(1; 5; 9) -. 4"), ["@(0; 1; 5)"]);
    // the minus before a number that opens with a dot is the minus
    assert_eq!(rows("= 5 - .5"), ["4.5"]);
    assert_eq!(
        rows_of(MIXED, "/list/*:: | %(p = $_; back = @_[$ORD -. 2])"),
        [
            "%(p = 5; back = null)",
            "%(p = 7; back = null)",
            "%(p = 9; back = 5)",
        ]
    );
}

/// The totals under every brace are a list, so their word stands
/// under `@` (ruling 2026-11-21: "Let's use @total and $total_UNIT
/// (better for i18n than the English "cost")"): one entry a brace
/// in brace order, a count brace its steps. `$costs`, the word of
/// the same bundle before the ruling, is no word.
#[test]
fn the_totals_under_every_brace_are_the_at_word() {
    assert_eq!(rows("/a(/*){1;3} | @total"), ["@(1)", "@(2)", "@(3)"]);
    // a list as any other: indexed, piped, counted
    assert_eq!(rows("/a(/*){1;3} | @total[1]"), ["1", "2", "3"]);
    assert_eq!(rows("/a(/*){1;2} | (@total | first) + 10"), ["11", "12"]);
    // a constructor names the field by the word
    assert_eq!(
        rows("/a(/*){1;2} | %(:name; @total)"),
        [
            r#"%(name = "b"; total = @(1))"#,
            r#"%(name = "c"; total = @(2))"#,
        ]
    );
    // the nest is numbered as the other facts are
    let e = refused("/a(/*){1;3} | @total2");
    assert!(
        e.contains("parse error")
            && e.contains(
                "'@total2' counts 2 quantifiers outward, and one encloses it here: '@total'"
            ),
        "{e}"
    );
    let e = refused("/a/b | @total");
    assert!(
        e.contains("'@total' reads a quantifier around it, and none encloses it here"),
        "{e}"
    );
    let e = refused("= 1 | .v(0) | .v(@total){2} | @.");
    assert!(
        e.contains("'@total' reads a walk")
            && e.contains("a quantified push, which takes no steps: its rounds are '$iter'"),
        "{e}"
    );
    for q in [
        "/a(/*){1;3} | @total1",
        "/a(/*){1;3} | @total0",
        "/a(/*){1;3} | @total02",
    ] {
        let e = refused(q);
        assert!(
            e.contains("the nearest quantifier is '@total', the one around it '@total2'"),
            "{q}: {e}"
        );
    }
    // the list takes no unit of its own: under the trait each item
    // converts (a count brace's number is no quantity: null), and a
    // unit in its brackets keeps the items of that dimension
    assert_eq!(rows("/a(/*){1;2} | @total<_km>"), ["@(null)", "@(null)"]);
    assert_eq!(rows("/a(/*){1;2} | @total[<_km>]"), ["@()", "@()"]);
    // the suffixes of the first builds are no words
    for q in ["/a(/*){1;3} | %(t = @total_km)", "/a(/*){1;3} | $total_km"] {
        let e = refused(q);
        assert!(
            e.contains("parse error") && e.contains("in an operand"),
            "{q}: {e}"
        );
    }
    // `$costs` is no word, and another `@` word none
    let e = refused("/a(/*){1;3} | $costs");
    assert!(
        e.contains("after '$' in an operand") && !e.contains("costs"),
        "{e}"
    );
    let e = refused("/a(/*){1;3} | %(t = @totals)");
    assert!(
        e.contains("'total' (a walk's totals under its braces) after '@' in an operand"),
        "{e}"
    );
}

/// A unit in a value's brackets keeps the items of a list that are
/// quantities of the unit's dimension, each as it is written
/// (ruling 2026-11-21: "that would be @total[<_h>]"); the unit names
/// the dimension, so another unit of it keeps the same items. It
/// stands alone there.
#[test]
fn a_unit_in_a_value_s_brackets_keeps_the_items_of_its_dimension() {
    let l = "= @(2; 14.75_h; 935_EUR; 30_min; null; \"3 h\")";
    assert_eq!(rows(&format!("{l}[<_h>]")), ["@(14.75_h; 30_min)"]);
    assert_eq!(rows(&format!("{l}[<_min>]")), ["@(14.75_h; 30_min)"]);
    assert_eq!(rows(&format!("{l}[<_EUR>]")), ["@(935_EUR)"]);
    assert_eq!(rows(&format!("{l}[<_km>]")), ["@()"]);
    assert_eq!(rows(&format!("{l}[<_EUR>][1]")), ["935_EUR"]);
    assert_eq!(rows(&format!("{l}[<_h>][1] | convert(min)")), ["885_min"]);
    // a compound unit names its dimension too
    assert_eq!(
        rows("= @(90_km/h; 5_km; 10_m/s)[<_m/s>]"),
        ["@(90_km/h; 10_m/s)"]
    );
    // on a held list, and after a pipe on the topic
    assert_eq!(rows(&format!("{l} | .v | $.v[<_EUR>]")), ["@(935_EUR)"]);
    assert_eq!(rows(&format!("{l} | $_[<_EUR>]")), ["@(935_EUR)"]);
    // the canonical text keeps the form
    assert_eq!(
        quarb::expand("= @(1_h; 2)[<_h>]", &quarb::Defs::default()).unwrap(),
        "= @(1_h; 2)[<_h>]"
    );
    // what it is not: a type's trait, a second index beside it, a
    // word that is no unit, a value that is no list
    let e = refused(&format!("{l}[<int>]"));
    assert!(
        e.contains("a trait in a value's brackets is a unit's") && e.contains("'[<_h>]'"),
        "{e}"
    );
    let e = refused(&format!("{l}[<_h>; 1]"));
    assert!(
        e.contains("a unit in a value's brackets stands alone"),
        "{e}"
    );
    let e = refused(&format!("{l}[<_quux>]"));
    assert!(e.contains("'<_quux>': no unit 'quux'"), "{e}");
    for q in ["= 5_h | .v | $.v[<_h>]", "= null | $_[<_h>]"] {
        let e = refused(q);
        assert!(
            e.contains("'[<_h>]' keeps the items of a list that measure s"),
            "{q}: {e}"
        );
    }
}

/// The unit trait is split by position (ruling 2026-11-21): where
/// data is read it declares, a bare number read in the unit; on a
/// value the query holds it only converts, and a bare number there
/// is null (it was minted until 0.73). A list item by item on both
/// sides.
#[test]
fn the_unit_trait_on_a_held_value_only_converts() {
    // held: a regula
    assert_eq!(rows("= 1500_m | .x | $.x<_km>"), ["1.5_km"]);
    assert_eq!(rows("= 7 | .x | $.x<_km>"), ["null"]);
    assert_eq!(rows("= \"7\" | .x | $.x<_km>"), ["null"]);
    assert_eq!(rows("= 2_h | .x | $.x<_km>"), ["null"]);
    assert_eq!(
        rows("= @(1500_m; 2_h; 5; 2_km) | .arr | $.arr<_km>"),
        ["@(1.5_km; null; null; 2_km)"]
    );
    // applying a unit to a held number is the command's
    assert_eq!(rows("= 7 | .x | $.x | unit(km)"), ["7_km"]);
    // right of '=' the trait is the same trait: on the held value it
    // converts, on a field it declares; on the key it declares the
    // field whatever stands right of '='
    assert_eq!(rows("= 1500_m | .x | %(a = $.x<_km>)"), ["%(a = 1.5_km)"]);
    assert_eq!(rows("= 7 | .x | %(a = $.x<_km>)"), ["%(a = null)"]);
    assert_eq!(rows("= \"130 min\" | .x | %(a = $.x<_h>)"), ["%(a = null)"]);
    assert_eq!(rows("= %(d = 7) | %(a = :d<_km>)"), ["%(a = 7_km)"]);
    assert_eq!(rows("= 7 | .x | %(a<_km> = $.x)"), ["%(a = 7_km)"]);
    // read: a property, a field, a column
    assert_eq!(rows_of(MIXED, "^ | ::list<_km>"), ["@(5_km; 7_km; 9_km)"]);
    assert_eq!(rows("= %(d = 7) | :d<_km>"), ["7_km"]);
    assert_eq!(
        rows("= #(@(d); %(3); %(1500_m)) | :d<_km>"),
        ["@(3_km; 1.5_km)"]
    );
}

/// After `$` a name in capitals is the language's: one it has not
/// is refused naming those it has.
#[test]
fn a_name_in_capitals_is_the_language_s() {
    let e = refused("= $FOO");
    assert!(
        e.contains("'$FOO': after '$' a name in capitals is the language's")
            && e.contains("'$ORD' and '$STEPS'"),
        "{e}"
    );
}
