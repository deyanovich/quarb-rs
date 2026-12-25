//! The first group of provenance mends of 0.78 (the user's order of
//! 2026-12-04, D12: the small mends and what has no origin first),
//! each a finding of lang's stress test of the same day, the same on
//! 0.76.0 and 0.77.0.
//!
//! The specification, Provenance of a Value (draft 279): "A value
//! computed from nothing that was read has no origin: a literal, and
//! an expression over literals alone. What is computed from a value
//! that has origins keeps them, whatever else enters the
//! computation: a comparison of a property with a literal carries
//! the property's origins". And: a record keeps one part per field.

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books": [{"title": "Faust", "year": 1808},
 {"title": "Candide", "year": 1759}, {"title": "Don Quixote", "year": 1605}]}"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-provg1-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    std::fs::write(dir.join("rows.csv"), "a,b\n1,x\n2,y\n3,z\n").unwrap();
    std::fs::write(dir.join("notes.md"), "# Notes\n\nA first paragraph.\n").unwrap();
    dir
}

/// `qua --reproducible` over a query and the mount strings given:
/// standard output and standard error, each trimmed, and whether the
/// run succeeded.
fn qua_over(dir: &Path, query: &str, mounts: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--reproducible", query])
        .args(mounts)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// `qua --reproducible` with `flags` over a query and the shelf under
/// the name `s`: standard output trimmed, nothing on standard error.
fn qua(dir: &Path, flags: &[&str], query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg("--reproducible")
        .args(flags)
        .args([query, "s=shelf.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// S7. `%(::title; ::year)` is the row most reports write. The
/// projector built a provenance per field and dropped them, so the
/// record had no origins once piped on, and one short item took the
/// keyed fields' with it.
#[test]
fn the_short_record_item_keeps_the_rows_origins() {
    let d = fixture("short");
    for (query, answer) in [
        ("/s/books/2 | %(::title) | :@origin | count", "1"),
        ("/s/books/2 | %(t = ::title) | :@origin | count", "1"),
        // a short item beside a keyed one: the keyed field's own
        (
            "/s/books/2 | %(::title; y = ::year) | :y:%origin:command",
            "1",
        ),
        // the record's line names each datum: the node and the
        // property read from it (the user's ruling of 2026-12-05,
        // D5.2; until 0.78 the node alone, once)
        (
            "/s/books/2 | %(::title; ::year) | :%provenance:text",
            "?s:/books/2::title;\
             s:/books/2::year",
        ),
        (
            "/s/books/2 | %(::title; ::year) | :year:%provenance:field",
            "year",
        ),
        (
            "/s/books/2 | %(::title; ::year) | :title:%provenance:path",
            "/books/2",
        ),
        // glued to the path, and inside an expression
        ("/s/books/2:%(::title; ::year) | :@origin | count", "1"),
        (
            "/s/books/2 | %(::title) ++ %(n = 2) | :@origin | count",
            "1",
        ),
    ] {
        assert_eq!(qua(&d, &[], query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// S10 and S6. A comparison is computed from what its sides read. A
/// literal is computed from nothing that was read. A predicate's
/// read is a test and no origin, as before.
#[test]
fn a_comparison_keeps_its_origins_and_a_literal_has_none() {
    let d = fixture("origin");
    for (query, answer) in [
        ("/s/books/2 | ::year > 1700 | :@origin | count", "1"),
        (
            "/s/books/2 | %(late = ::year > 1700) | :late:%provenance:text",
            "?s:/books/2::year",
        ),
        // two reads of one node at one command are one origin, and
        // two data of the node
        (
            r#"/s/books/2 | %(late = (::year > 1700 && ::title = "Candide")) | :late:%provenance:text"#,
            "?s:/books/2::year;\
             s:/books/2::title",
        ),
        (
            r#"/s/books/2 | %(late = (::year > 1700 && ::title = "Candide")) | :late:@origin | count"#,
            "1",
        ),
        // a literal field of a record: no origin, where it answered
        // the sources of the fields beside it
        (
            r#"/s/books/2 | %(t = ::title; cur = "EUR") | :cur:%provenance:text"#,
            "null",
        ),
        (
            r#"/s/books/2 | %(t = ::title; cur = "EUR") | :cur:@origin"#,
            "@()",
        ),
        (
            r#"/s/books/2 | %(t = ::title; cur = "EUR") | :t:%provenance:text"#,
            "?s:/books/2::title",
        ),
        // the test of a predicate is no origin of the title
        (
            "/s/books/*[::year > 1700]::title | :@origin | count",
            "1\n1",
        ),
    ] {
        assert_eq!(qua(&d, &[], query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// S6 in the export. A constant was given the node its thread stood
/// on, so `n=42` read as the data's. It is written with no
/// provenance; a value computed from a read keeps the read's; a node
/// result is its node.
#[test]
fn the_export_gives_a_constant_no_provenance() {
    let d = fixture("export");
    assert_eq!(
        qua(
            &d,
            &["--kaiv"],
            "/s/books/2 | %(t = ::title; n = 42; late = ::year > 1700)"
        ),
        ".!kaiv\n.?q s=shelf.json\n.?src1 shelf.json\n\n[/@results]\n?src1#books-2\nt=Candide\n\
         !int\nn=42\n!bool?src1#books-2\nlate=true\n[]"
    );
    assert_eq!(
        qua(&d, &["--kaiv"], "/s/books/2"),
        ".!kaiv\n.?q s=shelf.json\n.?src1 shelf.json\n\n[/@results]\n?src1#books-2\n\
         node=/s/books/2\n[]"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// S17. A query that reads nothing has no source to declare: its
/// export opened `.?q stdin`.
#[test]
fn a_query_that_reads_nothing_declares_no_source() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["--kaiv", "--reproducible", "= 42"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        ".!kaiv\n\n[/@results]\n!int\nvalue=42\n[]\n"
    );
    // a document on standard input is read, and is the source
    use std::io::Write as _;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["--kaiv", "--reproducible", "/a::"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"a\": 5}\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        ".!kaiv\n.?q stdin\n\n[/@results]\n!int?q#a\nvalue=5\n[]\n"
    );
}

/// The 27 commands of lang's sweep. A command applied to a thread
/// that stands on a node with nothing projected answers of that
/// node, which is its value's origin at that command (spec:
/// Provenance of a Value, "Every read of a node at a command …
/// records that coordinate on the value the command produces").
#[test]
fn a_command_on_a_node_thread_has_the_node_as_origin() {
    let d = fixture("commands");
    for (query, answer) in [
        ("/s/books/2 | type | :@origin | count", "1"),
        ("/s/books/2 | type | :%provenance:path", "/books/2"),
        ("/s/books/* | default(0) | :@origin | count", "1\n1\n1"),
    ] {
        assert_eq!(qua(&d, &[], query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// S8, its item half. An index of a list that keeps a part per item
/// keeps the provenance of the items it keeps: each answered the
/// whole list's origins, three for three rows. And the table made of
/// such a slice knows a row read whole from a record assembled from
/// a row's fields, which takes no header from the file.
#[test]
fn an_index_keeps_the_kept_items_provenance() {
    let d = fixture("index");
    for (query, answer) in [
        ("/r/row | % @| @ | $_[2] | :@origin | count", "1"),
        ("/r/row | % @| @ | $_[2..] | :@origin | count", "2"),
        ("/r/row | % @| @ | $_[:a > 1] | :@origin | count", "2"),
        (
            "/r/row | % @| @ | $_[2..] | # | header",
            "@(:a<*; int>; :b<*; text>)",
        ),
        (
            "/r/row | %(a = ::a) @| @ | $_[..2] | # | header",
            "@(:a<*; int>)",
        ),
        (
            "/r/row | %(::a) @| @ | $_[..2] | # | header",
            "@(:a<*; int>)",
        ),
    ] {
        let (out, err, ok) = qua_over(&d, query, &["r=rows.csv"]);
        assert!(ok, "{query}: {err}");
        assert_eq!(out, answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A field a record lacks. The null is computed from the record and
/// keeps its origins, the union of its parts ("What is computed from
/// a value that has origins keeps them, whatever else enters the
/// computation"), as a property a node lacks notes its node. A
/// record of literals alone has none.
#[test]
fn the_null_of_a_missing_field_keeps_the_records_origins() {
    let d = fixture("nofield");
    for (query, answer) in [
        (
            "/s/books/2 | %(t = ::title) | :nope | :@origin | count",
            "1",
        ),
        (
            r#"/s/books/2 | %(t = ::title; cur = "EUR") | :nope | :%provenance:path"#,
            "/books/2",
        ),
        (r#"/s/books/2 | %(cur = "EUR") | :nope | :@origin"#, "@()"),
    ] {
        let (out, err, ok) = qua_over(&d, query, &["s=shelf.json"]);
        assert!(ok, "{query}: {err}");
        assert!(
            err.starts_with("warning UNKNOWN_FIELD (:nope)"),
            "{query}: {err}"
        );
        assert_eq!(out, answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
