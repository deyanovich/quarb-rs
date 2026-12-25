//! Two rules of the grid and of `pretty` on quantities (the user's
//! rulings of 2026-12-24, typed to the documents' session: "Yes, both
//! rules go into this gate"; the specification's "The stream as a
//! table").
//!
//! A column of the grid whose cells present are quantities of one
//! unit is aligned as a numeric column is, on the decimal mark of
//! its magnitudes, the unit after the magnitude. A column that mixes
//! units stays to the left. Through the pin dev-d1adffa7 such a
//! column stood to the left as a text does.
//!
//! A quantity whose unit is a built-in currency is drawn by `pretty`
//! with at least the decimals of its ISO 4217 minor unit, zeros
//! filled and no digit dropped, wherever the command draws a
//! quantity: a cell of the grid, a field, an item, a lone value,
//! under a locale and under none. The plain print, `nfmt`, `json`
//! and `csv` are as they were.
//!
//! Every text held here is what the tool printed when this was
//! built.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn rows(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-grid-quant-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rows.json"),
        r#"{"rows": [{"n": 202, "iznos": 12400.0}, {"n": 37, "iznos": 18900.5}, {"n": 245, "iznos": 10000.01}, {"n": 358, "iznos": 137250.0}]}"#,
    )
    .unwrap();
    dir
}

fn run(tag: &str, args: &[&str], source: bool) -> String {
    let dir = rows(tag);
    let mut command = Command::new(env!("CARGO_BIN_EXE_qua"));
    command.args(args);
    if source {
        command.arg("rows.json");
    }
    let out = command
        .current_dir(&dir)
        .env("QUARB_LOCALE", "C")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn over_rows(tag: &str, args: &[&str]) -> String {
    run(tag, args, true)
}

fn lone(tag: &str, args: &[&str]) -> String {
    run(tag, args, false)
}

/// The amounts of the use case: each with its two decimals, mark under mark, beside an
/// identifier written as a text, a column of kilometres and one of minutes.
#[test]
fn a_column_of_euros_under_the_commands_locale() {
    assert_eq!(
        over_rows(
            "a_column_of_euros_under_the_commands_locale",
            &[
                r#"/rows/* | %(placanje = "${26070053 + ::n}"; iznos = ::iznos * 1_EUR; put = ::n * 1.25_km; t = ::n * 1min) @| pretty(-gl=hr-HR)"#
            ]
        ),
        [
            "placanje           iznos        put        t",
            "--------  --------------  ---------  -------",
            "26070255   12.400,00_EUR  252,5_km   202_min",
            "26070090   18.900,50_EUR   46,25_km   37_min",
            "26070298   10.000,01_EUR  306,25_km  245_min",
            "26070411  137.250,00_EUR  447,5_km   358_min",
        ]
        .join("\n")
    );
}

/// With no locale the column stands to the right on the point.
#[test]
fn a_column_of_quantities_with_no_locale() {
    assert_eq!(
        over_rows(
            "a_column_of_quantities_with_no_locale",
            &["/rows/* | %(iznos = ::iznos * 1_EUR; put = ::n * 1.25_km) @| pretty"]
        ),
        [
            "        iznos        put",
            "-------------  ---------",
            " 12400.00_EUR  252.5_km",
            " 18900.50_EUR   46.25_km",
            " 10000.01_EUR  306.25_km",
            "137250.00_EUR  447.5_km",
        ]
        .join("\n")
    );
}

/// Two units in one column: left-aligned as a text, each currency with its decimals.
#[test]
fn a_column_of_two_units_stays_to_the_left() {
    assert_eq!(
        over_rows(
            "a_column_of_two_units_stays_to_the_left",
            &["/rows/* | %(iznos = (::n > 100 ? ::iznos * 1_EUR : ::iznos * 1_USD)) @| pretty"]
        ),
        [
            "iznos",
            "-------------",
            "12400.00_EUR",
            "18900.50_USD",
            "10000.01_EUR",
            "137250.00_EUR",
        ]
        .join("\n")
    );
}

/// None for the yen, three for the Kuwaiti dinar, and no digit dropped.
#[test]
fn a_currency_has_the_decimals_of_its_minor_unit() {
    assert_eq!(
        over_rows(
            "a_currency_has_the_decimals_of_its_minor_unit",
            &["/rows/* | %(jen = ::iznos * 1_JPY; dinar = ::iznos * 1_KWD) @| pretty(-gl=hr-HR)"]
        ),
        [
            "           jen            dinar",
            "--------------  ---------------",
            " 12.400_JPY      12.400,000_KWD",
            " 18.900,5_JPY    18.900,500_KWD",
            " 10.000,01_JPY   10.000,010_KWD",
            "137.250_JPY     137.250,000_KWD",
        ]
        .join("\n")
    );
}

/// A lone value: zeros filled, a magnitude of four decimals drawn with its four.
#[test]
fn a_lone_currency() {
    assert_eq!(
        lone("a_lone_currency", &["= 12400_EUR | pretty"]),
        "12400.00_EUR"
    );
    assert_eq!(
        lone("a_lone_currency", &["= 12400.5_EUR | pretty"]),
        "12400.50_EUR"
    );
    assert_eq!(
        lone("a_lone_currency", &["= 13.4567_EUR | pretty"]),
        "13.4567_EUR"
    );
    assert_eq!(
        lone("a_lone_currency", &["= 12400_EUR | pretty(-gl=hr-HR)"]),
        "12.400,00_EUR"
    );
    assert_eq!(lone("a_lone_currency", &["= 500_JPY | pretty"]), "500_JPY");
    assert_eq!(
        lone("a_lone_currency", &["= 2.5_KWD | pretty"]),
        "2.500_KWD"
    );
}

/// A field of a record and an item of a list, under a locale and under none.
#[test]
fn a_field_and_an_item() {
    assert_eq!(
        lone(
            "a_field_and_an_item",
            &[
                "= %(a = 12400_EUR; l = @(1250.5_EUR; 3_km); j = 500_JPY; k = 2.5_KWD) | pretty(-gl=hr-HR)"
            ]
        ),
        [
            "%(a = 12.400,00_EUR;",
            "  l = @(1.250,50_EUR; 3_km);",
            "  j = 500_JPY;",
            "  k = 2,500_KWD)",
        ]
        .join("\n")
    );
    assert_eq!(
        lone(
            "a_field_and_an_item",
            &["= %(a = 12400_EUR; l = @(1250.5_EUR; 3_km)) | pretty"]
        ),
        ["%(a = 12400.00_EUR;", "  l = @(1250.50_EUR; 3_km))",].join("\n")
    );
}

/// The closing grid under the run's locale, and `--pretty`.
#[test]
fn under_the_runs_locale_and_the_flag() {
    assert_eq!(
        over_rows(
            "under_the_runs_locale_and_the_flag",
            &[
                "--locale",
                "hr-HR",
                "/rows/* | %(iznos = ::iznos * 1_EUR) @| pretty"
            ]
        ),
        [
            "        iznos",
            "-------------",
            " 12400,00_EUR",
            " 18900,50_EUR",
            " 10000,01_EUR",
            "137250,00_EUR",
        ]
        .join("\n")
    );
    assert_eq!(
        over_rows(
            "under_the_runs_locale_and_the_flag",
            &[
                "--locale",
                "hr-HR",
                "--pretty",
                "/rows/* | %(iznos = ::iznos * 1_EUR)"
            ]
        ),
        [
            "        iznos",
            "-------------",
            " 12400,00_EUR",
            " 18900,50_EUR",
            " 10000,01_EUR",
            "137250,00_EUR",
        ]
        .join("\n")
    );
}

/// The plain print, `nfmt`, `json`, `csv` and a unit that is no currency are as they were,
/// and a rounded value is drawn with its currency's decimals.
#[test]
fn what_is_no_drawing_of_pretty_stays() {
    assert_eq!(
        lone("what_is_no_drawing_of_pretty_stays", &["= 12400_EUR"]),
        "12400_EUR"
    );
    assert_eq!(
        lone(
            "what_is_no_drawing_of_pretty_stays",
            &["= 12400_EUR | nfmt(hr-HR; --decimals=0)"]
        ),
        "12.400_EUR"
    );
    assert_eq!(
        lone(
            "what_is_no_drawing_of_pretty_stays",
            &["= 12400_EUR | json"]
        ),
        r#""12400_EUR""#
    );
    assert_eq!(
        over_rows(
            "what_is_no_drawing_of_pretty_stays",
            &["/rows/* | %(iznos = ::iznos * 1_EUR) @| csv"]
        ),
        [
            "iznos",
            "12400_EUR",
            "18900.5_EUR",
            "10000.01_EUR",
            "137250_EUR",
        ]
        .join("\n")
    );
    assert_eq!(
        lone(
            "what_is_no_drawing_of_pretty_stays",
            &["= 3_apples | pretty"]
        ),
        "3_apples"
    );
    assert_eq!(
        lone(
            "what_is_no_drawing_of_pretty_stays",
            &["= 1234.5_km | pretty"]
        ),
        "1234.5_km"
    );
    assert_eq!(
        lone(
            "what_is_no_drawing_of_pretty_stays",
            &["= 1250.456_EUR | round | pretty(-gl=hr-HR)"]
        ),
        "1.250,00_EUR"
    );
}

/// Under the command's own locale a text that writes a quantity in the locale's form, a
/// magnitude and its unit, stands as a quantity does: an amount that `nfmt` wrote without
/// its cents lines up. With no locale a text is a text.
#[test]
fn a_text_that_writes_a_quantity_stands_as_one() {
    assert_eq!(
        lone(
            "a_text_that_writes_a_quantity_stands_as_one",
            &[
                r#"= @(%(t = "a"; n = (12400_EUR | nfmt(hr-HR; --decimals=0))); %(t = "b"; n = (137250.4_EUR | nfmt(hr-HR; --decimals=0)))) | pretty(-l=hr-HR)"#
            ]
        ),
        [
            "t            n",
            "-  -----------",
            "a   12.400_EUR",
            "b  137.250_EUR",
        ]
        .join("\n")
    );
    assert_eq!(
        lone(
            "a_text_that_writes_a_quantity_stands_as_one",
            &[
                r#"= @(%(t = "a"; n = (12400_EUR | nfmt(hr-HR; --decimals=0))); %(t = "b"; n = (137250.4_EUR | nfmt(hr-HR; --decimals=0)))) | pretty"#
            ]
        ),
        ["t  n", "-  -----------", "a  12.400_EUR", "b  137.250_EUR",].join("\n")
    );
}

/// `| pretty` over a list of records hands the grid the records as they are (the ruling on
/// L135, "(a)"): a text keeps its zero, and under the command's own locale a text that
/// writes a number stands as one. A table value is typed as before.
#[test]
fn a_list_of_records_is_drawn_as_the_list_holds_it() {
    assert_eq!(
        lone(
            "a_list_of_records_is_drawn_as_the_list_holds_it",
            &[r#"= @(%(zip = "01234"; n = "12.400"); %(zip = "90210"; n = "137.250")) | pretty"#]
        ),
        [
            "zip    n",
            "-----  -------",
            "01234  12.400",
            "90210  137.250",
        ]
        .join("\n")
    );
    assert_eq!(
        lone(
            "a_list_of_records_is_drawn_as_the_list_holds_it",
            &[
                r#"= @(%(t = "a"; n = (12400 | nfmt(hr-HR; --decimals=0))); %(t = "b"; n = (137250.4 | nfmt(hr-HR; --decimals=0)))) | pretty(-l=hr-HR)"#
            ]
        ),
        ["t        n", "-  -------", "a   12.400", "b  137.250",].join("\n")
    );
    assert_eq!(
        lone(
            "a_list_of_records_is_drawn_as_the_list_holds_it",
            &[
                r#"= @(%(zip = "01234"; n = "12.400"); %(zip = "90210"; n = "137.250")) | # | pretty"#
            ]
        ),
        [
            "  zip       n",
            "-----  ------",
            " 1234   12.4",
            "90210  137.25",
        ]
        .join("\n")
    );
}

/// The user's word with the two rules: "also make sure that any nfmt, round, etc. apply to
/// quantities as well (so that the currency could be rounded or displayed without cents if
/// desired)". A rounded amount is drawn with its currency's decimals, and the amount that
/// `nfmt` wrote without its cents is a text, drawn as written.
#[test]
fn the_number_commands_reach_a_quantity() {
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | round"]
        ),
        "1250_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | round(1)"]
        ),
        "1250.5_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | floor"]
        ),
        "1250_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | ceil"]
        ),
        "1251_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= -1250.456_EUR | abs"]
        ),
        "1250.456_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | nfmt(hr-HR)"]
        ),
        "1.250,456_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | nfmt(hr-HR; --decimals=0)"]
        ),
        "1.250_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | nfmt(hr-HR; --decimals=2)"]
        ),
        "1.250,46_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | round | pretty"]
        ),
        "1250.00_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | round(1) | pretty(-gl=hr-HR)"]
        ),
        "1.250,50_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_EUR | nfmt(hr-HR; --decimals=0) | pretty(-gl=hr-HR)"]
        ),
        "1.250_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= @(1250.456_EUR; 3_EUR) $| round | sum"]
        ),
        "1253_EUR"
    );
    assert_eq!(
        lone(
            "the_number_commands_reach_a_quantity",
            &["= 1250.456_km | round(2)"]
        ),
        "1250.46_km"
    );
}
