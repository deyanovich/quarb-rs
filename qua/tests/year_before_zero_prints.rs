//! A year before the year 0 prints its sign and then four digits, as
//! ISO 8601 writes it and as the period prints its year (`-0044`).
//! Until 0.80 the instant's width counted the sign, and the year -1
//! printed `-001`, three digits, which nothing reads (the review of
//! 2026-12-17, values B7, the printer's half; the reader's half waits
//! for a ruling).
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
fn a_year_before_zero_has_its_sign_and_four_digits() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= 0001-01-01T00:00:00Z - 1y - 1y", "-0001-01-01T00:00:00Z"),
        ("= 0001-01-01 - 1y - 1y", "-0001-01-01"),
        ("= 0001-01-01 - 45y", "-0044-01-01"),
        ("= 0001-06-15T00:00:00Z - 45y | isodate", "-0044-06-15"),
        ("= 0001-06-15T00:00:00Z - 45y | isomonth", "-0044-06"),
        ("= 0001-06-15T00:00:00Z - 45y | isoweek", "-0044-W24"),
        ("= -44 | period", "-0044"),
        // the year 0, and the years after it, as before
        ("= 0001-01-01T00:00:00Z - 1y", "0000-01-01T00:00:00Z"),
        ("= 0044-03-15", "0044-03-15"),
        ("= 2026-12-18T10:00:00Z", "2026-12-18T10:00:00Z"),
        ("= 9999-12-31T23:59:59Z + 1y", "10000-12-31T23:59:59Z"),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
