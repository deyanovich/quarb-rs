//! Three refusals whose words were for another case (the review of
//! 2026-12-17, syntax B15).
//!
//! A trait written as a condition, `[<list>]`, was read as the
//! sibling step `<list` and a `>` glued to the bracket, and told
//! in the words of a comparison nobody wrote. The metadata step in a
//! group at a path's head was told that a step stands before it. And
//! one sentence of the switch held a run of spaces from its source
//! line.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-their-case-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.json"), r#"{"a":{"n":1},"b":{"n":5},"c":[1]}"#).unwrap();
    std::fs::write(
        dir.join("note.md"),
        "Sing, goddess.[^1]\n\n[^1]: The proem of the Iliad.\n",
    )
    .unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end, and whether the run succeeded.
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

fn refusal(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(!ok && out.is_empty(), "{args:?}: {out}");
    err
}

#[test]
fn a_trait_written_as_a_condition_is_told_as_that() {
    let d = fixture("trait");
    // (the trait is `list`: the review's query wrote `object`, which
    // a JSON object carried until 0.80; it carries no trait now)
    for q in [
        "/*[<list>]:name",
        "/*[<list> && ::n > 3]",
        "/*[::n > 3 && <list>]",
        "/* | [<list>]",
    ] {
        let said = refusal(&d, &[q, "t.json"]);
        assert!(
            said.contains(
                "a trait is tested on its step and is no condition in brackets: '/*<list>' \
                 is the nodes with the trait 'list'"
            ),
            "{q}: {said}"
        );
        assert!(!said.contains("sibling step"), "{q}: {said}");
    }
    let said = refusal(&d, &["/*[!<list>]:name", "t.json"]);
    assert!(
        said.contains("'/*<!list>' is the nodes without the trait 'list'"),
        "{said}"
    );
    // the forms the refusal names
    assert_eq!(
        qua(&d, &["/*<list>:name", "t.json"]),
        ("c".to_string(), String::new(), true)
    );
    assert_eq!(
        qua(&d, &["/*<!list>:name", "t.json"]),
        ("a\nb".to_string(), String::new(), true)
    );
    assert_eq!(
        qua(&d, &["/*<!list>[::n > 3]:name", "t.json"]),
        ("b".to_string(), String::new(), true)
    );
    // a sibling step and a glued comparison keep their own words
    let said = refusal(&d, &["/*[<a>3]", "t.json"]);
    assert!(!said.contains("a trait is tested"), "{said}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_metadata_step_in_a_group_is_told_of_the_group() {
    let d = fixture("metadata");
    for q in [r"(^\*)", r"(^\note)+"] {
        let said = refusal(&d, &[q, "text:note.md"]);
        assert!(said.contains("and a group holds none"), "{q}: {said}");
        assert!(!said.contains("no step stands before it"), "{q}: {said}");
    }
    // the step where it stands, at the path's head
    assert_eq!(
        qua(&d, &[r"^\*", "text:note.md"]),
        ("/footnote".to_string(), String::new(), true)
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_switchs_refusal_is_one_sentence() {
    let d = fixture("switch");
    let said = refusal(&d, &["= (1 > 2 ?= 1 ? 2 : 3)"]);
    assert!(
        said.contains(
            "the switch compares a VALUE: '(x ?= k ? r : else)' — a boolean condition belongs \
             to the plain conditional"
        ),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
