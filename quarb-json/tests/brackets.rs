//! Brackets belong to what stands before them unless a pipe stands
//! between (rulings 2026-11-21).
//!
//! "Glued predicates applied in navigation mode filter threads. Glued
//! predicates in value mode (ie after projection) filter the list
//! value. Piping into a predicate filters threads." And: "commands
//! take the glued bracket", glued meaning "not through a pipe": white
//! space before a bracket changes nothing.
//!
//! So a bracket written on a command reads inside the command's
//! answer (`#[..3]`, `sort_by(:price; -d)[..2]`, `words[1]`), a
//! bracket after a projection reads inside the projected value
//! (`::tags[1]`, in its parenthesis too), and after a pipe a bracket
//! is a condition on the thread. The piped value forms are retired
//! and refused with the spelling without the pipe: `| [n]`, `|
//! [a..b]`, `| [n; m]`, `| [@(…)]`, `| [[label]]` at the parse, an
//! ordinal held in a variable and a condition over a table topic at
//! the run. Until 0.73 they read inside a list, a table or a record
//! topic.
//!
//! The short comparison: `[> 10]` is `[$_ > 10]` where the bracket's
//! subject is a value; at a step it is refused, naming the
//! projection. `[>10]`, glued, stays the sibling test.

use quarb::{Defs, QueryResult, Value};

/// Four books with scalar properties: a table of them is flat.
const FLAT: &str = r#"{"books": [
 {"title": "Iliad", "author": "Homer", "price": 12, "year": -750},
 {"title": "Odyssey", "author": "Homer", "price": 15, "year": -725},
 {"title": "Histories", "author": "Herodotus", "price": 20, "year": -430},
 {"title": "Anna Karenina", "author": "Tolstoy", "price": 8, "year": 1877}
]}"#;

/// The same four with a list property.
const TAGGED: &str = r#"{"books": [
 {"title": "Iliad", "tags": ["epic", "war", "greek"]},
 {"title": "Odyssey", "tags": ["epic", "sea"]},
 {"title": "Histories", "tags": ["history"]},
 {"title": "Anna Karenina", "tags": ["novel", "comedy"]}
]}"#;

fn rows_of(doc: &str, q: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse(doc).unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        other => panic!("{q}: expected values, got {other:?}"),
    }
}

fn rows(q: &str) -> Vec<String> {
    rows_of(FLAT, q)
}

fn tagged(q: &str) -> Vec<String> {
    rows_of(TAGGED, q)
}

fn refused_of(doc: &str, q: &str) -> String {
    let doc = quarb_json::JsonAdapter::parse(doc).unwrap();
    match quarb::run(q, &doc) {
        Ok(v) => panic!("{q}: expected a refusal, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

fn refused(q: &str) -> String {
    refused_of(FLAT, q)
}

fn expanded(q: &str) -> String {
    quarb::expand(q, &Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
}

const TWO_ROWS: &str = "#(@(title; author; price; year); %(\"Iliad\"; \"Homer\"; 12; -750); \
                        %(\"Odyssey\"; \"Homer\"; 15; -725))";

#[test]
fn a_command_takes_the_bracket_after_a_plain_pipe() {
    // a call with its operands, a bare name, a sigil, a constructor
    assert_eq!(
        rows("/books/* @| # | sort_by(:price; -d)[..2]"),
        [
            "#(@(title; author; price; year); %(\"Histories\"; \"Herodotus\"; 20; -430); \
          %(\"Odyssey\"; \"Homer\"; 15; -725))"
        ]
    );
    assert_eq!(
        rows("/books/* @| # | transpose[1]"),
        [
            r#"%(column = "title"; "1" = "Iliad"; "2" = "Odyssey"; "3" = "Histories"; "4" = "Anna Karenina")"#
        ]
    );
    assert_eq!(rows("/books/1 | %[2]"), [r#""Homer""#]);
    assert_eq!(rows(r#"/books/1 | %[["title"]]"#), [r#""Iliad""#]);
    assert_eq!(rows("/books/1 | % | keys[1]"), [r#""title""#]);
    assert_eq!(rows("/books/* @| # | %(n = :::nrows)[1]"), ["4"]);
    assert_eq!(
        rows("/books/* @| # | describe[1]"),
        [r#"%(statistic = "count"; price = 4.0; year = 4.0)"#]
    );
    // every form a held value's bracket takes: a condition, a chain,
    // the field of what was read
    assert_eq!(rows("/books/* @| # | #[:price > 10] | :::nrows"), ["3"]);
    assert_eq!(
        rows("/books/* @| # | #[:price > 10][1]"),
        [r#"%(title = "Iliad"; author = "Homer"; price = 12; year = -750)"#]
    );
    assert_eq!(rows("/books/* @| # | transpose[1]:column"), [r#""title""#]);
    // white space before the bracket changes nothing
    assert_eq!(rows("/books/1 | % [2]"), [r#""Homer""#]);
    assert_eq!(rows("/books/1 | %\n\t[2]"), [r#""Homer""#]);
    // the canonical text keeps the bracket on the command
    assert_eq!(
        expanded("/books/* @| # | sort_by(:price; -d)[..2]"),
        "/books/* @| # | sort_by(:price; --desc)[..2]"
    );
    assert_eq!(expanded("/books/1 | % [2]"), "/books/1 | %[2]");
    assert_eq!(
        expanded(r#"/books/1 | %[["title"]]"#),
        r#"/books/1 | %[["title"]]"#
    );
}

#[test]
fn a_command_that_spreads_answers_the_list_of_what_it_spread() {
    // `split`, `words`: one value into several threads, read among
    // under a bracket, a text of one piece included (it read as a
    // string and refused, "a string is not indexed")
    assert_eq!(
        rows(r#"/books/*::title | split("i")[1]"#),
        [r#""Il""#, r#""Odyssey""#, r#""H""#, r#""Anna Karen""#]
    );
    assert_eq!(
        rows(r#"/books/*::title | split("i")[-1]"#),
        [r#""ad""#, r#""Odyssey""#, r#""es""#, r#""na""#]
    );
    assert_eq!(
        rows(r#"/books/*::title | split("i")[2]"#),
        [r#""ad""#, "null", r#""stor""#, "\"na\""]
    );
    assert_eq!(rows(r#"= "a b c" | words[2..]"#), [r#"@("b"; "c")"#]);
    assert_eq!(rows(r#"= "abc" | words[1]"#), [r#""abc""#]);
    assert_eq!(rows(r#"= "a b c" | words[$_ != "b"]"#), [r#"@("a"; "c")"#]);
    // the same in an expression, and under the map pipe
    assert_eq!(
        rows(r#"/books/1 | %(a = (::title | split("i")[1]); b = (::title | split("i"))[2])"#),
        [r#"%(a = "Il"; b = "ad")"#]
    );
    assert_eq!(
        rows(r#"/books/*::title @| @ $| split("i")[1]"#),
        [r#"@("Il"; "Odyssey"; "H"; "Anna Karen")"#]
    );
    assert_eq!(
        expanded(r#"/books/*::title | split("i")[1]"#),
        r#"/books/*::title | split("i")[1]"#
    );
    assert_eq!(
        expanded(r#"= "abc" | @(words)[1]"#),
        r#"= "abc" | words[1]"#
    );
    // a command that answers one scalar is read as any scalar is
    assert_eq!(
        refused("/books/*::title | cc[1]"),
        "refused: a number has no index"
    );
}

#[test]
fn a_reduction_takes_the_bracket_after_the_aggregation_pipe() {
    assert_eq!(rows("/books/* @| #[..2]"), [TWO_ROWS]);
    assert_eq!(rows("/books/* @| # [..2]"), [TWO_ROWS]);
    assert_eq!(rows("/books/*::title @| @[2]"), [r#""Odyssey""#]);
    assert_eq!(
        rows("/books/* @| #[:price > 10][1]"),
        [r#"%(title = "Iliad"; author = "Homer"; price = 12; year = -750)"#]
    );
    // the answer after the pipe, then the read on it
    assert_eq!(expanded("/books/* @| #[..2]"), "/books/* @| # | $_[..2]");
    // a command that hands the context back as threads takes none:
    // thread selection is `@| [n]`
    assert_eq!(
        refused("/books/* @| sort_by(::price)[..3]"),
        "parse error: after '@|' 'sort_by' answers threads, and a bracket reads inside one \
         value: select the threads with '@| sort_by(::price) @| [..3]', or read inside each \
         result with '@| sort_by(::price) | $_[..3]' (at character 29)"
    );
    assert!(refused("/books/*::author @| unique[1]").contains(
        "select the threads with '@| unique @| [1]', or read inside each result with \
             '@| unique | $_[1]'"
    ));
    assert_eq!(
        rows("/books/* @| sort_by(::price) @| [..2] | ::title"),
        [r#""Anna Karenina""#, r#""Iliad""#]
    );
}

#[test]
fn a_projection_takes_the_bracket() {
    // at the end of a path, after a pipe, with white space
    assert_eq!(tagged("/books/1::tags[1]"), [r#""epic""#]);
    assert_eq!(
        tagged(r#"/books/*::tags[$_ != "epic"]"#),
        [
            r#"@("war"; "greek")"#,
            r#"@("sea")"#,
            r#"@("history")"#,
            r#"@("novel"; "comedy")"#
        ]
    );
    assert_eq!(
        tagged("/books/*::tags [-1]"),
        [r#""greek""#, r#""sea""#, r#""history""#, r#""comedy""#]
    );
    assert_eq!(tagged("/books/1 | ::tags[1]"), [r#""epic""#]);
    assert_eq!(tagged("/books/1 | /tags/..::tags[2]"), [r#""war""#]);
    assert_eq!(
        tagged(r#"/books/*::tags[!= "epic"][1]"#),
        [r#""war""#, r#""sea""#, r#""history""#, r#""novel""#]
    );
    // in a record item, in a predicate, and in its parenthesis ("the
    // group returns a value therefore (::tags)[1] should be allowed")
    assert_eq!(
        tagged("/books/1 | %(a = ::tags[1]; b = (::tags)[2])"),
        [r#"%(a = "epic"; b = "war")"#]
    );
    assert_eq!(
        tagged(r#"/books/*[::tags[1] = "epic"]::title"#),
        [r#""Iliad""#, r#""Odyssey""#]
    );
    assert_eq!(tagged("/books/1 | (::tags)[1]"), [r#""epic""#]);
    // each branch of a union keeps its own
    assert_eq!(
        tagged("/books/1::tags[1] || /books/2::title"),
        [r#""epic""#, r#""Odyssey""#]
    );
    // the canonical text: the read over the pipe at a path's end, as
    // the field chain is (`::head:year`); written on the projection
    // in an expression and in a union's branch
    assert_eq!(expanded("/books/1::tags[1]"), "/books/1::tags | $_[1]");
    assert_eq!(
        expanded("/books/1 | %(a = ::tags[1]; b = (::tags)[2])"),
        "/books/1 | %(a = ::tags[1]; b = ::tags[2])"
    );
    assert_eq!(
        expanded("/books/1::tags[1] || /books/2::title"),
        "/books/1::tags[1] || /books/2::title"
    );
    // a condition on a scalar projection is refused, naming the
    // filter after the pipe
    assert_eq!(
        refused_of(TAGGED, "/books/*::title[cc > 4]"),
        "refused: a condition in brackets reads the rows of a table or the items of a list, \
         not text: a condition on the value itself filters the thread, '@| [(cc) > 4]'"
    );
}

/// The bracket after a projection reads the value projected wherever
/// the path stands (spec: Indexing a Value; the user's ruling of
/// 2026-11-27, "mend the bracket before the release"): "each node the
/// path reaches has its own value read, so //speech::cite[3] is the
/// third item of every speech's list. A bracket that follows the
/// parenthesis reads what the group answers". Where the path was an
/// OPERAND, a record's field, a parenthesized group, a call's
/// argument, a predicate's operand, the bracket was read on the
/// operand's value, the list of every node's: `[2]` was the second
/// NODE's whole value, where the head of a query and a push's body
/// read each node's second item. (Lang's finding of 2026-11-27, old:
/// 0.74.0 too.)
#[test]
fn a_bracket_after_a_projection_reads_each_nodes_own_value() {
    const PLAY: &str = r#"[
 {"who": "BARNARDO",  "n": 1, "cite": ["Hamlet", "ACT I", "SCENE I"]},
 {"who": "FRANCISCO", "n": 2, "cite": ["Hamlet", "ACT I", "SCENE I"]},
 {"who": "KING",      "n": 3, "cite": ["Hamlet", "ACT I", "SCENE II"]},
 {"who": "HAMLET",    "n": 1, "cite": ["Hamlet", "ACT III", "SCENE I"]}
]"#;
    let doc = quarb_json::JsonAdapter::parse(PLAY).unwrap();
    let said = |q: &str| -> Vec<String> {
        match quarb::run(q, &doc).unwrap() {
            QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            QueryResult::Nodes(ns) => vec![format!("{} nodes", ns.len())],
        }
    };
    const ACTS: &str = r#"%(a = @("ACT I"; "ACT I"; "ACT I"; "ACT III"))"#;
    // the head of a query and a push's body, as they read before
    assert_eq!(
        said("//*[::who]::cite[2]"),
        ["ACT I", "ACT I", "ACT I", "ACT III"]
    );
    assert_eq!(
        said("^ | .x(//*[::who]::cite[2] @| @) | %(a = $.x)"),
        [ACTS]
    );
    // an operand: a record's field, a parenthesized group, the
    // expression's head
    assert_eq!(said("^ | %(a = //*[::who]::cite[2])"), [ACTS]);
    assert_eq!(
        said("^ | (//*[::who]::cite[2])"),
        ["ACT I", "ACT I", "ACT I", "ACT III"]
    );
    assert_eq!(said("^ | %(a = (//*[::who]::cite[2] @| @))"), [ACTS]);
    assert_eq!(
        said("^ | %(n = (//*[::who]::cite[2] @| unique @| count))"),
        ["%(n = 2)"]
    );
    assert_eq!(
        said("^ | //*[::who]::cite[2]"),
        ["ACT I", "ACT I", "ACT I", "ACT III"]
    );
    // in a predicate the path is compared one value at a time, as a
    // path operand is: true where any node's second item is the act
    assert_eq!(
        said(r#"//*[::who][^//*[::who]::cite[2] = "ACT III"] @| count"#),
        ["4"]
    );
    assert_eq!(
        said(r#"//*[::who][^//*[::who]::cite[2] = "ACT V"] @| count"#),
        ["0"]
    );
    // the read stands on the node it reads: a bracket that takes its
    // ordinal from the node's own property
    assert_eq!(
        said("^ | %(a = //*[::who]::cite[&::n])"),
        [r#"%(a = @("Hamlet"; "ACT I"; "SCENE II"; "Hamlet"))"#]
    );
    // a range, a condition and a pick after it, a position past the end
    assert_eq!(
        said("^ | %(a = //*[1]::cite[2..])"),
        [r#"%(a = @("ACT I"; "SCENE I"))"#]
    );
    assert_eq!(
        said(r#"^ | %(a = //*[::who]::cite[!= "ACT I"][2])"#),
        [r#"%(a = @("SCENE I"; "SCENE I"; "SCENE II"; "ACT III"))"#]
    );
    assert_eq!(
        said("^ | %(a = //*[::who]::cite[9])"),
        ["%(a = @(null; null; null; null))"]
    );
    // a bracket that follows the parenthesis reads what the group
    // answers: the third node's whole list, and inside it
    assert_eq!(
        said("^ | %(a = (//*[::who]::cite)[3])"),
        [r#"%(a = @("Hamlet"; "ACT I"; "SCENE II"))"#]
    );
    assert_eq!(
        said("^ | %(a = (//*[::who]::cite)[3][2]; b = (//*[::who]::cite[2])[4])"),
        [r#"%(a = "ACT I"; b = "ACT III")"#]
    );
    // a projection on the thread's own node is one value: both
    // spellings read inside it, as before
    assert_eq!(
        said("//*[::who] | %(a = ::cite[2]; b = (::cite)[2]) @| first"),
        [r#"%(a = "ACT I"; b = "ACT I")"#]
    );
    // the canonical text reads back as what it was
    assert_eq!(
        expanded("^ | %(a = //*[::who]::cite[2]; b = (//*[::who]::cite)[3])"),
        "^ | %(a = //*[::who]::cite[2]; b = (//*[::who]::cite)[3])"
    );
    // (a short condition is spelled in full there, as everywhere)
    assert_eq!(
        expanded(r#"^ | %(a = //*[::who]::cite[!= "ACT I"][2])"#),
        r#"^ | %(a = //*[::who]::cite[$_ != "ACT I"][2])"#
    );
}

#[test]
fn the_piped_value_forms_are_refused_with_the_spelling_without_the_pipe() {
    let retired = |base: &str, bracket: &str, threads: bool| {
        let select = match threads {
            true => format!("; the threads are selected with '@| {bracket}'"),
            false => String::new(),
        };
        format!(
            "parse error: '| {bracket}' is retired: after a pipe a bracket is a condition on \
             the thread. Inside the value it is written without the pipe, '{base}{bracket}'{select}"
        )
    };
    let starts = |q: &str, base: &str, bracket: &str, threads: bool| {
        let (said, want) = (refused(q), retired(base, bracket, threads));
        assert!(
            said.starts_with(&want),
            "{q}\n  said: {said}\n  want: {want}"
        );
    };
    // an ordinal, a range, an ordinal list, a list written out, a
    // label: the command before the pipe takes the bracket
    starts("/books/* @| # | [..2]", "#", "[..2]", true);
    starts("/books/* @| # | [@(1; 2)]", "#", "[@(1; 2)]", true);
    // an ordinal list is written on the value as the list of
    // positions: two coordinates there are a table's cell
    assert!(refused("/books/1 | % | [2; 4]").starts_with(
        "parse error: '| [2; 4]' is retired: after a pipe a bracket is a condition on the \
             thread. Inside the value it is written without the pipe, '%[@(2; 4)]'; the \
             threads are selected with '@| [2; 4]'"
    ));
    assert_eq!(
        rows("/books/1 | %[@(2; 4)]"),
        [r#"%(author = "Homer"; year = -750)"#]
    );
    starts("/books/* @| # | [[2]]", "#", "[[2]]", false);
    starts(
        "/books/* @| # | sort_by(:price; -d) | [..2]",
        "sort_by(:price; --desc)",
        "[..2]",
        true,
    );
    starts(
        r#"/books/*::title | split("i") | [1]"#,
        r#"split("i")"#,
        "[1]",
        true,
    );
    // a projection before the pipe takes it, the head's too
    starts("/books/1 | ::price | [1]", "::price", "[1]", true);
    starts("/books/1::price | [1]", "::price", "[1]", true);
    // anything else: the topic's own
    starts("/books/* | [2]", "$_", "[2]", true);
    // at the run, where the kind is first known: an ordinal held in a
    // variable, and a condition over a table topic
    assert_eq!(
        refused("^ | 2 | .k | /books/* @| # | [$.k]"),
        "refused: '| [$.k]' holds an ordinal here (2), and after a pipe a bracket is a \
         condition on the thread: inside the value it is written without the pipe, '$_[$.k]'; \
         the threads are selected with '@| [$.k]'; a test that it is there is \
         '@| [$.k != null]'"
    );
    assert_eq!(
        refused("/books/* @| # | [:price > 10]"),
        "refused: '[:price > 10]' piped onto a table is retired: after a pipe a bracket is a \
         condition on the thread. The rows are filtered without the pipe, on the command that \
         answers the table ('#[:price > 10]') or on the topic ('$_[:price > 10]')"
    );
    // a condition on a thread stays what it was, a variable holding a
    // truth value included
    assert_eq!(rows("/books/*::price | [$_ > 10]"), ["12", "15", "20"]);
    assert_eq!(
        rows("^ | 2 | .k | /books/*::title | [$.k > 1] @| count"),
        ["4"]
    );
    // and thread selection is untouched
    assert_eq!(
        rows("/books/* @| [..2] | ::title"),
        [r#""Iliad""#, r#""Odyssey""#]
    );
}

#[test]
fn the_row_condition_on_a_table_holds_the_refusals_the_piped_one_had() {
    // a column the table lacks (ruling 2026-11-11), and a property
    // read meant for a cell: the written form answered an empty table
    assert_eq!(
        refused("/books/* @| # | $_[:nope > 1]"),
        "refused: no column 'nope' (the columns: title, author, price, year)"
    );
    assert_eq!(
        refused("/books/* @| #[::price > 10]"),
        "refused: '::price' reads a property of the thread's node, which has none of that \
         name: the row's column is ':price'"
    );
}

#[test]
fn the_short_comparison_compares_the_subject_of_the_bracket() {
    // after a pipe: the topic
    assert_eq!(rows("/books/*::price | [> 10]"), ["12", "15", "20"]);
    assert_eq!(rows("/books/*::price | [< 10]"), ["8"]);
    assert_eq!(rows("/books/*::price | [> 10 && < 20]"), ["12", "15"]);
    assert_eq!(rows("/books/*::price | [>= 15 || = 8]"), ["15", "20", "8"]);
    assert_eq!(rows("/books/*::price | [<= 12][>= 12]"), ["12"]);
    assert_eq!(
        rows(r#"/books/*::title | [cc < 10 && != "Odyssey"]"#),
        [r#""Iliad""#, r#""Histories""#]
    );
    // on a value: each item
    assert_eq!(rows("/books/*::price @| @[> 10]"), ["@(12; 15; 20)"]);
    assert_eq!(rows("/books/*::price @| @ [!= 12]"), ["@(15; 20; 8)"]);
    assert_eq!(
        rows(r#"/books/*::author @| @[== "H"*]"#),
        [r#"@("Homer"; "Homer"; "Herodotus")"#]
    );
    assert_eq!(
        rows(r#"/books/*::author @| @[*= "ome"]"#),
        [r#"@("Homer"; "Homer")"#]
    );
    assert_eq!(rows("/books/*::price @| @[<<= @(8; 12)]"), ["@(12; 8)"]);
    assert_eq!(rows("/books/*::price @| @ $| [> 10]"), ["@(12; 15; 20)"]);
    // the canonical text writes the subject out
    assert_eq!(
        expanded("/books/*::price | [> 10 && < 20]"),
        "/books/*::price @| [$_ > 10 && $_ < 20]"
    );
    // at a step the subject is a node: refused, naming the projection
    assert_eq!(
        refused("/books/*[> 10]::title"),
        "parse error: '[> 10]' at a step: the short comparison compares a value, and a step's \
         member is a node. Name what is compared: '[:: > 10]' (at character 14)"
    );
    assert!(refused("/books/*[::price > 10 && < 20]::title").contains("'[:: < 20]'"));
    // glued, `>` is the sibling step it was: the book before book 4
    assert_eq!(rows("/books/*[>4]::title"), [r#""Histories""#]);
    // a negated ordering is an operator as `!=` is (0.75, ruling
    // 2026-11-29), so the short comparison takes it: it was a parse
    // error, the `!` read as a negation with no operand
    assert_eq!(rows("/books/*::price | [!> 10]"), ["8"]);
    assert_eq!(rows("/books/*::price | [!< 15]"), ["15", "20"]);
    assert_eq!(rows("/books/*::price @| @[!>= 12]"), ["@(8)"]);
    // not taken: after a negation, in a parenthesis, the spelled
    // comparison
    for q in [
        "/books/*::price | [! > 10]",
        "/books/*::price | [(> 10)]",
        "/books/*::price | [.gt. 10]",
    ] {
        assert!(refused(q).starts_with("parse error:"), "{q}");
    }
}

#[test]
fn the_negated_containments_are_one_operator_each() {
    // ruling 2026-11-21: "a !>>= b should be supported, it's a
    // natural variant of !(a >>= b)"; `!<<=` beside it
    assert_eq!(rows("= 2 !<<= @(1; 2; 3)"), ["false"]);
    assert_eq!(rows("= 5 !<<= @(1; 2; 3)"), ["true"]);
    assert_eq!(rows("= @(1; 2; 3) !>>= 5"), ["true"]);
    assert_eq!(rows("= @(1; 2; 3) !>>= 2"), ["false"]);
    assert_eq!(rows("= 15 !<<= 1..10"), ["true"]);
    assert_eq!(rows("= 5 !<<= 1..10"), ["false"]);
    // a null side is among the cases where the containment is false
    assert_eq!(rows("= null !<<= @(1; 2; 3)"), ["true"]);
    assert_eq!(rows("= !(null <<= @(1; 2; 3))"), ["true"]);
    // in a predicate, in a chain, as a short comparison
    assert_eq!(
        rows(r#"/books/*[::author !<<= @("Homer"; "Tolstoy")]::title"#),
        [r#""Histories""#]
    );
    assert_eq!(
        rows("/books/*[::price !<<= 10..16]::title"),
        [r#""Histories""#, r#""Anna Karenina""#]
    );
    assert_eq!(rows("= 1 < 2 !<<= @(5; 6)"), ["true"]);
    assert_eq!(rows("/books/*::price | [!<<= 10..16]"), ["20", "8"]);
    assert_eq!(
        expanded("/books/*[::price !<<= 10..16]::title"),
        "/books/*[::price !<<= 10..16]::title"
    );
    // spaced on both sides, as every operator of the value grammar
    assert_eq!(
        refused("= 2 !<<=@(1; 2)"),
        "lex error: '!<<=' is an operator and takes a space on both sides: write ' !<<= '"
    );
    // the negated sibling tests are untouched: no book has a
    // preceding sibling named x; only the last has no following one
    assert_eq!(rows("/books/*[!<<x] @| count"), ["4"]);
    assert_eq!(rows("/books/*[!>>*]::title"), [r#""Anna Karenina""#]);
}

/// The answers and the diagnostics of a query over the flat books.
fn outcome(q: &str) -> (Vec<String>, Vec<String>) {
    let doc = quarb_json::JsonAdapter::parse(FLAT).unwrap();
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, &doc)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&doc, &run)
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let values = match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    };
    (
        values,
        out.diagnostics.iter().map(|d| d.to_string()).collect(),
    )
}

/// The thread filter's canonical form stands after the aggregation
/// pipe, beside the selections by ordinal (ruling 2026-11-21: "make
/// @| [...] the canonical form (making a complete set with the other
/// @| ones), and accept | [...] as well (optionally with info pointing
/// to the canonical form)"). Until 0.73 a condition after `@|` was
/// refused in favour of the plain pipe's.
#[test]
fn the_thread_filter_is_canonical_after_the_aggregation_pipe() {
    // each thread judged on its own node and topic, the ones that
    // hold passed on, nodes and all
    let (values, told) = outcome("/books/* @| [::price > 10] | ::title");
    assert_eq!(values, [r#""Iliad""#, r#""Odyssey""#, r#""Histories""#]);
    assert!(told.is_empty(), "{told:?}");
    let (values, told) = outcome("/books/*::price @| [$_ > 10]");
    assert_eq!(values, ["12", "15", "20"]);
    assert!(told.is_empty(), "{told:?}");
    // two brackets hold both; the short comparison; in an inline pipe
    assert_eq!(rows("/books/*::price @| [> 10][< 20]"), ["12", "15"]);
    assert_eq!(rows("/books/*::price @| [> 10 && < 20]"), ["12", "15"]);
    assert_eq!(rows("^ | (/books/*::price @| [> 10] @| count)"), ["3"]);
    // the plain pipe's is accepted as the same filter, and told of the
    // canonical form once for the spelling
    let (values, told) = outcome("/books/* | [::price > 10] | ::title");
    assert_eq!(values, [r#""Iliad""#, r#""Odyssey""#, r#""Histories""#]);
    assert_eq!(
        told,
        [
            "info CANONICAL_FORM (| [::price > 10]): '| [::price > 10]' filters the threads; the \
          canonical form is '@| [::price > 10]', beside '@| [n]' and '@| [a..b]'. Spell it \
          another way: qua man CANONICAL_FORM"
        ]
    );
    // both print in the canonical form
    for q in [
        "/books/* | [::price > 10] | ::title",
        "/books/* @| [::price > 10] | ::title",
    ] {
        assert_eq!(expanded(q), "/books/* @| [::price > 10] | ::title", "{q}");
    }
    // a body that opens with the filter stands on its bracket
    assert_eq!(
        expanded(r#"/books/* | .old(q(| [::year < 0] | ::title)) | &$.old"#),
        r#"/books/* | .old(q([::year < 0] | ::title)) | &$.old"#
    );
    // the map pipe's own bracket filters the elements, and is told
    // nothing
    let (values, told) = outcome("/books/*::price @| @ $| [$_ > 10]");
    assert_eq!(values, ["@(12; 15; 20)"]);
    assert!(told.is_empty(), "{told:?}");
    // an ordinal predicate after a conditional predicate takes its own pipe; a fold has no
    // group for a condition to answer for
    assert!(
        refused("/books/*::price @| [> 10][1]").contains("'@| [cond] @| [n]'"),
        "{}",
        refused("/books/*::price @| [> 10][1]")
    );
    assert_eq!(rows("/books/*::price @| [> 10] @| [1]"), ["12"]);
    assert!(
        refused("/books/* | .a(::author) @|{.a} [::price > 10]")
            .contains("write it without the selector, '@| [cond]'")
    );
    // a condition piped onto a table is refused after either pipe
    assert!(
        refused("/books/* @| # @| [:price > 10]")
            .starts_with("refused: '[:price > 10]' piped onto a table is retired")
    );
}

/// `pivot` names its row, column and value fields; under a bracket,
/// and in a parenthesised pipe tail, the three were read as values on
/// the enclosing topic and the command refused ("the value is a field
/// name"), where its neighbours that name columns (`melt`, `clean`)
/// answered. The bracket is the spelling the retired `| pivot(…) |
/// [..n]` is told to take.
#[test]
fn pivot_takes_the_bracket_with_its_fields_named() {
    let t = r#"= #(@(d; loc; v); %("a"; "x"; 1); %("a"; "y"; 2); %("b"; "x"; 3); %("c"; "y"; 4))"#;
    let wide = r#"#(@(d; x; y); %("a"; 1; 2); %("b"; 3; null); %("c"; null; 4))"#;
    let two = r#"#(@(d; x; y); %("a"; 1; 2); %("b"; 3; null))"#;
    assert_eq!(rows(&format!("{t} | pivot(:d; :loc; :v)")), [wide]);
    assert_eq!(rows(&format!("{t} | ($_ | pivot(:d; :loc; :v))")), [wide]);
    assert_eq!(rows(&format!("{t} | pivot(:d; :loc; :v)[..2]")), [two]);
    assert_eq!(
        rows(&format!("{t} | pivot(:d; :loc; :v)[1]")),
        [r#"%(d = "a"; x = 1; y = 2)"#]
    );
    // the names as texts answer the same
    assert_eq!(
        rows(&format!(r#"{t} | pivot("d"; "loc"; "v")[..2]"#)),
        [two]
    );
    // a projector list as the row key
    assert_eq!(
        rows(&format!("{t} | pivot((:d; :loc); :loc; :v)[..2]")),
        [r#"#(@(d; loc; x; y); %("a"; "x"; 1; null); %("a"; "y"; null; 2))"#]
    );
}

/// The map pipe never drops a thread (ruling 2026-11-22: "$|
/// never drops threads, it does not operate on threads"): the items
/// it runs are a group within the thread, not threads beside it. A
/// topic that is no list is taken as a list of that one item: one
/// answer back is the answer, none is the empty list. The plain pipe
/// and the spread work on threads, and a filter after them leaves
/// none.
#[test]
fn the_iteration_pipe_never_drops_a_thread() {
    // a value that is no list: the item, or the empty list
    assert_eq!(rows("/books/*::price $| [> 10]"), ["12", "15", "20", "@()"]);
    assert_eq!(
        rows("/books/*::price $| ($_ * 2)"),
        ["24", "30", "40", "16"]
    );
    assert_eq!(rows("/books/*::price $| [> 100] @| count"), ["4"]);
    assert_eq!(rows("/books/*::price | [> 100] @| count"), ["0"]);
    // a list: its items filtered, the thread kept when none is left
    assert_eq!(
        tagged(r#"/books/*::tags $| [$_ = "epic"]"#),
        [r#"@("epic")"#, r#"@("epic")"#, "@()", "@()"]
    );
    assert_eq!(tagged(r#"/books/*::tags $| [$_ = "saga"] @| count"#), ["4"]);
    assert_eq!(
        tagged(r#"/books/*::tags | ... | [$_ = "saga"] @| count"#),
        ["0"]
    );
    // the items are numbered by `$ord`, and `$THREAD` stays the
    // thread's inside as in the next command (ruling 2026-11-23;
    // through 0.73 the one word, `$ORD`, numbered the items there)
    assert_eq!(
        tagged("/books/*::tags $| $ord"),
        ["@(1; 2; 3)", "@(1; 2)", "@(1)", "@(1; 2)"]
    );
    assert_eq!(
        tagged("/books/*::tags $| $THREAD"),
        ["@(1; 1; 1)", "@(2; 2)", "@(3)", "@(4; 4)"]
    );
    assert_eq!(
        tagged("/books/*::tags $| upper | $THREAD"),
        ["1", "2", "3", "4"]
    );
}

/// Brackets on a null answer null, under an ordinal and under a
/// condition alike (the user's ruling of 2026-11-26: "A null in
/// brackets answers null, under an ordinal and under a condition
/// alike. A text and a number stay refused, since "abc"[1] is a
/// mistake of kind and a missing list is absent data"). One book
/// without the property refused the whole run: an ordinal on a null
/// was "null has no index", then a refusal naming the read and two
/// spellings that run, and a condition was refused as on a value
/// that is no list. It is now what the map pipe answers, which
/// leaves a null as it is, and what an ordinal past the end of a
/// list answers.
#[test]
fn brackets_on_a_null_answer_null() {
    // the Iliad with two tags, the Histories with no `tags`, Anna Karenina
    // with an empty list
    const GAPS: &str = r#"{"books": [
 {"title": "Iliad", "tags": ["epic", "verse"]},
 {"title": "Histories"},
 {"title": "Anna Karenina", "tags": []}]}"#;
    let gaps = |q: &str| rows_of(GAPS, q);
    // an ordinal: the item, null for the book with no list, null
    // past the end of the empty one
    assert_eq!(
        gaps("/books/* | %(::title; first = ::tags[1])"),
        [
            r#"%(title = "Iliad"; first = "epic")"#,
            r#"%(title = "Histories"; first = null)"#,
            r#"%(title = "Anna Karenina"; first = null)"#
        ]
    );
    // a condition: the items that hold, null, the empty list
    assert_eq!(
        gaps(r#"/books/* | %(::title; long = ::tags[$_ != "verse"])"#),
        [
            r#"%(title = "Iliad"; long = @("epic"))"#,
            r#"%(title = "Histories"; long = null)"#,
            r#"%(title = "Anna Karenina"; long = @())"#
        ]
    );
    // every other bracket form: a slice, a list of ordinals, an
    // ordinal read off the thread, two coordinates, the unit filter
    for (q, answer) in [
        (
            "/books/* | (::tags[1..2])",
            [r#"@("epic"; "verse")"#, "null", "@()"],
        ),
        (
            "/books/* | (::tags[@(2; 1)])",
            [r#"@("verse"; "epic")"#, "null", "@()"],
        ),
        (
            "/books/* | .t(::tags) | ($.t[$THREAD])",
            [r#""epic""#, "null", "null"],
        ),
        ("/books/*[2] | (::tags[1; 2])", ["null", "", ""]),
        ("/books/* | (::tags[<_h>])", ["@()", "null", "@()"]),
    ] {
        let want: Vec<&str> = answer.into_iter().filter(|a| !a.is_empty()).collect();
        assert_eq!(gaps(q), want, "{q}");
    }
    // a null that is a record's field or a table's cell is the same
    // null
    assert_eq!(gaps("/books/*[2] | %(t = ::tags) | (:t[1])"), ["null"]);
    // the default and the flag predicate run as they did
    assert_eq!(
        gaps("/books/* | %(::title; first = (::tags ?? @())[1])"),
        [
            r#"%(title = "Iliad"; first = "epic")"#,
            r#"%(title = "Histories"; first = null)"#,
            r#"%(title = "Anna Karenina"; first = null)"#
        ]
    );
    assert_eq!(
        gaps("/books/*[::tags] | %(::title; first = ::tags[1])"),
        [r#"%(title = "Iliad"; first = "epic")"#]
    );
    // a number and a text are mistakes of kind, and refused word for
    // word as they were
    assert_eq!(refused("= 5[2]"), "refused: a number has no index");
    assert_eq!(
        refused(r#"= "abc"[1]"#),
        "refused: a string is not indexed: 'substr' and 'cc' read its characters"
    );
    assert_eq!(
        refused(r#"= "abc"[$_ != "a"]"#),
        "refused: a condition in brackets reads the rows of a table or the items of a list, not \
         text: a condition on the value itself filters the thread, '@| [$_ != \"a\"]'"
    );
}
