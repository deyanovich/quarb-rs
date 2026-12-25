//! The shaped provenance keys on a thread that stands on a node
//! (lang's findings of 2026-12-04, E1 and E2, the same on 0.76.0 and
//! on the pins of the 0.77 line).
//!
//! The specification, Provenance of a Value: "After a value operand
//! (a recall, the topic, a record's field, a piped operand) the
//! colon followed by a shape sigil reads the value's provenance over
//! its origins", and "on a node the origin is the node: its
//! `:%origin:id` is its `:id`, at command 0". And Data Provenance:
//! "`:%provenance` is the record of the anchoring entry in the one
//! shape the key has on a node and on a value alike, `%(source;
//! path; instant; instant-from; dpid; elided; text)`".
//!
//! E1: after a pipe on a node the shaped keys read the topic's
//! origins, which a node thread has none of, and answered the
//! all-null record, null and the empty list without a word. The
//! bare keys (`| :source`) answered. It is the first thing a report
//! writes: `… | %(::title; from = :%provenance)`.
//!
//! E2: glued to a path the record had five fields, on a value seven.

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books": [{"title": "Faust", "year": 1808},
 {"title": "Candide", "year": 1759}, {"title": "Don Quixote", "year": 1605}]}"#;

/// The record of the second book, on the node and on a value read
/// from it.
const BOOK_2: &str = r#"%(source = "s"; path = "/books/2"; field = null; instant = null; instant-from = null; dpid = null; node-digest = null; ancestry-digest = null; subtree-digest = null; claim = null; count = null; at-most = null; query = null; elided = 0; text = "?s:/books/2")"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-provnode-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// `qua --reproducible` over a query and the shelf under the name
/// `s`: standard output trimmed, with nothing on standard error.
fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--reproducible", query, "s=shelf.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_shaped_key_after_a_pipe_reads_the_node() {
    let d = fixture("piped");
    // the record: glued to the path, after a pipe, on the topic
    // written out, and as a field of a report's row
    for query in [
        "/s/books/2:%provenance",
        "/s/books/2 | :%provenance",
        "/s/books/2 | $_:%provenance",
    ] {
        assert_eq!(qua(&d, query), BOOK_2, "{query}");
    }
    assert_eq!(
        qua(&d, "/s/books/2 | %(t = ::title; from = :%provenance)"),
        format!(r#"%(t = "Candide"; from = {BOOK_2})"#)
    );
    // a field of the record, and the canonical text, which the
    // node's record did not hold
    // (the source is the mount's name, and the text the node's
    // locator, the source and the path: the user's ruling of
    // 2026-12-05. Until 0.78 the source was the target as written.)
    assert_eq!(qua(&d, "/s/books/2 | :%provenance:source"), "s");
    assert_eq!(qua(&d, "/s/books/2 | :%provenance:text"), "?s:/books/2");
    assert_eq!(qua(&d, "/s/books/2:%provenance:text"), "?s:/books/2");
    // the origin is the node itself, at command 0
    let glued = qua(&d, "/s/books/2:%origin");
    assert!(glued.ends_with("; command = 0)"), "{glued}");
    assert_eq!(qua(&d, "/s/books/2 | :%origin"), glued);
    assert_eq!(qua(&d, "/s/books/2 | :%origin:id = :id"), "true");
    assert_eq!(qua(&d, "/s/books/2 | :@origin"), format!("@({glued})"));
    // the list of entries: one, where it was the empty list
    let entries = r#"@(%(source = "s"; path = "/books/2"; field = null; instant = null; instant-from = null; dpid = null; node-digest = null; ancestry-digest = null; subtree-digest = null; claim = null; count = null; at-most = null; query = null))"#;
    assert_eq!(qua(&d, "/s/books/2:@provenance"), entries);
    assert_eq!(qua(&d, "/s/books/2 | :@provenance"), entries);
    // in a predicate: 0 of 3 until 0.77
    assert_eq!(
        qua(&d, r#"/s/books/*[:%provenance:source = "s"] @| count"#),
        "3"
    );
    assert_eq!(
        qua(&d, "/s/books/* | [::year > 1700] | :%provenance:path"),
        "/books/1\n/books/2"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A value still reads its own origins, and its record has the
/// shape the node's has.
#[test]
fn a_value_reads_its_own_origins_in_the_same_shape() {
    let d = fixture("value");
    // (the node's record, with the property the value was read from
    // and its line the datum's address)
    assert_eq!(
        qua(&d, "/s/books/2 | ::title | :%provenance"),
        BOOK_2
            .replace("field = null", r#"field = "title""#)
            .replace("?s:/books/2", "?s:/books/2::title")
    );
    // a core field and the node's own value are reads of no property
    assert_eq!(qua(&d, "/s/books/2 | :name | :%provenance"), BOOK_2);
    assert_eq!(
        qua(&d, "/s/books/2/title:: | :%provenance:text"),
        "?s:/books/2/title"
    );
    // a node answers no claim where its record makes none
    assert_eq!(qua(&d, "/s/books/2:claim"), "null");
    // a value read at the first command names that command
    let origin = qua(&d, "/s/books/2 | ::title | :%origin");
    assert!(origin.ends_with("; command = 1)"), "{origin}");
    let _ = std::fs::remove_dir_all(&d);
}
