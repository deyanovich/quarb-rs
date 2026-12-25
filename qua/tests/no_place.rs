//! A reduction's result is a value and has no place (spec:
//! Aggregation pipe; the user's ruling of 2026-11-25, "bare ::name -
//! null"): a read of the thread's node, `::name` with no path before
//! it, is null, as `:name` and `$$_::name` are. It read the root's
//! property in silence, wherever the root held one of the name.
//!
//! The read is told since 0.80 (NOT_A_NODE; the user's ruling of
//! 2026-12-23, IM16: "agreed, warn"): it answered null with no word.
//! The lines are held in not_a_node_after_a_reduction.rs; here a run
//! that reads the thread's node says them and nothing else.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-noplace-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // the root holds a property, `title`
    std::fs::write(
        dir.join("h.json"),
        r#"{"title":"Hamlet","speeches":[
            {"who":"BARNARDO","words":2},
            {"who":"FRANCISCO","words":7},
            {"who":"BARNARDO","words":4}]}"#,
    )
    .unwrap();
    dir
}

fn ok(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, "h.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .replace('\n', " ")
}

/// The output of a run whose reads of the thread's node are told:
/// the run succeeded and said NOT_A_NODE's lines of a read after a
/// reduction, and no other line.
fn told(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, "h.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert!(
        !err.is_empty()
            && err.lines().all(|line| {
                line.starts_with("warning NOT_A_NODE (")
                    && line.contains(
                        " after a reduction, where the thread stands on no node, and answered \
                         null; ",
                    )
            }),
        "{query}: {err}"
    );
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .replace('\n', " ")
}

#[test]
fn a_bare_read_of_no_place_is_null() {
    let d = fixture("bare");
    let after = |rest: &str| told(&d, &format!("/speeches/* @| count | {rest}"));
    // every spelling of the read agrees
    assert_eq!(
        after("%(a = ::title; b = $$_::title; c = :name; d = $$_)"),
        "%(a = null; b = null; c = null; d = null)"
    );
    assert_eq!(after("::title"), "null");
    assert_eq!(after("%(::title)"), "%(title = null)");
    assert_eq!(after("\"[${::title}]\""), "[]");
    assert_eq!(after("(::title | upper)"), "null");
    assert_eq!(after("(::title ?? \"none\")"), "none");
    // a condition that reads it does not hold
    assert_eq!(after("[::title]"), "");
    assert_eq!(after("[!::title]"), "3");
    // after the aggregation pipe's push, and after a reducer with a
    // tail
    assert_eq!(told(&d, "/speeches/* @| .n(count) | ::title"), "null");
    assert_eq!(
        told(
            &d,
            "/speeches/* | ::words @| sum | %(total = $_; title = ::title)"
        ),
        "%(total = 13; title = null)"
    );
}

#[test]
fn the_query_says_from_where() {
    let d = fixture("anchored");
    let after = |rest: &str| ok(&d, &format!("/speeches/* @| count | {rest}"));
    // the root by its anchor, and a path from it
    assert_eq!(after("%(t = ^::title)"), "%(t = \"Hamlet\")");
    assert_eq!(after("%(w = /speeches/*[1]::who)"), "%(w = \"BARNARDO\")");
    // a thread that keeps its place reads its node as ever: the
    // push that passes the threads on, and a query that opens at the
    // root. (An expression head stood here too, read at the root:
    // its thread stands on no node since 0.78, the user's ruling of
    // 2026-12-08, and is held in head_on_no_node.rs.)
    assert_eq!(
        ok(&d, "/speeches/* | .n@(count) | ::who"),
        "BARNARDO FRANCISCO BARNARDO"
    );
    assert_eq!(
        ok(&d, "^ | 5 | %(a = ::title; b = $$_)"),
        "%(a = \"Hamlet\"; b = /)"
    );
}
