//! A quantity prints "its unit as written, so that the printed value
//! is a bare word that reads back as the same quantity" (spec:
//! Physical Quantities). A currency's sign alone is its code (`1_$` is
//! `1_USD`); until 0.80 the sign among the factors of a compound was
//! an opaque name of its own, so `1_$/kg` was unequal to `1_USD/kg`
//! and the quotient `6_$ / 2_kg`, which prints `3_$/kg`, unequal to
//! the literal it prints as (the review of 2026-12-17, values B13).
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

#[test]
fn a_sign_in_a_compound_is_its_code() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= 1_$ = 1_USD", "true"),
        ("= 1_$/kg = 1_USD/kg", "true"),
        ("= 6_$ / 2_kg", "3_$/kg"),
        ("= (6_$ / 2_kg) = 3_$/kg", "true"),
        ("= 2_$/kg + 1_USD/kg", "3_$/kg"),
        ("= 1_€/kg = 1_EUR/kg", "true"),
        ("= 1_$/kg | dimension", "USD/M"),
        ("= 3_kg*$ | dimension", "M*USD"),
        ("= 1_$/kg^2 | dimension", "USD/M^2"),
        ("= 1_$/kg", "1_$/kg"),
        // a sign alone, and a compound with no sign, as before
        ("= 1_$ | dimension", "USD"),
        ("= 1_$", "1_$"),
        ("= 1_USD/kg | dimension", "USD/M"),
        ("= 1_km/h | dimension", "L/T"),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
