//! The calendar offset beside a period: the user's ruling of
//! 2026-12-22 (L96, "The calendar offset: a fraction and a period").
//!
//! His words: "Remind me - didn't we have 1_y and 1_yr, one was
//! supposed to be an increment of the year and the other 365.25_d. I
//! forgot which is which, but sounds like 1_y is the increment. So (a)
//! is clearly what the design intent was - if the result is null, then
//! 1_y is useless. Your wording makes me wonder: you speak of "glued
//! form" and show different results for 1y and 1_y - those should
//! behave identically; not sure if you meant only 1y by "glued form"."
//!
//! - A period is moved by a calendar offset and keeps its grain:
//!   `2025-10 + 1y` is `2026-10`, `2025-10 + 1mo` is `2025-11`, and
//!   `2025- + 1y` is the year 2026. Each answered null.
//! - An offset that is no whole number of the period's grain, a month
//!   added to a year, answers null and is told nothing. Every other
//!   arithmetic with a period stays null.
//! - An offset subtracted from a period moves it back, `2025-10 - 1y`
//!   being `2024-10`. The item said "plus": this is the documents'
//!   reading beyond its words, recorded as the user's to strike.
//! - "Those should behave identically": every query here that writes
//!   an offset is run in both spellings, `1y` and `1_y`, `6mo` and
//!   `6_mo`, `1.5y` and `1.5_y`, and holds one answer for the two.
//!   A fraction glued to `y` or `mo` is the quantity where its type
//!   is asked, as the canonical spelling is.
//!
//! Every answer and line here was taken from the engine's output.

use quarb::{ArborAdapter, NodeId, QueryResult, Value};

/// A source of one node: the queries here compute on what they write.
struct Leaf;

impl ArborAdapter for Leaf {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _node: NodeId) -> Vec<NodeId> {
        vec![]
    }
    fn name(&self, _node: NodeId) -> Option<String> {
        None
    }
}

/// The answer on one line, and the lines the run was told.
fn told(q: &str) -> (String, Vec<String>) {
    let out = quarb::Query::parse(q, &Leaf)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&Leaf, &quarb::Run::default())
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

/// The refusal of a query that does not run.
fn refused(q: &str) -> String {
    match quarb::Query::parse(q, &Leaf).and_then(|p| p.run(&Leaf, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

/// The query with every glued calendar offset in it written in the
/// canonical spelling: `1y` as `1_y`, `18mo` as `18_mo`, `1.5y` as
/// `1.5_y`. A date's digits, a span (`30d`) and the year of the unit
/// table (`1yr`, `1a`) are left as they are.
fn underscored(q: &str) -> String {
    let chars: Vec<char> = q.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(q.len() + 4);
    let mut k = 0;
    while k < chars.len() {
        let opens = chars[k].is_ascii_digit() && (k == 0 || !word(chars[k - 1]));
        if !opens {
            out.push(chars[k]);
            k += 1;
            continue;
        }
        let mut end = k;
        while end < chars.len() && (chars[end].is_ascii_digit() || chars[end] == '.') {
            end += 1;
        }
        let rest: String = chars[end..].iter().take(3).collect();
        let unit = ["mo", "y"]
            .into_iter()
            .find(|u| rest.starts_with(u) && !rest[u.len()..].chars().next().is_some_and(word));
        out.extend(&chars[k..end]);
        if unit.is_some() {
            out.push('_');
        }
        k = end;
    }
    out
}

/// Each query answers its text and is told nothing; every mismatch
/// is listed at once.
fn answers(cases: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (q, expected) in cases {
        let (answer, lines) = told(q);
        if answer != *expected || !lines.is_empty() {
            wrong.push(format!(
                "{q}\n    answered {answer:?}, expected {expected:?}; told {lines:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Each query, written with its offsets glued, answers its text and
/// is told nothing, and so does the same query with every offset in
/// the canonical spelling: the two spellings are one value.
fn answers_in_both_spellings(cases: &[(&str, &str)]) {
    let mut both = Vec::new();
    for (q, expected) in cases {
        let canonical = underscored(q);
        assert_ne!(canonical, *q, "{q} writes no glued calendar offset");
        both.push((q.to_string(), *expected));
        both.push((canonical, *expected));
    }
    let both: Vec<(&str, &str)> = both.iter().map(|(q, e)| (q.as_str(), *e)).collect();
    answers(&both);
}

#[test]
fn the_canonical_spelling_is_written_for_the_calendars_units_alone() {
    for (glued, canonical) in [
        ("= 2025-10 + 1y", "= 2025-10 + 1_y"),
        ("= 2025- + 18mo", "= 2025- + 18_mo"),
        ("= 2025-10 + 1.5y | type", "= 2025-10 + 1.5_y | type"),
        ("= 1y + 6mo", "= 1_y + 6_mo"),
        ("= 2025-10 + -1y", "= 2025-10 + -1_y"),
        ("= 2025-10 + @(1y; 1mo)", "= 2025-10 + @(1_y; 1_mo)"),
        // a date, a span, the year of the unit table and a text
        ("= 2025-01-01 + 30d", "= 2025-01-01 + 30d"),
        ("= 2025-10 + 1yr", "= 2025-10 + 1yr"),
        ("= 2025-10 + 1a", "= 2025-10 + 1a"),
        ("= 2025-10 + 1_y", "= 2025-10 + 1_y"),
        ("= 2025-10-31T10 + 1", "= 2025-10-31T10 + 1"),
    ] {
        assert_eq!(underscored(glued), canonical);
    }
}

#[test]
fn a_period_is_moved_by_a_calendar_offset_and_keeps_its_grain() {
    answers_in_both_spellings(&[
        // the ruling's three
        ("= 2025-10 + 1y", "2026-10"),
        ("= 2025-10 + 1mo", "2025-11"),
        ("= 2025- + 1y", "2026"),
        // months on, past the year's end
        ("= 2025-10 + 3mo", "2026-01"),
        ("= 2025-12 + 1mo", "2026-01"),
        ("= 2025-10 + 18mo", "2027-04"),
        // a fraction of a year that is whole months
        ("= 2025-10 + 1.5y", "2027-04"),
        // whole years written in months move a year
        ("= 2025- + 12mo", "2026"),
        ("= 2025- + 24mo", "2027"),
        ("= 2025- + 10y", "2035"),
        // the offset on either side of the plus, as beside an instant
        ("= 1y + 2025-10", "2026-10"),
        ("= 1mo + 2025-10", "2025-11"),
        ("= 1y + 2025-", "2026"),
        ("= 1y + 2025-01-01", "2026-01-01"),
        // the answer is a period of the grain it had
        ("= 2025-10 + 1y | type", "period"),
        ("= 2025-10 + 1y | grain", "month"),
        ("= 2025- + 1y | type", "period"),
        ("= 2025- + 1y | grain", "year"),
        ("= 2025-10 + 1y = 2026-10", "true"),
        ("= 2025- + 1y = 2026-", "true"),
        ("= 2025-10 + 12mo = 2025-10 + 1y", "true"),
        ("= 2026-10-15 <<= 2025-10 + 1y", "true"),
        ("= 2025-10 + 1y | datetime", "2026-10-01"),
        ("= 2025-10 + 1y | json", r#""2026-10""#),
        // no offset, and an offset below zero
        ("= 2025-10 + 0y", "2025-10"),
        ("= 2025-10 + -1y", "2024-10"),
        ("= 2025-10 + (1y - 2y)", "2024-10"),
        ("= 0001- + -2y", "-0001"),
        // an offset that is computed, and one move after another
        ("= 2025-10 + (1y + 6mo)", "2027-04"),
        ("= 2025- + 1y * 2", "2027"),
        ("= 2025-10 + 1y / 2", "2026-04"),
        ("= 2025-10 + 1y + 1mo", "2026-11"),
        // a year of five digits
        ("= 9999- + 1y", "10000"),
        // a list of offsets, cell by cell, and a list of periods
        // under the map pipe
        ("= 2025-10 + @(1y; 1mo)", "@(2026-10; 2025-11)"),
        ("= @(2025-10; 2025-11) $| $_ + 1y", "@(2026-10; 2026-11)"),
        // a text is read as the offset it writes, as beside an
        // instant
        (r#"= 2025-10 + "1y""#, "2026-10"),
        (r#"= 2025-01-01 + "1y""#, "2026-01-01"),
    ]);
}

#[test]
fn a_period_of_the_day_or_finer_keeps_its_day_and_its_time() {
    answers_in_both_spellings(&[
        // the day: `period` reads a full date as one
        (r#"= ("2025-10-06" | period) + 1mo"#, "2025-11-06"),
        (r#"= ("2025-10-06" | period) + 1y"#, "2026-10-06"),
        (r#"= ("2025-10-06" | period) + 1y | type"#, "period"),
        (r#"= ("2025-10-06" | period) + 1y | grain"#, "day"),
        // a day the target month lacks is that month's last, which
        // is what the instant of that date answers
        (r#"= ("2024-02-29" | period) + 1y"#, "2025-02-28"),
        ("= 2024-02-29 + 1y", "2025-02-28"),
        (r#"= ("2024-02-29" | period) + 4y"#, "2028-02-29"),
        (r#"= ("2025-01-31" | period) + 1mo"#, "2025-02-28"),
        ("= 2025-01-31 + 1mo", "2025-02-28"),
        (r#"= ("2025-01-31" | period) + 1mo | grain"#, "day"),
        // the hour, written bare
        ("= 2025-10-31T10 + 1y", "2026-10-31T10"),
        ("= 2025-10-31T10 + 1mo", "2025-11-30T10"),
        ("= 2025-10-31T10 + 4mo", "2026-02-28T10"),
        ("= 2025-10-31T10 + 1mo | grain", "hour"),
        // the minute and the second
        (
            r#"= ("2025-10-31T10:30" | period) + 1y"#,
            "2026-10-31T10:30",
        ),
        (
            r#"= ("2025-10-31T10:30" | period) + 1mo"#,
            "2025-11-30T10:30",
        ),
        (r#"= ("2025-10-31T10:30" | period) + 1y | grain"#, "minute"),
        (
            r#"= ("2025-10-31T10:30:15" | period) + 1y"#,
            "2026-10-31T10:30:15",
        ),
        (
            r#"= ("2025-10-31T10:30:15" | period) + 4mo"#,
            "2026-02-28T10:30:15",
        ),
        (
            r#"= ("2025-10-31T10:30:15" | period) + 1y | grain"#,
            "second",
        ),
    ]);
}

#[test]
fn an_offset_that_is_no_whole_number_of_the_grain_answers_null() {
    // told nothing: the item's option was null, not null and told
    answers_in_both_spellings(&[
        // a month added to a year
        ("= 2025- + 1mo", "null"),
        ("= 2025- + 18mo", "null"),
        ("= 2025- + 1.5y", "null"),
        ("= 2025- + 0.5y", "null"),
        ("= 2025- + 1y / 2", "null"),
        (r#"= 2025- + 1mo ?? "none""#, "none"),
        // half a month added to anything
        ("= 2025-10 + 0.5mo", "null"),
        ("= 2025-10 + 1mo / 2", "null"),
        (r#"= ("2025-10-06" | period) + 0.5mo"#, "null"),
        // a year past the ones a period names
        ("= (999999 | period) + 1y", "null"),
    ]);
    // beside an instant the half is refused, as before
    for q in ["= 2025-01-01 + 0.5mo", "= 2025-01-01 + 0.5_mo"] {
        let e = refused(q);
        assert!(
            e.contains("a calendar offset is a whole number of months")
                && e.contains("an instant moves by whole months"),
            "{q}: {e}"
        );
    }
}

#[test]
fn every_other_arithmetic_with_a_period_stays_null() {
    answers(&[
        // a span is no calendar offset
        ("= 2025-10 + 30d", "null"),
        ("= 2025-10 + 1d", "null"),
        ("= 2025-10 + 2h", "null"),
        // a number, and another period
        ("= 2025-10 + 1", "null"),
        ("= 2025-10 * 2", "null"),
        ("= 2025-10 - 2025-09", "null"),
        ("= 2025-10 + 2025-09", "null"),
        // the year of the unit table, 365.25 days, is a span: `yr`
        // and `a` are no calendar offset
        ("= 2025-10 + 1yr", "null"),
        ("= 2025-10 + 1_yr", "null"),
        ("= 2025-10 + 1a", "null"),
        ("= 2025-10 + 1_a", "null"),
        ("= 2025- + 1yr", "null"),
        ("= 1yr | type", "duration"),
        ("= 1_a | type", "duration"),
    ]);
    answers_in_both_spellings(&[
        // an offset under another operator
        ("= 2025-10 * 1y", "null"),
        ("= 2025-10 div 1y", "null"),
        ("= 1y - 2025-10", "null"),
        // a text that writes a period is no period beside an offset:
        // a typed operand lifts the text of an instant or of a span
        (r#"= "2025-10" + 1y"#, "null"),
        // a period of another calendar: its months are not the ones
        // an offset counts
        (
            r#"= (2025-03-15 | calendar("islamic") | period("month")) + 1mo"#,
            "null",
        ),
        // a list of periods under the offset moves item by item, as
        // a list of instants does (both were left as they were, with
        // no word, the test of what a cell admits counting a span
        // alone: found with L96, mended 2026-12-22)
        ("= @(2025-10; 2025-11) + 1y", "@(2026-10; 2026-11)"),
        (
            "= @(2025-01-01; 2025-02-01) + 1y",
            "@(2026-01-01; 2026-02-01)",
        ),
    ]);
}

#[test]
fn an_offset_subtracted_from_a_period_moves_it_back() {
    answers_in_both_spellings(&[
        ("= 2025-10 - 1y", "2024-10"),
        ("= 2025-10 - 1mo", "2025-09"),
        ("= 2025- - 1y", "2024"),
        // months back, past the year's start
        ("= 2025-01 - 1mo", "2024-12"),
        ("= 2025-10 - 18mo", "2024-04"),
        ("= 2025-10 - 1.5y", "2024-04"),
        ("= 2025- - 12mo", "2024"),
        // the answer is a period of the grain it had
        ("= 2025-10 - 1y | type", "period"),
        ("= 2025-10 - 1y | grain", "month"),
        ("= 2025- - 1y | grain", "year"),
        ("= 2025-10 - 1y = 2024-10", "true"),
        ("= 2025- - 1y = 2024-", "true"),
        // there and back, and an offset below zero
        ("= 2025-10 + 1y - 1y", "2025-10"),
        ("= 2025-10 - 1y + 1y", "2025-10"),
        ("= 2025-10 - -1y", "2026-10"),
        ("= 2025-10 - 0y", "2025-10"),
        // before the year 1
        ("= 0001- - 2y", "-0001"),
        // the monus is the minus here, as beside an instant
        ("= 2025-10 -. 1y", "2024-10"),
        ("= 2025-01-01 -. 1y", "2024-01-01"),
        // the day and the time kept, and a day the target month
        // lacks its last, which is what the instant answers
        (r#"= ("2025-10-06" | period) - 1mo"#, "2025-09-06"),
        (r#"= ("2024-02-29" | period) - 1y"#, "2023-02-28"),
        ("= 2024-02-29 - 1y", "2023-02-28"),
        (r#"= ("2025-03-31" | period) - 1mo"#, "2025-02-28"),
        ("= 2025-03-31 - 1mo", "2025-02-28"),
        (r#"= ("2025-03-31" | period) - 1mo | grain"#, "day"),
        ("= 2025-10-31T10 - 1y", "2024-10-31T10"),
        ("= 2025-10-31T10 - 8mo", "2025-02-28T10"),
        (
            r#"= ("2025-10-31T10:30:15" | period) - 1y"#,
            "2024-10-31T10:30:15",
        ),
        // a list of offsets, cell by cell
        ("= 2025-10 - @(1y; 1mo)", "@(2024-10; 2025-09)"),
        // a text is read as the offset it writes
        (r#"= 2025-10 - "1y""#, "2024-10"),
    ]);
    // null, and told nothing, as under the plus
    answers_in_both_spellings(&[
        // an offset that is no whole number of the grain
        ("= 2025- - 1mo", "null"),
        ("= 2025- - 18mo", "null"),
        ("= 2025- - 1.5y", "null"),
        ("= 2025-10 - 0.5mo", "null"),
        // a year before the ones a period names
        ("= (-999999 | period) - 1y", "null"),
        // the period subtracted from the offset
        ("= 1y - 2025-10", "null"),
        ("= 1mo - 2025-", "null"),
        // a period of another calendar
        (
            r#"= (2025-03-15 | calendar("islamic") | period("month")) - 1mo"#,
            "null",
        ),
        // a list of periods under the offset moves back item by item
        ("= @(2025-10; 2025-11) - 1y", "@(2024-10; 2024-11)"),
    ]);
    answers(&[
        // a span and the year of the unit table are no calendar
        // offset, and a period less a period is no span
        ("= 2025-10 - 30d", "null"),
        ("= 2025-10 - 1yr", "null"),
        ("= 2025-10 - 1_a", "null"),
        ("= 2025-10 - 2025-09", "null"),
        // (the first year a period names is one)
        ("= -999999 | period | grain", "year"),
    ]);
}

#[test]
fn the_two_spellings_of_an_offset_compute_alike() {
    answers_in_both_spellings(&[
        ("= 1y | type", "quantity"),
        ("= 18mo | type", "quantity"),
        ("= 1y | dimension", "mo"),
        ("= 1y | magnitude", "1"),
        ("= 1y | unit", "y"),
        ("= 1y = 12mo", "true"),
        ("= 1y + 6mo", "1.5_y"),
        ("= 1y * 2", "2_y"),
        ("= 18mo | convert(y)", "1.5_y"),
        ("= 6mo < 1y", "true"),
        // a fraction, where its value is asked and not its type
        ("= 1.5y | dimension", "mo"),
        ("= 1.5y | magnitude", "1.5"),
        ("= 1.5y | unit", "y"),
        ("= 1.5y | convert(mo)", "18_mo"),
        ("= 1.5y = 18mo", "true"),
        ("= 1.5y * 2", "3_y"),
        ("= 1.5y + 6mo", "2_y"),
        ("= 1.5y > 1y", "true"),
        ("= 0.5mo < 1mo", "true"),
    ]);
}

/// Point 1 of the ruling: a fraction glued to `y` or `mo` is the
/// quantity, as every built-in unit glues one, `1.5y` being `1.5_y`.
/// It is NOT BUILT. The one thing that keeps `1.5y` a text is the
/// filter on a whole magnitude in `literal_value`
/// (quarb/src/syntax/parser.rs), a file this change was not to edit.
///
/// Each answer here is the one the canonical spelling gives, taken
/// from the engine's output, and the test asks the glued spelling
/// for the same. Until 0.80 the glued spelling answered `text` for
/// the types and `false`, with a NUMBERS_AS_TEXT warning, for the
/// text beside it.
#[test]
fn a_fraction_glued_to_y_or_mo_is_the_quantity() {
    answers_in_both_spellings(&[
        ("= 1.5y | type", "quantity"),
        ("= 0.5mo | type", "quantity"),
        ("= 2.25y | type", "quantity"),
        (
            "= @(1y; 18mo; 1.5y) $| type",
            r#"@("quantity"; "quantity"; "quantity")"#,
        ),
        // a text beside it is read by the typed side
        (r#"= "18 mo" = 1.5y"#, "true"),
        (r#"= 1.5y = "18 mo""#, "true"),
    ]);
}

#[test]
fn an_instant_moves_as_it_did() {
    answers_in_both_spellings(&[
        ("= 2025-01-01 + 1y", "2026-01-01"),
        ("= 2025-01-01 - 1y", "2024-01-01"),
        ("= 2025-10-31 - 2mo", "2025-08-31"),
        ("= 2025-01-01 + 1.5y", "2026-07-01"),
        ("= 2025-01-01 + 6mo", "2025-07-01"),
        ("= 2025-10-06T14:30:00Z + 1y", "2026-10-06T14:30:00Z"),
    ]);
}
