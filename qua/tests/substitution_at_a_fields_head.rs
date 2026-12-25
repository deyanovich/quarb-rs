//! A substitution stands at the head of a field as it does at the
//! head of an item: "The head of each field and of each item is head
//! position, as if the command there stood right after the pipe the
//! constructor follows" (spec: The Structured Command).
//!
//! `%(b = s/a/A/)` was refused in the division's words ("'/' divides
//! with a space on both sides"), where `@(s/a/A/)` and `%(b =
//! (s/a/A/))` answered, and the canonical text of the second is the
//! first, which did not read back (the review of 2026-12-17, syntax
//! B11).

use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-subst-head-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.json"),
        r#"{"a":{"name":"alpha"},"b":{"name":"beta"}}"#,
    )
    .unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_substitution_stands_at_a_fields_head() {
    let d = fixture();
    let answer = |q: &str| {
        let (out, err) = qua(&d, &[q, "t.json"]);
        assert_eq!(err, "", "{q}");
        out
    };
    assert_eq!(
        answer("/*::name | %(b = s/a/A/)"),
        "%(b = \"Alpha\")\n%(b = \"betA\")"
    );
    // a later field, and the record push
    assert_eq!(
        answer("/*::name | %(u = upper; c = s/a/A/)"),
        "%(u = \"ALPHA\"; c = \"Alpha\")\n%(u = \"BETA\"; c = \"betA\")"
    );
    assert_eq!(
        answer("/*::name | .x%(b = s/a/A/g) | $.x"),
        "%(b = \"AlphA\")\n%(b = \"betA\")"
    );
    // as at an item's head and in a parenthesis
    assert_eq!(
        answer("/*::name | @(s/a/A/; upper)"),
        "@(\"Alpha\"; \"ALPHA\")\n@(\"betA\"; \"BETA\")"
    );
    assert_eq!(
        answer("/*::name | %(b = (s/a/A/))"),
        "%(b = \"Alpha\")\n%(b = \"betA\")"
    );
    // the canonical text of the parenthesized form reads back
    let (canonical, err) = qua(&d, &["--expand", "/*::name | %(b = (s/a/A/))"]);
    assert_eq!(err, "");
    assert_eq!(canonical, "/*::name | %(b = s/a/A/)");
    assert_eq!(answer(&canonical), "%(b = \"Alpha\")\n%(b = \"betA\")");
    let _ = std::fs::remove_dir_all(&d);
}
