//! Brackets of ordinals (spec: Ordinal Predicates), the rulings of
//! 2026-11-24, held on the `qua` program in the four brackets that
//! pick: at a step, after `@|`, under `$|`, on a value.
//!
//! A list or a range of ordinals answers each of its numbers in
//! turn, in the order written, as often as written; a number that
//! names nothing answers nothing; the open forms name a side. In
//! his words: "The selector should respect the order of ordinals:
//! $_[3;1] should return @($_[3]; $_[1]). Same for ranges"; "the
//! stride in brackets is a gap, this should be implemented
//! correctly"; "1. yes to open forms; 2. agreed, no nulls. 3. respect
//! duplicates just like any other [a; b; c] - [1; 1] should return a
//! list of two".

use std::path::PathBuf;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-ordinals-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.json");
    std::fs::write(
        &file,
        r#"{"rows": [
            {"n": 1, "v": [10, 20, 30, 40]},
            {"n": 2, "v": [60, 70, 80, 90]},
            {"n": 3, "v": [1, 2, 3, 4]},
            {"n": 4, "v": []},
            {"n": 5, "v": [7]}]}"#,
    )
    .unwrap();
    file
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

/// Whether the run answered, its output's lines, its diagnostics.
fn qua(q: &str, file: &str) -> (bool, Vec<String>, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(&[q, file]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The answer of a query that answers with nothing said beside it.
fn answer(q: &str, file: &str) -> Vec<String> {
    let (ok, out, err) = qua(q, file);
    assert!(ok, "{q}: {err}");
    assert_eq!(err, "", "{q}");
    out
}

/// The answer as one line, where it is one value.
fn one(q: &str, file: &str) -> String {
    answer(q, file).join(" ")
}

/// The diagnostics of a query that is refused.
fn refused(q: &str, file: &str) -> String {
    let (ok, out, err) = qua(q, file);
    assert!(!ok, "{q}: expected a refusal, got {out:?}");
    err
}

/// The order written, and a repeat as often as written, on a value
/// and under the map pipe. A list answered in the value's
/// order, each ordinal once.
#[test]
fn a_list_answers_in_the_order_written_as_often_as_written() {
    let f = fixture("list");
    let f = f.to_str().unwrap();
    let v = "/rows/1::v";
    for (bracket, list) in [
        ("[3; 1]", "@(30; 10)"),
        ("[1; 1]", "@(10; 10)"),
        ("[1; 9]", "@(10)"),
        ("[1; 3..4; 1]", "@(10; 30; 40; 10)"),
        // a list held by an expression, the same
        ("[@(3; 1)]", "@(30; 10)"),
        ("[@(1..2; 2)]", "@(10; 20; 20)"),
    ] {
        assert_eq!(one(&format!("{v} | $_{bracket}"), f), list, "v{bracket}");
        assert_eq!(one(&format!("{v} $| {bracket}"), f), list, "$| {bracket}");
    }
    // one ordinal that names nothing is null on a value
    assert_eq!(one(&format!("{v} | $_[0]"), f), "null");
    assert_eq!(one(&format!("{v} | $_[9]"), f), "null");
}

/// A closed range is the numbers it lists, toward its second bound
/// and across zero, each looked up as one ordinal ("A range is the
/// numbers it lists"). It was a slice between two places: `[3..1]`
/// was empty, and `[2..-2]` the second through the one before the
/// last.
#[test]
fn a_closed_range_is_the_numbers_it_lists() {
    let f = fixture("closed");
    let f = f.to_str().unwrap();
    let v = "/rows/1::v";
    for (bracket, list) in [
        ("[1..3]", "@(10; 20; 30)"),
        ("[3..1]", "@(30; 20; 10)"),
        // 2, 1, nothing for the zero, -1, -2
        ("[2..-2]", "@(20; 10; 40; 30)"),
        // the numbers past the list name nothing
        ("[2..9]", "@(20; 30; 40)"),
        ("[9..3]", "@(40; 30)"),
        // a range far longer than the list costs the list
        ("[2..1000000000000]", "@(20; 30; 40)"),
        ("[-1000000000000..2]", "@(10; 20; 30; 40; 10; 20)"),
    ] {
        assert_eq!(one(&format!("{v} | $_{bracket}"), f), list, "v{bracket}");
        assert_eq!(one(&format!("{v} $| {bracket}"), f), list, "$| {bracket}");
    }
    // a range between two sides names an item twice where the list
    // is shorter than the range is long
    assert_eq!(one("= @(10; 20; 30) | $_[2..-2]", f), "@(20; 10; 30; 20)");
}

/// The open forms name a side and not a number, in the candidates'
/// order: unchanged by the rulings.
#[test]
fn an_open_range_names_a_side() {
    let f = fixture("open");
    let f = f.to_str().unwrap();
    let v = "/rows/1::v";
    for (bracket, list) in [
        ("[2..]", "@(20; 30; 40)"),
        ("[..2]", "@(10; 20)"),
        ("[..-2]", "@(10; 20; 30)"),
        ("[-3..]", "@(20; 30; 40)"),
        ("[..0]", "@()"),
        ("[9..]", "@()"),
        ("[..]", "@(10; 20; 30; 40)"),
    ] {
        assert_eq!(one(&format!("{v} | $_{bracket}"), f), list, "v{bracket}");
    }
    // "the second through the last" is the open form; with the one
    // before the last, the chain
    assert_eq!(one(&format!("{v} | $_[2..][..-2]"), f), "@(20; 30)");
    assert_eq!(answer("/rows/*[2..][..-2]::n", f), ["2", "3", "4"]);
}

/// The stride in brackets, in every bracket: the range value's own
/// rule, a stride that points away from the second bound listing
/// nothing. On a value it did not parse, and at a step it was a truth
/// test that kept everything.
#[test]
fn a_range_in_brackets_takes_a_stride() {
    let f = fixture("stride");
    let f = f.to_str().unwrap();
    let v = "/rows/1::v";
    for (bracket, list) in [
        ("[1..4..2]", "@(10; 30)"),
        ("[4..1..-2]", "@(40; 20)"),
        ("[1..4..-2]", "@()"),
        ("[4..1..2]", "@()"),
        ("[1; 4..1..-3]", "@(10; 40; 10)"),
    ] {
        assert_eq!(one(&format!("{v} | $_{bracket}"), f), list, "v{bracket}");
        assert_eq!(one(&format!("{v} $| {bracket}"), f), list, "$| {bracket}");
    }
    assert_eq!(answer("/rows/*[1..5..2]::n", f), ["1", "3", "5"]);
    assert_eq!(answer("/rows/*[5..1..-2]::n", f), ["5", "3", "1"]);
    assert_eq!(answer("/rows/* @| [5..1..-2] | ::n", f), ["5", "3", "1"]);
    // what a stride is not
    let e = refused(&format!("{v} | $_[1..4..0]"), f);
    assert!(e.contains("'1..4..0': a range's stride is not zero"), "{e}");
    let e = refused("/rows/*[1....2]::n", f);
    assert!(
        e.contains("'1....2': a stride stands after two bounds, '1..9..2'"),
        "{e}"
    );
}

/// The same rules among nodes and among threads. At a step a node
/// named twice arrives twice at one node, and the step's own merge
/// makes the arrivals one ("forget my thread overgeneralization":
/// no exception to the merge); after `@|` two threads alike stay two.
#[test]
fn nodes_and_threads_answer_as_values_do() {
    let f = fixture("threads");
    let f = f.to_str().unwrap();
    assert_eq!(answer("/rows/*[3; 1]::n", f), ["3", "1"]);
    assert_eq!(answer("/rows/*[3..1]::n", f), ["3", "2", "1"]);
    assert_eq!(answer("/rows/*[2..-2]::n", f), ["2", "1", "5", "4"]);
    assert_eq!(answer("/rows/*[1; 1]::n", f), ["1"]);
    assert_eq!(answer("/rows/*[1; 1] @| count", f), ["1"]);
    assert_eq!(answer("/rows/* @| [3; 1] | ::n", f), ["3", "1"]);
    assert_eq!(answer("/rows/* @| [3..1] | ::n", f), ["3", "2", "1"]);
    assert_eq!(answer("/rows/* @| [1; 1] | ::n", f), ["1", "1"]);
    assert_eq!(answer("/rows/* @| [1; 1] @| count", f), ["2"]);
    // inside parentheses, the threads of each entering thread
    assert_eq!(
        answer("/rows/* | (/v/* @| [3; 1] | ::)", f),
        ["30", "10", "80", "60", "3", "1", "null", "7"]
    );
    // a predicate before the range cuts the list the range reads
    assert_eq!(answer("/rows/*[::n > 1][2..1]::n", f), ["3", "2"]);
}

/// A computed bound stands in parentheses, in the closed and the open
/// forms; a range is read by its bounds, an ordinal word among them;
/// a whole float is its integer and a fraction is refused. The open
/// forms did not parse, and a range with an ordinal word for a bound
/// was a truth test.
#[test]
fn a_computed_bound_stands_in_parentheses() {
    let f = fixture("computed");
    let f = f.to_str().unwrap();
    let v = "/rows/1::v";
    for (bracket, list) in [
        ("[..($.k)]", "@(10; 20)"),
        ("[($.k)..]", "@(20; 30; 40)"),
        ("[($.k + 1)..1]", "@(30; 20; 10)"),
        ("[1..($.k + 1)..2]", "@(10; 30)"),
        ("[1..($.k)]", "@(10; 20)"),
    ] {
        assert_eq!(
            one(&format!("{v} | .k(2) | $_{bracket}"), f),
            list,
            "v{bracket}"
        );
    }
    assert_eq!(answer("/rows/*[..(1 + 1)]::n", f), ["1", "2"]);
    assert_eq!(answer("/rows/*[(2 + 2)..]::n", f), ["4", "5"]);
    assert_eq!(answer("/rows/* @| [..(1 + 1)] | ::n", f), ["1", "2"]);
    assert_eq!(
        answer("/rows/* | .k(2) @| [($.k)..] | ::n", f),
        ["2", "3", "4", "5"]
    );
    // an ordinal word of what stands around the brackets: the k-th
    // thread takes its first k nodes
    assert_eq!(
        answer("/rows/*/v/*[1..($THREAD)]::", f),
        ["10", "60", "70", "1", "2", "3", "7"]
    );
    assert_eq!(
        answer("/rows/* | (/v/* @| [1..($THREAD)] | ::)", f),
        ["10", "60", "70", "1", "2", "3", "null", "7"]
    );
    // a whole float is its integer, written and computed, and in the
    // range value itself
    assert_eq!(one(&format!("{v} | $_[1..3.0]"), f), "@(10; 20; 30)");
    assert_eq!(
        one(&format!("{v} | .k(2.0) | $_[1..($.k)]"), f),
        "@(10; 20)"
    );
    assert_eq!(answer("= 1..(3.0)", f), ["1", "2", "3"]);
    let e = refused(&format!("{v} | $_[1..2.5]"), f);
    assert!(
        e.contains("'1..2.5': a range's bound is a whole number, and 2.5 is not"),
        "{e}"
    );
    let e = refused(&format!("{v} | .k(2.5) | $_[1..($.k)]"), f);
    assert!(
        e.contains("a range's end is a whole number, and 2.5 is not"),
        "{e}"
    );
    let e = refused("= 1..(2.5)", f);
    assert!(
        e.contains("a range's end is a whole number, and 2.5 is not"),
        "{e}"
    );
    // a bare computed bound is refused with its parentheses
    for q in [
        format!("{v} | .k(2) | $_[..$.k]"),
        "/rows/*[..$.n]::n".to_string(),
    ] {
        let e = refused(&q, f);
        assert!(
            e.contains(
                "a range's computed bound stands in parentheses: '[..($.n)]', '[1..($.n)]', \
                 '[($.n)..]'"
            ),
            "{q}: {e}"
        );
    }
}

/// A range is read once, before its candidates. One whose bound is
/// read on each candidate was taken for a value and judged by its
/// truth, a list that is never empty: the brackets kept everything.
/// It is refused, the brackets' own ordinal by its name.
#[test]
fn a_range_read_on_each_candidate_is_refused() {
    let f = fixture("candidate");
    let f = f.to_str().unwrap();
    for (q, word) in [
        ("/rows/*[1..($ord)]::n", "$ord"),
        ("/rows/* @| [1..($THREAD)] | ::n", "$THREAD"),
        ("/rows/* | (/v/* @| [1..($thread)] | ::)", "$thread"),
    ] {
        let e = refused(q, f);
        assert!(
            e.contains("a range in brackets is read once, before its candidates, and")
                && e.contains(&format!(
                    "'{word}' is these brackets' own ordinal, one for each candidate"
                ))
                && e.contains(&format!("'[{word} >= 2]'")),
            "{q}: {e}"
        );
    }
    for q in [
        "/rows/*[1..(::n)]::n",
        "/rows/* @| [1..(::n)] | ::n",
        "/rows/1::v | $_[1..(::n)]",
        "/rows/1::v | $_[..(::n)]",
    ] {
        let e = refused(q, f);
        assert!(
            e.contains("never a read of a node or the topic")
                && e.contains("'.n(::n)', then '[1..($.n)]'"),
            "{q}: {e}"
        );
    }
}

/// A record's fields and a table's columns answer in the order
/// written, and a name stands once in either: a field or a column
/// named twice is refused by name, as a header that names a column
/// twice is. A table's rows repeat as written.
#[test]
fn fields_and_columns_follow_the_order_and_stand_once() {
    let f = fixture("names");
    let f = f.to_str().unwrap();
    let r = "= %(a = 1; b = 2; c = 3)";
    assert_eq!(one(&format!("{r} | $_[3..1]"), f), "%(c = 3; b = 2; a = 1)");
    assert_eq!(one(&format!("{r} | $_[2..]"), f), "%(b = 2; c = 3)");
    assert_eq!(
        one(&format!("{r} | $_[3; 1; 2]"), f),
        "%(c = 3; a = 1; b = 2)"
    );
    for q in [format!("{r} | $_[1; 2; 1]"), format!("{r} | $_[2..-2]")] {
        let e = refused(&q, f);
        assert!(
            e.contains("twice: every field has a name of its own"),
            "{q}: {e}"
        );
    }
    let t = "/rows/* | %(::n; k = ::n * 2) @| #";
    assert_eq!(one(&format!("{t} | $_[2; 2..1]"), f), "%(k = 4; n = 2)");
    assert_eq!(one(&format!("{t} | $_[@(2; 2); 1]"), f), "@(2; 2)");
    let e = refused(&format!("{t} | $_[2; @(1; 1)]"), f);
    assert!(
        e.contains("the index names the column 'n' twice: every column has a name of its own"),
        "{e}"
    );
}

/// The same rulings on a table, coordinate by coordinate (his
/// question of 2026-11-24: "But what about tables? Do any of the
/// rulings we reached today apply to tables?"): the rows answer as a
/// list's items do, the columns in the order written, each once. On
/// a table the semicolon parts the two coordinates, so a list of
/// rows is a list value, `t[@(3; 1)]`.
#[test]
fn a_tables_coordinates_follow_the_rulings() {
    let f = fixture("table");
    let f = f.to_str().unwrap();
    let t = "= #(@(a; b; c); %(1; 2; 3); %(4; 5; 6); %(7; 8; 9))";
    let (r1, r2, r3) = ("%(1; 2; 3)", "%(4; 5; 6)", "%(7; 8; 9)");
    let table = |header: &str, rows: &[&str]| {
        let mut text = format!("#(@({header})");
        for r in rows {
            text.push_str(&format!(";\n  {r}"));
        }
        text + ")"
    };
    let lines = |q: &str| answer(q, f).join("\n");
    for (bracket, rows) in [
        ("[3..1]", vec![r3, r2, r1]),
        ("[@(3; 1)]", vec![r3, r1]),
        ("[@(1; 1)]", vec![r1, r1]),
        ("[@(2.0; 1)]", vec![r2, r1]),
        ("[2..-1]", vec![r2, r1, r3]),
        ("[1..3..2]", vec![r1, r3]),
        ("[..(1 + 1)]", vec![r1, r2]),
        ("[$ord = 2]", vec![r2]),
    ] {
        assert_eq!(
            lines(&format!("{t} | $_{bracket}")),
            table("a; b; c", &rows),
            "t{bracket}"
        );
    }
    // one row is the row: a number alone, whatever its type
    for bracket in ["[2]", "[2.0]"] {
        assert_eq!(
            lines(&format!("{t} | $_{bracket}")),
            "%(a = 4; b = 5; c = 6)",
            "t{bracket}"
        );
    }
    // a single lookup that names nothing is null; two coordinates
    // are the cell
    assert_eq!(lines(&format!("{t} | $_[9]")), "null");
    assert_eq!(lines(&format!("{t} | $_[0]")), "null");
    assert_eq!(lines(&format!("{t} | $_[1; 1]")), "1");
    assert_eq!(lines(&format!("{t} | $_[2; \"c\"]")), "6");
    // the columns in the order written
    assert_eq!(
        lines(&format!("{t} | $_[1..2; 3..2]")),
        table("c; b", &["%(3; 2)", "%(6; 5)"])
    );
    assert_eq!(
        lines(&format!("{t} | $_[1..3; @(3; 1)]")),
        table("c; a", &["%(3; 1)", "%(6; 4)", "%(9; 7)"])
    );
    assert_eq!(
        lines(&format!("{t} | $_[1..3; @(1; 3.0)]")),
        table("a; c", &["%(1; 3)", "%(4; 6)", "%(7; 9)"])
    );
    assert_eq!(lines(&format!("{t} | $_[3..1; 2]")), "@(8; 5; 2)");
    assert_eq!(
        lines(&format!("{t} | $_[2; 3..1]")),
        "%(c = 6; b = 5; a = 4)"
    );
    assert_eq!(lines(&format!("{t} | $_[2; 1..3..2]")), "%(a = 4; c = 6)");
    // a column named twice
    let e = refused(&format!("{t} | $_[1..3; @(1; 1)]"), f);
    assert!(
        e.contains("the index names the column 'a' twice: every column has a name of its own"),
        "{e}"
    );
    // the ordinal's own warning, on rows
    let (ok, out, err) = qua(&format!("{t} | $_[$ord = -1]"), f);
    assert!(ok, "{err}");
    assert_eq!(out, ["#(@(a; b; c))"]);
    assert!(
        err.contains("warning ORDINAL_BELOW_ONE ($ord = -1)"),
        "{err}"
    );
}

/// An ordinal word compared for equality with zero or a negative
/// number warns (ruling 2026-11-24: "I would at least give a
/// diagnostics warning for negative values or zero in [$ord = -1] as
/// it going to lead to misuse ($ord can never be negative or zero)";
/// "a warning pointing to [-1] as the form that counts from the
/// end"). The answer is unchanged: the comparison holds for nothing.
/// It is told for a number written in the query alone.
#[test]
fn an_ordinal_compared_with_a_number_below_one_warns() {
    let f = fixture("below");
    let f = f.to_str().unwrap();
    for (q, written, tail) in [
        (
            "/rows/*/v/*[$ord = -1]::",
            "$ord = -1",
            "'[-1]' counts from the end",
        ),
        (
            "/rows/*/v/*[-1 = $ord]::",
            "-1 = $ord",
            "'[-1]' counts from the end",
        ),
        ("/rows/*/v/*[$ord = 0]::", "$ord = 0", "the first is 1"),
        (
            "/rows/*/v/* @| [$THREAD = 0] | ::",
            "$THREAD = 0",
            "the first is 1",
        ),
    ] {
        let (ok, out, err) = qua(q, f);
        assert!(ok, "{q}: {err}");
        assert_eq!(out, Vec::<String>::new(), "{q}");
        assert_eq!(
            err.matches("warning ORDINAL_BELOW_ONE").count(),
            1,
            "{q}: {err}"
        );
        assert!(
            err.contains(&format!(
                "warning ORDINAL_BELOW_ONE ({written}): an ordinal counts from one, so \
                 '{written}' holds for nothing; {tail}"
            )),
            "{q}: {err}"
        );
    }
    // a comparison that is no equality, a fraction and a number
    // from one on say nothing; nor does a number the author did not
    // write, one held in a register, computed, or read from the data
    // (ruling 2026-11-24: "ok, sounds good (literal only)"): the
    // warning said "holds for nothing" of `[$ord = ::n]` when one
    // node's `n` was zero and three others matched
    for q in [
        "/rows/*/v/*[$ord != -1] @| count",
        "/rows/*/v/*[$ord = 1.5]::",
        "/rows/*/v/*[$ord = 2]::",
        "/rows/*/v/*[$ord > 0] @| count",
        "/rows/* | .k(-2) | /v/*[$ord = $.k]::",
        "/rows/*/v/*[$ord = 1 - 1]::",
        "/rows/*/v/*[$ord = $_ - $_]::",
    ] {
        let (ok, _, err) = qua(q, f);
        assert!(ok && err.is_empty(), "{q}: {err}");
    }
}

/// A bracket picks by ordinal by the VALUE of its content, where
/// the content reads nothing of what the bracket judges (the user's
/// ruling of 2026-12-21, IM50, on his ruling of 2026-11-24: "no
/// number is a truth test there"; spec: the step's brackets and
/// Indexing a Value). Such a content is read once, and a number or a
/// list of numbers picks, in whatever form it is written: a lone
/// regula, arithmetic, a regula's field, a null default, a
/// conditional. A null default and a conditional were judged for
/// their truth on every item, so a 2 kept everything, and arithmetic
/// over a regula's field or over a null default was refused as
/// arithmetic on what the brackets judge.
#[test]
fn a_bracket_picks_by_the_value_of_what_reads_no_item() {
    let file = fixture("by-value");
    let f = file.to_str().unwrap();
    for (query, picked) in [
        // as before: a lone regula, arithmetic over one
        ("= @(10;20;30;40) | .k(3) | $_[$.k]", "30"),
        ("= @(10;20;30;40) | .k(3) | $_[$.k + 1]", "40"),
        // a null default, either way it falls
        ("= @(10;20;30;40) | .k(3) | $_[$.k ?? 2]", "30"),
        ("= @(10;20;30;40) | .k(null) | $_[$.k ?? 2]", "20"),
        // a conditional, of literals and of a regula
        ("= @(10;20;30;40) | $_[(1 = 1 ? 2 : 3)]", "20"),
        ("= @(10;20;30;40) | .n(5) | $_[($.n > 3 ? 1 : 2)]", "10"),
        // arithmetic over a regula's field and over a null default
        ("= @(10;20;30;40) | .a(%(n = 2)) | $_[$.a:n + 1]", "30"),
        ("= @(10;20;30;40) | .k(3) | $_[($.k ?? 2) + 0]", "30"),
        // the same at a step
        ("/rows/*[1 + 1]::n", "2"),
        ("/rows/*[(1 = 1 ? 2 : 3)]::n", "2"),
        ("/rows/* | .k(2) | ^/rows/*[$.k ?? 1]::n @| unique", "2"),
        // and a value that is no number is a condition judged once
        (
            "= @(10;20;30;40) | .k(\"x\") | $_[$.k ?? 2]",
            "@(10; 20; 30; 40)",
        ),
        ("= @(10;20;30;40) | .k(null) | $_[$.k ?? null]", "@()"),
    ] {
        assert_eq!(one(query, f), picked, "{query}");
    }
    // A content that reads each item stays a condition, judged by
    // the truth of its value on every one.
    for (query, kept) in [
        ("= @(0; 1; 2) | $_[$_ ?? 7]", "@(1; 2)"),
        ("= @(10;20;30;40) | $_[($_ > 15 ? 1 : 0)]", "@(20; 30; 40)"),
    ] {
        assert_eq!(one(query, f), kept, "{query}");
    }
    // and arithmetic that reads the item stays refused
    assert!(
        refused("= @(10;20;30;40) | $_[$_ + 1]", f)
            .contains("is arithmetic on what the brackets are judging"),
    );
    // The same contents in the two other brackets, as a lone regula
    // is there already: after the aggregation pipe the number
    // selects a thread, and after the plain pipe, where a bracket is
    // a condition on the thread, an ordinal is refused with the three
    // ways to write what may be meant. Each kept every thread.
    for (content, tested) in [
        ("$.k ?? 1", "($.k ?? 1) != null"),
        ("(1 = 1 ? 2 : 3)", "(1 = 1 ? 2 : 3) != null"),
        ("$.r:lo", "$.r:lo != null"),
    ] {
        let lead = "/rows/* | .k(2) | .r(%(lo = 2))";
        assert_eq!(
            one(&format!("{lead} @| [{content}] | ::n"), f),
            "2",
            "{content}"
        );
        let why = refused(&format!("{lead} | [{content}] | ::n"), f);
        assert!(
            why.contains(&format!(
                "'| [{content}]' holds an ordinal here (2), and after a pipe a bracket is a \
                 condition on the thread"
            )),
            "{content}: {why}"
        );
        assert!(
            why.contains(&format!("a test that it is there is '@| [{tested}]'")),
            "{content}: {why}"
        );
    }
    // a lone field of a regula picks at a step and on a value too
    assert_eq!(
        one("/rows/* | .r(%(lo = 2)) | ^/rows/*[$.r:lo]::n @| unique", f),
        "2"
    );
    assert_eq!(one("= @(10;20;30) | .r(%(lo = 2)) | $_[$.r:lo]", f), "20");
    // and what is no number there is the condition it was
    assert_eq!(
        one("/rows/* | .k(true) @| [$.k ?? false] | ::n @| count", f),
        "5"
    );
    assert_eq!(
        one("/rows/* | [(1 = 1 ? true : false)] | ::n @| count", f),
        "5"
    );
}

/// After the aggregation pipe an ordinal is one value for the
/// context, as a command's operand there is: where the brackets read
/// a regula it is read on every thread, and two threads that
/// disagree refuse the selection (spec: "read on every thread and
/// refused where two of them disagree"; "Predicates are commands
/// too"). The first thread's value was taken in silence. Lang's
/// finding of 2026-12-21.
#[test]
fn an_ordinal_for_the_context_is_one_the_threads_agree_on() {
    let file = fixture("agree");
    let f = file.to_str().unwrap();
    // the threads agree: as before
    assert_eq!(one("/rows/* | .k(2) @| [$.k] | ::n", f), "2");
    assert_eq!(one("/rows/* | .k(2) @| [$.k + 1] | ::n", f), "3");
    assert_eq!(one("/rows/* | .k(2) @| [($.k)..] | ::n", f), "2 3 4 5");
    assert_eq!(one("/rows/* | .k(@(1; 3)) @| [$.k] | ::n", f), "1 3");
    // what reads no thread is read once
    assert_eq!(one("/rows/* @| [$NTHREADS] | ::n", f), "5");
    // they disagree: refused, the two values named
    for (query, said) in [
        (
            "/rows/* | .k(::n) @| [$.k] | ::n",
            "'@| [$.k]': '$.k' is read on each thread, and the threads disagree: 1 on the \
             first, 2 on thread 2. One value for the context is pushed before the pipe, or \
             reduced inside the brackets",
        ),
        (
            "/rows/* | .k(::n - 1) @| [$.k ?? 0] | ::n",
            "'@| [$.k ?? 0]': '$.k ?? 0' is read on each thread, and the threads disagree: 0 \
             on the first, 1 on thread 2.",
        ),
        (
            "/rows/* | .k(::n) @| [($.k)..] | ::n",
            "'@| [($.k)..]': '$.k' is read on each thread, and the threads disagree: 1 on the \
             first, 2 on thread 2.",
        ),
    ] {
        let why = refused(query, f);
        assert!(why.contains(said), "{query}: {why}");
    }
    // a content that is a condition is judged on each thread, as it was
    assert_eq!(one("/rows/* | .k(::n > 3) @| [$.k] | ::n", f), "4 5");
}
