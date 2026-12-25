//! A word that spells an arithmetic operator goes on from a complete
//! operand wherever one of them does (spec: "as does a path followed
//! by an arithmetic operator"; the syntax index's rows `monus`, `-.`,
//! and `matrix`, `x`). Four places each kept a list of the words by
//! hand, and each lacked some: the monus after a path was trailing
//! input, `idiv` and the monus after a text under `==` closed no
//! predicate, a concatenation there was a parse error where `=` read
//! it, and a definition's body and a negation had their pointed
//! refusals for some operators and a bare one for the others (the
//! review of 2026-12-17, syntax W2).

use std::path::{Path, PathBuf};

const WORKS: &str = r#"[{"name":"alpha","n":3,"head":{"year":1320}},
{"name":"beta","n":5,"head":{"year":1808}},
{"name":"gamma","n":7,"head":{"year":-440}}]
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-arithwords-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.json"), WORKS).unwrap();
    dir
}

/// Standard output and standard error, each trimmed.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "t.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

#[test]
fn every_operator_goes_on_from_a_path() {
    let d = fixture("path");
    for (query, answer) in [
        ("/* | /head::year - 1", "1319\n1807\n-441"),
        ("/* | /head::year -. 1", WANT_MONUS),
        ("/* | /head::year idiv 7", "188\n258\n-62"),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), String::new()),
            "{query}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_MONUS: &str = "1319\n\
    1807\n\
    0";

#[test]
fn every_operator_goes_on_from_a_text_under_a_match() {
    let d = fixture("match");
    for query in [
        // (as before: the list had this one)
        "/*[::n == \"9\" - 6]::name",
        "/*[::n == \"9\" idiv 3]::name",
        "/*[::n == \"9\" -. 6]::name",
        "/*[::name == \"al\" ++ \"pha\"]::name",
    ] {
        assert_eq!(
            qua(&d, query),
            ("alpha".to_string(), String::new()),
            "{query}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The two pointed refusals are worded for every operator alike.
#[test]
fn the_pointed_refusals_name_every_operator() {
    let d = fixture("refusals");
    let (out, err) = qua(&d, "def &kp: ::n -. 1; /* | &kp");
    assert_eq!(out, "");
    assert_eq!(err, WANT_DEFINITION);
    let (out, err) = qua(&d, "/*[!::n x 3]::name");
    assert_eq!(out, "");
    assert_eq!(err, WANT_NEGATION);
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_DEFINITION: &str = "error SYNTAX (query): parse error: expected ';' to end the definition: '-.' goes on from the path as an expression would, and a definition's body is a path, a predicate or a pipeline; a value is defined from a read and its pipe: 'def &kp: ::pages | $_ div 1000;' (at character 14)";
const WANT_NEGATION: &str = "error SYNTAX (query): parse error: '[!::n x 3]' is arithmetic on a negation, '!' taking what stands right after it alone: the arithmetic negated is written '[!(::n x 3)]' (at character 15)";
