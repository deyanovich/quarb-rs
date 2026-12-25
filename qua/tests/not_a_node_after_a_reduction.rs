//! A read of the thread's node after a reduction is told (the user's
//! ruling of 2026-12-23, IM16: "agreed, warn"; the item's words:
//! "NOT_A_NODE after a reduction too, in the words it has after a
//! head"). A reduction's result is a value and has no place (spec:
//! Aggregation pipe), so a property, a core field or adapter metadata
//! read there is null. It was null with no word, where the same read
//! after an expression head is told: a reader of `t = null` after
//! `@| count | %(n = $_; t = ::title)` could not tell a book with no
//! title from a read that had no node to read.
//!
//! The answers are the ones they were. What is told is the read the
//! head tells, at the places the head tells it, and nothing else: a
//! reduction that keeps a node is read, the cursor and a read through
//! it ask nothing, and a read that names its node is that node's.
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

const SHELF_JSON: &str = r#"{"title": "Epics", "books": [{"title": "Iliad", "author": "Homer", "lines": 15693}, {"title": "Odyssey", "author": "Homer", "lines": 12109}, {"title": "Theogony", "author": "Hesiod", "lines": 1022}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-not-a-node-reduction-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF_JSON).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded. A query that opens with an
/// expression head reads no source and is run with none named.
fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let mut args = vec![query];
    if !query.trim_start().starts_with('=') {
        args.push("shelf.json");
    }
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

/// One run that succeeded, held to what it printed and what it said.
fn held(dir: &Path, query: &str, out: &str, err: &str) {
    assert_eq!(
        qua(dir, query),
        (out.to_string(), err.to_string(), true),
        "{query}"
    );
}

/// The line of a read after a reduction, for the read as written and
/// the times it was made, `once` or `2 times`. The three lines of the
/// first test are written whole.
fn told(read: &str, times: &str) -> String {
    format!(
        "warning NOT_A_NODE ({read}): '{read}' was read {times} after a reduction, where the \
         thread stands on no node, and answered null; a reduction's result is a value and has \
         no place, and a query that reads a node after it names the node ('(^{read})' reads \
         the root). Spell it another way: qua man NOT_A_NODE"
    )
}

/// The line of the same read after an expression head, as it was.
fn told_at_head(read: &str) -> String {
    format!(
        "warning NOT_A_NODE ({read}): '{read}' was read once after an expression head, where \
         the thread stands on no node, and answered null; the head reads no data, and a query \
         that reads the root opens at it ('^ | {read}'). Spell it another way: qua man \
         NOT_A_NODE"
    )
}

/// The item's two runs. The first said nothing until 0.80; the
/// second is the head's, as it was.
#[test]
fn the_read_after_a_reduction_is_told_as_the_one_after_a_head() {
    let d = fixture("the-items-two-runs");
    held(
        &d,
        "/books/* @| count | %(n = $_; t = ::title)",
        "%(n = 3; t = null)",
        "warning NOT_A_NODE (::title): '::title' was read once after a reduction, where the thread stands on no node, and answered null; a reduction's result is a value and has no place, and a query that reads a node after it names the node ('(^::title)' reads the root). Spell it another way: qua man NOT_A_NODE",
    );
    held(
        &d,
        "= 3 | %(n = $_; t = ::title)",
        "%(n = 3; t = null)",
        "warning NOT_A_NODE (::title): '::title' was read once after an expression head, where the thread stands on no node, and answered null; the head reads no data, and a query that reads the root opens at it ('^ | ::title'). Spell it another way: qua man NOT_A_NODE",
    );
    // a core field and adapter metadata, their lines whole
    held(
        &d,
        "/books/* @| count | :path",
        "null",
        "warning NOT_A_NODE (:path): ':path' was read once after a reduction, where the thread stands on no node, and answered null; a reduction's result is a value and has no place, and a query that reads a node after it names the node ('(^:path)' reads the root). Spell it another way: qua man NOT_A_NODE",
    );
    held(
        &d,
        "/books/* @| count | :::kind",
        "null",
        "warning NOT_A_NODE (:::kind): ':::kind' was read once after a reduction, where the thread stands on no node, and answered null; a reduction's result is a value and has no place, and a query that reads a node after it names the node ('(^:::kind)' reads the root). Spell it another way: qua man NOT_A_NODE",
    );
    // and what the line names reads the root, with no word
    held(&d, "/books/* @| count | (^::title)", "Epics", "");
    held(&d, "/books/* @| count | (^:path)", "/", "");
    let _ = std::fs::remove_dir_all(&d);
}

/// Each kind of read: a property, a core field and adapter metadata,
/// as a command, in a record, in a text, in a parenthesized
/// expression, at the left of `??` and in a condition, which drops
/// the thread or keeps it as it did. Once a run for each spelling,
/// with the count: two reads of one spelling are one line, two
/// spellings two lines, and a read on two threads counts two.
#[test]
fn each_kind_of_read_is_told_once_for_its_spelling() {
    let d = fixture("each-kind-of-read");
    let after = |rest: &str, out: &str, err: &str| {
        held(&d, &format!("/books/* @| count | {rest}"), out, err)
    };
    let title = told("::title", "once");
    after("::title", "null", &title);
    after(":name", "null", &told(":name", "once"));
    after(":kind", "null", &told(":kind", "once"));
    after(":source", "null", &told(":source", "once"));
    after("%(::title)", "%(title = null)", &title);
    after("\"[${::title}]\"", "[]", &title);
    after("(::title | upper)", "null", &title);
    after("::title | upper", "null", &title);
    after("(::title ?? \"none\")", "none", &title);
    after("[::title]", "", &title);
    after("[!::title]", "3", &title);
    // the plural of the read, each peer's
    after("@@_::title", "@(null)", &title);
    // after a push and after an expression, the thread stands where
    // it stood
    after(".n | ::title", "null", &title);
    after("%(n = $_) | ::title", "null", &title);
    after(
        "%(a = ::title; b = ::title)",
        "%(a = null; b = null)",
        &told("::title", "2 times"),
    );
    after(
        "%(a = ::title; b = ::author)",
        "%(a = null; b = null)",
        &format!("{title}\n{}", told("::author", "once")),
    );
    after(
        "%(a = :name; b = :::kind)",
        "%(a = null; b = null)",
        &format!("{}\n{}", told(":name", "once"), told(":::kind", "once")),
    );
    // a reduction of each group leaves two threads, and each reads
    held(
        &d,
        "/books/* @|{.::author} count | %(n = $_; t = ::title)",
        "%(n = 2; t = null)\n%(n = 1; t = null)",
        &told("::title", "2 times"),
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Each kind of reduction that leaves no node: a reducer over the
/// nodes and over their values, a reducer of an empty context, the
/// aggregation pipe's push, a drawing of the context, a reduction of
/// a reduction, and a reducer of each group.
#[test]
fn each_reduction_that_leaves_no_node_is_told() {
    let d = fixture("each-reduction");
    let both = format!("{}\n{}", told("::title", "once"), told(":path", "once"));
    for (reduction, value) in [
        ("/books/* @| count", "3"),
        ("/books/*::lines @| sum", "28824"),
        ("/books/*::lines @| min", "1022"),
        ("/books/*::lines @| max", "15693"),
        ("/books/*::lines @| mean", "9608.0"),
        ("/books/*::lines @| median", "12109"),
        (
            "/books/*::title @| join(\", \")",
            "\"Iliad, Odyssey, Theogony\"",
        ),
        ("/books/* @| count @| sum", "3"),
        ("/books/*[::lines > 99999] @| first", "null"),
        ("/books/*[::lines > 99999]::lines @| max", "null"),
    ] {
        held(
            &d,
            &format!("{reduction} | %(v = $_; t = ::title; p = :path)"),
            &format!("%(v = {value}; t = null; p = null)"),
            &both,
        );
    }
    held(
        &d,
        "/books/* @| .n(count) | ::title",
        "null",
        &told("::title", "once"),
    );
    held(
        &d,
        "/books/* @| threads | ::title",
        "null",
        &told("::title", "once"),
    );
    held(
        &d,
        "/books/* @|{.::author} count | %(v = $_; t = ::title; p = :path)",
        "%(v = 2; t = null; p = null)\n%(v = 1; t = null; p = null)",
        &format!(
            "{}\n{}",
            told("::title", "2 times"),
            told(":path", "2 times")
        ),
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A reduction that keeps a node keeps it, and its node is read with
/// no word: the commands that choose among the threads, over the
/// context and over each group, whether the threads stand on their
/// nodes alone or hold a value read from them.
#[test]
fn a_reduction_that_keeps_a_node_is_read() {
    let d = fixture("keeps-a-node");
    let read = |reduction: &str, out: &str| {
        held(
            &d,
            &format!("{reduction} | %(t = ::title; p = :path)"),
            out,
            "",
        )
    };
    read("/books/* @| first", "%(t = \"Iliad\"; p = \"/books/1\")");
    read("/books/* @| last", "%(t = \"Theogony\"; p = \"/books/3\")");
    read(
        "/books/* @| top(1; ::lines)",
        "%(t = \"Iliad\"; p = \"/books/1\")",
    );
    read(
        "/books/* @| max_by(::lines)",
        "%(t = \"Iliad\"; p = \"/books/1\")",
    );
    read(
        "/books/* @| min_by(::lines)",
        "%(t = \"Theogony\"; p = \"/books/3\")",
    );
    read(
        "/books/*::title @| first",
        "%(t = \"Iliad\"; p = \"/books/1\")",
    );
    read(
        "/books/*::title @| last",
        "%(t = \"Theogony\"; p = \"/books/3\")",
    );
    held(
        &d,
        "/books/* @| sort_by(::lines) | ::title",
        "Theogony\nOdyssey\nIliad",
        "",
    );
    held(
        &d,
        "/books/*::lines @| sort | ::title",
        "Theogony\nOdyssey\nIliad",
        "",
    );
    held(
        &d,
        "/books/*::author @| unique | ::title",
        "Iliad\nTheogony",
        "",
    );
    held(
        &d,
        "/books/* @|{.::author} first | ::title",
        "Iliad\nTheogony",
        "",
    );
    held(
        &d,
        "/books/* @|{.::author} last | ::title",
        "Odyssey\nTheogony",
        "",
    );
    held(
        &d,
        "/books/* @|{.::author} max_by(::lines) | %(t = ::title)",
        "%(t = \"Iliad\")\n%(t = \"Theogony\")",
        "",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The one value of the whole context stands on no node, as a
/// reducer's answer does (the user's ruling of 2026-12-23, L128:
/// "there should not be any difference between @| count and @|
/// (count), ever", and "the topic is affected in the end when the
/// subcontext returns, but the position should not be"): a record, a
/// table, a list, an expression, a recall and a whole pipeline in a
/// parenthesis after the aggregation pipe, over the context and over
/// each partition of a fold, and over an empty context. A read of
/// the thread's node after one is null and told. Until 0.80 the
/// thread stood on the first node of the context, the seed's, and
/// `@| %(n = count) | ::title` answered the first book's title with
/// no word. A fold by a mark keeps the mark's node, as before.
#[test]
fn the_one_value_of_the_whole_context_stands_on_no_node() {
    let d = fixture("one-value");
    let title = told("::title", "once");
    held(&d, "/books/* @| %(n = count) | ::title", "null", &title);
    held(
        &d,
        "/books/* @| #(::title; ::lines) | ::title",
        "null",
        &title,
    );
    held(
        &d,
        "/books/* @| (count) | %(t = ::title)",
        "%(t = null)",
        &title,
    );
    held(
        &d,
        "/books/*::lines @| %(lo = min; hi = max) | %(v = $_; t = ::title)",
        "%(v = %(lo = 1022; hi = 15693); t = null)",
        &title,
    );
    held(
        &d,
        "/books/* @| @(count; 1) | %(v = $_; t = ::title; d = $$_)",
        "%(v = @(3; 1); t = null; d = null)",
        &title,
    );
    held(
        &d,
        "/books/* | .k(1) @| $.k | %(v = $_; t = ::title; d = $$_)",
        "%(v = 1; t = null; d = null)",
        &title,
    );
    held(
        &d,
        "/books/* | .k(1) @| %. | %(v = $_; t = ::title; d = $$_)",
        "%(v = %(k = 1); t = null; d = null)",
        &title,
    );
    held(
        &d,
        "/books/*[::lines > 99999] @| %(n = count) | %(v = $_; t = ::title; d = $$_)",
        "%(v = %(n = 0); t = null; d = null)",
        &title,
    );
    held(
        &d,
        "/books/* @|{.::author} %($.author; n = count) | %(a = :author; t = ::title)",
        "%(a = \"Homer\"; t = null)\n%(a = \"Hesiod\"; t = null)",
        &told("::title", "2 times"),
    );
    // a whole pipeline in a parenthesis is a subcontext and answers
    // a value, where the same commands after the pipe keep the thread
    held(
        &d,
        "/books/*::title @| (last | upper) | %(v = $_; t = ::title)",
        "%(v = \"THEOGONY\"; t = null)",
        &title,
    );
    held(
        &d,
        "/books/*::title @| last | upper | %(v = $_; t = ::title)",
        "%(v = \"THEOGONY\"; t = \"Theogony\")",
        "",
    );
    // a fold by a mark keeps the mark's node
    held(
        &d,
        "^ | .r | /books/* @|{.r} %(n = count) | %(n = $_; t = ::title; d = $$_)",
        "%(n = %(n = 3); t = \"Epics\"; d = /)",
        "",
    );
    held(
        &d,
        "/books/* | .b @|{.b} (count) | %(n = $_; t = ::title; d = $$_)",
        "%(n = 1; t = \"Iliad\"; d = /books/1)\n%(n = 1; t = \"Odyssey\"; d = /books/2)\n%(n = 1; t = \"Theogony\"; d = /books/3)",
        "",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The reads that are no read of the thread's node are told nothing:
/// the topic, a regula, a node pushed before the reduction and read
/// by its recall or its mark, the root by its anchor, a path that
/// goes on from the root, a field of a record, a descriptor of a
/// table. The cursor is null there and a read through it asks
/// nothing, a null being no value to read a property on, as after a
/// head. A bare read as a command over a null topic reads nothing.
/// And a neighbour that is not there is read as nothing, with no
/// word, as the windowed push rules it.
#[test]
fn a_read_that_is_not_of_the_threads_node_is_told_nothing() {
    let d = fixture("not-of-the-node");
    let quiet = |query: &str, out: &str| held(&d, query, out, "");
    quiet("/books/* @| count | $_", "3");
    quiet("/books/* @| count | %(a = $_)", "%(a = 3)");
    quiet("/books/*::lines @| sum | $_ * 2", "57648");
    quiet(
        "^ | .s(::title) | /books/* @| count | %(n = $_; s = $.s)",
        "%(n = 3; s = \"Epics\")",
    );
    quiet(
        "^ | .r | /books/* @| count | %(n = $_; t = $$.r::title)",
        "%(n = 3; t = \"Epics\")",
    );
    quiet(
        "^ | .r | /books/* @| count | %(t = ((r))::title)",
        "%(t = \"Epics\")",
    );
    quiet(
        "/books/* @| count | %(t = ^::title; p = ^:path)",
        "%(t = \"Epics\"; p = \"/\")",
    );
    quiet("/books/* @| count | [^::title]", "3");
    quiet("/books/* @| count | \"[${^::title}]\"", "[Epics]");
    quiet(
        "/books/* @| count | %(t = /books/1::title)",
        "%(t = \"Iliad\")",
    );
    quiet("/books/* @| %(n = count) | :n", "3");
    quiet("/books/* @| count | %(n = $_) | :n", "3");
    quiet("/books/* @| #(::title; ::lines) | :::nrows", "3");
    quiet(
        "/books/* @| count | %(a = $$_; b = $$_::title; c = $$_:name; d = _)",
        "%(a = null; b = null; c = null; d = %(topic = 3; position = null))",
    );
    quiet("/books/* @| count | @@_", "@(null)");
    quiet("/books/*[::lines > 99999] @| first | ::title", "null");
    quiet(
        "/books/* | .p@[-1](%(n = :name; w = ::title; r = $$_)) | $.p",
        "%(n = null; w = null; r = null)\n%(n = \"1\"; w = \"Iliad\"; r = /books/1)\n%(n = \"2\"; w = \"Odyssey\"; r = /books/2)",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A step where no node stands is told as it was: an arrow step in
/// an expression under the same code, in its own line, and a path
/// written with no anchor after a push goes on from the root with
/// the restart's line.
#[test]
fn a_step_after_a_reduction_is_told_as_before() {
    let d = fixture("a-step");
    held(
        &d,
        "/books/* @| count | %(t = ->x)",
        "%(t = null)",
        "warning NOT_A_NODE (->x): the arrow step '->x' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE",
    );
    held(
        &d,
        "/books/* @| count | .n | /books/1 | ::title",
        "Iliad",
        "warning NAVIGATION_RESTARTED (pipeline): navigation restarted from the root after the aggregation pipe: the context stood on no node. Spell it another way: qua man NAVIGATION_RESTARTED",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// In a query that opens with an expression head the line is the
/// head's, after a reduction too: the query reads no data, the root
/// is not there to be read, and the calculator says the head's words
/// of every such read. These said nothing until 0.80.
#[test]
fn after_a_head_a_reduction_is_told_the_heads_words() {
    let d = fixture("after-a-head");
    held(
        &d,
        "= 3 @| count | %(n = $_; t = ::title; p = :path)",
        "%(n = 1; t = null; p = null)",
        &format!("{}\n{}", told_at_head("::title"), told_at_head(":path")),
    );
    held(
        &d,
        "= @(1; 2; 3) | ... @| count | %(n = $_; t = ::title)",
        "%(n = 3; t = null)",
        &told_at_head("::title"),
    );
    held(&d, "= 1..3 @| sum | :name", "null", &told_at_head(":name"));
    let _ = std::fs::remove_dir_all(&d);
}

/// In a body fed its context as a whole a member that stands on no
/// node has none to read: its item is null, and the read is told as
/// the thread's own is after a pipe (the user's ruling of 2026-11-25
/// on a reduced thread, "bare ::name - null"). The root was read in
/// its place: `/books/* @| count @| %(t = ::title)` answered the
/// root's own title, `t = @("Epics")`, with no word. So in a record,
/// a list, a table, a push and a windowed push's body, for a property
/// and for adapter metadata. The neighbours of the read are as after
/// a pipe: the cursor is null and a read through it asks nothing, the
/// plural of the read is told, the root by its anchor and a path from
/// it are read. A core field written there is a field of each topic
/// and is told as that. Members that stand on nodes are read as
/// before, and after a head the line is the head's.
#[test]
fn a_whole_context_body_reads_no_node_of_a_reduced_thread() {
    let d = fixture("whole-context-body");
    let title = told("::title", "once");
    let after = |rest: &str, out: &str, err: &str| {
        held(&d, &format!("/books/* @| count @| {rest}"), out, err)
    };
    after("%(t = ::title)", "%(t = @(null))", &title);
    after("(::title)", "@(null)", &title);
    after("(::title | first)", "null", &title);
    after(
        "#(::title; n = $_)",
        "#(@(title; n);\n  %(null; 3))",
        &title,
    );
    after(".t(::title) | $.t", "@(null)", &title);
    after("[::title]", "", &title);
    after("%(k = :::type)", "%(k = @(null))", &told(":::type", "once"));
    after(
        "%(a = ::title; b = ::title)",
        "%(a = @(null); b = @(null))",
        &told("::title", "2 times"),
    );
    after(
        "%(c = $$_; d = $$_::title; e = $$_:path; f = _)",
        "%(c = null; d = null; e = null; f = %(topic = @(3); position = null))",
        "",
    );
    after("%(c = @@_)", "%(c = @(null))", "");
    after("%(c = @@_::title)", "%(c = @(null))", &title);
    after(
        "%(p = :path)",
        "%(p = @(null))",
        "warning NOT_A_RECORD (:path): 1 value read for the field is no record (a number 3) and answers null; a record still serialized as text is decoded before the read ('| decode(json) | :path'). Spell it another way: qua man NOT_A_RECORD",
    );
    after("%(t = (^::title))", "%(t = \"Epics\")", "");
    after("%(t = /books/1::title)", "%(t = \"Iliad\")", "");
    // each group's thread is a member
    held(
        &d,
        "/books/* @|{.::author} count @| %(t = ::title; n = sum)",
        "%(t = @(null; null); n = 3)",
        &told("::title", "2 times"),
    );
    // the neighbours a windowed push feeds its body
    held(
        &d,
        "/books/* @| count | .w@[-1..0](::title) | $.w",
        "@(null)",
        &title,
    );
    // members on nodes
    held(
        &d,
        "/books/* @| %(t = ::title)",
        "%(t = @(\"Iliad\"; \"Odyssey\"; \"Theogony\"))",
        "",
    );
    held(
        &d,
        "/books/* @| %(k = :::type)",
        "%(k = @(\"object\"; \"object\"; \"object\"))",
        "",
    );
    // after a head (it said the placeholder had no such property)
    held(
        &d,
        "= 3 @| %(t = ::title)",
        "%(t = @(null))",
        &told_at_head("::title"),
    );
    let _ = std::fs::remove_dir_all(&d);
}
