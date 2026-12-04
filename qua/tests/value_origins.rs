//! The provenance of a value (spec: Provenance of a Value): where a
//! value was read from, and what is no origin of it.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-origins-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.json"),
        r#"{"books": [
 {"title": "Iliad", "pages": 683, "tags": ["epic", "war"]},
 {"title": "Odyssey", "pages": 541, "tags": ["epic"]},
 {"title": "Faust", "pages": 503, "tags": ["drama"]},
 {"title": "Anna Karenina", "pages": 474, "tags": ["novel"]},
 {"title": "Histories", "pages": 716, "tags": ["history"]}
]}"#,
    )
    .unwrap();
    dir
}

/// The answer of a run that answers and says nothing beside it, on
/// one line.
fn quiet(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args([query, "lib.json"])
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

/// "The reads a predicate makes are not origins: a condition's test,
/// a group's, a match arm's decide which value is produced, not
/// where it came from." On the main path none was noted; in a path
/// that stands inside a command every candidate the test was asked
/// of was, so the title a nested path picked answered with all five
/// books' nodes, and "Odyssey" came from the Iliad's (lang's finding
/// of 2026-11-26).
#[test]
fn a_predicates_reads_are_no_origins_in_a_nested_path() {
    let d = dir("predicate");
    for (query, answer) in [
        // the main path: the title's own node, as it was
        (
            "/books/*[::pages > 700]::title | %(t = $_; from = $_:@origin:id)",
            r#"%(t = "Histories"; from = @(23))"#,
        ),
        // a nested path picks by the thread's topic: the title's node
        (
            "/books/*[..2]::pages | (^/books/*[::pages = $_]::title) \
             | %(t = $_; from = $_:@origin:id)",
            r#"%(t = "Iliad"; from = @(2)) %(t = "Odyssey"; from = @(8))"#,
        ),
        // by the context's item, by a regula: the same
        (
            "/books/*[..2]::pages | (^/books/*[::pages = @_[$THREAD]]::title) | $_:@origin:id",
            "@(2) @(8)",
        ),
        (
            "/books/*[..2] | .p(::pages) | (^/books/*[::pages = $.p]::title) | $_:@origin:id",
            "@(2) @(8)",
        ),
        // a reduction over what a nested path kept: the nodes it
        // reduced, not those the test dropped
        (
            "/books/*[1] | (^/books/*[::pages > 600]::pages @| sum) \
             | %(n = $_; from = $_:@origin:id)",
            "%(n = 1399; from = @(2; 23))",
        ),
        // a test that walks: neither its steps' nodes
        (
            r#"/books/*[1] | (^/books/*[/tags/*[:: = "epic"]]::title @| count) | $_:@origin:id"#,
            "@(2; 8)",
        ),
        // a relative path, as it was
        (
            r#"/books/*[..2] | (/tags/*[:: = "epic"]::) | $_:@origin:id"#,
            "@(6) @(12)",
        ),
    ] {
        assert_eq!(quiet(&d, query), answer, "{query}");
    }
}
