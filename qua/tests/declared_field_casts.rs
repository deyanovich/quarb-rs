//! A declared field "casts its value on build and keeps the type"
//! (spec: Record): what a command or an operator computes for it is
//! cast into the type, or the query is refused naming the field, as a
//! declared column does. Until 0.80 the result stood as it was under
//! a header that still said the type: `%(a<int> = 2) | sqrt` answered
//! `%(a = 1.4142135623730951)` (the review of 2026-12-17, values W2,
//! read by lang on 2026-12-18).
//!
//! Beside it, lang's finding of that day: an operator over a whole
//! table left a list column as it was, where "Arithmetic over the
//! column is item by item" (spec: The Table, List columns).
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
fn a_command_over_a_declared_field_casts_or_refuses() {
    held(&[
        (
            "= %(a<int> = 2) | sqrt",
            " !! error REFUSED (query): refused: sqrt: field 'a' is declared int, and the result 1.4142135623730951 does not cast to it",
        ),
        (
            "= %(a<int> = 2) | map(sqrt)",
            " !! error REFUSED (query): refused: map: field 'a' is declared int, and the result 1.4142135623730951 does not cast to it",
        ),
        (
            "= #(@(a<int>; b); %(2; 1)) | sqrt",
            " !! error REFUSED (query): refused: sqrt: column 'a' is declared int, and row 1 holds 1.4142135623730951, which does not cast to it",
        ),
        ("= %(a<int> = 2) | round(1)", "%(a = 2)"),
        ("= %(a<int> = 2) | round(1) | header", "@(:a<int>)"),
        ("= %(a<int> = 4) | sqrt", "%(a = 2)"),
        (
            "= %(a<float> = 2; b = 3) | sqrt",
            "%(a = 1.4142135623730951; b = 1.7320508075688772)",
        ),
        (
            "= %(a<text> = \"x\"; n<int> = 2) | upper",
            "%(a = \"X\"; n = 2)",
        ),
        // no declaration, as before
        ("= %(a = 2) | sqrt", "%(a = 1.4142135623730951)"),
    ]);
}

#[test]
fn an_operator_over_a_declared_field_casts_or_refuses() {
    held(&[
        ("= %(a<int> = 2) | $_ * 1.5", "%(a = 3)"),
        (
            "= #(@(a<int>; b); %(2; 1)) | $_ * 1.5",
            "#(@(a; b); %(3; 1.5))",
        ),
        ("= %(a<int> = 2) | $_ * 2", "%(a = 4)"),
        ("= %(a<int> = 2) | $_ * 2 | header", "@(:a<int>)"),
        (
            "= %(a<int> = 2) | $_ / 4",
            " !! error REFUSED (query): refused: div: field 'a' is declared int, and the result 0.5 does not cast to it",
        ),
        ("= %(a<int> = 2; b = 3) | $_ * @(1.5; 2)", "%(a = 3; b = 6)"),
        (
            "= %(a<int> = 2; b = 3) | $_ * @(2; 1.5)",
            "%(a = 4; b = 4.5)",
        ),
        // no declaration, as before
        ("= %(a = 2) | $_ * 1.5", "%(a = 3.0)"),
    ]);
}

#[test]
fn an_operator_over_a_table_takes_a_list_column_item_by_item() {
    held(&[
        (
            "= #(@(n; @m); %(5; @(1; 2))) | $_ * 2",
            "#(@(n; m); %(10; @(2; 4)))",
        ),
        ("= #(@(n; @m); %(5; @(1; 2))) | $_:@m * 2", "@(@(2; 4))"),
        (
            "= #(@(n; @m); %(5; @(1; 2))) | 2 * $_",
            "#(@(n; m); %(10; @(2; 4)))",
        ),
        (
            "= #(@(n; @m<int>); %(5; @(1; 2))) | $_ * 1.5",
            " !! error REFUSED (query): refused: column 'm' is declared a list of int, and row 1 holds @(1.5; 3.0), which does not cast to it",
        ),
        (
            "= #(@(n; @m); %(5; @(\"a\"; 2))) | $_ * 2",
            "#(@(n; m); %(10; @(\"a\"; \"2\")))",
        ),
        // a table with no list column, as before
        ("= #(@(n; m); %(5; 1)) | $_ * 2", "#(@(n; m); %(10; 2))"),
    ]);
}
