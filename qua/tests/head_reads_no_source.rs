//! A query that opens with an expression head reads no source (the
//! user's ruling of 2026-12-22, typed to the engine session: "When a
//! query starts with \"=\", it sees no source - no root, no
//! navigation, nothing. All that query can do is work in value mode.
//! No navigation. Not in an argument `sum(/books/...)`, not after a
//! pipe, none. If qua sees a query starting with = and a source
//! provided, it should raise a warning that the source is ignored.
//! In quai, there is no need for a warning as the source is
//! associated with the session and not the =-query"; and "A query
//! starting with = is \"calculator mode\" meaning it only calculates
//! with values provided i.e. literals, like a calculator; not data
//! drawn from a source"; spec: Expression Head).
//!
//! The run of such a query has no root and its thread no node: a path
//! or a step is refused where the run comes to it, in the head, as an
//! operand, in a body, after a pipe, in a quarq recalled, and from a
//! document that the query itself grafted. A read of the thread's own
//! node takes no step and is null and told, as before. The tool
//! warns, once, where the command line names a source beside such a
//! query (SOURCE_UNREAD).
//!
//! Until 0.80 a path in a head or after it went on from the root of
//! the source: `= sum(/books/*::stock)` read the source, and with no
//! source named it answered null with nothing said.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the ruling before it was kept.

use std::path::{Path, PathBuf};

const BOOKS: &str = r#"{"title": "Library", "books": [{"title": "Iliad", "stock": 3}, {"title": "Odyssey", "stock": 5}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-head-no-source-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("books.json"), BOOKS).unwrap();
    std::fs::write(dir.join("more.json"), BOOKS).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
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

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// The refusal of a path, less the path it names.
const NAVIGATES_NOWHERE: &str = ": a query that opens with an expression head, '= ...', reads no source and navigates nowhere: it has no root and no node to step from. A query that navigates opens at the root, '^ | ...', or with its path";

/// A run that was refused for the path `written`.
fn refused(dir: &Path, args: &[&str], written: &str) {
    let (out, err, good) = qua(dir, args);
    assert!(!good, "{args:?}: {out}");
    assert_eq!(out, "", "{args:?}");
    let last = err.lines().last().unwrap_or_default();
    assert_eq!(
        last,
        format!("error REFUSED (query): refused: '{written}'{NAVIGATES_NOWHERE}"),
        "{args:?}"
    );
}

const UNREAD: &str = "is ignored: a query that opens with an expression head, '= ...', reads no source. Leave the source out: qua man SOURCE_UNREAD";

/// A source named beside a calculation is told as ignored, once a
/// run, and the answer is the calculation's.
#[test]
fn a_source_named_beside_a_head_is_told_as_ignored() {
    let d = fixture("told");
    held(
        &d,
        &["= 1 + 1", "books.json"],
        "2",
        &format!("warning SOURCE_UNREAD (source): 'books.json' {UNREAD}"),
        true,
    );
    // every source the line names, in one message
    held(
        &d,
        &["= 1 + 1", "a=books.json", "b=more.json"],
        "2",
        "warning SOURCE_UNREAD (source): 'a=books.json', 'b=more.json' are ignored: a query that opens with an expression head, '= ...', reads no source. Leave the source out: qua man SOURCE_UNREAD",
        true,
    );
    // the head written without its sign is the same head
    held(
        &d,
        &[r#""abc" | upper"#, "books.json"],
        "ABC",
        &format!("warning SOURCE_UNREAD (source): 'books.json' {UNREAD}"),
        true,
    );
    // beside a read of the thread's node, which is null and told as
    // it was
    let (out, err, good) = qua(&d, &["= 1 | ::title", "books.json"]);
    assert_eq!((out.as_str(), good), ("null", true), "{err}");
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("warning SOURCE_UNREAD (source): 'books.json' is ignored")),
        "{err}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("warning NOT_A_NODE (::title)")),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Nothing is told where the line names no source: a calculation
/// alone, an environment, which is no source, and a model's own
/// mount, which the model named.
#[test]
fn a_run_that_names_no_source_is_told_nothing() {
    let d = fixture("quiet");
    held(&d, &["= 1 + 1"], "2", "", true);
    held(&d, &["= 1 + 1", "u=exec:/usr/bin"], "2", "", true);
    std::fs::write(
        d.join("lib.model"),
        format!("mount lib={};\n", d.join("books.json").display()),
    )
    .unwrap();
    held(&d, &["--model", "lib.model", "= 1 + 1"], "2", "", true);
    // a query that opens at the root reads its source and is told
    // nothing
    held(&d, &["^ | ::title", "books.json"], "Library", "", true);
    held(&d, &["/books/*::stock @| sum", "books.json"], "8", "", true);
    let _ = std::fs::remove_dir_all(&d);
}

/// A path is refused wherever the run comes to it, beside a source
/// and with none.
#[test]
fn a_path_in_a_head_query_is_refused() {
    let d = fixture("refused");
    // an operand of a command in the head
    refused(&d, &["= sum(/books/*::stock)", "books.json"], "/books/*");
    refused(&d, &["= sum(/books/*::stock)"], "/books/*");
    // an item of a list, with the sign and without it
    refused(
        &d,
        &["= @(/books/* @| count; 2) | sum", "books.json"],
        "/books/*",
    );
    refused(
        &d,
        &["@(/books/* @| count; 2) | sum", "books.json"],
        "/books/*",
    );
    // after a pipe, once the value is pushed
    refused(
        &d,
        &["= 1 | .n | /books/*::title", "books.json"],
        "/books/*",
    );
    // right after the head's value the parse refuses the step, in
    // the run's sentence (it said to push the value first, "and
    // navigation resumes", which the run then refused)
    let (out, err, good) = qua(&d, &["= 1 | /books/*::title"]);
    assert!(!good, "{out}");
    assert_eq!(
        err,
        "error SYNTAX (query): parse error: a query that opens with an expression head, \
         '= ...', reads no source and navigates nowhere: no step follows its value. A query \
         that navigates opens at the root, '^ | ...', or with its path (at character 7)"
    );
    // in a body
    refused(
        &d,
        &["= 5 | .x(/books/* @| count) | $.x", "books.json"],
        "/books/*",
    );
    // the root named, after a push and as an operand
    refused(&d, &["= 1 | .n | ^ | ::title", "books.json"], "^");
    refused(&d, &["= 1 | %(t = ^::title)", "books.json"], "^::title");
    refused(
        &d,
        &["= 1 | %(t = ^/books/1::title)", "books.json"],
        "^/books/1",
    );
    // after a reduction
    refused(
        &d,
        &["= @(1; 2; 3) | ... @| sum | .s | /books/*", "books.json"],
        "/books/*",
    );
    // a quarq that navigates, where it is recalled
    refused(
        &d,
        &["= q(/books/* @| count) | .f | &$.f", "books.json"],
        "/books/*",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The document that a query grafts is walked by a query that opens
/// at the root. After a head a step from it is refused as any step
/// is, and a read of the grafted node answers.
#[test]
fn a_grafted_document_is_walked_from_the_root() {
    let d = fixture("graft");
    refused(
        &d,
        &[r#"= "{\"a\": [1, 2, 3]}" | graft(json) | /a/*::"#],
        "/a/*",
    );
    held(
        &d,
        &[r#"^ | "{\"a\": [1, 2, 3]}" | graft(json) | /a/*::"#],
        "1\n2\n3",
        "",
        true,
    );
    held(
        &d,
        &[r#"= "{\"a\": [1, 2, 3]}" | graft(json) | ::a"#],
        "@(1; 2; 3)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What computes with the values the query writes stays as it was: a
/// record read after a pipe, a quarq held and never run, an arm that
/// the run never comes to, a fragment that is a head.
#[test]
fn what_reads_no_node_stays() {
    let d = fixture("stays");
    held(&d, &["= %(a = 1; b = 2) | :a"], "1", "", true);
    held(&d, &["= 1..3 | $_ * 2"], "2\n4\n6", "", true);
    held(&d, &["= q(/books/*) | type"], "quarq", "", true);
    held(&d, &["= true ? 1 : sum(/books/*::stock)"], "1", "", true);
    held(&d, &["def &three: = 3; = &three + 1"], "4", "", true);
    held(&d, &["def &three: = 3; &three | $_ + 1"], "4", "", true);
    let _ = std::fs::remove_dir_all(&d);
}

/// A data-aware macro is refused in such a query: its expansion
/// reads the dataset, and the query has none.
#[test]
fn a_data_aware_macro_is_refused_in_a_head_query() {
    let d = fixture("macro");
    let (out, err, good) = qua(
        &d,
        &[
            "macro &n!: q(${/data/books/* @| count}); = &n!",
            "books.json",
        ],
    );
    assert!(!good, "{out}");
    assert_eq!(
        err,
        "error SYNTAX (query): parse error: '&n!' is a data-aware macro, whose expansion reads \
         the dataset, and a query that opens with an expression head, '= ...', reads no \
         source: open the query at the root, '^ | ...', or with its path (at character 46)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A data-aware macro where no source is named is refused by name:
/// in a query that opens with a head by the head's rule, before the
/// macro expands, and in a query that navigates by the parse that
/// has no data, "it needs an input". Under the bare root the
/// expansion ran over nothing first, and both lines read "macro
/// '&n' expanded to nothing. Correct the definition", the remedy
/// for a definition that was right (lang's finding of 2026-12-22,
/// on both working pins; 0.79 said the second).
#[test]
fn a_data_aware_macro_with_no_source_is_refused_by_name() {
    let d = fixture("macro-alone");
    let head = "error SYNTAX (query): parse error: '&n!' is a data-aware macro, whose expansion \
                reads the dataset, and a query that opens with an expression head, '= ...', \
                reads no source: open the query at the root, '^ | ...', or with its path (at \
                character 50)";
    held(
        &d,
        &["macro &n!: q(${/data/books/* @| count}); = 1 | &n!"],
        "",
        head,
        false,
    );
    held(
        &d,
        &["macro &n!: q(${/data/books/* @| count}); ^ | &n!"],
        "",
        "error SYNTAX (query): parse error: macro '&n!' is data-aware: its expansion reads the \
         dataset, so it needs an input (it cannot expand from query text alone)",
        false,
    );
    // beside a source the macro expands, and the head's refusal is
    // the same line
    held(
        &d,
        &[
            "macro &n!: q(${/data/books/* @| count}); ^ | &n!",
            "books.json",
        ],
        "2",
        "",
        true,
    );
    let (_, err, good) = qua(
        &d,
        &[
            "macro &n!: q(${/data/books/* @| count}); = 1 | &n!",
            "books.json",
        ],
    );
    assert!(!good);
    assert_eq!(err.lines().last().unwrap_or_default(), head);
    let _ = std::fs::remove_dir_all(&d);
}
