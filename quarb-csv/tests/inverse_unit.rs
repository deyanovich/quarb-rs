//! A unit that only divides, `1/s`, read from a file's cells: under
//! a read's trait, `::f<_1/s>`, and beside a quantity, where the
//! cell's text is the quantity it writes (the user's ruling of
//! 2026-12-21, L89 1(a): a unit may open with `1/` wherever a unit
//! is read, so that what the engine prints reads back: "1(a) is not
//! specific to the division of a number by a quantity - you can
//! already get the same issue with 4_m/s div 2_m (result: 2_1/s)").
//!
//! It was read as a command's operand alone: `<_1/s>` was a parse
//! error, `[::g = 2_Hz]` passed over a cell that holds `2 1/s`, and a
//! quantity written into a file as `2_1/s` came back a text.
//! Every answer and line here was taken from the engine's output.

use quarb_csv::CsvAdapter;

/// Three rates: a number, and the same frequency in three spellings.
const RATES: &str = "\
name,f,g
a,2,2 1/s
b,3,3_1/s
c,4,4 Hz
";

/// The answer on one line, and the lines the run was told.
fn told(doc: &str, q: &str) -> (String, Vec<String>) {
    let a = CsvAdapter::parse(doc).unwrap();
    let out = quarb::Query::parse(q, &a)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&a, &quarb::Run::default())
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let answer = match out.result {
        quarb::QueryResult::Values(vs) => vs
            .iter()
            .map(quarb::Value::display_form)
            .collect::<Vec<_>>()
            .join(" "),
        quarb::QueryResult::Nodes(ns) => format!("{} nodes", ns.len()),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

/// The answer of a run that was told nothing.
fn quiet(doc: &str, q: &str) -> String {
    let (answer, lines) = told(doc, q);
    assert!(lines.is_empty(), "{q}: {lines:?}");
    answer
}

fn refused(doc: &str, q: &str) -> String {
    let a = CsvAdapter::parse(doc).unwrap();
    match quarb::Query::parse(q, &a).and_then(|p| p.run(&a, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

#[test]
fn the_unit_under_a_read_opens_with_one_over() {
    // a number is minted in the unit
    assert_eq!(quiet(RATES, "/row::f<_Hz>"), "2_Hz 3_Hz 4_Hz");
    assert_eq!(quiet(RATES, "/row::f<_km/h>"), "2_km/h 3_km/h 4_km/h");
    assert_eq!(quiet(RATES, "/row::f<_1/s>"), "2_1/s 3_1/s 4_1/s");
    assert_eq!(quiet(RATES, "/row::f<_1/m^2>"), "2_1/m^2 3_1/m^2 4_1/m^2");
    // a cell that writes a quantity is converted, whichever way the
    // unit is spelled in the cell and on the read
    assert_eq!(quiet(RATES, "/row::g<_Hz>"), "2_Hz 3_Hz 4_Hz");
    assert_eq!(quiet(RATES, "/row::g<_1/s>"), "2_1/s 3_1/s 4_1/s");
    // the open unit reads each in the unit it is written in
    assert_eq!(quiet(RATES, "/row::g<quantity>"), "2_1/s 3_1/s 4_Hz");
    assert_eq!(quiet(RATES, "/row::g<_*>"), "2_1/s 3_1/s 4_Hz");
    // as a record's typed key, and printed as it was written
    assert_eq!(quiet(RATES, "/row[1] | %(q<_1/s> = ::f)"), "%(q = 2_1/s)");
    assert_eq!(
        quarb::expand("/row::f<_1/s>", &quarb::Defs::default()).unwrap(),
        "/row | ::f<_1/s>"
    );
    // the unit is one the run knows, as any unit under a read
    assert_eq!(
        refused(RATES, "/row::f<_1/quux>"),
        "parse error: '<_1/quux>': no unit 'quux' (the nearest: ulx) (at character 16)"
    );
}

#[test]
fn a_word_under_a_read_that_is_no_unit_is_told_how_a_unit_opens() {
    // a product after the `1/` and a word that opens with a digit:
    // the word has its underscore, and the advice was '<__1/m*s>'
    for (q, word) in [("/row::f<_1/m*s>", "_1/m*s"), ("/row::f<_9x>", "_9x")] {
        assert_eq!(
            refused(RATES, q),
            format!(
                "parse error: '<{word}>' on a projector declares its type, and '{word}' is \
                 none; the types are bool, int, float, instant, duration, period, quantity, \
                 node, bytes, text; after its underscore a unit opens with a name, '<_km/h>', \
                 or with '1/' where it only divides, '<_1/s>'; '<*>' declares nothing (at \
                 character {})",
                q.len()
            )
        );
    }
    // a unit without its underscore is told of the underscore, as before
    assert!(refused(RATES, "/row::f<h>").contains("a unit is written with its underscore, '<_h>'"));
}

#[test]
fn a_cell_beside_a_quantity_is_the_quantity_it_writes() {
    assert_eq!(quiet(RATES, "/row[::g = 2_Hz]::name"), "a");
    assert_eq!(quiet(RATES, "/row[::g = 3_1/s]::name"), "b");
    assert_eq!(quiet(RATES, "/row[::g >= 3_Hz]::name"), "b c");
    assert_eq!(quiet(RATES, "/row[::g < 4_1/s]::name"), "a b");
    // a reducer reads the quantity each cell writes
    assert_eq!(quiet(RATES, "/row::g @| sum"), "9_1/s");
    // a number divided by the cell's quantity
    assert_eq!(quiet(RATES, "/row | ::f / ::g"), "1_s 1_s 1_1/Hz");
    assert_eq!(quiet(RATES, "/row[::f / 2_h > 1_1/h]::name"), "b c");
}

#[test]
fn a_quantity_written_into_a_file_comes_back_as_one() {
    // what `@| csv` writes of a quotient that leaves a unit under the
    // line alone
    let a = CsvAdapter::parse("").unwrap();
    let written = match quarb::run(r#"= %(name = "a"; rate = (4_m/s div 2_m)) @| csv"#, &a).unwrap()
    {
        quarb::QueryResult::Values(vs) => vs[0].to_string(),
        quarb::QueryResult::Nodes(_) => panic!("expected the file's text"),
    };
    assert_eq!(written, "name,rate\na,2_1/s");
    // the cell is the text, and beside a quantity the quantity
    assert_eq!(quiet(&written, "/row::rate"), "2_1/s");
    assert_eq!(quiet(&written, "/row[::rate = 2_Hz]::name"), "a");
    assert_eq!(quiet(&written, "/row[::rate = 2_1/s]::name"), "a");
    assert_eq!(quiet(&written, "/row::rate<quantity>"), "2_1/s");
    assert_eq!(quiet(&written, "/row::rate<_1/s>"), "2_1/s");
    assert_eq!(quiet(&written, "/row::rate<_Hz>"), "2_Hz");
    assert_eq!(quiet(&written, "/row::rate<quantity> | type"), "quantity");
    // a number divided by a quantity, written and read
    let written = match quarb::run(r#"= %(name = "a"; rate = 6 / 3_h) @| csv"#, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs[0].to_string(),
        quarb::QueryResult::Nodes(_) => panic!("expected the file's text"),
    };
    assert_eq!(written, "name,rate\na,2_1/h");
    assert_eq!(quiet(&written, "/row[::rate = 2_1/h]::name"), "a");
    assert_eq!(
        quiet(&written, "/row::rate<_1/min>"),
        "0.0333333333333333_1/min"
    );
}
