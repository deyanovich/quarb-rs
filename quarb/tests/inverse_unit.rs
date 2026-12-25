//! A unit that only divides, `1/h`: the user's rulings of 2026-12-21.
//!
//! - L17, (b): a number divided by a quantity is a quantity of the
//!   inverse dimension. "Any physicist would disagree with your
//!   recommendation; (b), definitely." `6 / 2_h` is `3_1/h`; it was
//!   null with no word.
//! - L89, 1(a): a unit may open with `1/` wherever a unit is read, so
//!   that what the engine prints reads back. "agreed: 1(a), 2(a).
//!   Note that 1(a) is not specific to the division of a number by a
//!   quantity - you can already get the same issue with 4_m/s div 2_m
//!   (result: 2_1/s)". The literal `5_1/h` was a parse error and a
//!   text beside a quantity, `"2 1/s"`, was read as no quantity.
//! - L89, 2(a): `idiv` and `mod` of a number by a quantity stay
//!   refused, in the words they have.
//!
//! The unit under a read, `<_1/s>`, and the round trip through a
//! file are held over a CSV in `quarb-csv/tests/inverse_unit.rs`.
//! Every answer and line here was taken from the engine's output.

use quarb::{ArborAdapter, Defs, NodeId, QueryResult, Value};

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

/// The refusal of a query that does not parse or does not run.
fn refused(q: &str) -> String {
    match quarb::Query::parse(q, &Leaf).and_then(|p| p.run(&Leaf, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

fn canon(q: &str) -> String {
    quarb::expand(q, &Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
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

/// Each query prints as its canonical text; every mismatch at once.
fn prints(cases: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (q, expected) in cases {
        let text = quarb::expand(q, &Defs::default()).unwrap_or_else(|e| format!("refused: {e}"));
        if text != *expected {
            wrong.push(format!("{q}\n    printed {text:?}, expected {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

const GLUED_SLASH: &str = "'/' divides with a space on both sides";

#[test]
fn a_number_by_a_quantity_is_a_quantity_of_the_inverse_dimension() {
    answers(&[
        // the slash between white space and the word are one operator
        ("= 6 / 2_h", "3_1/h"),
        ("= 6 div 2_h", "3_1/h"),
        ("= 1 / 4_s", "0.25_1/s"),
        ("= 6.5 / 2_h", "3.25_1/h"),
        ("= 180 / 1_min", "180_1/min"),
        // a first division that answers a bare number, then a number
        // by a quantity
        ("= 10_km / 2_km / 5_h", "1_1/h"),
        // the quotients of two quantities, as before
        ("= 6_m / (2_m * 3_m)", "1_1/m"),
        ("= 2_pages / (1_pages * 4_h)", "0.5_1/h"),
        ("= 4_m/s div 2_m", "2_1/s"),
        // the unit of the divisor goes under the line, and what was
        // under it comes above
        ("= 6 / 2_km/h", "3_h/km"),
        ("= 6 / 2_1/s", "3_s"),
        ("= 6 / 2_Hz", "3_1/Hz"),
        ("= 6 / 2_EUR", "3_1/EUR"),
        ("= 6 / 2_apples", "3_1/apples"),
        // a glued literal and a calendar offset divide as quantities
        ("= 6 / 2h", "3_1/h"),
        ("= 6 / 1y", "6_1/y"),
        ("= 10_km / 1y", "10_km/y"),
        // the signs, and a zero on either side as the numbers divide
        ("= -6 / 2_h", "-3_1/h"),
        ("= 6 / -2_h", "-3_1/h"),
        ("= 0 / 2_h", "0_1/h"),
        ("= 6 / 0_h", "inf_1/h"),
        // it is a quantity: it converts, cancels, adds and compares
        ("= 6 / 2_h | type", "quantity"),
        ("= 6 / 2_h | dimension", "1/T"),
        ("= 6 / 2_h | magnitude", "3"),
        ("= 6 / 2_h | unit(1/min)", "0.05_1/min"),
        ("= 1 / 4_s | unit(Hz)", "0.25_Hz"),
        ("= 6 / 2_h * 4_h", "12.0"),
        ("= 6 / 2_h + 1_1/h", "4_1/h"),
        ("= 1 / 4_s = 0.25_Hz", "true"),
        ("= 6 / 2_s = 3_Hz", "true"),
        ("= 6 / 3_h = 2_1/h", "true"),
        // over a list on either side, cell by cell
        ("= @(6; 8) / 2_h", "@(3_1/h; 4_1/h)"),
        ("= 6 / @(2_h; 3_h)", "@(3_1/h; 2_1/h)"),
        // a text is read as what it writes, on either side
        (r#"= "6" / 2_h"#, "3_1/h"),
        (r#"= 6 / "2 h""#, "3_1/h"),
        (r#"= "6" / "2 h""#, "3_1/h"),
        (r#"= 6 / "2_km""#, "3_1/km"),
        // a side with no reading keeps the null that propagates
        ("= null / 2_h", "null"),
        (r#"= "x" / 2_h"#, "null"),
        ("= true / 2_h", "null"),
        // a quantity of dimension one divides as the number it is
        ("= 6 / 2_%", "300.0"),
        ("= 6 / 2_rad", "3.0"),
    ]);
    // the canonical text writes the word
    assert_eq!(canon("= 6 / 2_h"), "= 6 div 2_h");
}

#[test]
fn the_whole_quotient_and_the_remainder_of_a_number_by_a_quantity_stay_refused() {
    assert_eq!(
        refused("= 7 idiv 2_h"),
        "refused: 'idiv' takes a quantity by a bare number, answered in the quantity's unit \
         (10_km idiv 3), or by a quantity of its dimension (10_km idiv 3_km); a number by a \
         quantity is not defined"
    );
    assert_eq!(
        refused("= 7 mod 2_h"),
        "refused: 'mod' takes a quantity by a bare number, answered in the quantity's unit \
         (10_km mod 3), or by a quantity of its dimension (10_km mod 3_km); a number by a \
         quantity is not defined"
    );
    // by a quantity of the inverse dimension too
    assert!(refused("= 7 idiv 2_1/h").contains("a number by a quantity is not defined"));
    assert!(refused("= 7 mod 2_1/h").contains("a number by a quantity is not defined"));
}

#[test]
fn a_literals_unit_opens_with_one_over() {
    answers(&[
        ("= 5_1/h", "5_1/h"),
        ("= 2_1/s", "2_1/s"),
        ("= 5_1/m^2", "5_1/m^2"),
        ("= 5_1/m/s", "5_1/m/s"),
        ("= 5_1/s^2", "5_1/s^2"),
        // the magnitude as any number is written
        ("= -5_1/h", "-5_1/h"),
        ("= +5_1/h", "5_1/h"),
        ("= 5.5_1/h", "5.5_1/h"),
        ("= 1_000_1/h", "1000_1/h"),
        // a currency's sign, an opaque name, another script
        ("= 5_1/€", "5_1/€"),
        ("= 5_1/$", "5_1/$"),
        ("= 5_1/apples", "5_1/apples"),
        ("= 5_1/с", "5_1/s"),
        // the head drops its sigil before it, as before any quantity
        ("5_1/h", "5_1/h"),
        ("5_1/h + 1_1/h", "6_1/h"),
        // wherever a value stands
        ("= (5_1/h)", "5_1/h"),
        ("= 5_1/h * 2_h", "10.0"),
        ("= 5_1/h * 2", "10_1/h"),
        ("= 2 * 5_1/h", "10_1/h"),
        ("= 5_1/h / 2", "2.5_1/h"),
        ("= 5_1/h + 1_1/h", "6_1/h"),
        ("= 5_1/h = 5_1/h", "true"),
        ("= 5_1/h > 2_1/h", "true"),
        ("= 2_1/s = 2_Hz", "true"),
        ("= (2 > 1 ? 5_1/h : 2_1/h)", "5_1/h"),
        ("= @(5_1/h; 2_1/h) | sum", "7_1/h"),
        ("= @(5_1/h;2_1/h) | sort", "@(2_1/h; 5_1/h)"),
        ("= %(rate = 5_1/h)", "%(rate = 5_1/h)"),
        (r#"= "rate ${5_1/h}""#, "rate 5_1/h"),
        ("def &r: = 5_1/h; &r", "5_1/h"),
        ("= 5_1/h | unit(1/min)", "0.0833333333333333_1/min"),
        (
            "= 5_1/h | %(m = magnitude; u = unit)",
            r#"%(m = 5; u = "1/h")"#,
        ),
        ("= 2_1/m^2 | dimension", "1/L^2"),
        // the unit above the line of a unit of time's inverse is time
        ("= 3_1/Hz | type", "duration"),
    ]);
    prints(&[
        ("= 5_1/h", "= 5_1/h"),
        ("= 1_000_1/h", "= 1000_1/h"),
        ("= @(5_1/h;2_1/h)", "= @(5_1/h; 2_1/h)"),
        ("= (2 > 1 ? 5_1/h : 2_1/h)", "= (2 > 1 ? 5_1/h : 2_1/h)"),
        ("5_1/h", "= 5_1/h"),
        // a number with a group of one digit is the number it was
        ("= 5_1", "= 51"),
        ("= 5_1 / 1", "= 51 div 1"),
    ]);
    assert!(quarb::is_calculator("= 5_1/h"));
}

#[test]
fn what_a_quotient_prints_reads_back() {
    // each quotient's print is a literal that answers the same print
    for q in [
        "4_m/s div 2_m",
        "6_m / (2_m * 3_m)",
        "2_pages / (1_pages * 4_h)",
        "6 / 2_h",
        "6 / 3_h",
        "1 / 4_s",
        "10_km / 2_km / 5_h",
        "6 / 2_km/h",
        "6 / 2_Hz",
        "6 / 2_€",
    ] {
        let (printed, lines) = told(&format!("= {q}"));
        assert!(lines.is_empty(), "{q}: {lines:?}");
        let (again, lines) = told(&format!("= {printed}"));
        assert!(lines.is_empty(), "{printed}: {lines:?}");
        assert_eq!(again, printed, "{q}");
    }
    // and the two are equal where the magnitudes are exact in the
    // base unit (an equality of two quantities is of their base
    // magnitudes, floats)
    answers(&[
        ("= (4_m/s div 2_m) = 2_1/s", "true"),
        ("= 6_m / (2_m * 3_m) = 1_1/m", "true"),
        ("= 2_pages / (1_pages * 4_h) = 0.5_1/h", "true"),
        ("= 6 / 3_h = 2_1/h", "true"),
        ("= 1 / 4_s = 0.25_1/s", "true"),
        ("= 6 / 2_€ = 3_1/€", "true"),
    ]);
}

#[test]
fn a_text_beside_a_quantity_reads_the_unit() {
    answers(&[
        (r#"= "2 km/h" = 2_km/h"#, "true"),
        // spaced and with the underscore
        (r#"= "2 1/s" = 2_Hz"#, "true"),
        (r#"= "2_1/s" = 2_Hz"#, "true"),
        (r#"= "5 1/a" = 5_1/a"#, "true"),
        (r#"= "2 1/s" + 1_Hz"#, "3_1/s"),
        (r#"= "2 1/s" | unit(Hz)"#, "2_Hz"),
        (r#"= "2_1/s" | unit(Hz)"#, "2_Hz"),
        (r#"= "2 1/s" | magnitude"#, "2"),
        (r#"= @("2 1/s"; "3 1/s") | sum"#, "5_1/s"),
        // a fraction, a number glued to its slash, a unit alone and a
        // product after the `1/` write no quantity, as before
        (r#"= "5 1/2" = 2_Hz"#, "false"),
        (r#"= "21/s" = 21_Hz"#, "false"),
        (r#"= "1/s" = 1_Hz"#, "false"),
        (r#"= "2 1/s*m" = 2_m/s"#, "false"),
        // two texts are two texts
        (r#"= "2 1/s" = "2 Hz""#, "false"),
    ]);
}

#[test]
fn a_step_named_as_a_number_keeps_its_slash() {
    // In a path a word of digits that ends in `_1` is a step's name
    // and the slash after it the next step, as before: the literal
    // is read where a value stands.
    prints(&[
        ("/row/2024_1/total", "/row/2024_1/total"),
        ("/row/5_1/h", "/row/5_1/h"),
        ("/row/5_1/h/x", "/row/5_1/h/x"),
        ("//5_1/h", "//5_1/h"),
        ("/row\\5_1/h", "/row\\5_1/h"),
        ("/row >5_1/h", "/row>5_1/h"),
        ("/row<5_1/h", "/row<5_1/h"),
        ("/row>>5_1/h", "/row>>5_1/h"),
        ("/row->5_1/h", "/row->5_1/h"),
        ("/row<--5_1/h", "/row<--5_1/h"),
        ("/row--5_1/h", "/row--5_1/h"),
        ("/row~5_1/h", "/row~5_1/h"),
        ("/row//!5_1/h", "/row//!5_1/h"),
        ("/row[/5_1/h = 1]", "/row[/5_1/h = 1]"),
        // the alternatives of a group after a navigation operator
        ("/row/(5_1/h|z)", "/row(/5_1/h|/z)"),
        ("/row/(z|5_1/h)", "/row(/z|/5_1/h)"),
        ("/row/( 5_1/h | z )", "/row(/5_1/h|/z)"),
        ("/row/( z | 5_1/h )", "/row(/z|/5_1/h)"),
        ("/row/(a/(5_1/h|c)|d)", "/row(/a(/5_1/h|/c)|/d)"),
        ("(/row/5_1/h|/z)", "(/row/5_1/h|/z)"),
        ("/row | sum(/row/5_1/h)", "/row | (sum(/row/5_1/h))"),
        // a step and a literal in one query
        (
            "/row/2024_1/x[::rate > 5_1/h]",
            "/row/2024_1/x[::rate > 5_1/h]",
        ),
        (
            "/row/(5_1/h|z)[::rate > 5_1/h]",
            "/row(/5_1/h|/z)[::rate > 5_1/h]",
        ),
        ("/row[5_1/h < ::rate]", "/row[5_1/h < ::rate]"),
        ("/row | ::n / 2_h", "/row | ::n div 2_h"),
        // the quantity literal that opens with a letter is one word
        // in a path too, as before
        ("/row/5_km/h", r#"/row/"5_km/h""#),
    ]);
}

/// The cases the corpus of tree-sitter-quarb holds of the form, each
/// a query the engine parses.
#[test]
fn the_cases_of_the_grammars_corpus_parse() {
    prints(&[
        ("= 5_1/h + 6 / 2_h", "= 5_1/h + 6 div 2_h"),
        (
            "/rows/*[::rate > 2_1/s && ::area < -5.5_1/m^2]::id",
            "/rows/*[::rate > 2_1/s && ::area < -5.5_1/m^2]::id",
        ),
        ("/row::f<_1/s>", "/row | ::f<_1/s>"),
        ("/reports/2024_1/total", "/reports/2024_1/total"),
        (
            "/reports/(5_1/h|z)[::rate > 5_1/h]",
            "/reports(/5_1/h|/z)[::rate > 5_1/h]",
        ),
    ]);
}

#[test]
fn what_is_no_such_literal_is_refused_as_before() {
    for q in [
        // a product after the `1/`
        "= 5_1/m*s",
        // no underscore
        "= 5/h",
        // a number with groups and a slash
        "= 5_10/h",
        // a fraction
        "= 5_1/2",
        // a unit that ends in an operator or goes on in a number
        "= 5_1/",
        "= 5_1/h/2",
        "= 5_1/h*2",
        // white space on one side of the slash
        "= 5_1 /h",
        "= 5_1/ h",
        // glued to a projection's colons, a property's name
        "/row::5_1/h",
        "/row:5_1/h",
    ] {
        let e = refused(q);
        assert!(e.contains(GLUED_SLASH), "{q}: {e}");
    }
    assert_eq!(
        refused("= 5 1/h"),
        "parse error: unexpected trailing input at '1' (at character 5)"
    );
}
