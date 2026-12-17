//! The expression head's thread stands on no node (the user's ruling
//! of 2026-12-08, IM13: "= means no data is looked at, therefore
//! there is no root to speak of"; spec: Expression Head), and a
//! property read on a value that names no node is told (IM15; spec:
//! A value where a step is taken). Both under the code NOT_A_NODE,
//! with the arrow step's line of 0.78's first cut. With them a
//! defect by the spec's text (IM18; spec: Node references): a core
//! field glued to a regula that holds a node is read through it.
//!
//! Until 0.78 the head's thread was held at the root: `= 1 | :path`
//! answered `/` and `= 1 | ::title` the root's title. The tree did
//! not tell `= expr` from `^ | expr`, and the printer wrote `^ |
//! ::title` as `= ::title`, which the parser refuses.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the spec's sections before it was kept.

use std::path::{Path, PathBuf};

const DOC_JSON: &str = r#"{"title": "Odyssey", "books": [{"title": "Telemachus", "lines": 444}, {"title": "Pylos", "lines": 434}, {"title": "Sparta", "lines": 497}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-head-no-node-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.json"), DOC_JSON).unwrap();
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

/// A property, a core field and adapter metadata read after a head are
/// null and told once for the read, with the count; a condition that
/// reads one drops its thread and is told alike; two reads are two
/// lines.
#[test]
fn a_read_after_a_head_is_on_no_node() {
    let d = fixture("a-read-after-a-head-is-on-no-node");
    held(
        &d,
        &["= 1 | ::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | :path", "doc.json"],
        "null",
        "warning NOT_A_NODE (:path): ':path' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | :path'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | :name", "doc.json"],
        "null",
        "warning NOT_A_NODE (:name): ':name' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | :name'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | :::kind", "doc.json"],
        "null",
        "warning NOT_A_NODE (:::kind): ':::kind' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | :::kind'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | [::title]", "doc.json"],
        "",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | %(t = ::title; p = :path)", "doc.json"],
        "%(t = null; p = null)",
        r#"warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE
warning NOT_A_NODE (:path): ':path' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | :path'). Spell it another way: qua man NOT_A_NODE"#,
        true,
    );
    held(
        &d,
        &["= 1..3 | ::title", "doc.json"],
        r#"null
null
null"#,
        "warning NOT_A_NODE (::title): '::title' was read 3 times after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | .n | ::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `$$_` is null there, and a read through it asks nothing, a null
/// being no value to read a property on.
#[test]
fn the_cursor_after_a_head_is_null() {
    let d = fixture("the-cursor-after-a-head-is-null");
    held(&d, &["= 1 | $$_", "doc.json"], "null", "", true);
    held(&d, &["= 1 | $$_:path", "doc.json"], "null", "", true);
    held(&d, &["= 1 | $$_::title", "doc.json"], "null", "", true);
    held(&d, &["= 1 | .n | $$_", "doc.json"], "null", "", true);
    let _ = std::fs::remove_dir_all(&d);
}

/// Until the query navigates: a path after the head goes on from the
/// root without a word, a path operand and a body read from the root,
/// and the root is read after the anchor.
#[test]
fn a_head_navigates_from_the_root() {
    let d = fixture("a-head-navigates-from-the-root");
    held(
        &d,
        &["= 1 | .n | /books/*::title", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["= 1 | .n | /books/*[::lines > 440] | ::title", "doc.json"],
        r#"Telemachus
Sparta"#,
        "",
        true,
    );
    held(&d, &["= 1 | .n | ^ | :path", "doc.json"], "/", "", true);
    held(
        &d,
        &["= 1 | .n | ^ | ::title", "doc.json"],
        "Odyssey",
        "",
        true,
    );
    held(
        &d,
        &["= 1 | %(n = $_; t = /books/1::title)", "doc.json"],
        r#"%(n = 1; t = "Telemachus")"#,
        "",
        true,
    );
    held(
        &d,
        &["= 1 | .n(/books/* @| count) | $.n", "doc.json"],
        "3",
        "",
        true,
    );
    held(
        &d,
        &["= sum(/books/*::lines)", "doc.json"],
        "1375",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `^ | ::title` reads the root, a value after the anchor too, and an
/// arrow step in a field there steps from the root, where it stands on
/// a node.
#[test]
fn the_root_is_read_by_a_query_that_opens_at_it() {
    let d = fixture("the-root-is-read-by-a-query-that-opens-at-it");
    held(&d, &["^ | ::title", "doc.json"], "Odyssey", "", true);
    held(&d, &["^ | :path", "doc.json"], "/", "", true);
    held(&d, &["^ | 1 | ::title", "doc.json"], "Odyssey", "", true);
    held(&d, &["^ | %(a = ->x)", "doc.json"], "%(a = null)", "", true);
    held(
        &d,
        &["= %(a = ->x)", "doc.json"],
        "%(a = null)",
        "warning NOT_A_NODE (->x): the arrow step '->x' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A head prints as it was written and the root as it was written:
/// each printed text reads back as the query it prints.
#[test]
fn the_printer_tells_a_head_from_the_root() {
    let d = fixture("the-printer-tells-a-head-from-the-root");
    held(
        &d,
        &["--expand", "= 1 | ::title"],
        "= 1 | ::title",
        "",
        true,
    );
    held(&d, &["--expand", "^ | ::title"], "^ | ::title", "", true);
    held(&d, &["--expand", "^ | 1"], "^ | 1", "", true);
    held(&d, &["--expand", "= 1"], "= 1", "", true);
    held(
        &d,
        &["--expand", r#""secret" | upper"#],
        r#"= "secret" | upper"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= .f(0) | ::title"],
        "^ | .f(0) | ::title",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A read of the thread's node after a reduction is null and says
/// nothing, as before: the line is the head's.
#[test]
fn a_reduction_leaves_its_thread_as_before() {
    let d = fixture("a-reduction-leaves-its-thread-as-before");
    held(
        &d,
        &["/books/* @| count | ::title", "doc.json"],
        "null",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| count | :path", "doc.json"],
        "null",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| count | .n | /books/1 | ::title", "doc.json"],
        "Telemachus",
        "warning NAVIGATION_RESTARTED (pipeline): navigation restarted from the root after the aggregation pipe: the context stood on no node. Spell it another way: qua man NAVIGATION_RESTARTED",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `$.n::title` where the regula holds a number or a text is null and
/// told, with the count of such values and the first; a null asks
/// nothing; a node the regula holds is read; the one-colon read of a
/// field on such a value is NOT_A_RECORD as before.
#[test]
fn a_property_read_on_a_value_that_names_no_node_is_told() {
    let d = fixture("a-property-read-on-a-value-that-names-no-node-is-told");
    held(
        &d,
        &["/books/* | .n(7) | $.n::title", "doc.json"],
        r#"null
null
null"#,
        "warning NOT_A_NODE (::title): 3 values read for '::title' are no node (the first: a number 7) and answer null; a property is read on a node, and a push that is to hold one files the node ('| $$_'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &[r#"/books/1 | .n("x") | $.n::title"#, "doc.json"],
        "null",
        r#"warning NOT_A_NODE (::title): 1 value read for '::title' is no node (text "x") and answers null; a property is read on a node, and a push that is to hold one files the node ('| $$_'). Spell it another way: qua man NOT_A_NODE"#,
        true,
    );
    held(
        &d,
        &["/books/1 | .n(null) | $.n::title", "doc.json"],
        "null",
        "",
        true,
    );
    held(
        &d,
        &["/books/1 | .m | $.m::title", "doc.json"],
        "Telemachus",
        "",
        true,
    );
    held(
        &d,
        &["/books/1 | .n(%(title = 1)) | $.n::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): 1 value read for '::title' is no node (a record %(title = 1)) and answers null; a property is read on a node, and a push that is to hold one files the node ('| $$_'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["/books/1 | .n(7) | $.n:title", "doc.json"],
        "null",
        "warning NOT_A_RECORD (:title): 1 value read for the field is no record (a number 7) and answers null; a record still serialized as text is decoded before the read ('| decode(json) | :title'). Spell it another way: qua man NOT_A_RECORD",
        true,
    );
    held(
        &d,
        &[
            "/books/1 | .n(7) | %(a = $.n::title; b = $.n::lines)",
            "doc.json",
        ],
        "%(a = null; b = null)",
        r#"warning NOT_A_NODE (::title): 1 value read for '::title' is no node (a number 7) and answers null; a property is read on a node, and a push that is to hold one files the node ('| $$_'). Spell it another way: qua man NOT_A_NODE
warning NOT_A_NODE (::lines): 1 value read for '::lines' is no node (a number 7) and answers null; a property is read on a node, and a push that is to hold one files the node ('| $$_'). Spell it another way: qua man NOT_A_NODE"#,
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `$.m:path` and `$.m:name` read the node the regula holds, as `$.m |
/// :path` does (spec: Node references; the finding IM18, a defect: the
/// glued read answered null without a word). A key that is no core
/// field is refused there as the piped read is (the user's ruling
/// AS175 of 2026-12-16: it stayed the null it was), and a regula that
/// holds a number is told as before.
#[test]
fn a_core_field_is_read_through_the_node_a_regula_holds() {
    let d = fixture("a-core-field-is-read-through-the-node-a-regula-holds");
    held(
        &d,
        &["/books/1 | .m | $.m:path", "doc.json"],
        "/books/1",
        "",
        true,
    );
    held(
        &d,
        &["/books/* | .m | $.m:index", "doc.json"],
        r#"1
2
3"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/1 | .m | $.m | :path", "doc.json"],
        "/books/1",
        "",
        true,
    );
    let piped = qua(&d, &["/books/1 | .m | $.m | :nokey", "doc.json"]);
    assert!(
        !piped.2 && piped.1.contains("':nokey' is no core field"),
        "{piped:?}"
    );
    assert_eq!(qua(&d, &["/books/1 | .m | $.m:nokey", "doc.json"]), piped);
    held(
        &d,
        &["/books/1 | .n(7) | $.n:path", "doc.json"],
        "null",
        "warning NOT_A_RECORD (:path): 1 value read for the field is no record (a number 7) and answers null; a record still serialized as text is decoded before the read ('| decode(json) | :path'). Spell it another way: qua man NOT_A_RECORD",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A definition whose body is a head, a head whose first word is the
/// negation, and a value that can only open one: each stands on no
/// node and prints as a head.
#[test]
fn a_head_is_a_head_however_it_is_written() {
    let d = fixture("a-head-is-a-head-however-it-is-written");
    held(
        &d,
        &["def &t: = 1; &t | ::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["def &t: = 1; &t | .n | /books/1::title", "doc.json"],
        "Telemachus",
        "",
        true,
    );
    held(
        &d,
        &["= .not. true | ::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["--expand", "def &t: = 1; &t | ::title"],
        "= 1 | ::title",
        "",
        true,
    );
    held(&d, &["--expand", "= .not. true"], "= (!true)", "", true);
    let _ = std::fs::remove_dir_all(&d);
}
