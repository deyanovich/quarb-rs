//! Three rulings of 2026-11-24 ("1. nothing everywhere; 2. yes; 3.
//! retire it"), held on the `qua` program:
//!
//! - a query that ends in a session push prints nothing, in every
//!   host;
//! - the plain spelling of the thread filter, `| [cond]`, gets both
//!   checks of its canonical twin `@| [cond]`: the written-list guard
//!   and LONE_LIST;
//! - the leaf anchor, `name$`, is retired for the test `[:is-leaf]`.

use std::path::PathBuf;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-rulings1124-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.json");
    std::fs::write(
        &file,
        r#"{"rows": [
            {"n": 1, "v": [10, 20, 30, 40]},
            {"n": 2, "v": [60, 70, 80, 90]},
            {"n": 3, "v": []}]}"#,
    )
    .unwrap();
    file
}

/// Whether the run answered, its output, its diagnostics.
fn qua(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// A query that ends in a session push prints nothing: the push has
/// the value. (`qua` and the quai prompt printed it, the
/// notebook runner no line.) In the middle of a pipeline the push
/// passes the topic on; a body in parentheses that ends in one hands
/// its value to what stands around it; a capsa push prints as ever.
#[test]
fn a_query_that_ends_in_a_session_push_prints_nothing() {
    let f = fixture("push");
    let f = f.to_str().unwrap();
    for q in ["= 5 | ,x", "/rows/*::n | ,x"] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(ok, "{q}: {err}");
        assert_eq!((out.as_str(), err.as_str()), ("", ""), "{q}");
    }
    for (q, printed) in [
        ("= 5 | ,x | $_ + 1", "6\n"),
        ("= 5 | .x", "5\n"),
        ("= 1 | (5 | ,x)", "5\n"),
        ("/rows/*::n | ,x @| count", "3\n"),
    ] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(ok, "{q}: {err}");
        assert_eq!(out, printed, "{q}");
    }
}

/// The plain spelling of the thread filter after a written list is
/// refused as the canonical one is, named as it was written; and
/// inside parentheses, handed one thread that holds a list, it tells
/// LONE_LIST as the canonical one does. At the top of the query the
/// filter judges the thread, and says nothing.
#[test]
fn the_plain_filter_gets_the_canonical_filters_checks() {
    let f = fixture("filter");
    let f = f.to_str().unwrap();
    let (ok, _, err) = qua(&["= (@(1; 2; 3) | [> 1])"]);
    assert!(!ok);
    assert!(
        err.contains(
            "'(@(1; …) | [$_ > 1])': a list written there is one thread, and a bracket after a \
             pipe selects among threads; the bracket on the list reads it, '@(1; …)[$_ > 1]', \
             and '| ... @| [$_ > 1]' opens it into threads first"
        ),
        "{err}"
    );
    let (ok, _, err) = qua(&["= (@(1; 2; 3) @| [> 1])"]);
    assert!(!ok);
    assert!(err.contains("and '@|' selects among threads"), "{err}");
    // one thread holding a list, inside parentheses
    let plain = qua(&["/rows/* | (::v | [count > 2])", f]);
    let canonical = qua(&["/rows/* | (::v @| [count > 2])", f]);
    assert!(plain.0, "{}", plain.2);
    assert_eq!(plain.1, "@(10; 20; 30; 40)\n@(60; 70; 80; 90)\nnull\n");
    assert_eq!(plain, canonical);
    assert!(
        plain.2.contains(
            "warning LONE_LIST (pipeline): '@| [(count) > 2]' inside parentheses was handed \
             one thread holding a list 3 times"
        ),
        "{}",
        plain.2
    );
    // at the top of the query the thread is judged, and nothing said
    let (ok, out, err) = qua(&["/rows/* | ::v | [count > 2]", f]);
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(out, "@(10; 20; 30; 40)\n@(60; 70; 80; 90)\n");
}

/// The leaf anchor is refused with the test that says the same, at
/// the end of a path and inside a group; the test answers what the
/// anchor answered; `$|` after a step is the iteration pipe as ever;
/// and the step constructor takes no third operand.
#[test]
fn the_leaf_anchor_is_retired_for_the_leaf_test() {
    let f = fixture("leaf");
    let f = f.to_str().unwrap();
    for (q, step) in [
        ("//*$ @| count", "//*"),
        ("/rows/*/v/*$", "/*"),
        ("/rows/1(/v$ | /n)", "/v"),
    ] {
        let (ok, _, err) = qua(&[q, f]);
        assert!(!ok, "{q}");
        assert!(
            err.contains(&format!(
                "'{step}$' is retired: a node with no children is '[:is-leaf]', \
                 '{step}[:is-leaf]'"
            )),
            "{q}: {err}"
        );
    }
    let (ok, out, err) = qua(&["//*[:is-leaf] @| count", f]);
    assert!(ok, "{err}");
    assert_eq!(out, "12\n");
    let (ok, out, err) = qua(&["/rows/1::v $| $_ + 1", f]);
    assert!(ok, "{err}");
    assert_eq!(out, "@(11; 21; 31; 41)\n");
    // the constructor
    let (ok, out, _) = qua(&[r#"= syntax:step("/"; "a")"#]);
    assert!(ok);
    assert_eq!(out, "q(/a)\n");
    for q in [
        r#"= syntax:step("/"; "a"; true)"#,
        r#"= syntax:node("step"; %(axis = "/"; matcher = "a"; leaf = true))"#,
    ] {
        let (ok, _, err) = qua(&[q]);
        assert!(!ok, "{q}");
        assert!(
            err.contains(
                "syntax:step: the leaf anchor is retired: build the predicate, '[:is-leaf]', \
                 beneath the step"
            ),
            "{q}: {err}"
        );
    }
    // the manual's page of the glyph names the successor
    let (ok, out, _) = qua(&["man", "$"]);
    assert!(ok);
    assert!(
        out.starts_with(
            "$ — leaf anchor\n  kind      retired\n  see       : — core field projection"
        ),
        "{out}"
    );
}
