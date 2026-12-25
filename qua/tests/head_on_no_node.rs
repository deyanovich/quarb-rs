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

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(command_line(args))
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

/// A run refused for the path `written`: a query that opens with an
/// expression head navigates nowhere (the user's ruling of
/// 2026-12-22: "it sees no source - no root, no navigation,
/// nothing").
fn refused(dir: &Path, args: &[&str], written: &str) {
    held(
        dir,
        args,
        "",
        &format!(
            "error REFUSED (query): refused: '{written}': a query that opens with an expression \
             head, '= ...', reads no source and navigates nowhere: it has no root and no node \
             to step from. A query that navigates opens at the root, '^ | ...', or with its path"
        ),
        false,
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

/// The query navigates nowhere: a path after the head, a path as an
/// operand, a body's path and the root named are each refused where
/// the run comes to them (the user's ruling of 2026-12-22). Until
/// 0.80 each went on from the root of the source: `= 1 | .n |
/// /books/*::title` answered the three titles and `= sum(/books/*::
/// lines)` 1375.
#[test]
fn a_head_navigates_nowhere() {
    let d = fixture("a-head-navigates-nowhere");
    refused(&d, &["= 1 | .n | /books/*::title"], "/books/*");
    refused(
        &d,
        &["= 1 | .n | /books/*[::lines > 440] | ::title"],
        "/books/*[::lines > 440]",
    );
    refused(&d, &["= 1 | .n | ^ | :path"], "^");
    refused(&d, &["= 1 | .n | ^ | ::title"], "^");
    refused(&d, &["= 1 | %(n = $_; t = /books/1::title)"], "/books/1");
    refused(&d, &["= 1 | .n(/books/* @| count) | $.n"], "/books/*");
    refused(&d, &["= sum(/books/*::lines)"], "/books/*");
    // beside a source the same, the source being ignored
    let (out, err, good) = qua(&d, &["= sum(/books/*::lines)", "doc.json"]);
    assert_eq!((out.as_str(), good), ("", false), "{err}");
    // the query that reads the source opens at the root or with its
    // path
    held(
        &d,
        &["/books/*::lines @| sum", "doc.json"],
        "1375",
        "",
        true,
    );
    held(
        &d,
        &["^ | 1 | .n | /books/*::title", "doc.json"],
        "Telemachus\nPylos\nSparta",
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
        &["= %(a = ->x)"],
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
        "= .f(0) | ::title",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "^ | .f(0) | ::title"],
        "^ | .f(0) | ::title",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The head whose expression is left out stands on no node, as every
/// head (the user's ruling of 2026-12-18, AS169: "agreed"; the
/// specification's reading since draft 288). `= .f(0) | ::title`
/// answered the root's title, the query being `^ | .f(0) | ::title`
/// until 0.80. A path after it is refused, as after any head, and
/// the caret's query reads the root as before.
#[test]
fn the_head_left_out_stands_on_no_node() {
    let d = fixture("the-head-left-out-stands-on-no-node");
    let (out, err, good) = qua(&d, &["= .f(0) | ::title", "doc.json"]);
    assert_eq!((out.as_str(), good), ("null", true), "{err}");
    assert!(
        err.starts_with(
            "warning NOT_A_NODE (::title): '::title' was read once after an expression head, \
             where the thread stands on no node, and answered null"
        ),
        "{err}"
    );
    refused(&d, &["= .f(0) | /books/* @| count"], "/books/*");
    held(&d, &["= .f(0) | $.f + 1", "doc.json"], "1", "", true);
    held(
        &d,
        &["^ | .f(0) | ::title", "doc.json"],
        "Odyssey",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The plural reads follow the single ones (spec: "`@@_` the peers'
/// positions as a list of node references, the plural of `$$_`"): a
/// peer that stands on no node has no position and no property, on
/// the head's thread and after a reduction. The root was named and
/// read in its place: `= 1 | @@_` answered `@(/)` and `= 1 |
/// @@_::title` the root's title (the review of 2026-12-17,
/// evaluation W3).
#[test]
fn the_positions_of_a_thread_on_no_node_are_null() {
    let d = fixture("positions-on-no-node");
    let read: Vec<(String, String, bool)> = [
        "= 1 | @@_",
        "= 1 | #_",
        "= 1 | @@_::title",
        "/books/* | ::lines @| sum | @@_",
        "/books/* | ::lines @| sum | #_",
        "/books/* | ::lines @| sum | @@_::title",
        // a thread on a node is read as before
        "/books/*[1] | @@_",
        "/books/* | @@_::title @| first",
    ]
    .into_iter()
    .map(|query| qua(&d, &[query, "doc.json"]))
    .collect();
    let held = |out: &str, err: &str| (out.to_string(), err.to_string(), true);
    assert_eq!(
        read,
        [
            held("@(null)", ""),
            held("#(@(topic; position);\n  %(1; null))", ""),
            held(
                "@(null)",
                "warning NOT_A_NODE (::title): '::title' was read once after an expression \
                 head, where the thread stands on no node, and answered null; the head reads \
                 no data, and a query that reads the root opens at it ('^ | ::title'). Spell \
                 it another way: qua man NOT_A_NODE"
            ),
            held("@(null)", ""),
            held("#(@(topic; position);\n  %(1375; null))", ""),
            // (after a reduction the read is told as `| ::title` is
            // there, in the reduction's words: the user's ruling of
            // 2026-12-23, IM16. It was silent until 0.80.)
            held(
                "@(null)",
                "warning NOT_A_NODE (::title): '::title' was read once after a reduction, \
                 where the thread stands on no node, and answered null; a reduction's \
                 result is a value and has no place, and a query that reads a node after it \
                 names the node ('(^::title)' reads the root). Spell it another way: qua man \
                 NOT_A_NODE"
            ),
            held("@(/books/1)", ""),
            held("@(\"Telemachus\"; \"Pylos\"; \"Sparta\")", ""),
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A read of the thread's node after a reduction is null as before,
/// and told in the reduction's own words (the user's ruling of
/// 2026-12-23, IM16: "agreed, warn"). It said nothing until 0.80,
/// the line being the head's alone. The rest is held in
/// not_a_node_after_a_reduction.rs. A path with no anchor after a
/// push goes on from the root with the restart's line, as before.
#[test]
fn a_read_after_a_reduction_is_told_in_its_own_words() {
    let d = fixture("a-read-after-a-reduction-is-told");
    held(
        &d,
        &["/books/* @| count | ::title", "doc.json"],
        "null",
        "warning NOT_A_NODE (::title): '::title' was read once after a reduction, where the thread stands on no node, and answered null; a reduction's result is a value and has no place, and a query that reads a node after it names the node ('(^::title)' reads the root). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["/books/* @| count | :path", "doc.json"],
        "null",
        "warning NOT_A_NODE (:path): ':path' was read once after a reduction, where the thread stands on no node, and answered null; a reduction's result is a value and has no place, and a query that reads a node after it names the node ('(^:path)' reads the root). Spell it another way: qua man NOT_A_NODE",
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
        "warning NOT_A_NODE (::title): 3 values read for '::title' are no node (the first: a number 7) and answer null; a property is read on a node, and a push holds a node where the node itself is pushed ('| .m($$_)', or a push body that ends '| $$_'). Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &[r#"/books/1 | .n("x") | $.n::title"#, "doc.json"],
        "null",
        r#"warning NOT_A_NODE (::title): 1 value read for '::title' is no node (text "x") and answers null; a property is read on a node, and a push holds a node where the node itself is pushed ('| .m($$_)', or a push body that ends '| $$_'). Spell it another way: qua man NOT_A_NODE"#,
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
        "warning NOT_A_NODE (::title): 1 value read for '::title' is no node (a record %(title = 1)) and answers null; a property is read on a node, and a push holds a node where the node itself is pushed ('| .m($$_)', or a push body that ends '| $$_'). Spell it another way: qua man NOT_A_NODE",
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
        r#"warning NOT_A_NODE (::title): 1 value read for '::title' is no node (a number 7) and answers null; a property is read on a node, and a push holds a node where the node itself is pushed ('| .m($$_)', or a push body that ends '| $$_'). Spell it another way: qua man NOT_A_NODE
warning NOT_A_NODE (::lines): 1 value read for '::lines' is no node (a number 7) and answers null; a property is read on a node, and a push holds a node where the node itself is pushed ('| .m($$_)', or a push body that ends '| $$_'). Spell it another way: qua man NOT_A_NODE"#,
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
    refused(&d, &["def &t: = 1; &t | .n | /books/1::title"], "/books/1");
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
