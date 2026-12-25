//! The canonical text of a query reads back: "The reference
//! implementation renders any parsed query back to canonical text
//! ..., so `qua --expand` is macroexpand: it prints the query the
//! fragments wrote, which itself parses and runs" (spec).
//!
//! A path that opens a parenthesis with a regex literal after it
//! takes a space after the parenthesis: `(/` to the regex's own `/)`
//! is read as one regex literal. The printer kept the space for a
//! piped operand whose head held the regex, and dropped it for a
//! comparison, a null default, a concatenation, a conditional and a
//! piped operand whose regex stands in its tail, so ten of these
//! forms printed a text that was refused (the review of 2026-12-17,
//! syntax B10).

use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-canonical-regex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.json"),
        r#"{"a": {"tags": ["x", "y", "z"], "n": 3, "name": "alpha"},
            "b": {"tags": ["p", "q"], "n": 5, "name": "beta"},
            "c": {"tags": [], "n": 7, "name": "gamma"}}"#,
    )
    .unwrap();
    dir
}

/// Standard output, standard error and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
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
        out.status.success(),
    )
}

#[test]
fn the_canonical_text_reads_back_and_answers_the_same() {
    let d = fixture();
    for query in [
        "/*[( /tags/*:: == (/^x/))]:name",
        "/* | ( /tags/*:: | == (/^x/))",
        "/* | ( /tags/*[:: == (/^x/)] | ::)",
        r#"/* | ( /tags/*[:: == (/^x/)]:: ?? "none")"#,
        r#"/* | %(a = ( /tags/*[:: == (/^x/)]:: ?? "none"))"#,
        "/*[( /tags/*[:: == (/^x/)])]:name",
        "/*[!( /tags/*[:: == (/^x/)])]:name",
        r#"/* | (::name == (/^a/) ? ( /tags/*[:: == (/x/)]::) : "no")"#,
        "/* | ( /tags/*[:: == (/^x/)]:: ? 1 : 2)",
        r#"/* | ( /tags/*:: ++ "!" | == (/^x/))"#,
        r"/* | 1 + ( /tags/*[:: == (/^\d/)]:: | number)",
        "/* | @(( /tags/*:: | == (/^x/)); 1)",
        "/* | ( /tags/*::)[$_ == (/^x/)]",
        "/* | ( /tags/*:: | upper | lower | == (/^x/))",
    ] {
        let written = qua(&d, &[query, "t.json"]);
        assert!(written.2, "{query}: {}", written.1);
        let (canonical, err, ok) = qua(&d, &["--expand", query]);
        assert!(ok && err.is_empty(), "{query}: {err}");
        // the text reads back, to itself
        let (again, err, ok) = qua(&d, &["--expand", &canonical]);
        assert!(ok && err.is_empty(), "{query} => {canonical}: {err}");
        assert_eq!(again, canonical, "{query}");
        // and answers what the query as written answers
        assert_eq!(
            qua(&d, &[&canonical, "t.json"]),
            written,
            "{query} => {canonical}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
