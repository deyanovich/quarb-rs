//! Two texts compare as texts, whatever they write (spec: Relations;
//! the user's rulings of 2026-11-29, relayed by lang with his words:
//! "any interpretation of strings by default will cause more harm
//! than good ... commands like sort etc should have a option for
//! interpreting strings, e.g. --as=instant --as=version and
//! --as=auto, but without it it should not interpret them, and
//! compare as they are"; "yes, a quoted literal is text, a bare ISO
//! date is an instant").
//!
//! A text beside a TYPED value is read as that value's kind, as it
//! was; arithmetic and the numeric commands read a number out of a
//! text, as they did. What ends is the reading of one text against
//! another: `"007" = "7"`, `"1.10" = "1.1"`, `"5 km" = "5000 m"`
//! were true, a sort put `"9"` before `"10"`, and `unique` took `5`,
//! `"5"` and `"5.0"` for one value. (It was not even one behaviour:
//! `"5.0" <<= LIST` held over a list of 63 texts and not over one of
//! 64, which is probed as a set of texts.)

use quarb::{QueryResult, Value};

fn answers(q: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse("{}").unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

fn answer(q: &str) -> String {
    answers(q).join(" ")
}

#[test]
fn two_texts_are_equal_when_they_are_the_same_text() {
    for (q, holds) in [
        // two texts, as written
        (r#"= "5" = "5.0""#, false),
        (r#"= "007" = "7""#, false),
        (r#"= "1.10" = "1.1""#, false),
        (r#"= "5 km" = "5000 m""#, false),
        (r#"= "90min" = "1.5h""#, false),
        (r#"= "2026-01-01" = "2026-01-01T00:00:00Z""#, false),
        (r#"= "5" = "5""#, true),
        // a text beside a typed value is read as its kind
        (r#"= "5" = 5"#, true),
        (r#"= "5.0" = 5"#, true),
        (r#"= "5 km" = 5000_m"#, true),
        (r#"= "PT1H" = 1_h"#, true),
        (r#"= "2026-01-01" = 2026-01-01"#, true),
        // the orders
        (r#"= "10" < "9""#, true),
        (r#"= "10" < 9"#, false),
        (r#"= 10 < "9""#, false),
        (r#"= "b" > "a""#, true),
        (r#"= "2026-01-02" > 2026-01-01"#, true),
        // containment: a text holds itself alone
        (r#"= "2024-05-01" <<= "2024-05""#, false),
        (r#"= 2024-05-01 <<= "2024-05""#, true),
        (r#"= "5.0" <<= @("5"; "x")"#, false),
        (r#"= "5" <<= @("5"; "x")"#, true),
        (r#"= 5 <<= @("5"; "x")"#, true),
    ] {
        assert_eq!(answer(q), holds.to_string(), "{q}");
    }
}

/// Arithmetic reads what the reducers read out of a text, a literal
/// and a read alike (the user's ruling of 2026-11-29, relayed by
/// lang: "yes, that's 2.5_h - the + implicitly wants a sum"): a
/// number, else the span, the quantity or the instant it writes. A
/// literal was read so before; two texts read from the document
/// added to null.
#[test]
fn arithmetic_reads_what_a_text_writes() {
    assert_eq!(answer(r#"= "3" + "4""#), "7");
    assert_eq!(answer(r#"= "3" + 4"#), "7");
    assert_eq!(answer(r#"= "2h" + "30min""#), "2.5_h");
    assert_eq!(answer("= 2h + 30min"), "2.5_h");
    assert_eq!(answer("= 2h * 3"), "6_h");
    assert_eq!(answer(r#"= "5 km" * 2"#), "10_km");
    assert_eq!(answer(r#"= 2026-01-01 + "2h""#), "2026-01-01T02:00:00");
    assert_eq!(answer(r#"= "2026-01-01" + 1_d"#), "2026-01-02");
    assert_eq!(answer(r#"= "2026-01-02" - "2026-01-01""#), "1d");
    // two texts held in a list, read and added
    assert_eq!(answer(r#"= @("2h"; "30min") | $_[1] + $_[2]"#), "2.5_h");
    // what writes nothing is null
    assert_eq!(answer(r#"= "abc" + "def""#), "null");
}

#[test]
fn the_keyed_commands_take_a_text_as_a_text() {
    // a text orders as a text, after the numbers of a mixed column
    assert_eq!(answer(r#"= @("10"; "9"; "100") | ... @| sort"#), "10 100 9");
    assert_eq!(answer(r#"= @(10; "9"; 2) | ... @| sort"#), "2 10 9");
    assert_eq!(
        answer(r#"= @("b"; 2; "10"; 1.5; "9") | ... @| sort"#),
        "1.5 2 10 9 b"
    );
    assert_eq!(
        answer(r#"= @("5 km"; "900 m"; "10"; "1h") | ... @| sort"#),
        "10 1h 5 km 900 m"
    );
    // and is told apart as a text: a number and the text that
    // writes it are two values, though `=` holds between them
    assert_eq!(answer(r#"= @(5; "5"; "5.0") | ... @| unique"#), "5 5 5.0");
    assert_eq!(answer(r#"= @("5"; "5.0"; "5") | ... @| unique"#), "5 5.0");
    assert_eq!(
        answers(r#"= @("2"; "2.0"; 2) | ... @| frequencies"#),
        [
            r#"%(value = 2; n = 1)"#,
            r#"%(value = "2"; n = 1)"#,
            r#"%(value = "2.0"; n = 1)"#
        ]
    );
    // the numeric commands read what a text writes, as they did
    assert_eq!(answer(r#"= @("10"; "9"; "x") | ... @| sum"#), "19");
    assert_eq!(answer(r#"= @("10"; "9"; "100") | ... @| max"#), "100");
    assert_eq!(answer(r#"= @("10"; "9"; "100") | ... @| min"#), "9");
    assert_eq!(answer(r#"= @(5_km; "3 km") | ... @| max"#), "5_km");
}

#[test]
fn the_reading_a_command_is_asked_for() {
    // `--as=number`: a text that reads takes the number's place, one
    // that does not stays a text, after the numbers
    assert_eq!(
        answer(r#"= @("10"; "9"; "100") | ... @| sort(--as=number)"#),
        "9 10 100"
    );
    assert_eq!(
        answer(r#"= @("10"; "9"; "x"; 2) | ... @| sort(--as=number)"#),
        "2 9 10 x"
    );
    assert_eq!(
        answer(r#"= @(5; "5"; "5.0") | ... @| unique(--as=number)"#),
        "5"
    );
    assert_eq!(
        answers(r#"= @("2"; "2.0"; 2) | ... @| frequencies(--as=number)"#),
        [r#"%(value = "2"; n = 3)"#]
    );
    // `--as=text`: every value by its text, a number among them
    assert_eq!(
        answer(r#"= @(5; "5"; "5.0") | ... @| unique(--as=text)"#),
        "5 5.0"
    );
    // `--as=instant`
    assert_eq!(
        answer(r#"= @("2026-01-05"; "2025-12-31T10:00:00Z"; "x") | ... @| sort(--as=instant)"#),
        "2025-12-31T10:00:00Z 2026-01-05 x"
    );
    // `--as=auto`: the number, the quantity, the span or the instant
    // a text writes, the reading every key had before
    assert_eq!(
        answer(r#"= @("5 km"; "900 m"; "10"; "1h") | ... @| sort(--as=auto)"#),
        "10 900 m 5 km 1h"
    );
    // the option changes the comparison and never the values: what is
    // kept is each value as it came
    assert_eq!(
        answer(r#"= @("10"; "9") | ... @| sort(--as=number) | type"#),
        "text text"
    );
    // a word that is no kind
    let said = quarb::run(
        r#"= @("10"; "9") | ... @| sort(--as=numbers)"#,
        &quarb_json::JsonAdapter::parse("{}").unwrap(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        said.contains(
            "sort: --as takes a kind to read the texts among the keys as: number, instant, \
             version, auto or text, not 'numbers'"
        ),
        "{said}"
    );
}

/// `--as=version` (the user's ruling of 2026-11-29: "yes, semver
/// precedence"): the sample lang computed by semver.org's item 11.
#[test]
fn versions_order_by_semver_precedence() {
    assert_eq!(
        answer(
            r#"= @("1.10"; "1.9"; "1.2"; "1.2.0"; "1.0.0-rc1"; "1.0.0"; "1.0.0-alpha"; "1.0.0-alpha.2"; "1.0.0-alpha.10"; "1.0.0+build7"; "v1.3"; "2.0") | ... @| sort(--as=version)"#
        ),
        "1.0.0-alpha 1.0.0-alpha.2 1.0.0-alpha.10 1.0.0-rc1 1.0.0 1.0.0+build7 1.2 1.2.0 v1.3 \
         1.9 1.10 2.0"
    );
    // what follows a `+` is not compared, and a leading `v` is
    // skipped: one version
    assert_eq!(
        answer(r#"= @("1.0.0"; "1.0.0+build7"; "v1.0.0") | ... @| unique(--as=version)"#),
        "1.0.0"
    );
    // a text with no digit stays a text, after the versions
    assert_eq!(
        answer(r#"= @("beta"; "1.2"; "alpha") | ... @| sort(--as=version)"#),
        "1.2 alpha beta"
    );
}

/// A date written bare at reduced precision is the period it writes
/// (the user's ruling of 2026-11-29, relayed by lang: "agreed"), as a
/// full date written bare is the instant: the query's own literal
/// says what it is, where a comparison of two texts no longer reads
/// one as a period.
#[test]
fn a_bare_date_at_reduced_precision_is_a_period() {
    assert_eq!(answer("= 2025-10 | type"), "period");
    assert_eq!(answer("= 2025- | type"), "period");
    assert_eq!(answer("= 2025-10-31T10 | type"), "period");
    assert_eq!(answer("= 2025-10-31 | type"), "instant");
    // (a word that is no period is a text: as an item here, for
    // after `=` it is refused as an operation written without its
    // spaces, the user's ruling of 2026-12-16)
    assert_eq!(answer("= @(2025-1234) | $_[1] | type"), "text");
    assert_eq!(answer("= 2025-10"), "2025-10");
    // a text beside the typed period is read as what it writes
    assert_eq!(answer(r#"= "2025-10-31" <<= 2025-10"#), "true");
    assert_eq!(answer(r#"= "2025-11-01" <<= 2025-10"#), "false");
    assert_eq!(answer(r#"= "2025-10-31" <<= "2025-10""#), "false");
}
