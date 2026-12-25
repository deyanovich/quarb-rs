//! "The head of each field and of each item is head position, as if
//! the command there stood right after the pipe the constructor
//! follows" (spec: The Structured Command). Until 0.80 the two
//! commands whose names hold a hyphen, `row-to-header` and
//! `header-to-row`, answered their own name as a text there, with no
//! word (the review of 2026-12-17, commands-stdlib B7).
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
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

const T: &str = "= #(@(a; b); %(1; 2); %(3; 4))";

#[test]
fn a_command_with_a_hyphen_stands_at_a_head() {
    let mut wrong = Vec::new();
    for (tail, want) in [
        ("| row-to-header", "#(@(\"1\"; \"2\"); %(3; 4))"),
        (
            "| %(f = row-to-header)",
            "%(f = #(@(\"1\"; \"2\"); %(3; 4)))",
        ),
        (
            "| @(row-to-header; count)",
            "@(#(@(\"1\"; \"2\"); %(3; 4)); 2)",
        ),
        (
            "| %(f = count; g = header-to-row)",
            "%(f = 2; g = #(@(\"a\"; \"b\"); @(\"1\"; \"2\"); @(\"3\"; \"4\")))",
        ),
        (
            "| .s(header-to-row) | $.s",
            "#(@(\"a\"; \"b\"); @(\"1\"; \"2\"); @(\"3\"; \"4\"))",
        ),
        (
            "| header-to-row",
            "#(@(\"a\"; \"b\"); @(\"1\"; \"2\"); @(\"3\"; \"4\"))",
        ),
        // a word with a hyphen that names no command is the text
        ("| %(f = well-known)", "%(f = \"well-known\")"),
        (r#"| %(f = "row-to-header")"#, r#"%(f = "row-to-header")"#),
    ] {
        let got = qua(&[&format!("{T} {tail}")]);
        if got != want {
            wrong.push(format!("{tail}\n    got:  {got}\n    want: {want}"));
        }
    }
    let got = qua(&[
        "--expand",
        &format!("{T} | %(f = count; g = header-to-row)"),
    ]);
    // (the query reads back with the command a command)
    let want = format!("{T} | %(f = count; g = header-to-row)");
    if got != want {
        wrong.push(format!("--expand\n    got:  {got}\n    want: {want}"));
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
