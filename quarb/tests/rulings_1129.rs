//! The user's rulings of 2026-11-29 that follow the rule on texts,
//! each relayed by lang with his words:
//!
//! - THE OPERATORS TELL: "Yes, adding warnings to comparisons of
//!   texts that may be quantities or numbers would be an ergonomic
//!   gain. The warning should state that comparisons are done at
//!   text level, and point to ::cooling<int> or ::cooling<_kW> forms
//!   to compare parsed quantities." The commands' telling is widened
//!   with it, to quantities and spans.
//! - THE OPEN UNIT: "let's rule on <_*> as canonical and <quantity>
//!   becomes sugar for it".
//! - A UNIT ON A READ TELLS: "yes, the unit on a read should warn
//!   too."
//! - A SCALAR OVER A STRUCTURE: "Bare number is also a quantity with
//!   dimension=1, so the behavior must not be different ... carry
//!   over the value that does not support the operation due to
//!   mismatched dimensions"; "Just make sure that warnings are issued
//!   whenever there is such a carry-over".
//!
//! Every answer and line here was taken from the engine's output.

use quarb::{ArborAdapter, NodeId, QueryResult, Value};

/// `/racks/*` with text properties, as a CSV or a JSON of strings
/// hands them over, and one number, `k`.
struct Racks(Vec<Vec<(&'static str, Value)>>);

impl ArborAdapter for Racks {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match node.0 {
            0 => vec![NodeId(1)],
            1 => (0..self.0.len() as u64).map(|i| NodeId(i + 2)).collect(),
            _ => vec![],
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        match node.0 {
            0 => None,
            1 => Some("racks".to_string()),
            _ => Some("rack".to_string()),
        }
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match node.0 {
            0 => None,
            1 => Some(NodeId(0)),
            _ => Some(NodeId(1)),
        }
    }
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let row = self.0.get(node.0.checked_sub(2)? as usize)?;
        row.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone())
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        match node.0.checked_sub(2).and_then(|i| self.0.get(i as usize)) {
            Some(row) => row
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            None => vec![],
        }
    }
}

fn racks() -> Racks {
    let s = |text: &str| Value::Str(text.to_string());
    Racks(vec![
        vec![
            ("name", s("r1")),
            ("cooling", s("5 kW")),
            ("draw", s("10 kW")),
            ("n", s("10")),
            ("m", s("9")),
            ("took", s("2h")),
            ("code", s("007")),
            ("alt", s("7")),
            ("k", Value::Int(3)),
        ],
        vec![
            ("name", s("r2")),
            ("cooling", s("12000 W")),
            ("draw", s("6.4 kW")),
            ("n", s("9")),
            ("m", s("100")),
            ("took", s("90min")),
            ("code", s("8")),
            ("alt", s("8")),
            ("k", Value::Int(4)),
        ],
        vec![
            ("name", s("r3")),
            ("cooling", s("x")),
            ("draw", s("2 kW")),
            ("n", s("abc")),
            ("m", s("5")),
            ("took", s("PT3H")),
            ("code", s("2 kW")),
            ("alt", s("2000 W")),
            ("k", Value::Int(5)),
        ],
    ])
}

/// The answer on one line, and the lines the run was told.
fn told(q: &str) -> (String, Vec<String>) {
    let a = racks();
    let out = quarb::Query::parse(q, &a)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&a, &quarb::Run::default())
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let answer = match out.result {
        QueryResult::Values(vs) => vs
            .iter()
            .map(Value::display_form)
            .collect::<Vec<_>>()
            .join(" "),
        QueryResult::Nodes(ns) => format!("{} nodes", ns.len()),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

/// The answer of a run that was told nothing.
fn quiet(q: &str) -> String {
    let (answer, lines) = told(q);
    assert!(lines.is_empty(), "{q}: {lines:?}");
    answer
}

/// The answer and the one line the run was told.
fn one_line(q: &str) -> (String, String) {
    let (answer, mut lines) = told(q);
    assert_eq!(lines.len(), 1, "{q}: {lines:?}");
    (answer, lines.remove(0))
}

fn refused(q: &str) -> String {
    let a = racks();
    match quarb::Query::parse(q, &a).and_then(|p| p.run(&a, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

const COMPARED: &str = "a comparison of two texts is made on the texts";

#[test]
fn an_order_between_two_texts_that_write_values_is_told() {
    // quantities: "5 kW" stands after "10 kW" as a text
    let (answer, line) = one_line("/racks/*[::cooling < ::draw]::name");
    assert_eq!(answer, "r2");
    assert_eq!(
        line,
        format!(
            "warning NUMBERS_AS_TEXT (::cooling < ::draw): 2 pairs of texts that write \
             quantities were ordered as texts (the first: \"5 kW\" and \"10 kW\"): {COMPARED}; \
             read them as quantities with the unit on the read, '::cooling<_*>' (a unit that \
             is known by its name, '<_kW>'). Spell it another way: qua man NUMBERS_AS_TEXT"
        )
    );
    // numbers, with the type the pointer names
    let (answer, line) = one_line("/racks/*[::n < ::m]::name");
    assert_eq!(answer, "r1");
    assert!(
        line.contains(
            "2 pairs of texts that write numbers were ordered as texts (the first: \"10\" and \
             \"9\")"
        ) && line.contains("with the type on the read, '::n<int>' or '<float>'"),
        "{line}"
    );
    // spans, and a quoted text on the right is a text too
    let (answer, line) = one_line(r#"/racks/*[::took > "100min"]::name"#);
    assert_eq!(answer, "r1 r2 r3");
    assert!(
        line.contains("3 pairs of texts that write spans were ordered as texts")
            && line.contains("with the type on the read, '::took<duration>'"),
        "{line}"
    );
    // a held value on the left is the read the pointer shows
    let (_, line) = one_line("/racks/* | .x(::n) @| [$.x < ::m] | ::name");
    assert!(line.contains("'$.x<int>' or '<float>'"), "{line}");
    // two texts the query wrote: a value it writes is written bare
    let (answer, line) = one_line(r#"= "10" < "9""#);
    assert_eq!(answer, "true");
    assert!(
        line.contains("1 pair of texts that write numbers was ordered as texts (\"10\" and \"9\")")
            && line.contains(
                "on a read, '::x<int>' or '<float>'; a value the query writes is written bare"
            ),
        "{line}"
    );
}

#[test]
fn an_equality_is_told_only_of_two_writings_of_one_value() {
    // "007" beside "7", "2 kW" beside "2000 W": kept apart as texts
    let (answer, line) = one_line("/racks/*[::code = ::alt]::name");
    assert_eq!(answer, "r2");
    assert!(
        line.starts_with(
            "warning NUMBERS_AS_TEXT (::code = ::alt): 2 pairs of texts write one value each \
             and were compared as two texts (the first: \"007\" and \"7\")"
        ),
        "{line}"
    );
    let (answer, _) = one_line("/racks/*[::code != ::alt]::name");
    assert_eq!(answer, "r1 r3");
    let (answer, line) = one_line(r#"= "2 kW" = "2000 W""#);
    assert_eq!(answer, "false");
    assert!(
        line.contains("1 pair of texts writes one quantity and was compared as two texts"),
        "{line}"
    );
}

#[test]
fn a_comparison_that_is_no_trap_says_nothing() {
    // names, and a text against itself
    assert_eq!(quiet(r#"/racks/*[::name < "r2"]::name"#), "r1");
    assert_eq!(quiet("/racks/*[::n <= ::n]::name"), "r1 r2 r3");
    assert_eq!(quiet(r#"= "a" < "b""#), "true");
    // two different numbers under `=` are two values either way
    assert_eq!(quiet("/racks/*[::n = ::m]::name"), "");
    // a typed side: the text beside it is read as its kind
    assert_eq!(quiet("/racks/*[::draw<_kW> > 5_kW]::name"), "r1 r2");
    assert_eq!(quiet("/racks/*[::k < 5]::name"), "r1 r2");
}

#[test]
fn the_commands_tell_of_quantities_and_spans_too() {
    let (answer, line) = one_line("/racks/* @| sort_by(::draw) | ::name");
    assert_eq!(answer, "r1 r3 r2");
    assert_eq!(
        line,
        "warning NUMBERS_AS_TEXT (sort_by(::draw)): 3 texts that write quantities were ordered \
         as texts (the first: \"10 kW\" and \"6.4 kW\"): a text is a text to a command that \
         orders or tells apart; read them as quantities with the unit on the read, \
         '::draw<_*>', or with '--as=auto'; '--as=text' says that the texts are meant as they \
         are written. Spell it another way: qua man NUMBERS_AS_TEXT"
    );
    let (answer, line) = one_line("/racks/* @| sort_by(::took) | ::name");
    assert_eq!(answer, "r1 r2 r3");
    assert!(
        line.contains("3 texts that write spans were ordered as texts")
            && line.contains("'::took<duration>', or with '--as=auto'"),
        "{line}"
    );
    // numbers keep their own pointer
    let (_, line) = one_line("/racks/* @| sort_by(::n) | ::name");
    assert!(
        line.contains("2 texts that write numbers were ordered as texts")
            && line.contains("'::age<int>', or with '--as=number'"),
        "{line}"
    );
    // several kinds in one column
    let (_, line) = one_line("/racks/* @| sort_by(::code) | ::name");
    assert!(
        line.contains("3 texts that write numbers, quantities or spans were ordered as texts")
            && line.contains("or with '--as=auto'"),
        "{line}"
    );
    // read by the unit, the order is the values' and nothing is said
    assert_eq!(
        quiet("/racks/* @| sort_by(::draw<_*>) | ::name"),
        "r3 r2 r1"
    );
}

/// A command tells only where the texts that write a number, a
/// quantity or a span are the bulk of the texts it read, more than
/// half (the user's ruling of 2026-11-29, relayed by lang: "C,
/// agreed"). A stream of words that holds a few numerals is a
/// stream of words.
#[test]
fn a_command_tells_only_where_such_texts_are_the_bulk() {
    // two of four: quiet, and the order is the texts'
    assert_eq!(quiet(r#"= "b 10 a 2" | words @| sort"#), "10 2 a b");
    // two of three: told
    let (answer, line) = one_line(r#"= "10 9 a" | words @| sort"#);
    assert_eq!(answer, "10 9 a");
    assert_eq!(
        line,
        "warning NUMBERS_AS_TEXT (sort): 2 texts that write numbers were ordered as texts (the \
         first: \"10\" and \"9\"): a text is a text to a command that orders or tells apart; \
         read them as numbers with a type on the read, '::age<int>', or with '--as=number'; \
         '--as=text' says that the texts are meant as they are written. Spell it another way: \
         qua man NUMBERS_AS_TEXT"
    );
    // exactly half is quiet
    assert_eq!(quiet(r#"= "10 a" | words @| sort"#), "10 a");
    // the texts alone are counted: a number beside the one text
    // that writes one is on neither side
    let (answer, line) = one_line(r#"= @(10; 9; "8") | sort"#);
    assert_eq!(answer, r#"@(9; 10; "8")"#);
    assert!(
        line.contains(r#"1 text that writes a number was ordered as a text ("8" beside 10)"#),
        "{line}"
    );
    // the command that tells apart keeps its own condition, and the
    // bound with it: four of four, a numeral that closes with its
    // point among them
    let (answer, line) = one_line(r#"= "+1 1. 2 2." | words @| unique"#);
    assert_eq!(answer, "+1 1. 2 2.");
    assert!(
        line.contains(
            r#"2 values were told apart from another writing of their number (the first: "+1" and "1.")"#
        ),
        "{line}"
    );
    // two writings of one number among words: two of four, quiet
    assert_eq!(
        quiet(r#"= @("1"; "1.0"; "a"; "b") | unique"#),
        r#"@("1"; "1.0"; "a"; "b")"#
    );
    // either reading named quiets it
    assert_eq!(quiet(r#"= "10 9 a" | words @| sort(--as=text)"#), "10 9 a");
    assert_eq!(
        quiet(r#"= "10 9 a" | words @| sort(--as=number)"#),
        "9 10 a"
    );
}

#[test]
fn the_open_unit_reads_a_quantity_in_its_own_unit() {
    let (answer, line) = one_line("/racks/* | ::cooling<_*>");
    assert_eq!(answer, "5_kW 12000_W null");
    assert_eq!(
        line,
        "warning NOT_OF_TYPE (::cooling<_*>): '<_*>' reads a value as a quantity: 1 value does \
         not read as a quantity (\"x\") and answers null. Spell it another way: qua man \
         NOT_OF_TYPE"
    );
    // a bare number names no unit and does not read
    let (answer, line) = one_line("/racks/* | ::k<_*>");
    assert_eq!(answer, "null null null");
    assert!(
        line.contains("3 values do not read as a quantity (the first: 3)"),
        "{line}"
    );
    // the comparison the pointer names
    let (answer, _) = one_line("/racks/*[::cooling<_*> < ::draw<_*>]::name");
    assert_eq!(answer, "r1");
    // `<quantity>` is the same trait, and the canonical text writes
    // the star
    let defs = quarb::Defs::default();
    for written in [
        "/racks/*[::cooling<quantity> < ::draw]::name",
        "/racks/*[::cooling<_*> < ::draw]::name",
    ] {
        assert_eq!(
            quarb::expand(written, &defs).unwrap(),
            "/racks/*[::cooling<_*> < ::draw]::name",
            "{written}"
        );
    }
    assert_eq!(
        quarb::expand("/racks/*::cooling<quantity>", &defs).unwrap(),
        "/racks/* | ::cooling<_*>"
    );
    // `| type` and a header's reported type keep the word
    assert_eq!(
        quiet("/racks/* | ::draw<_*> | type"),
        "quantity quantity quantity"
    );
    assert_eq!(
        quiet("/racks/* | %(::name; d = ::draw<_*>) @| # | header"),
        "@(:name<*; text>; :d<*; quantity>)"
    );
}

#[test]
fn a_unit_on_a_read_tells_what_does_not_read() {
    let (answer, line) = one_line("/racks/* | ::cooling<_kW>");
    assert_eq!(answer, "5_kW 12_kW null");
    assert_eq!(
        line,
        "warning NOT_OF_TYPE (::cooling<_kW>): '<_kW>' reads a value as a quantity in kW: 1 \
         value does not read as a quantity in kW (\"x\") and answers null. Spell it another \
         way: qua man NOT_OF_TYPE"
    );
    // at a path's end the same read, the same line
    assert_eq!(
        told("/racks/*::cooling<_kW>"),
        told("/racks/* | ::cooling<_kW>")
    );
    // a number is minted in the unit and a null is no value: quiet
    assert_eq!(quiet("/racks/* | ::k<_km>"), "3_km 4_km 5_km");
    // in a condition
    let (answer, line) = one_line("/racks/*[::cooling<_W> < ::draw]::name");
    assert_eq!(answer, "r1");
    assert!(
        line.starts_with("warning NOT_OF_TYPE (::cooling<_W>)"),
        "{line}"
    );
}

#[test]
fn a_scalar_over_a_structure_leaves_a_cell_of_another_dimension() {
    // a bare number is a quantity of dimension one: one case with a
    // quantity of another dimension
    for (q, answer, left) in [
        (
            "= @(2026-01-01; 1) + 1_d",
            "@(2026-01-02; 1)",
            "(1 beside 1_d, a bare number and s)",
        ),
        (
            "= @(5_km; 2_h) + 1_km",
            "@(6_km; 2_h)",
            "(2_h beside 1_km, s and m)",
        ),
        (
            "= @(5_km; 3) + 1_km",
            "@(6_km; 3)",
            "(3 beside 1_km, a bare number and m)",
        ),
        (
            "= @(5_km; 3) -. 1_km",
            "@(4_km; 3)",
            "(3 beside 1_km, a bare number and m)",
        ),
    ] {
        let (got, line) = one_line(q);
        assert_eq!(got, answer, "{q}");
        assert_eq!(
            line,
            format!(
                "warning UNLIKE_DIMENSIONS ({}): 1 cell is of another dimension than the scalar \
                 and was left as it is {left}; a sum or a difference meets one dimension. Spell \
                 it another way: qua man UNLIKE_DIMENSIONS",
                q.trim_start_matches("= ")
            ),
            "{q}"
        );
    }
    // a record, and its count over the threads
    let (answer, line) = one_line("/racks/* | %(k = ::k; d = ::draw<_*>) | $_ + 1_kW");
    assert_eq!(
        answer,
        "%(k = 3; d = 11_kW) %(k = 4; d = 7.4_kW) %(k = 5; d = 3_kW)"
    );
    assert!(
        line.starts_with(
            "warning UNLIKE_DIMENSIONS ($_ + 1_kW): 3 cells are of another dimension than the \
             scalar and were left as they are (the first: 3 beside 1_kW, a bare number and"
        ),
        "{line}"
    );
}

#[test]
fn what_the_operation_passes_over_or_meets_is_untold() {
    // a text and a date are no cells of the operation: left, untold
    assert_eq!(
        quiet(r#"= @(5_km; "x"; 2026-01-01) + 1_km"#),
        r#"@(6_km; "x"; 2026-01-01)"#
    );
    // `*` meets any dimension
    assert_eq!(quiet("= @(5_km; 2_h) * 2"), "@(10_km; 4_h)");
    // numbers under a number, and a ratio beside a number
    assert_eq!(quiet("= @(1; 2; 3) + 1"), "@(2; 3; 4)");
    assert_eq!(quiet("= @(5_%; 3) + 1"), "@(1.05; 4)");
}

#[test]
fn a_lone_expression_keeps_its_refusal() {
    assert!(
        refused("= 1 + 1_d").contains("the sum of a quantity and a number without a unit"),
        "= 1 + 1_d"
    );
    assert!(
        refused("= 2_h + 1_km").contains("the sum of quantities of unlike dimensions (s and m)"),
        "= 2_h + 1_km"
    );
}

/// THE CALENDAR OFFSET (spec: The calendar offset; the user's words:
/// "I would make a distinction between 1yr (365.25 days) and 1y
/// which should increment the year in an instant by 1. So 1yr works
/// as a unit on durations but not adding to instants, and with 1y it
/// is the other way around."; of the four points, "agreed on all
/// four"; of the units' home, "1. engine's own").
#[test]
fn a_calendar_offset_moves_an_instant_by_the_calendar() {
    for (q, answer) in [
        // the literal: a number glued to `y` or `mo`, a fraction
        // too since 0.80 (L96; `1.5y` was the text)
        ("= 1y", "1y"),
        ("= 18mo", "18mo"),
        ("= 1y | type", "quantity"),
        ("= 1.5y | type", "quantity"),
        // the day and the time kept
        ("= 2025-01-01 + 1y", "2026-01-01"),
        ("= 1y + 2025-01-01", "2026-01-01"),
        ("= 2025-10-31 - 2mo", "2025-08-31"),
        (
            "= 2025-10-06T14:30:00+02:00 + 1mo",
            "2025-11-06T14:30:00+02:00",
        ),
        ("= 2025-10-06T14:30:00Z - 1y", "2024-10-06T14:30:00Z"),
        // a day the target month lacks is that month's last
        ("= 2024-02-29 + 1y", "2025-02-28"),
        ("= 2025-01-31 + 1mo", "2025-02-28"),
        ("= 2025-03-31 - 1mo", "2025-02-28"),
        // among themselves, quantities of one dimension
        ("= 1y + 6mo", "1.5_y"),
        ("= 1y + 6mo | convert(mo)", "18_mo"),
        ("= 1y = 12mo", "true"),
        ("= 1y * 2", "2_y"),
        ("= @(1y; 6mo; 18mo) | sort", "@(6mo; 1y; 18mo)"),
        // a text beside it is read as the instant it moves, and an
        // offset moves before a span is added
        (r#"= "2025-01-01" + 1y"#, "2026-01-01"),
        ("= 2025-01-01 + 1y + 1d", "2026-01-02"),
        // the year as a span still scales a span
        ("= 1yr | convert(d)", "365.25_d"),
    ] {
        assert_eq!(quiet(q), answer, "{q}");
    }
}

#[test]
fn an_offset_is_no_span_and_a_span_in_years_moves_no_instant() {
    for (q, why) in [
        (
            "= 1y + 1d",
            "the sum of quantities of unlike dimensions (mo and s): arithmetic is not defined \
             for them; a calendar offset has no length in days: the year as a span, 365.25 \
             days, is 'yr'",
        ),
        (
            "= 1y | convert(d)",
            "convert(d): a quantity converts within its own dimension, and these are unlike (mo \
             and s): a calendar offset has no length in days; the year as a span, 365.25 days, \
             is 'yr'",
        ),
        (
            "= 2025-01-01 + 1yr",
            "a span in 'yr' is so many times 365.25 days and is not added to an instant: the \
             calendar's year is 'y', as in '2025-01-01 + 1y'",
        ),
        (
            "= 2025-01-01 - 1_a",
            "a span in 'a' is so many times 365.25 days and is not added to an instant",
        ),
        (
            "= 2025-01-01 + 0.5_mo",
            "a calendar offset is a whole number of months, and 0.5_mo is 0.5 months",
        ),
    ] {
        let e = refused(q);
        assert!(e.contains(why), "{q}: {e}");
    }
}

/// A numeric reducer tells whatever it left out, of any kind (lang's
/// finding of 2026-11-29 on pin 51: `@| mean` over threads that hold
/// records answered null with no word, where a text was told and a
/// list refused).
///
/// Threads that hold records of one shape are the list of those
/// records, and reduce column by column as the list does on the
/// plain pipe (spec: Commands of the Aggregation Pipe; the user's
/// ruling of 2026-11-29, relayed by lang: the engine follows the
/// sentence on both pipes). They answered null, told of every
/// record.
#[test]
fn a_reducer_tells_the_records_and_instants_it_left_out() {
    const RECORDS: &str = "= @(%(a = 1; b = 2); %(a = 3; b = 4))";
    for (reducer, answer) in [
        ("mean", "%(a = 2.0; b = 3.0)"),
        ("sum", "%(a = 4; b = 6)"),
        ("max", "%(a = 3; b = 4)"),
    ] {
        assert_eq!(
            quiet(&format!("{RECORDS} | ... @| {reducer}")),
            answer,
            "{reducer}"
        );
        // the plain pipe over the list, and the gather before it
        assert_eq!(
            quiet(&format!("{RECORDS} | {reducer}")),
            answer,
            "{reducer}"
        );
        assert_eq!(
            quiet(&format!("{RECORDS} | ... @| @ | {reducer}")),
            answer,
            "{reducer}"
        );
    }
    // one thread holding a record is the list of one record
    assert_eq!(quiet("= %(a = 1; b = 2) @| mean"), "%(a = 1.0; b = 2.0)");
    // a column with no number is null, and told as a text is
    let (got, line) = one_line(r#"= @(%(a = 1; b = "x"); %(a = 3; b = "y")) | ... @| mean"#);
    assert_eq!(got, "%(a = 2.0; b = null)");
    assert_eq!(
        line,
        "warning NOT_NUMERIC (pipeline): mean reads numbers and quantities: 2 values are of \
         another kind (the first: text \"x\") and were left out"
    );
    // records of two shapes are no table: each is left out, and told
    let (got, line) = one_line("= @(%(a = 1; b = 2); %(a = 3)) | ... @| mean");
    assert_eq!(got, "null");
    assert_eq!(
        line,
        "warning NOT_NUMERIC (pipeline): mean reads numbers and quantities: 2 values are of \
         another kind (the first: a record %(a = 1; b = 2)) and were left out"
    );
    // the count of the threads is the count it was
    assert_eq!(quiet(&format!("{RECORDS} | ... @| count")), "2");
    // a record among numbers: the numbers are reduced, and it is told
    let (got, line) = one_line("= @(%(a = 1; b = 2); 5; 7) | ... @| sum");
    assert_eq!(got, "12");
    assert!(
        line.contains("1 value is of another kind (a record %(a = 1; b = 2)) and was left out"),
        "{line}"
    );
    // an instant is no number to a sum or a mean
    let (got, line) = one_line("= @(2026-01-01; 5) | ... @| mean");
    assert_eq!(got, "5.0");
    assert!(
        line.contains("1 value is of another kind (an instant 2026-01-01) and was left out"),
        "{line}"
    );
    // `min` and `max` order instants, and say nothing of them
    assert_eq!(
        quiet("= @(2026-01-01; 2026-03-01) | ... @| max"),
        "2026-03-01"
    );
    assert_eq!(quiet("= @(2026-01-01; 2026-03-01) | min"), "2026-01-01");
    // the list of the records reduces column by column, on either
    // pipe once the threads are gathered
    assert_eq!(quiet(&format!("{RECORDS} | mean")), "%(a = 2.0; b = 3.0)");
    assert_eq!(
        quiet(&format!("{RECORDS} | ... @| @ | mean")),
        "%(a = 2.0; b = 3.0)"
    );
    assert_eq!(quiet("/racks/* | %(k = ::k) @| # | mean"), "%(k = 4.0)");
    // numbers, spans and the texts that write them
    assert_eq!(quiet("/racks/*::k @| sum"), "12");
    assert_eq!(quiet(r#"= @("2h"; "30min") | sum"#), "2.5_h");
}

/// A command written with its parenthesis and no operand is the
/// simple command the bare word is, and takes the pipe after it in a
/// record's field as the word does (lang's finding of 2026-11-29;
/// spec: "a command name followed by a parenthesis is a simple
/// command"). The rule on texts puts `--as=text` on `unique`
/// wherever words are counted, and the field refused it.
#[test]
fn a_call_with_no_operand_takes_its_pipe_in_a_field() {
    for (q, answer) in [
        ("= @(1; 2; 2) | ... @| %(u = unique | count)", "%(u = 2)"),
        (
            "= @(1; 2; 2) | ... @| %(u = unique(--as=text) | count)",
            "%(u = 2)",
        ),
        ("= @(1; 2; 2) | ... @| %(u = sort(-d) | first)", "%(u = 2)"),
        (
            "= @(1; 2; 2) | ... @| %(n = count; u = unique(--as=text) | count; m = max)",
            "%(n = 3; u = 2; m = 2)",
        ),
        // on the plain pipe, over a list
        (
            "= @(3; 1; 2) | %(a = sort(-d) | first; b = 5)",
            "%(a = 3; b = 5)",
        ),
        // the field's own parentheses, as before
        (
            "= @(1; 2; 2) | ... @| %(u = (unique(--as=text) | count))",
            "%(u = 2)",
        ),
    ] {
        assert_eq!(quiet(q), answer, "{q}");
    }
    // the canonical text is the form that stood already
    assert_eq!(
        quarb::expand(
            "= @(1; 2; 2) | ... @| %(u = unique(--as=text) | count)",
            &quarb::Defs::default()
        )
        .unwrap(),
        "= @(1; 2; 2) | ... @| %(u = ($_ | unique(--as=text) | count))"
    );
    // a VALUE followed by a pipe is a body too (the user's ruling of
    // 2026-12-03: a field runs to its `;`, pipes included). It stood
    // in parentheses of its own, and was refused without them.
    assert_eq!(
        quiet(r#"= %(a = 1; says = @("x"; "y") | join(" "))"#),
        r#"%(a = 1; says = "x y")"#
    );
    // the canonical text keeps the parentheses
    assert_eq!(
        quarb::expand(
            r#"= %(a = 1; says = @("x"; "y") | join(" "))"#,
            &quarb::Defs::default()
        )
        .unwrap(),
        r#"= ($_ | %(a = 1; says = (@("x"; "y") | join(" "))))"#
    );
}

/// A number's text beside a quantity's or a span's text under `*`
/// and `div` is the scaling factor (spec: "Scaling factors are exempt
/// (a number beside × / ÷ stays a number), and a text operand is read
/// as what it writes"). The rule that two texts are read together or
/// not at all took the pair for two texts with nothing between them,
/// and `::size div ::pages` over such cells answered null with no
/// word on pins 51 and 52 (lang's finding of 2026-11-29); the
/// answers here are the ones of 0.74.
#[test]
fn a_numbers_text_scales_a_quantitys_text() {
    for (q, answer) in [
        (r#"= "1.8 GiB" div "716""#, "0.00251396648044693_GiB"),
        (r#"= "1.8 GiB" * "2""#, "3.6_GiB"),
        (r#"= "2" * "1.8 GiB""#, "3.6_GiB"),
        (r#"= "2h" * "3""#, "6_h"),
        (r#"= "10" * "4""#, "40"),
        (r#"= "1.8 GiB" - "800 MiB""#, "1.01875_GiB"),
        // over cells
        ("/racks/* | ::cooling * ::m", "45_kW 1200000_W null"),
        (
            "/racks/* | ::draw div ::n",
            "1_kW 0.711111111111111_kW null",
        ),
        // what was null stays null: a text that writes nothing, an
        // instant's text
        (r#"= "3 km" * "abc""#, "null"),
        (r#"= "2026-01-01" * "2""#, "null"),
        // a number over a quantity is a quantity of the inverse
        // dimension (the user's ruling of 2026-12-21, L17), and so
        // is a number's text over a quantity's: it was null
        (r#"= "716" div "1.8 GiB""#, "397.777777777778_1/GiB"),
    ] {
        assert_eq!(quiet(q), answer, "{q}");
    }
}

/// What a pattern comparison in a step's predicate captures is the
/// thread's that is made of the node, inside a parenthesized
/// subquery as after a step of the query's own path (the user's
/// "agreed" of 2026-11-29 that it is a defect; spec: the pattern
/// comparison). The subquery's threads held the enclosing thread's
/// captures, so `$1` there read null.
#[test]
fn a_step_predicates_captures_bind_in_a_parenthesized_subquery() {
    // as the query's own path binds them
    assert_eq!(quiet(r"/racks/*[::name == (/^r(\d)$/)] | $1"), "1 2 3");
    // the subquery's path, a thread for each node
    assert_eq!(
        quiet(r"/racks | ( /rack[::name == (/^r(\d)$/)] | $1)"),
        "1 2 3"
    );
    assert_eq!(
        quiet(r#"/racks | ( /rack[::name == (/^r(\d)$/)] | $1 @| join(","))"#),
        "1,2,3"
    );
    // read by a later command of the subquery, and under a
    // projection glued to the step
    assert_eq!(
        quiet(r#"/racks | ( /rack[::name == (/^r(\d)$/)] @| [$1 = "2"] | ::name)"#),
        "r2"
    );
    assert_eq!(
        quiet(r#"/racks | ( /rack[::name == (/^r(\d)$/)]::k | "$_:${$1}" @| join(","))"#),
        "3:1,4:2,5:3"
    );
    // in a record's field and in an expression at the root
    assert_eq!(
        quiet(r#"/racks | %(n = ( /rack[::name == (/^r(\d)$/)] | $1 @| join(",")))"#),
        r#"%(n = "1,2,3")"#
    );
    assert_eq!(
        quiet(r#"^ | ( /racks/*[::name == (/^r(\d)$/)] | $1 @| join(","))"#),
        "1,2,3"
    );
    // the named groups with them
    assert_eq!(
        quiet(
            r#"/racks | ( /rack[::name == (/^(?<letter>r)(?<digit>\d)$/)] | %+:digit @| join(","))"#
        ),
        "1,2,3"
    );
    // a subquery whose path captures nothing reads the enclosing
    // thread's, as it did, and one that captures reads its own
    assert_eq!(
        quiet(r#"/racks/*[::name == (/^(r)\d$/)] | ( ^/racks/*[::k > 3] | $1 @| join(","))"#),
        "r,r r,r r,r"
    );
    assert_eq!(
        quiet(
            r#"/racks/*[::name == (/^(r)\d$/)] | ( ^/racks/*[::name == (/(\d)$/)] | $1 @| join(","))"#
        ),
        "1,2,3 1,2,3 1,2,3"
    );
}

/// The printer writes a reducer's call as the call (a defect on the
/// list of 2026-11-29: "`--expand` prints a call as a parenthesized
/// pipe"). The call gathers what its first operand reaches into one
/// list; the pipe form it was printed as does not say that of a
/// path, so the printed text answered otherwise, and with a regex in
/// the path it did not parse.
#[test]
fn a_reducers_call_prints_as_the_call_and_reads_back() {
    let printed =
        |q: &str| quarb::expand(q, &quarb::Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"));
    for (q, text, answer) in [
        ("^ | count(/racks/*)", "^ | (count(/racks/*))", "3"),
        (
            r"^ | count(/racks/*[::name == (/^r(\d)$/)])",
            r"^ | (count(/racks/*[::name == (/^r(\d)$/)]))",
            "3",
        ),
        (
            "/racks | %(n = count(/rack); s = sum(/rack::k))",
            "/racks | %(n = count(/rack); s = sum(/rack::k))",
            "%(n = 3; s = 12)",
        ),
        (
            r#"/racks | %(names = join(/rack::name; "+"))"#,
            r#"/racks | %(names = join(/rack::name; "+"))"#,
            r#"%(names = "r1+r2+r3")"#,
        ),
        ("= sum(@(1; 2)) + 1", "= sum(@(1; 2)) + 1", "4"),
        // a command that takes one value at a time is the pipe it
        // is, and a path with a regex keeps a space after the
        // parenthesis: `(/` to the regex's `/)` is a regex literal
        (
            "/racks/*[1] | %(u = upper(::name))",
            "/racks/*[1] | %(u = (::name | upper))",
            r#"%(u = "R1")"#,
        ),
        (
            "/racks | %(u = upper(/rack[::name == (/1/)]::name))",
            "/racks | %(u = ( /rack[::name == (/1/)]::name | upper))",
            r#"%(u = "R1")"#,
        ),
    ] {
        assert_eq!(printed(q), text, "{q}");
        assert_eq!(printed(text), text, "{text}");
        assert_eq!(quiet(q), answer, "{q}");
        assert_eq!(quiet(text), answer, "{text}");
    }
    // the pipe form over a path is another query: a count on each
    // node, which the run tells
    let (answer, lines) = told("^ | (/racks/* | count)");
    assert_eq!(answer, "1 1 1");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("warning NOT_A_LIST"), "{lines:?}");
}

/// A path that opens a parenthesis and holds a regex is read as one
/// regex literal, from `(/` to the regex's own `/)`. The refusal says
/// so and names the space that keeps the path a path (lang's request
/// of 2026-11-29: it named a regex's fault, or a missing command).
#[test]
fn a_path_read_as_a_regex_literal_is_told_the_space() {
    const SAID: &str = "is read as a regex literal, from '(/' to the first '/)', which is the one \
                        that closes the regex written inside it: a path that opens a parenthesis \
                        takes a space after the parenthesis";
    for (q, head) in [
        // where a command stands
        (r"/racks | (/rack[::name == (/^r(\d)$/)] | $1)", "rack"),
        // at an expression's head and in a record's field
        (r"= (/racks/*[::name == (/^r(\d)$/)] | count)", "racks/*"),
        ("/racks | %(n = (/rack[::name == (/1/)] | count))", "rack"),
    ] {
        let said = refused(q);
        assert!(
            said.starts_with(&format!("parse error: '(/{head}…' {SAID}, '( /{head}…'")),
            "{q}: {said}"
        );
    }
    // with the space it is the path
    assert_eq!(
        quiet(r"/racks | ( /rack[::name == (/^r(\d)$/)] | $1)"),
        "1 2 3"
    );
    // a regex that is one keeps its own refusal
    assert_eq!(
        refused("/racks/*[::name == (/r[/)]"),
        "parse error: bad regex '/r[/': unclosed character class (at character 20)"
    );
}

/// The pointer of a retired `:::key` after a value names a spelling
/// that reads (lang's finding of 2026-11-29: `:::provenance` was
/// sent to `:%provenance:provenance`, which reads null, the record
/// having no such field). A field of the record is named as the
/// field; any other key is sent to the record.
#[test]
fn a_retired_provenance_key_points_at_a_spelling_that_reads() {
    assert_eq!(
        refused("/racks/*[1] | ::name | .f | $.f:::provenance"),
        "parse error: ':::provenance' after a value is retired: its provenance reads as \
         ':%provenance' (the record; ':%provenance:source' for one field), ':@provenance', \
         ':%origin' or ':@origin' (at character 35)"
    );
    assert_eq!(
        refused("/racks/*[1] | ::name | .f | $.f:::source"),
        "parse error: ':::source' after a value is retired: its provenance reads as \
         ':%provenance:source' (a field of the record ':%provenance'), ':@provenance', \
         ':%origin' or ':@origin' (at character 35)"
    );
}
