//! A pattern comparison's groups are "the last successful match under
//! `&&`" (spec: the pattern comparison), and a contiguous run of a
//! step's brackets is one conjunction. Until 0.80 the thread made of
//! the node kept the groups of the FIRST bracket that captures, where
//! `&&` in one bracket and two predicates after `@|` keep the last,
//! and a match that reads the step's ordinal bound nothing (the review
//! of 2026-12-17, graph B10).
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-last-match-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.json"),
        r#"{"books":[{"title":"Faust"},{"title":"Iliad"}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .arg(query)
        .arg("shelf.json")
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
fn two_brackets_keep_what_one_conjunction_keeps() {
    let d = fixture("last");
    let mut wrong = Vec::new();
    for (query, want) in [
        (
            "/books/*[::title == (/(F)aust/)][::title == (/F(a)ust/)] | $1",
            "a",
        ),
        (
            "/books/*[::title == (/(F)aust/) && ::title == (/F(a)ust/)] | $1",
            "a",
        ),
        (
            "/books/* @| [::title == (/(F)aust/)] @| [::title == (/F(a)ust/)] | $1",
            "a",
        ),
        (
            r#"/books/*[::title == (/(F)aust/)][::title == (/F(a)ust/)][$1 = "a"] | $1"#,
            "a",
        ),
        // one bracket, and a bracket that captures nothing after it
        ("/books/*[::title == (/(F)aust/)] | $1", "F"),
        (
            r#"/books/*[::title == (/(F)aust/)][::title = "Faust"] | $1"#,
            "F",
        ),
        // a match that reads the step's ordinal
        (r#"/books/*[@("x"; ::title)[2] == (/(F)aust/)] | $1"#, "F"),
        (
            r#"/books/*[@("x"; ::title)[$ord + 1] == (/(F)aust/)] | $1"#,
            "F",
        ),
    ] {
        let got = qua(&d, query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
