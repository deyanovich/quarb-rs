//! A quantity literal's magnitude is a number as the query writes
//! numbers, its digits grouped or not (spec: the quantity literal, "a
//! digit run followed by `_` and a letter opens it, an underscore
//! before a digit grouping digits as before (`1_000`)", and "every
//! printed quantity reads back as itself"). Until 0.80 the first
//! underscore of the word was taken for the one that opens the unit,
//! so `1_000_km` was a text: `= 1_000_km + 1_km` was null with no
//! word. The glued literal the same (`1_000km`). Fix F42 of the review
//! of 2026-12-17, lang's reading of 2026-12-18: a defect of the lexer.
//!
//! `nfmt` over a glued quantity groups its digits and prints it glued
//! (the review's values B11): it grouped nothing.
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says, folded the same.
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

/// Every query answers what is written beside it; the ones that do
/// not are printed together.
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

/// `1_000_km` is the thousand kilometres, with a decimal part and
/// as a compound too, and prints as a number prints, with no group.
#[test]
fn the_grouped_canonical_literal_is_the_quantity() {
    held(&[
        (r#"= 1_000_km"#, "1000_km"),
        (r#"= 1_000_km + 1_km"#, "1001_km"),
        (r#"= 1_000_km | convert(m)"#, "1000000_m"),
        (r#"= 1_000_km | type"#, "quantity"),
        (r#"= 12_345.5_kg"#, "12345.5_kg"),
        (r#"= 12_345.5_kg | type"#, "quantity"),
        (r#"= 1_000_km/h"#, "1000_km/h"),
        (r#"= 1_000_km/h | type"#, "quantity"),
        (r#"= -1_000_km"#, "-1000_km"),
        (r#"= 1_234_567_km | magnitude"#, "1234567"),
        (r#"= 1_000_km = 1000_km"#, "true"),
        (r#"= 1_000_€ + 1_€"#, "1001_€"),
    ]);
}

/// The glued literal the same: `1_000km`, `1_000h`.
#[test]
fn the_grouped_glued_literal_is_the_quantity() {
    held(&[
        (r#"= 1_000km"#, "1000km"),
        (r#"= 1_000km + 1km"#, "1001_km"),
        (r#"= 1_000km | type"#, "quantity"),
        (r#"= 1_000h"#, "1000h"),
        (r#"= 1_000h | type"#, "duration"),
        (r#"= 1_000km = 1000km"#, "true"),
        (r#"= 12_345.5kg"#, "12345.5kg"),
    ]);
}

/// A number stays a number, and a word that only begins as a
/// literal the text it was.
#[test]
fn what_was_no_quantity_is_none_still() {
    held(&[
        (r#"= 1_000 + 1"#, "1001"),
        (r#"= 1_000"#, "1000"),
        (r#"= 5_km"#, "5_km"),
        (r#"= 1.5_kg"#, "1.5_kg"),
        (r#"= 100_km/h"#, "100_km/h"),
        (r#"= 1__000_km | type"#, "text"),
        (r#"= 1_000_ | type"#, "text"),
        (r#"= 1_2x | type"#, "text"),
        (r#"= 1_000_km_ | type"#, "text"),
        (r#"= 2_min + 30_s"#, "2.5_min"),
    ]);
}

/// `nfmt`'s bare form of a quantity is a spelling the query reads:
/// the canonical one with its underscore, the glued one glued.
#[test]
fn nfmt_over_a_quantity_reads_back() {
    held(&[
        (r#"= 1234567_km | nfmt"#, "1_234_567_km"),
        (r#"= 1234567km | nfmt"#, "1_234_567km"),
        (r#"= 1234567h | nfmt"#, "1_234_567h"),
        (r#"= 1234.5km | nfmt"#, "1_234.5km"),
        (r#"= 1234567_km | nfmt(en)"#, "1,234,567_km"),
        (r#"= 1234567km | nfmt(en)"#, "1,234,567km"),
        (r#"= 1234567km | nfmt(de)"#, "1.234.567km"),
        (r#"= 999km | nfmt"#, "999km"),
        (r#"= 1_234_567km + 1km"#, "1234568_km"),
        (r#"= 1_234_567_km + 1_km"#, "1234568_km"),
    ]);
}
