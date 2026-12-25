//! A thread that stands on a node with nothing projected has no topic,
//! and "a command that reads the topic reads null there" (spec). The
//! topic of the thread outside a predicate is the PREDICATE's own
//! read: "A path standing as an operand inside a command is evaluated
//! under that command's capsa, so a predicate within it reads `$_` as
//! the thread's topic". Until 0.80 a tail nested in such a predicate,
//! on its own thread, read the outer topic too: in
//! `[(^/rows/*[1] | $_) = 2]` the inner `$_` was the outer thread's
//! `::k` (the review of 2026-12-17, evaluation W6, read by lang on
//! 2026-12-18).
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-nested-tail-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rows.json"),
        r#"{"rows":[{"k":2,"name":"a"},{"k":1,"name":"b"},{"k":1,"name":"c"},{"k":3,"name":"d"}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output with its lines joined by ` / `; after it, behind
/// ` !! `, what standard error says, folded.
fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .arg(query)
        .arg("rows.json")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let o = String::from_utf8_lossy(&out.stdout)
        .lines()
        .collect::<Vec<_>>()
        .join(" / ");
    let e = String::from_utf8_lossy(&out.stderr)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

#[test]
fn a_nested_tail_on_a_node_reads_no_outer_topic() {
    let d = fixture("tail");
    let mut wrong = Vec::new();
    for (query, want) in [
        // the tail alone, and the same tail in a predicate
        (
            "/rows/* | ::k | (^/rows/*[1] | $_)",
            "null / null / null / null",
        ),
        (
            "/rows/* | ::k | (^/rows/*[(^/rows/*[1] | $_) = 2]::name @| join)",
            " /  /  / ",
        ),
        (
            "/rows/* | ::k | (^/rows/*[(^/rows/*[1] | cc) = 1]::name @| join)",
            " /  /  /  !! warning NOT_A_VALUE (pipeline): 'cc' reads a value: 16 threads stand on a node with nothing projected (the first: /rows/1) and answer null; project the value first: ':: | cc'. Spell it another way: qua man NOT_A_VALUE",
        ),
        (
            "/rows/* | ::k | (^/rows/*[($$_/name | $_) = 2]::name @| join)",
            " /  /  / ",
        ),
        // the predicate's own read, which stays
        (
            "/rows/* | ::k | (^/rows/*[::k = $_]::name @| join)",
            "a / bc / bc / d",
        ),
        (
            "/rows/* | ::k | (^/rows/*[cc = 1]::name @| join)",
            "abcd / abcd / abcd / abcd",
        ),
        (
            "/rows/* | ::k | (^/rows/*[(^/rows/*[::k = $_] @| count) = 2]::name @| join)",
            " / abcd / abcd / ",
        ),
    ] {
        let got = qua(&d, query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
