//! Span text is "the systemd time-span form: decimal components glued
//! to unit names (`12h`, `5d3h5min`, `'5d 3h 5min'`, `1.5h`)" (spec:
//! The durational coercion): a unit's name alone has no component and
//! writes no span. Until 0.80 arithmetic read such a text as one of
//! the unit, `= "a" * 2` as two years, so a column of one-letter codes
//! answered spans (the review of 2026-12-17, commands-stdlib B4).
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

fn held(pairs: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (query, want) in pairs {
        let got = qua(query);
        if got != *want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn a_units_name_alone_writes_no_span() {
    held(&[
        (r#"= "a" * 2"#, "null"),
        (r#"= "a" + 1"#, "null"),
        (r#"= "b" + 1"#, "null"),
        (
            r#"= "h" + "h""#,
            "null !! warning TEXTS_ADDED (\"h\" + \"h\"): '+' stood between two texts (\"h\" and \"h\"): it adds what they write, a number, a span or a quantity, and is null where one writes none; two texts are joined with '++'. Spell it another way: qua man TEXTS_ADDED",
        ),
        (r#"= "day" * 3"#, "null"),
        (r#"= "week" div 2"#, "null"),
        (
            r#"= @("a"; "h") | sum"#,
            "null !! warning NOT_NUMERIC (pipeline): sum reads numbers and quantities: 2 values are of another kind (the first: text \"a\") and were left out",
        ),
    ]);
}

#[test]
fn a_span_written_with_its_magnitude_is_read_as_before() {
    held(&[
        (r#"= "2h" * 2"#, "4_h"),
        (
            r#"= "1.5h" + "30min""#,
            "2_h !! warning TEXTS_ADDED (\"1.5h\" + \"30min\"): '+' stood between two texts (\"1.5h\" and \"30min\"): it adds what they write, a number, a span or a quantity, and is null where one writes none; two texts are joined with '++'. Spell it another way: qua man TEXTS_ADDED",
        ),
        (r#"= "5d3h" - "3h""#, "5d"),
        (r#"= "5d 3h 5min" * 2"#, "10d 6h 10min"),
    ]);
}

/// The same beside a typed span and under the cast: the text gives a
/// unit's bare name no span anywhere (lang's reading of 2026-12-18).
/// Until 0.80 `= "h" | duration` was an hour and `= 1d + "h"` a day
/// and an hour.
#[test]
fn a_units_name_is_no_span_beside_a_span_or_under_the_cast() {
    held(&[
        (r#"= 2h + "h""#, "null"),
        (r#"= 3h div "h""#, "null"),
        (r#"= 1d + "h""#, "null"),
        (r#"= 1d > "h""#, "false"),
        (r#"= "h" | duration"#, "null"),
        (r#"= "week" | duration"#, "null"),
        (r#"= "1h" | duration"#, "1_h"),
        (r#"= "2 weeks" | duration"#, "2_weeks"),
    ]);
}
