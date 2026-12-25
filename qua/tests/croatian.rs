//! Croatian, the twelfth language the engine carries (the user's
//! rulings of 2026-12-22, relayed by lang: "L100: yes, add it."; and
//! on the tag, typed to the engine's session: "use hr-HR for
//! Croatian"). The tables are the Unicode CLDR's, release 48.2.0:
//! the number and date rules, the month and weekday names, the
//! other calendars' names, the duration words with their plural
//! rule. A tag is read by its language, so `hr-HR`, `hr` and
//! `hr_HR.UTF-8` reach the same tables.
//!
//! Every text held here is what the tool printed when the tables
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

/// A number takes the comma, and the point between groups where
/// grouping is asked; an instant takes the CLDR's medium form,
/// `d. MMM y.` and `HH:mm:ss`.
#[test]
fn the_output_locale_writes_croatian_numbers_and_instants() {
    for tag in ["hr-HR", "hr", "hr_HR.UTF-8"] {
        assert_eq!(
            quiet(&["--locale", tag, "= @(1234567.5; 0.25)"]),
            "@(1234567,5; 0,25)",
            "{tag}"
        );
    }
    assert_eq!(
        quiet(&["--locale", "hr-HR", "= 2026-03-07T14:05:09Z"]),
        "7. ožu 2026. 14:05:09"
    );
    assert_eq!(
        quiet(&["= @(1234567.5; 1234; 12345) $| nfmt(\"hr-HR\")"]),
        "@(\"1.234.567,5\"; \"1.234\"; \"12.345\")"
    );
    // the decimal comma makes the semicolon the CSV's delimiter
    assert_eq!(
        quiet(&[
            "--locale",
            "hr-HR",
            "--csv",
            "= #(@(a; d); %(1.5; 2026-03-07T14:05:09Z))"
        ]),
        "a;d\n1,5;7. ožu 2026. 14:05:09"
    );
    // a number written the Croatian way reads
    assert_eq!(
        quiet(&[r#"= "1.234,50" | clean(--locale="hr-HR")"#]),
        "1234.5"
    );
}

/// A month in a date is in the genitive, its stand-alone form the
/// nominative, and both read.
#[test]
fn the_month_and_weekday_names_are_croatian() {
    let write = |fmt: &str| quiet(&[&format!(r#"= 2026-03-07 | strftime("{fmt}"; "hr-HR")"#)]);
    assert_eq!(write("%-d. %B %Y."), "7. ožujka 2026.");
    assert_eq!(write("%B %Y"), "ožujak 2026");
    assert_eq!(write("%A, %a, %b"), "subota, sub, ožu");
    assert_eq!(
        quiet(&[r#"= 2026-03-07 | strftime("%-d. %B %Y."; "hr")"#]),
        "7. ožujka 2026."
    );
    assert_eq!(
        quiet(&[r#"= "7. ožujka 2026." | tp("%d. %B %Y."; "hr-HR")"#]),
        "2026-03-07"
    );
    assert_eq!(
        quiet(&[r#"= "ožujak 2026" | tp("%B %Y"; "hr-HR")"#]),
        "2026-03-01"
    );
}

/// The duration words take the plural of the count: one, few and
/// the rest (`1 dan`, `2 dana`, `5 dana`, `21 dan`).
#[test]
fn the_duration_words_take_the_croatian_plural() {
    assert_eq!(
        quiet(&[r#"= @(1d; 2d; 5d; 21d; 22d; 1d + 3h) $| dfmt("hr-HR")"#]),
        r#"@("1 dan"; "2 dana"; "5 dana"; "21 dan"; "22 dana"; "1 dan 3 h")"#
    );
}

/// The other calendars' names and the Croatian words for a calendar
/// and a grain: `hebrejski` names the Hebrew calendar, `julijanski`
/// the Julian, `mjesec` the month.
#[test]
fn the_calendars_and_grains_answer_to_their_croatian_names() {
    let hebrew = quiet(&[
        r#"= "2024-03-05" | datetime | calendar(hebrew) | strftime("%-d. %B %Y."; "hr-HR")"#,
    ]);
    assert_eq!(hebrew, "25. Adar I 5784.");
    assert_eq!(
        quiet(&[
            r#"= "2024-03-05" | datetime | calendar(hebrejski) | strftime("%-d. %B %Y."; "hr-HR")"#,
        ]),
        hebrew
    );
    assert_eq!(
        quiet(&[r#"= "2024-03-05" | datetime | calendar(julijanski) | strftime("%Y-%m-%d")"#]),
        quiet(&[r#"= "2024-03-05" | datetime | calendar(julian) | strftime("%Y-%m-%d")"#])
    );
    assert_eq!(quiet(&["= 2026-03-07 | period(mjesec)"]), "2026-03");
}

/// The list of the languages carried names Croatian.
#[test]
fn the_unknown_locales_line_names_croatian_among_the_carried() {
    let (out, err, good) = qua(&["--locale", "xx", "= 1"]);
    assert!(good);
    assert_eq!(out, "1");
    assert_eq!(
        err,
        "warning LOCALE_UNKNOWN (--locale): locale: xx (from --locale) has no rendering rules; \
         canonical (shipped: en, zh, es, ar, pt, ru, ja, de, fr, tr, it, hr; C is the canonical \
         form)"
    );
}
