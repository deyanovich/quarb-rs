//! The walks of the query tree reach every place a read can stand
//! (the review of 2026-11-23, the syntax findings). A read written
//! in a value's brackets, `v[…]`, or after a branch's projection in
//! a union, `/a::tags[…] || /b::name`, was seen by no check of the
//! parse and by no analysis of the run; a fragment's parameter
//! inside a computed ordinal stayed a condition; a predicate
//! fragment after a pipe kept the reading of a step's bracket; the
//! template's fill skipped operands its own refusal lists.

use std::path::PathBuf;

const DATA: &str = r#"{"a": {"tags": ["x", "y", "z"], "n": 3, "name": "alpha"},
 "b": {"tags": ["p", "q"], "n": 5, "name": "beta"},
 "c": {"tags": [], "n": 7, "name": "gamma"}}"#;

fn data(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-treewalks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.json");
    std::fs::write(&file, DATA).unwrap();
    file
}

/// One run: the output's lines, or the diagnostics of a refusal.
fn run(file: &PathBuf, pre: &[&str], query: &str) -> Result<Vec<String>, String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(pre)
        .arg(query)
        .arg(file)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    match out.status.success() {
        true => Ok(String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()),
        false => Err(String::from_utf8_lossy(&out.stderr).to_string()),
    }
}

fn lines(file: &PathBuf, query: &str) -> Vec<String> {
    run(file, &[], query).unwrap_or_else(|e| panic!("{query}: {e}"))
}

fn refused(file: &PathBuf, query: &str) -> String {
    match run(file, &[], query) {
        Ok(out) => panic!("{query}: expected a refusal, got {out:?}"),
        Err(e) => e,
    }
}

/// The printed form of a query, which must read back.
fn expanded(file: &PathBuf, query: &str) -> String {
    run(file, &["--expand"], query)
        .unwrap_or_else(|e| panic!("{query}: {e}"))
        .join("\n")
}

/// A read of the context inside a value's brackets is seen: the
/// context is kept for it. No walk looked into the brackets, the
/// context was not kept, and `@_` there read null.
#[test]
fn the_context_is_kept_for_a_read_in_a_values_brackets() {
    let f = data("ctx");
    assert_eq!(
        lines(&f, "= @(1;2;3) | ... | @(1;5;9)[$_ > (@_ | sum)]"),
        ["@(9)", "@(9)", "@(9)"]
    );
    // a condition on the items reads the thread's node as before
    assert_eq!(
        lines(&f, "/* | @(1;5;9)[$_ > ::n]"),
        ["@(5; 9)", "@(9)", "@(9)"]
    );
}

/// The checks of the parse reach a value's brackets: a push that was
/// never made, a walk's fact with no quantifier around it, a written
/// list handed to the aggregation pipe, an environment that is not
/// mounted. Each was an answer, a warning, or a refusal of the run
/// under another kind.
#[test]
fn the_parses_checks_reach_a_values_brackets() {
    let f = data("checks");
    let e = refused(&f, "= @(1;2)[$.nope]");
    assert!(
        e.contains("SYNTAX") && e.contains("no push '.nope' before this point"),
        "{e}"
    );
    let e = refused(&f, "= @(1;2)[$iter]");
    assert!(
        e.contains("SYNTAX") && e.contains("'$iter' reads a quantifier around it"),
        "{e}"
    );
    let e = refused(&f, "= @(1;2)[(@(3;1;2) @| sort) = 1]");
    assert!(
        e.contains("SYNTAX") && e.contains("a list written there is one thread"),
        "{e}"
    );
    let e = refused(&f, "= @(1;2)[($_ | nosuch:cmd) = 1]");
    assert!(
        e.contains("UNSUPPORTED") && e.contains("environment 'nosuch' is not mounted"),
        "{e}"
    );
    // what is written rightly there still answers
    assert_eq!(lines(&f, "= @(1;5;9)[$_ > 2]"), ["@(5; 9)"]);
    assert_eq!(lines(&f, "= @(1;5;9) | .k(2) | $_[$.k]"), ["5"]);
}

/// What a branch reads after its projection is walked where a
/// union's branches differ and the reads stay on the branch: the
/// ordinals' check, the pushes' check and a fragment's substitution
/// reach it. `/a::tags[$ord]` alone is a parse error; beside a second
/// branch it answered, and a fragment's parameter there stayed a
/// parameter and reached the run.
#[test]
fn a_branchs_trailing_reads_are_walked() {
    let f = data("fields");
    assert_eq!(lines(&f, "/a::tags[2] || /b::name"), ["y", "beta"]);
    let alone = refused(&f, "/a::tags[$ord]");
    let e = refused(&f, "/a::tags[$ord] || /b::name");
    assert!(
        alone.contains("'$ord' reads a bracket's condition")
            && e.contains("'$ord' reads a bracket's condition"),
        "{alone}\n{e}"
    );
    let e = refused(&f, "/a::tags[$.nope] || /b::name");
    assert!(e.contains("no push '.nope' before this point"), "{e}");
    assert_eq!(
        lines(&f, "def &f($n): /a::tags[$n] || /b::name; &f(2)"),
        ["y", "beta"]
    );
}

/// A bound form stands wherever the written form would stand: a
/// fragment's parameter inside a computed ordinal is read as the
/// expression written there. `v[$n + 1]` bound to 1 kept every item
/// where `v[1 + 1]` is the second, and `/*[$THREAD + $n]` kept every
/// node where `/*[$THREAD + 1]` picks one.
#[test]
fn a_parameter_in_a_computed_position_is_a_position() {
    let f = data("bound");
    assert_eq!(
        lines(&f, "def &f($n): | @(10;20;30)[$n + 1]; ^ | &f(1)"),
        ["20"]
    );
    assert_eq!(
        lines(&f, "def &f($n): | .k(1) | @(10;20;30)[$.k + $n]; ^ | &f(1)"),
        ["20"]
    );
    assert_eq!(
        lines(&f, "def &f($n): /*[$THREAD + $n]:name; &f(1)"),
        lines(&f, "/*[$THREAD + 1]:name")
    );
    assert_eq!(lines(&f, "/*[$THREAD + 1]:name"), ["b"]);
    // a parameter alone, and one in a condition, as before
    assert_eq!(
        lines(&f, "def &f($n): | @(10;20;30)[$n]; ^ | &f(2)"),
        ["20"]
    );
    assert_eq!(
        lines(&f, "def &f($n): | @(10;20;30)[$_ > $n]; ^ | &f(15)"),
        ["@(20; 30)"]
    );
}

/// A predicate fragment after a pipe works as its expansion written
/// there (ruling 2026-11-22). Its body is read as a step's brackets,
/// where a number made of an ordinal word is a computed ordinal;
/// after a pipe the same text is a condition, and `[$THREAD]` alone
/// the refused tautology. The fragment kept every thread.
#[test]
fn a_predicate_fragment_after_a_pipe_is_its_expansion() {
    let f = data("fragment");
    let written = refused(&f, "/* @| [$THREAD] | :name");
    let bound = refused(&f, "def &k: [$THREAD]; /* @| &k | :name");
    assert!(
        written.contains("compares the bracket's own ordinal with itself")
            && bound.contains("compares the bracket's own ordinal with itself"),
        "{written}\n{bound}"
    );
    let written = refused(&f, "/* | [$THREAD] | :name");
    let bound = refused(&f, "def &k: [$THREAD]; /* | &k | :name");
    assert!(
        written.contains("compares the bracket's own ordinal with itself")
            && bound.contains("compares the bracket's own ordinal with itself"),
        "{written}\n{bound}"
    );
    // at a step the fragment is the step's bracket, as before
    assert_eq!(lines(&f, "def &k: [$THREAD]; /*&k:name"), ["a"]);
    assert_eq!(lines(&f, "def &k: [2]; /* @| &k | :name"), ["b"]);
    assert_eq!(lines(&f, "def &k: [::n > 3]; /* @| &k | :name"), ["b", "c"]);
}

/// The template's fill reaches every place an operand or a command
/// stands: a computed selection, where the retired piped ordinal
/// sends its reader, and a table's and a record array's cells. Each
/// was refused as standing "where the template is not filled".
#[test]
fn the_templates_fill_reaches_a_selection_and_a_tables_cells() {
    let f = data("fill");
    assert_eq!(
        lines(&f, "= @(4;5) | .n(2) | q($_ | ... @| [${$.n}])"),
        ["q($_ | ... @| [2])"]
    );
    assert_eq!(
        lines(&f, "= 3 | q(@%(@(a; b); %(${$_}; 2)))"),
        ["q((@%(@(a; b); %(3; 2))))"]
    );
    assert_eq!(
        lines(&f, "= 3 | q(#(@(a; b); %(${$_}; 2)))"),
        ["q((#(@(a; b); %(3; 2))))"]
    );
    assert_eq!(lines(&f, "= 3 | q(@(${$_}; 2))"), ["q(@(3; 2))"]);
}

/// `| %` is decided thread by thread: a thread that holds a plain
/// value is read as it is where no thread of the context stands on a
/// node. It passed untouched, by what a sibling thread held, where it
/// is refused.
#[test]
fn the_record_reading_is_decided_per_thread() {
    let f = data("perthread");
    let alone = refused(&f, "/*[..2] | ::n | %");
    let beside = refused(&f, "/*[..2] | ($THREAD = 1 ? $$_ : ::n) | %");
    assert!(
        alone.contains("%: the rows have no field names (a number among them)")
            && beside.contains("%: the rows have no field names (a number among them)"),
        "{alone}\n{beside}"
    );
    // a node and a record beside it are each read
    assert_eq!(
        lines(
            &f,
            "/*[..2] | ($THREAD = 1 ? $$_ : %(a = 1)) | % | keys | count"
        ),
        ["3", "1"]
    );
}

/// The printed form reads back: the parentheses the parser strips
/// are put back around a coalescence in a chain, in a bare condition
/// and in a value's brackets, and a name that is no bare word is
/// spelled as a key.
#[test]
fn the_printed_form_reads_back() {
    let f = data("printed");
    for q in [
        "= (1 < (null ?? 2) < 3)",
        "= ((1 ?? 2) < 2 < 3)",
        "/*[(::zz ?? ::n)]:name",
        "= @(1;2;3)[(1 ?? 2)]",
        r#"= @%(@("my col"; b); %(1; 2))"#,
        r#"/a | .x($$_) | $.x::"a b""#,
    ] {
        let printed = expanded(&f, q);
        assert_eq!(lines(&f, &printed), lines(&f, q), "{q} printed {printed}");
        assert_eq!(expanded(&f, &printed), printed, "{q}");
    }
    assert_eq!(
        expanded(&f, "= (1 < (null ?? 2) < 3)"),
        "= (1 < (null ?? 2) < 3)"
    );
}

/// Small texts of the review: the regex literal as it is written, a
/// character the language has no reading of, the switch's message
/// without its run of spaces, the piped bracket's pointer spelled as
/// the command is written.
#[test]
fn the_small_texts() {
    let f = data("texts");
    let e = refused(&f, "= 1 (/abc/)");
    assert!(e.contains("unexpected trailing input at '(/abc/)'"), "{e}");
    let e = refused(&f, "= 1 § 2");
    assert!(
        e.contains("SYNTAX") && e.contains("'§' is no character of the query language"),
        "{e}"
    );
    let e = refused(&f, "= (1 ?= 2)");
    assert!(
        e.contains("a switch needs at least one arm: '(x ?= k ? r : else)'"),
        "{e}"
    );
    let e = refused(&f, "/a | ::tags | %(a = 1) | [1]");
    assert!(e.contains("written without the pipe, '%(a = 1)[1]'"), "{e}");
    let e = refused(&f, "/a | ::name | s/a/b/ | [1]");
    assert!(e.contains("written without the pipe, 's/a/b/[1]'"), "{e}");
}
