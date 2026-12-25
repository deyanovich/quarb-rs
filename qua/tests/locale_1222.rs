//! Three rulings of 2026-12-22 on what a locale writes (relayed by
//! lang, L111 and L112): an instant that prints at the day takes
//! the locale's date pattern alone; `nfmt` takes a count of
//! decimals; Italian groups from five digits, as the CLDR has it.
//!
//! Every text held here is what the tool printed when the rulings
//! were built.

fn qua(args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env_remove("QUARB_LOCALE")
        .env_remove("QUARB_TRACK")
        .env("LC_ALL", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that said nothing.
fn quiet(args: &[&str]) -> String {
    let (out, err, good) = qua(args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// What a refused run said.
fn refused(args: &[&str]) -> String {
    let (out, err, good) = qua(args);
    assert!(!good, "{args:?}: {out}");
    err
}

/// "L111: agreed, 1(a)". An instant that prints at the day, a
/// midnight instant with no offset, takes the medium date pattern
/// alone, as its canonical form has no time. `--locale de '=
/// 2026-03-07'` printed `07.03.2026, 00:00:00`. A midnight with an
/// offset prints its time in the canonical form too, and keeps it.
#[test]
fn an_instant_that_prints_at_the_day_takes_the_date_pattern_alone() {
    let four = "= @(2026-03-07; 2026-03-07T00:00:00; 2026-03-07T00:00:00Z; 2026-03-07T12:30)";
    // the canonical form, which decides
    assert_eq!(
        quiet(&[four]),
        "@(2026-03-07; 2026-03-07; 2026-03-07T00:00:00Z; 2026-03-07T12:30:00)"
    );
    assert_eq!(
        quiet(&["--locale", "de", four]),
        "@(07.03.2026; 07.03.2026; 07.03.2026, 00:00:00; 07.03.2026, 12:30:00)"
    );
    assert_eq!(
        quiet(&["--locale", "hr-HR", four]),
        "@(7. ožu 2026.; 7. ožu 2026.; 7. ožu 2026. 00:00:00; 7. ožu 2026. 12:30:00)"
    );
    assert_eq!(quiet(&["--locale", "en", "= 2026-03-07"]), "Mar 7, 2026");
    // a region the CLDR tailors has its own date form
    assert_eq!(quiet(&["--locale", "en-GB", "= 2026-03-07"]), "7 Mar 2026");
    // in another calendar, that calendar's date form
    assert_eq!(
        quiet(&[
            "--locale",
            "en",
            r#"= "2024-03-05" | datetime | calendar(hebrew)"#
        ]),
        "25 Adar I 5784"
    );
    // a table's cell under the flag
    assert_eq!(
        quiet(&[
            "--locale",
            "de",
            "--csv",
            "= #(@(a; d); %(1.5; 2026-03-07))"
        ]),
        "a;d\n1,5;07.03.2026"
    );
    // a month and a year are periods, and stay canonical under
    // every locale
    assert_eq!(
        quiet(&["--locale", "de", "= @(2026-03; 2026)"]),
        "@(2026-03; 2026)"
    );
}

/// "L111: agreed, ... 2(a)". `nfmt` takes a count of decimals: the
/// fraction written to n places, rounded as `round` rounds and
/// filled with zeros.
#[test]
fn nfmt_writes_a_fixed_count_of_decimals() {
    let one = |q: &str| quiet(&[q]);
    assert_eq!(one("= 12400 | nfmt(de; --decimals=2)"), "12.400,00");
    assert_eq!(
        one("= @(18900.5; 10000.01; 0.005; 2.5; -0.004) $| nfmt(de; --decimals=2)"),
        r#"@("18.900,50"; "10.000,01"; "0,01"; "2,50"; "0,00")"#
    );
    assert_eq!(one("= 2.5 | nfmt(de; --decimals=0)"), "3");
    // with no locale, the underscore between groups
    assert_eq!(one("= 1234567.891 | nfmt(--decimals=1)"), "1_234_567.9");
    // the canonical form, and Croatian
    assert_eq!(one(r#"= 1234.5 | nfmt("C"; --decimals=2)"#), "1234.50");
    assert_eq!(one(r#"= 1234.5 | nfmt("hr-HR"; --decimals=2)"#), "1.234,50");
    // a whole number past a double's reach keeps every digit
    assert_eq!(
        one("= 9007199254740993 | nfmt(de; --decimals=2)"),
        "9.007.199.254.740.993,00"
    );
    // a quantity keeps its unit
    assert_eq!(one("= 1234.5_km | nfmt(de; --decimals=2)"), "1.234,50_km");
    // without the option, as before
    assert_eq!(one("= 12400.5 | nfmt(de)"), "12.400,5");
    // a count that is none is refused in words
    assert_eq!(
        refused(&["= 1 | nfmt(de; --decimals=-1)"]),
        "error REFUSED (query): refused: nfmt: --decimals takes the count of places after the decimal \
         mark, a whole number from 0 to 30: nfmt(--decimals=2)"
    );
    assert_eq!(
        refused(&["= 1 | nfmt(de; --decimals=1.5)"]),
        "error REFUSED (query): refused: nfmt: --decimals takes the count of places after the decimal \
         mark, a whole number from 0 to 30: nfmt(--decimals=2)"
    );
}

/// "L112: agreed, (a)". Italian's least grouping follows the CLDR:
/// four digits stand ungrouped, five are grouped, as in Spanish.
/// The table had 1, and `1234 | nfmt(it)` answered "1.234".
#[test]
fn italian_groups_from_five_digits() {
    assert_eq!(
        quiet(&["= @(1234; 12345; 1234.5; 1234567) $| nfmt(it)"]),
        r#"@("1234"; "12.345"; "1234,5"; "1.234.567")"#
    );
    assert_eq!(
        quiet(&["= @(1234; 12345) $| nfmt(es)"]),
        r#"@("1234"; "12.345")"#
    );
    assert_eq!(
        quiet(&["= @(1234; 12345) $| nfmt(de)"]),
        r#"@("1.234"; "12.345")"#
    );
}

/// Under `--grouping` a grid groups a float as it groups a whole
/// number (spec: "It then takes the locale's separator and its
/// minimum number of grouping digits (1 234 567,5)"; lang's use case
/// of 2026-12-23). The grid wrote a float to the digits and changed
/// its decimal mark alone, so a column held `98765,5` under
/// `1.234.567`, where the record form and `csv` grouped both. A
/// locale that groups from five digits (Spanish) leaves a float of
/// four whole digits as it leaves the number, and one that groups
/// from four (Croatian) groups both: the grid as the record form.
#[test]
fn a_grid_groups_a_float_as_it_groups_a_whole_number() {
    let dir = std::env::temp_dir().join(format!("quarb-grid-grouping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sales = dir.join("sales.json");
    std::fs::write(
        &sales,
        r#"{"sales": [
  {"city": "London", "books": 1234567, "takings": 98765.5},
  {"city": "Athens", "books": 234567, "takings": 8765.25},
  {"city": "Mantua", "books": 4567, "takings": 1234.125}
]}"#,
    )
    .unwrap();
    let sales = sales.to_str().unwrap();
    const GRID: &str = "/sales/* | %(::city; ::books; ::takings) @| pretty";
    const THIRD: &str = "/sales/*[3] | %(::books; ::takings)";
    let grouped =
        |locale: &str, query: &str| quiet(&["--locale", locale, "--grouping", query, sales]);
    assert_eq!(
        grouped("de", GRID),
        "city        books     takings\n------  ---------  ----------\n\
         London  1.234.567  98.765,5\nAthens    234.567   8.765,25\n\
         Mantua      4.567   1.234,125"
    );
    // the record form, as it was
    assert_eq!(
        grouped("de", THIRD),
        "%(books = 4.567; takings = 1.234,125)"
    );
    // Spanish groups from five digits
    assert_eq!(
        grouped("es", GRID),
        "city        books     takings\n------  ---------  ----------\n\
         London  1.234.567  98.765,5\nAthens    234.567    8765,25\n\
         Mantua       4567    1234,125"
    );
    assert_eq!(grouped("es", THIRD), "%(books = 4567; takings = 1234,125)");
    // Croatian groups from four
    assert_eq!(
        grouped("hr-HR", GRID),
        "city        books     takings\n------  ---------  ----------\n\
         London  1.234.567  98.765,5\nAthens    234.567   8.765,25\n\
         Mantua      4.567   1.234,125"
    );
    assert_eq!(
        grouped("hr-HR", THIRD),
        "%(books = 4.567; takings = 1.234,125)"
    );
    // without the switch nothing is grouped, as before
    assert_eq!(
        quiet(&["--locale", "de", GRID, sales]),
        "city      books    takings\n------  -------  ---------\n\
         London  1234567  98765,5\nAthens   234567   8765,25\n\
         Mantua     4567   1234,125"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
