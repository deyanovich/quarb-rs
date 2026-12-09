//! The triple colon once the topic is a record (the user's ruling of
//! 2026-11-26 on the articles' review A4): on a record, a table or a
//! list of records `:::key` reads the VALUE's descriptors, as it
//! did. The node's own metadata has a spelling, the position's read
//! `$$_:::key`, whatever the topic; and a name that is no descriptor
//! of the value, which answered null in silence, is told once when
//! the run ends, UNKNOWN_DESCRIPTOR.

use std::path::{Path, PathBuf};

/// A directory of two files, 39 and 16 bytes.
fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-descriptors-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("two")).unwrap();
    std::fs::write(
        dir.join("two/iliad.txt"),
        "Sing, O goddess, the anger of Achilles\n",
    )
    .unwrap();
    std::fs::write(dir.join("two/odyssey.txt"), "Tell me, O muse\n").unwrap();
    dir
}

/// The answer on one line, and what the run said beside it.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args([query, "two"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        err,
    )
}

/// The warning of `name` read on a value of `kind`.
fn unknown(name: &str, kind: &str) -> String {
    format!(
        "warning UNKNOWN_DESCRIPTOR (:::{name}): '{name}' is no descriptor of {kind}; its \
         descriptors: fields, keys, header, index, name, type, dim, nrows, ncols; the node's own \
         is '$$_:::{name}'. Spell it another way: qua man UNKNOWN_DESCRIPTOR"
    )
}

/// `$$_:::key` is the node's metadata whatever the topic, as
/// `$$_:name` is its name. (It went through the bare read and
/// answered null once the topic was a record, so after `| %(:name)`
/// no spelling reached a file's size.) The invoking node's read,
/// `$$__:::key`, is the same read at another node.
#[test]
fn the_position_reads_the_nodes_metadata_whatever_the_topic() {
    let d = dir("position");
    assert_eq!(
        qua(
            &d,
            "/iliad.txt | %(:name) | %(a = :::size; b = $$_:::size; c = $$_:name; d = ::size)"
        ),
        (
            r#"%(a = null; b = 39_B; c = "iliad.txt"; d = 39_B)"#.to_string(),
            unknown("size", "a record")
        )
    );
    // a condition and a sort key over records: by the size
    for (query, answer) in [
        (
            "/* | %(:name) @| [$$_:::size > 20_B]",
            r#"%(name = "iliad.txt")"#,
        ),
        (
            "/* | %(:name) @| sort_by($$_:::size)",
            r#"%(name = "odyssey.txt") %(name = "iliad.txt")"#,
        ),
        ("/iliad.txt | (%(:name) | $$__:::size)", "39_B"),
        // on a node the bare read is the node's, as ever
        ("/* | :::size", "39_B 16_B"),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), String::new()),
            "{query}"
        );
    }
}

/// A name that is no descriptor of the value answers null, as it
/// did, and the run tells of it once when it ends: what the value
/// was, the descriptors there are, and the position's read. (`/* |
/// %(:name) @| [:::size > 1_B]` kept nothing and `@| sort_by(:::size)`
/// sorted by nulls, in silence.)
#[test]
fn a_name_that_is_no_descriptor_is_told_once() {
    let d = dir("unknown");
    for (query, answer, kind) in [
        ("/* | %(:name) @| [:::size > 1_B]", "", "a record"),
        (
            "/* | %(:name) @| sort_by(:::size)",
            r#"%(name = "iliad.txt") %(name = "odyssey.txt")"#,
            "a record",
        ),
        // a flag predicate is a read as any other
        ("/* | %(:name) | [:::size]", "", "a record"),
        ("/* | %(:name) @| # | :::size", "null", "a table"),
        ("/* | %(:name) @| @ | :::size", "null", "a list of records"),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), unknown("size", kind)),
            "{query}"
        );
    }
    // two names, two warnings, in the order read
    assert_eq!(
        qua(&d, "/iliad.txt | %(:name) | %(a = :::size; b = :::colour)"),
        (
            "%(a = null; b = null)".to_string(),
            format!(
                "{}\n{}",
                unknown("size", "a record"),
                unknown("colour", "a record")
            )
        )
    );
}

/// Quiet: a descriptor the value has, `index` and `name` among them,
/// which are null where the value carries none; and a read the query
/// gives a default for, which answers for the absence itself.
#[test]
fn the_descriptors_and_a_defaulted_read_are_quiet() {
    let d = dir("quiet");
    for (query, answer) in [
        (
            "/iliad.txt | %(:name) | %(f = :::fields; k = :::keys; t = :::type; d = :::dim)",
            r#"%(f = @(:name); k = @("name"); t = "record"; d = @(1; 1))"#,
        ),
        (
            "/iliad.txt | %(:name) | %(r = :::nrows; c = :::ncols; i = :::index; n = :::name)",
            "%(r = 1; c = 1; i = null; n = null)",
        ),
        ("/* | %(:name) | (:::size ?? 0)", "0 0"),
    ] {
        assert_eq!(
            qua(&d, query),
            (answer.to_string(), String::new()),
            "{query}"
        );
    }
}

/// The code has its page.
#[test]
fn the_code_has_its_page() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "UNKNOWN_DESCRIPTOR"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let page = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{page}");
    assert!(
        page.starts_with("UNKNOWN_DESCRIPTOR — warning, spec") && page.contains("`$$_:::size`"),
        "{page}"
    );
}
