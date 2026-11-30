//! The property push in a partition's selector, `@|{.::name}` (the
//! user's ruling of 2026-11-26): the property pushed on every thread
//! and the threads gone by it, `| .name(::name) @|{.name}` exactly.
//! One rule for every selector: the fold's, the aggregate push's,
//! the windowed push's, and the rounded form's. A list of items
//! takes it beside plain regulae. Only the property, whole as
//! written; `--expand` prints the long form, which is what a plan
//! and the reflection see.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-selpush-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("p.json"),
        r#"{"p":[{"severity":"high","team":"a","first name":"A","n":3},
                 {"severity":"low","team":"a","first name":"B","n":5},
                 {"severity":"high","team":"b","first name":"A","n":7},
                 {"severity":"high","team":"a","first name":"C","n":11}]}"#,
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, "p.json"]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

fn expanded(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &["--expand", query, "p.json"]);
    assert!(ran, "{query}: {err}");
    out
}

fn refused(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, "p.json"]);
    assert!(!ran, "{query} ran: {out}");
    err
}

#[test]
fn it_pushes_and_goes_by_the_property() {
    let d = fixture("fold");
    // the count by group, in one move
    assert_eq!(
        ok(&d, "/p/* @|{.::severity} %($.severity; n = count)"),
        r#"%(severity = "high"; n = 3) %(severity = "low"; n = 1)"#
    );
    assert_eq!(ok(&d, "/p/* @|{.::severity} count"), "3 1");
    // the key is there after the fold, as a pushed key is
    assert_eq!(
        ok(&d, "/p/* @|{.::severity} count | $.severity"),
        "high low"
    );
    // every form is its long form, and is printed as it
    for (short, long) in [
        (
            "/p/* @|{.::severity} %($.severity; n = count)",
            "/p/* | .severity(::severity) @|{.severity} %($.severity; n = count)",
        ),
        (
            "/p/* @|{.::severity; .::team} count",
            "/p/* | .severity(::severity) | .team(::team) @|{.severity; .team} count",
        ),
        // the aggregate push's selector
        (
            "/p/* | .n@{.::severity}(count) | $.n",
            "/p/* | .severity(::severity) | .n@{.severity}(count) | $.n",
        ),
    ] {
        assert_eq!(expanded(&d, short), long, "{short}");
        assert_eq!(ok(&d, short), ok(&d, long), "{short}");
    }
}

#[test]
fn every_selector_takes_it() {
    let d = fixture("every");
    // a list of items, beside a plain regula in either order
    let both = r#"%(severity = "high"; team = "a"; n = 2) %(severity = "low"; team = "a"; n = 1) %(severity = "high"; team = "b"; n = 1)"#;
    assert_eq!(
        ok(
            &d,
            "/p/* @|{.::severity; .::team} %($.severity; $.team; n = count)"
        ),
        both
    );
    assert_eq!(
        ok(
            &d,
            "/p/* | .::team @|{.team; .::severity} %($.severity; $.team; n = count)"
        ),
        both
    );
    // the aggregate push: every thread keeps its place and takes its
    // group's figure
    assert_eq!(
        ok(
            &d,
            r#"/p/* | .n@{.::severity}(count) | %(::"first name"; $.severity; $.n)"#
        ),
        r#"%("first name" = "A"; severity = "high"; n = 3) %("first name" = "B"; severity = "low"; n = 1) %("first name" = "A"; severity = "high"; n = 3) %("first name" = "C"; severity = "high"; n = 3)"#
    );
    // the windowed push: a running total within each group
    assert_eq!(
        ok(
            &d,
            "/p/* | .x@{.::severity}[-1..0](sum(--of=::n)) | %($.severity; $.x)"
        ),
        r#"%(severity = "high"; x = 3) %(severity = "low"; x = 5) %(severity = "high"; x = 10) %(severity = "high"; x = 18)"#
    );
    // the rounded form
    assert_eq!(
        ok(&d, "/p/* | .n*(.::severity)(count) | %($.severity; $.n)"),
        r#"%(severity = "high"; n = 3) %(severity = "low"; n = 1) %(severity = "high"; n = 3) %(severity = "high"; n = 3)"#
    );
    // a name that is no word, quoted
    assert_eq!(
        ok(
            &d,
            r#"/p/* @|{.::"first name"} %($."first name"; n = count)"#
        ),
        r#"%("first name" = "A"; n = 2) %("first name" = "B"; n = 1) %("first name" = "C"; n = 1)"#
    );
    // it writes: a regula of the name is the property after it
    assert_eq!(
        ok(
            &d,
            r#"/p/* | .severity("x") @|{.::severity} %($.severity; n = count)"#
        ),
        r#"%(severity = "high"; n = 3) %(severity = "low"; n = 1)"#
    );
}

#[test]
fn what_is_no_property_push_is_told() {
    let d = fixture("refused");
    // the projection with no dot names the push
    for q in [
        "/p/* @|{::severity} count",
        "/p/* | .n@{::severity}(count) | $.n",
    ] {
        let err = refused(&d, q);
        assert!(
            err.contains(
                "a selector's item starts with its dot: the property push is '.::severity' \
                 ('@|{.::severity}' pushes the property on every thread and goes by it)"
            ),
            "{q}: {err}"
        );
    }
    // a fact of the adapter takes the long form
    let err = refused(&d, "/p/* @|{.:::severity} count");
    assert!(
        err.contains(
            "'.:::severity' is no push: the property push reads a property, '.::name'; a fact of \
             the adapter is pushed before the pipe, '| .severity(:::severity)', and the selector \
             names the regula, '.severity'"
        ),
        "{err}"
    );
    // no name, and a body
    let err = refused(&d, "/p/* @|{.::} count");
    assert!(
        err.contains(
            "a property push names the property it reads and pushes under that name: \
             '@|{.::name}' is '| .name(::name) @|{.name}'"
        ),
        "{err}"
    );
    let err = refused(&d, "/p/* @|{.::severity(1)} count");
    assert!(
        err.contains(
            "'.::severity(1)' is no selector's item: a property push is whole as written, \
             '.::name' (a name that is no word quoted, '.::\"first name\"'); a key that is \
             computed is pushed before the pipe, '| .k(…) @|{.k}'"
        ),
        "{err}"
    );
}
