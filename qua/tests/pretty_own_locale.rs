//! `pretty(--locale=tag)` writes the locale's form wherever it draws
//! a number, an instant or a quantity: in a cell of the grid, in a
//! field of a record and an item of a list at any depth, and for a
//! lone value, and it groups the digits in the same places where
//! grouping is asked beside the locale (the user's ruling of
//! 2026-12-24 on L131, "1. (a), every number"). Through the pin
//! dev-63cb29bc the locale was the grid's alone: on a value that
//! draws no grid the option did nothing and said nothing, and
//! `= 1234567.5 | pretty(-gl=hr-HR)` printed `1234567.5`.
//!
//! Every text held here is what the tool printed when this was
//! built.

use std::process::{Command, Stdio};

fn qua(query: &str) -> (String, String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg(query)
        .env("QUARB_LOCALE", "C")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
        out.status.success(),
    )
}

fn prints(query: &str) -> String {
    let (out, err, good) = qua(query);
    assert!(good && err.is_empty(), "{query}: {err}");
    out
}

#[test]
fn a_lone_value_takes_the_commands_locale() {
    assert_eq!(prints("= 1234567.5 | pretty(-l=hr-HR)"), "1234567,5");
    assert_eq!(prints("= 1234567.5 | pretty(--locale=hr-HR)"), "1234567,5");
    assert_eq!(prints("= 1234567.5 | pretty(-gl=hr-HR)"), "1.234.567,5");
    assert_eq!(
        prints("= 1234567.5 | pretty(--locale=hr-HR --grouping)"),
        "1.234.567,5"
    );
    assert_eq!(prints("= 1234567 | pretty(-gl=hr-HR)"), "1.234.567");
    assert_eq!(
        prints("= 1234567.891 | pretty(--precision=1 -gl=hr-HR)"),
        "1.234.567,9"
    );
    // an instant and a quantity in the locale's form
    assert_eq!(
        prints("= 1899-10-06T14:30:00Z | pretty(-l=de-DE)"),
        "06.10.1899, 14:30:00"
    );
    assert_eq!(prints("= 1234.5_km | pretty(-gl=de-DE)"), "1.234,5_km");
    // a text is no number, whatever it writes
    assert_eq!(prints(r#"= "1234.5" | pretty(-l=hr-HR)"#), "1234.5");
}

#[test]
fn a_records_field_and_a_lists_item_at_any_depth() {
    assert_eq!(
        prints("= %(n = 1234567.5) | pretty(-gl=hr-HR)"),
        "%(n = 1.234.567,5)"
    );
    assert_eq!(
        prints(
            r#"= %(t = 1899-10-06T14:30:00Z; n = 1234.5; q = 1234.5_km; d = 90min; s = "1234.5"; i = 1234567; z = null; b = true) | pretty(-l=de-DE)"#
        ),
        "%(t = 06.10.1899, 14:30:00;\n  n = 1234,5;\n  q = 1234,5_km;\n  d = 90min;\n  \
         s = \"1234.5\";\n  i = 1234567;\n  z = null;\n  b = true)"
    );
    assert_eq!(
        prints(
            r#"= %(t = 1899-10-06T14:30:00Z; n = 1234.5; q = 1234.5_km; d = 90min; s = "1234.5"; i = 1234567) | pretty(-gl=de-DE)"#
        ),
        "%(t = 06.10.1899, 14:30:00;\n  n = 1.234,5;\n  q = 1.234,5_km;\n  d = 90min;\n  \
         s = \"1234.5\";\n  i = 1.234.567)"
    );
    assert_eq!(
        prints(
            "= %(a = %(b = %(n = 1234567.5)); l = @(@(1234.5; 2.25); @(3.5))) | pretty(-gl=hr-HR)"
        ),
        "%(a = %(b = %(n = 1.234.567,5));\n  l = @(@(1.234,5; 2,25); @(3,5)))"
    );
    assert_eq!(
        prints(r#"= @(1234.5; 2.25; "x") | pretty(-l=hr-HR)"#),
        r#"@(1234,5; 2,25; "x")"#
    );
}

#[test]
fn a_cell_of_the_grid_draws_the_same_forms() {
    assert_eq!(
        prints(
            "= %(t = 1899-10-06T14:30:00Z; n = 1234.5; q = 1234.5_km; d = 90min) @| pretty(-l=de-DE)"
        ),
        "t                          n          q  d\n\
         --------------------  ------  ---------  -----\n\
         06.10.1899, 14:30:00  1234,5  1234,5_km  90min"
    );
}

#[test]
fn with_no_locale_the_forms_are_canonical_and_grouping_alone_is_refused() {
    assert_eq!(prints("= 1234567.5 | pretty"), "1234567.5");
    assert_eq!(prints("= %(n = 1234567.5) | pretty"), "%(n = 1234567.5)");
    let (out, err, good) = qua("= 1234567.5 | pretty(-g)");
    assert!(!good && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error REFUSED (query): refused: pretty(--grouping): grouping is asked beside the command's \
         own locale, 'pretty(--locale=tag --grouping)'"
    );
}
