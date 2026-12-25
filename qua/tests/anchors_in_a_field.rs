//! "An item runs to its semicolon or to the closing parenthesis,
//! pipes included" (spec: The Structured Command; the same of an
//! operand, a field and a parenthesis).
//!
//! The parser's scans ahead count what a field opens. A mark anchor,
//! `$$.m` or `((m))`, opens one level that a plain parenthesis
//! closes, and the scan for a field's pipe had no arm for it: its
//! closer ended the search, and a field that read a mark before its
//! pipe was refused, "expected ')' to close the record". The id
//! anchor `((!…))` closes with two parentheses, and three other
//! scans counted it as one level: `[> ((!1))::n && < 9]` was refused
//! where `[> ^/a::n && < 9]` answered (the review of 2026-12-17,
//! syntax B5).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-anchors-field-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.json"),
        r#"{"a":{"n":3},"b":{"n":5},"c":{"n":7}}"#,
    )
    .unwrap();
    dir
}

/// Standard output and standard error, each folded to one line.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "t.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    (fold(&out.stdout), fold(&out.stderr))
}

#[test]
fn a_mark_read_before_a_fields_pipe() {
    let d = fixture("mark");
    for (query, answer) in [
        (
            "/* | .m | %(k = $$.m::n | round; b = 1)",
            "%(k = 3; b = 1) %(k = 5; b = 1) %(k = 7; b = 1)",
        ),
        (
            "/* | .m | %(b = 1; k = $$.m::n | round)",
            "%(b = 1; k = 3) %(b = 1; k = 5) %(b = 1; k = 7)",
        ),
        ("/* | .m | @($$.m::n | round)", "@(3) @(5) @(7)"),
        ("/* | .m | @($$.::n | round)", "@(3) @(5) @(7)"),
        // without a pipe the field read before and reads now
        (
            "/* | .m | %(k = $$.m::n; b = 1)",
            "%(k = 3; b = 1) %(k = 5; b = 1) %(k = 7; b = 1)",
        ),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), String::new()),
            "{query}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_id_anchor_closes_with_two_parentheses() {
    let d = fixture("id");
    for (query, answer) in [
        ("/*::n | [> ((!1))::n && < 9]", "5 7"),
        ("/*::n | [> ^/a::n && < 9]", "5 7"),
        (
            "/* | .m | %(k = ((!1))::n | round; b = 1)",
            "%(k = 3; b = 1) %(k = 3; b = 1) %(k = 3; b = 1)",
        ),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), String::new()),
            "{query}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
