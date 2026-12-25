//! A quantity of dimension one "computes with a bare number ... as the
//! number it is" (the user's ruling of 2026-11-09), and "a zero
//! divisor follows IEEE 754: `div` gives `inf`, `-inf` or `nan` by the
//! dividend" (spec: Operators). Until 0.80 `12_% / 0` and `6 / 0_%`
//! were null with no word, where `0.12 / 0` is `inf` (the review of
//! 2026-12-17, commands-stdlib W7).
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
fn a_ratio_by_zero_is_the_numbers_own_division() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= 0.12 / 0", "inf"),
        ("= 12_% / 0", "inf"),
        ("= 6 / 0_%", "inf"),
        ("= -12_% / 0", "-inf"),
        ("= 0_% / 0", "nan"),
        ("= 12_% / 0_%", "inf"),
        ("= 0.12 idiv 0", "nan"),
        ("= 12_% idiv 0", "nan"),
        ("= 0.12 mod 0", "nan"),
        ("= 12_% mod 0", "nan"),
        // as before
        ("= 12_% / 4", "0.03"),
        ("= 12_% mod 5", "0.12"),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A dimensioned quantity by zero: "Quantity ÷ number" scales, and "a
/// zero divisor follows IEEE 754" (lang's reading of 2026-12-18).
/// Until 0.80 each of these was null with no word, where `10_km * (1 /
/// 0)` answers `inf_km`.
#[test]
fn a_quantity_by_zero_is_ieee_in_its_unit() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= 10_km * (1 / 0)", "inf_km"),
        ("= 10_km / 0", "inf_km"),
        ("= -10_km / 0", "-inf_km"),
        ("= 0_km / 0", "nan_km"),
        ("= 10_km / 0_h", "inf_km/h"),
        ("= 10_km / 0_km", "inf"),
        ("= 10_km / 0_%", "inf_km"),
        ("= 10 idiv 0", "nan"),
        ("= 10 mod 0", "nan"),
        ("= 10_km idiv 0", "nan_km"),
        ("= 10_km mod 0", "nan_km"),
        ("= 10_km idiv 0_km", "nan"),
        ("= 10_km mod 0_km", "nan_km"),
        // a divisor that is not zero, as before
        ("= 10_km / 4", "2.5_km"),
        ("= 10_km / 2_h", "5_km/h"),
        ("= 10_km mod 3", "1_km"),
        ("= 10_km idiv 3_km", "3"),
        // a null divisor is still the null that propagates
        ("= 10_km / null", "null"),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
