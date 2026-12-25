//! A serializer on a node with nothing projected writes the node's
//! subtree, after either pipe (spec: Output Commands, "A thread that
//! stands on a node with nothing projected is written as the node's
//! subtree after either pipe"; the user's ruling of 2026-12-21, L6:
//! "(a)"). `/books/* | json` wrote each node's subtree already.
//! Four cells answered nulls with no word: `@| json`, `@| jsonl`,
//! `@| kaiv` and `| pretty`. `/books/* @| json` was `[null, null]`.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the specification's sentence before it was
//! kept.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-node-serial-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "Iliad", "pages": 200}, {"title": "Odyssey", "pages": 300}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args([query, "books.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that said nothing.
fn quiet(dir: &Path, query: &str) -> String {
    let (out, err, good) = qua(dir, query);
    assert!(good, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

/// `@| json` is the array of what `| json` writes for each node, and
/// `@| jsonl` a line for each.
#[test]
fn the_aggregation_pipe_writes_each_nodes_subtree() {
    let d = fixture("agg");
    let each = quiet(&d, "/books/* | json");
    assert_eq!(
        each,
        "{\"title\": \"Iliad\", \"pages\": 200}\n{\"title\": \"Odyssey\", \"pages\": 300}"
    );
    assert_eq!(
        quiet(&d, "/books/* @| json"),
        r#"[{"title": "Iliad", "pages": 200}, {"title": "Odyssey", "pages": 300}]"#
    );
    assert_eq!(quiet(&d, "/books/* @| jsonl"), each);
    // one node, and the root
    assert_eq!(
        quiet(&d, "/books/*[2] @| json"),
        r#"[{"title": "Odyssey", "pages": 300}]"#
    );
    assert_eq!(
        quiet(&d, "^ @| jsonl"),
        r#"{"books": [{"title": "Iliad", "pages": 200}, {"title": "Odyssey", "pages": 300}]}"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `@| kaiv` renders each subtree, as `| kaiv` does on a node.
#[test]
fn kaiv_renders_each_nodes_subtree() {
    let d = fixture("kaiv");
    assert_eq!(
        quiet(&d, "/books/*[1] | kaiv"),
        ".!kaiv\n\n[/@results]\ntitle=Iliad\n!int\npages=200\n[]"
    );
    assert_eq!(
        quiet(&d, "/books/* @| kaiv"),
        ".!kaiv\n\n[/@results]\ntitle=Iliad\n!int\npages=200\n[/@results]\ntitle=Odyssey\n!int\npages=300\n[]"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `| pretty` on a node draws the node's subtree, the value `| json`
/// writes there.
#[test]
fn pretty_draws_a_nodes_subtree() {
    let d = fixture("pretty");
    assert_eq!(
        quiet(&d, "/books/*[1] | pretty"),
        "%(title = \"Iliad\";\n  pages = 200)"
    );
    assert_eq!(
        quiet(&d, "/books | pretty"),
        "title    pages\n-------  -----\nIliad      200\nOdyssey    300"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What was projected is written as it was, and the commands that
/// draw a bare node as its locator still do.
#[test]
fn a_projected_value_and_a_drawn_locator_stay() {
    let d = fixture("stays");
    assert_eq!(
        quiet(&d, "/books/*::title @| json"),
        r#"["Iliad", "Odyssey"]"#
    );
    assert_eq!(quiet(&d, "/books/*::pages @| jsonl"), "200\n300");
    assert_eq!(quiet(&d, "/books/* @| csv"), "value\n/books/1\n/books/2");
    let _ = std::fs::remove_dir_all(&d);
}
