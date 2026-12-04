//! The reads of a command's input context (`@_`, `@@_`, `#.`, `#_`;
//! spec: Context Accessors): what they answer, and that an item of
//! them is read without the whole being built again on every thread.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-ctxreads-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.json"),
        r#"{"books": [
 {"title": "Iliad", "pages": 683, "genre": "epic"},
 {"title": "Faust", "pages": 503, "genre": "drama"},
 {"title": "Anna Karenina", "pages": 474, "genre": "novel"},
 {"title": "Hamlet", "pages": 342, "genre": "drama"}
]}"#,
    )
    .unwrap();
    dir
}

/// One run of `qua` in `dir`: its output on one line, what it said
/// beside it, whether it answered.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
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

/// The answer of a run that answers and says nothing beside it.
fn quiet(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, "lib.json"]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

/// `$_` is `@_[$THREAD]`, `$$_` is `@@_[$THREAD]` and `$.x` is
/// `#.:x[$THREAD]` (the user's question of 2026-11-26): the item of
/// the context's list at the thread's own ordinal is the thread's.
#[test]
fn the_item_at_the_threads_ordinal_is_the_threads() {
    let d = dir("identity");
    for (own, of_the_context) in [
        ("/books/*::pages | ($_)", "/books/*::pages | (@_[$THREAD])"),
        ("/books/*::title | ($_)", "/books/*::title | (@_[$THREAD])"),
        (
            "/books/* | %(::title; ::pages) | ($_)",
            "/books/* | %(::title; ::pages) | (@_[$THREAD])",
        ),
        ("/books/* | ($$_)", "/books/* | (@@_[$THREAD])"),
        (
            "/books/*::pages | .x($_) | ($.x)",
            "/books/*::pages | .x($_) | (#.:x[$THREAD])",
        ),
        (
            "/books/*::pages | .x($_) | ($.x)",
            "/books/*::pages | .x($_) | (#.*:x[$THREAD])",
        ),
        (
            "/books/*::pages | ($_)",
            "/books/*::pages | (#_:topic[$THREAD])",
        ),
        // after a sort and a filter the ordinal is the new context's
        (
            "/books/*::pages @| sort @| [$_ > 400] | ($_)",
            "/books/*::pages @| sort @| [$_ > 400] | (@_[$THREAD])",
        ),
    ] {
        assert_eq!(
            quiet(&d, own),
            quiet(&d, of_the_context),
            "{of_the_context}"
        );
    }
    assert_eq!(
        quiet(&d, "/books/*::pages @| [$_ != @_[$THREAD]] @| count"),
        "0"
    );
    // the neighbours, null past either end
    assert_eq!(
        quiet(&d, "/books/*::pages | (@_[$THREAD - 1])"),
        "null 683 503 474"
    );
    assert_eq!(
        quiet(
            &d,
            "/books/* | .p(::pages) | %(::title; next = #.:p[$THREAD + 1])"
        ),
        r#"%(title = "Iliad"; next = 503) %(title = "Faust"; next = 474) %(title = "Anna Karenina"; next = 342) %(title = "Hamlet"; next = null)"#
    );
}

/// The lists and the tables whole answer as they did, every thread
/// the same: the snapshot is one for the command.
#[test]
fn the_whole_context_reads_alike_on_every_thread() {
    let d = dir("whole");
    assert_eq!(
        quiet(&d, "/books/*::pages @| [..2] | (@_)"),
        "@(683; 503) @(683; 503)"
    );
    assert_eq!(
        quiet(&d, "/books/*::pages | ($_ * 100 div sum(@_) | round)"),
        "34 25 24 17"
    );
    assert_eq!(quiet(&d, "/books/* | (@@_ | count)"), "4 4 4 4");
    assert_eq!(
        quiet(&d, "/books/*::pages @| [..2] | .x($_) | (#.)"),
        // (a table prints a row a line: the lines joined here)
        "#(@(x);   %(683);   %(503)) #(@(x);   %(683);   %(503))"
    );
    // a filter that reads the context while it shrinks it reads its
    // input, and the command after it the filtered one
    assert_eq!(
        quiet(&d, "/books/*::pages @| [$_ > mean(@_)] | (@_ | count)"),
        "2 2"
    );
    // a fold's members are a context of their own
    assert_eq!(
        quiet(
            &d,
            "/books/* | .g(::genre) | ::pages @|{.g} (@_ | count) @| sum"
        ),
        "4"
    );
    // a column the table lacks, and a table that is refused, are told
    // at the read as they were
    let (_, said, ran) = qua(
        &d,
        &["/books/*::pages | .x($_) | (#.:nosuch[1])", "lib.json"],
    );
    assert!(!ran);
    assert_eq!(
        said,
        "error REFUSED (query): refused: no column 'nosuch' (the columns: x)"
    );
    let (_, said, ran) = qua(&d, &["/books/*::pages | .x(@(1; 2)) | (#.:x)", "lib.json"]);
    assert!(!ran);
    assert_eq!(
        said,
        "error REFUSED (query): refused: '#.' holds a list under 'x': a table cell is flat \
         (read the regula with '$.x' instead)"
    );
}

/// An item of a list of the context has the item's own origins, those
/// `$_`, `$$_` and `$.x` have on the thread it is read from (spec:
/// Provenance of a Value, "a record keeps one part per field and a
/// list one per item"). The item answered with every peer's origins,
/// so `(@_[$THREAD]):%origin` was the first thread's on every thread,
/// and a column's item with none. What is not one ordinal notes the
/// whole, as it did.
#[test]
fn an_item_of_the_context_has_its_own_origins() {
    let d = dir("origins");
    let ids = |read: &str| quiet(&d, &format!("{read} | $_:@origin:id"));
    // the nodes the four threads were read from
    assert_eq!(quiet(&d, "/books/*::pages | $_:%origin:id"), "2 6 10 14");
    for (read, origins) in [
        // the topics
        ("/books/*::pages | (@_[$THREAD])", "@(2) @(6) @(10) @(14)"),
        ("/books/*::pages | (@_[1])", "@(2) @(2) @(2) @(2)"),
        ("/books/*::pages | (@_[-1])", "@(14) @(14) @(14) @(14)"),
        // the thread before this one; none before the first
        ("/books/*::pages | (@_[$THREAD - 1])", "@() @(2) @(6) @(10)"),
        (
            "/books/*::pages | (#_:topic[$THREAD])",
            "@(2) @(6) @(10) @(14)",
        ),
        // the nodes, and a read through the one picked
        ("/books/* | (@@_[$THREAD])", "@(2) @(6) @(10) @(14)"),
        (
            "/books/* | (@@_[$THREAD + 1]::title)",
            "@(6) @(10) @(14) @()",
        ),
        (
            "/books/*::pages | (#_:position[$THREAD])",
            "@(2) @(6) @(10) @(14)",
        ),
        // a regula's column: what `$.x` reads back on that thread
        (
            "/books/*::pages | .x($_) | (#.:x[$THREAD])",
            "@(2) @(6) @(10) @(14)",
        ),
        (
            "/books/*::pages | .x($_) | (#.*:x[1])",
            "@(2) @(2) @(2) @(2)",
        ),
        ("/books/* | .B | (##.:B[$THREAD])", "@(2) @(6) @(10) @(14)"),
        // two items in one expression: each its own, in the order read
        (
            "/books/*::pages | (@_[$THREAD] + @_[1])",
            "@(2) @(6; 2) @(10; 2) @(14; 2)",
        ),
        // the whole, a slice and a condition: every peer's, as before
        ("/books/*::pages @| [..2] | (@_)", "@(2; 6) @(2; 6)"),
        (
            "/books/*::pages | (@_[2..3])",
            "@(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14)",
        ),
        (
            "/books/*::pages | (@_[$_ > 500])",
            "@(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14)",
        ),
    ] {
        assert_eq!(ids(read), origins, "{read}");
    }
    // the first origin is the item's, on every thread its own
    assert_eq!(
        quiet(&d, "/books/*::pages | (@_[$THREAD]) | $_:%origin:id"),
        "2 6 10 14"
    );
    // the item's origins stand before those its ordinal was read from
    assert_eq!(
        quiet(
            &d,
            "/books/* | .k(::pages div 200) | ::title | (@_[$.k]) | $_:@origin"
        ),
        "@(%(id = 2; command = 1)) @(%(id = 6; command = 1)) @(%(id = 10; command = 1)) \
         @(%(id = 14; command = 1))"
    );
}

/// A reduction of the whole context that reads nothing of the thread
/// is one value for the command, in either form and under a
/// projection (`Peers::reduction`); what reads the thread, and a
/// draw, is the thread's as before.
#[test]
fn a_reduction_of_the_whole_context_is_the_commands() {
    let d = dir("reductions");
    for (query, answer) in [
        ("/books/*::pages | (sum(@_))", "2002 2002 2002 2002"),
        ("/books/*::pages | (@_ | count)", "4 4 4 4"),
        (
            "/books/*::pages | ($_ * 100 div sum(@_) | round)",
            "34 25 24 17",
        ),
        ("/books/* | (mean(@@_::pages))", "500.5 500.5 500.5 500.5"),
        (
            "/books/* | ((::pages div sum(@@_::pages)) * 100 | round)",
            "34 25 24 17",
        ),
        (
            "/books/*::pages | .x($_) | (max(#.:x) - min(#.:x))",
            "341 341 341 341",
        ),
        // twice in one record, and beside a read of the thread
        (
            "/books/*::pages @| [..2] | %(v = $_; n = (@_ | count); of = sum(@_))",
            "%(v = 683; n = 2; of = 1186) %(v = 503; n = 2; of = 1186)",
        ),
        // the context a filter leaves, and a fold's members
        (
            "/books/*::pages @| [$_ > mean(@_)] | (sum(@_))",
            "1186 1186",
        ),
        (
            "/books/* | .g(::genre) | ::pages @|{.g} (sum(@_))",
            "683 845 474",
        ),
        // an option that reads the thread is the thread's
        (
            "/books/* | .w(::pages mod 10) | ::pages | (sum(@_; --of=$_ * $.w))",
            "6006 6006 8008 4004",
        ),
    ] {
        assert_eq!(quiet(&d, query), answer, "{query}");
    }
    // its origins are every peer's, on every thread, as they were
    assert_eq!(
        quiet(&d, "/books/*::pages | (sum(@_)) | $_:@origin:id"),
        "@(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14) @(2; 6; 10; 14)"
    );
    // one evaluation for the command tells what one evaluation tells:
    // the context holds one list, and `sum` skips one, as `@| sum`
    // says it (it said "3 values are lists", one for each thread
    // that reduced); beside a read of the thread too
    for query in [
        "= @(1; @(2; 3); 4) | ... | (sum(@_))",
        "= @(1; @(2; 3); 4) | ... | ($_ + sum(@_))",
        "= @(1; @(2; 3); 4) | ... @| sum",
    ] {
        let (_, said, ran) = qua(&d, &[query]);
        assert!(ran, "{query}: {said}");
        assert!(
            said.starts_with(
                "warning LISTS_SKIPPED (pipeline): sum: 1 value is a list (@(2; 3)) and was \
                 skipped beside the numbers"
            ),
            "{query}: {said}"
        );
    }
    // beside another read the origins are as an evaluation there
    // notes them: the thread's own node first, then the peers'
    assert_eq!(
        quiet(
            &d,
            "/books/* @| [2..3] | (::pages + sum(@@_::pages)) | $_:@origin:id"
        ),
        "@(6; 10) @(10; 6)"
    );
    // a share of the total over 30,000 threads: the reduction once,
    // where it was done on every thread (13 s over 16,000 in the
    // release build)
    for query in [
        "= 1..30000 | ($_ * 100 div sum(@_)) @| count",
        "= 1..30000 | (@_ | count) @| count",
        "= 1..30000 | (@@_ | count) @| count",
    ] {
        let started = std::time::Instant::now();
        let (out, err, ran) = qua(&d, &[query]);
        assert!(ran, "{query}: {err}");
        assert_eq!(out, "30000", "{query}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "{query}: {:?}",
            started.elapsed()
        );
    }
}

/// In a predicate the context accessors read as the topic reads
/// there (the user's ruling of 2026-11-26, "It should mirror $_
/// behavior"): in the predicate of a path that stands inside a
/// command, that command's input context, the peers of the thread
/// whose topic `$_` is there; on the main path no context exists,
/// and they read null, as `$_` does. (They read null in every
/// predicate: the first three were refused, "null has no index", and
/// the fourth answered "Anna Karenina".)
#[test]
fn in_a_predicate_the_context_accessors_read_as_the_topic_does() {
    let d = dir("predicate");
    for (query, answer) in [
        // a record's field, a push's body, a filter's condition
        (
            "/books/*::pages @| [..2] | %(a = $_; t = (^/books/*[::pages = @_[$THREAD]]::title))",
            r#"%(a = 683; t = "Iliad") %(a = 503; t = "Faust")"#,
        ),
        (
            "/books/*::pages @| [..2] | .t(^/books/*[::pages = @_[$THREAD]]::title) | %.",
            r#"%(t = "Iliad") %(t = "Faust")"#,
        ),
        (
            "/books/*::pages @| [^/books/*[::pages = @_[$THREAD]]] @| count",
            "4",
        ),
        // the list is there, so it is not null
        (
            r#"/books/*::pages @| [..2] | (^/books/*[::title = "Anna Karenina"][@_ = null]::title)"#,
            "null null",
        ),
        // as `$_` reads the thread's topic in the same place
        (
            "/books/*::pages @| [..2] | (^/books/*[::pages = $_]::title)",
            "Iliad Faust",
        ),
        // the thread beside this one, a regula's column, a reduction
        (
            "/books/*::pages | (^/books/*[::pages = @_[$THREAD + 1]]::title)",
            "Faust Anna Karenina Hamlet null",
        ),
        (
            "/books/* | .p(::pages) | (^/books/*[::pages = #.:p[$THREAD]]::title)",
            "Iliad Faust Anna Karenina Hamlet",
        ),
        (
            "/books/*::pages @| [..2] | (^/books/*[::pages > mean(@_)]::title @| count)",
            "1 1",
        ),
        // the main path: no context yet
        ("/books/*[@_ = null]::title @| count", "4"),
        ("/books/*[(#_) = null]::title @| count", "4"),
    ] {
        assert_eq!(quiet(&d, query), answer, "{query}");
    }
}

/// An item of the context is read without the context being built
/// again on every thread. (`| (@_[$THREAD])` over 16,000 threads took
/// 9 s and `#.:x[$THREAD]` 54 s in the release build, the square of
/// the context; 30,000 threads here answer in a fraction of a second,
/// and would not in minutes. The bound is two orders wide of that,
/// for a loaded machine.)
#[test]
fn an_item_of_the_context_is_one_lookup() {
    let d = dir("lookup");
    for query in [
        "= 1..30000 | (@_[$THREAD]) @| count",
        "= 1..30000 | (@_[$THREAD - 1]) @| count",
        "= 1..30000 | .x($_) | (#.:x[$THREAD]) @| count",
        "= 1..30000 @| [$_ = @_[$THREAD]] @| count",
    ] {
        let started = std::time::Instant::now();
        let (out, err, ran) = qua(&d, &[query]);
        assert!(ran, "{query}: {err}");
        assert_eq!(out, "30000", "{query}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "{query}: {:?}",
            started.elapsed()
        );
    }
}
