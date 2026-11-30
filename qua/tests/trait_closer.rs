//! A trait filter's closing `>` ends the filter wherever it stands,
//! and the character after it is read anew (the user's ruling of
//! 2026-11-29, relayed by lang: "A trait's closing `>` ends the trait
//! everywhere"; spec: Spacing). `//token<word>>token<word>` is a
//! filtered step, the next-sibling step and a filtered step. The two
//! `>` made one token, the following siblings, so the filter was
//! never closed: the query read as a previous sibling named `word`
//! and the siblings after it, and answered nothing in silence. It is
//! also the printer's own spelling of two such steps.
//!
//! Inside a predicate the same holds, and there an operand's path
//! goes on with a bare sibling step as it opens with one (spec:
//! "glued to what follows they are the sibling steps", "in every
//! position"): `[/token>token]` was refused with the comparison's
//! pointer, so what the printer wrote for `;-` did not read back.

use quarb::{Defs, QueryResult, Value};

const PROSE: &str = "One two. Three four.\n\nFive six one.\n\nSeven One eight.\n";

fn corpus() -> quarb_text::TextModel {
    let mut m = quarb_text::TextModel::parse_plain(PROSE);
    m.tokenize();
    m
}

fn answers(q: &str) -> Vec<String> {
    let m = corpus();
    match quarb::run(q, &m).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::to_string).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

fn refusal(q: &str) -> String {
    quarb::run(q, &corpus()).unwrap_err().to_string()
}

fn printed(q: &str) -> String {
    quarb::expand(q, &Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
}

#[test]
fn the_closer_is_one_character_whatever_follows_it() {
    // a filtered step, the next-sibling step, a filtered step: the
    // spaced form's answer
    assert_eq!(answers("//token<word>>token<word> @| count"), ["6"]);
    assert_eq!(answers("//token<word> >token<word> @| count"), ["6"]);
    assert_eq!(
        answers("//token<word>>token<word>::"),
        ["two", "four", "six", "one", "One", "eight"]
    );
    assert_eq!(answers("//token<word>>token<punct> @| count"), ["4"]);
    // three in a row, and any sibling
    assert_eq!(
        answers("//token<word>>token<word>>token<word>::"),
        ["one", "eight"]
    );
    assert_eq!(answers("//token<word>>* @| count"), ["10"]);
    // the following siblings after a filter, with a reach selector
    // too: the first `>` closes, the two after it are the step
    assert_eq!(
        answers("//token<word>>>token<punct>::"),
        [".", ".", ".", "."]
    );
    assert_eq!(
        answers("//token<word>>>?token<punct>::"),
        [".", ".", ".", "."]
    );
    // a filter's algebra closes the same way
    assert_eq!(
        answers("//token<!punct>>token<!word>::"),
        [".", ".", ".", "."]
    );
    assert_eq!(
        answers("//token<word || punct>>token<punct>::"),
        [".", ".", ".", "."]
    );
    // an operator after the closer is read as it is written: glued,
    // the comparison's own refusal
    assert!(
        refusal("//token<word>>=token").contains("'>=' is an operator"),
        "{}",
        refusal("//token<word>>=token")
    );
}

#[test]
fn a_predicate_reads_the_steps_as_a_path_does() {
    assert_eq!(
        answers("//sentence[/token<word>>token<punct>] @| count"),
        ["4"]
    );
    assert_eq!(
        answers("//sentence[/token<word>>token<word>>token<punct>]:::n"),
        ["1", "2", "3", "4"]
    );
    assert_eq!(
        answers(r#"//sentence[/token<word>>token<word>::lower = "four"]:::n"#),
        ["2"]
    );
    assert_eq!(
        answers("//sentence[(/token<word>>token<word> @| count) >= 2] @| count"),
        ["2"]
    );
    // a path that opens with a sibling step and goes on with one
    assert_eq!(
        answers("//token[<token<word>>token<punct>]::"),
        [".", ".", ".", "."]
    );
    assert_eq!(
        answers("//token<punct>[<token<word><token<word>]:::n"),
        ["3", "6", "10", "14"]
    );
    // with no filter at all: the bare step mid-path
    assert_eq!(answers("//sentence[/token>token] @| count"), ["4"]);
    assert_eq!(answers("//sentence[/token>*] @| count"), ["4"]);
    // a record's field and a subcontext
    assert_eq!(
        answers("//token<word> | %(after = >token>token::) @| [1]"),
        [r#"%(after = ".")"#]
    );
    assert_eq!(
        answers("//token<word> | (>token<word>>token<punct> @| count) @| sum"),
        ["4"]
    );
}

#[test]
fn the_comparison_written_glued_keeps_its_pointer() {
    for q in [
        "//sentence[/token::lower>3] @| count",
        "//sentence[/token>3] @| count",
        "//sentence[/token>-5] @| count",
        r#"//sentence[/token>"x"] @| count"#,
        "//sentence[/token<word>>3] @| count",
        "//sentence[/token>::n] @| count",
    ] {
        let said = refusal(q);
        assert!(
            said.contains(
                "'>' glued to what follows is the sibling step; the comparison is spaced"
            ),
            "{q}: {said}"
        );
    }
    // spaced, the comparison, after a filter as after a name
    assert_eq!(
        answers(r#"//sentence[/token<word>::lower > "o"] @| count"#),
        ["4"]
    );
}

#[test]
fn what_the_printer_writes_reads_back() {
    for (written, canonical) in [
        (
            "//token<word>;-token<word> @| count",
            "//token<word>>token<word> @| count",
        ),
        (
            "//token<word>;;-token<punct> @| count",
            "//token<word>>>token<punct> @| count",
        ),
        (
            "//token<word>;;-?token<punct> @| count",
            "//token<word>>>?token<punct> @| count",
        ),
        (
            "//sentence[/token<word>;-token<punct>] @| count",
            "//sentence[/token<word>>token<punct>] @| count",
        ),
        (
            "//sentence[/token;-token] @| count",
            "//sentence[/token>token] @| count",
        ),
        (
            "//sentence[/token-;token] @| count",
            "//sentence[/token<token] @| count",
        ),
        (
            "//sentence[/token<word>-;token<word>] @| count",
            "//sentence[/token<word><token<word>] @| count",
        ),
    ] {
        let once = printed(written);
        assert_eq!(once, canonical, "{written}");
        assert_eq!(printed(&once), once, "{written}: no fixpoint");
        assert_eq!(answers(&once), answers(written), "{written}");
    }
}
