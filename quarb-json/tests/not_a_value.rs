//! NOT_A_VALUE: a command that reads a value, on a thread standing on a
//! node with nothing projected (ruling 2026-11-21: "warn").
//!
//! A thread that never projected holds no topic, so a command that
//! reads one reads null there, a comparison answering false: a value
//! command after the pipe (`//title | cc`), an expression headed by
//! the topic, left out or written (`| + 2`, `| $_ + 2`), a reducer of
//! values (`@| sum`), and a bare command in a step's predicate
//! (`//title[cc > 10]`). Each was silent. The run now warns once per
//! command, with the count, the first node's path and the projection to
//! write before it. The topic read anywhere else, and a command that
//! reads the node itself, are told nothing.

use quarb::{QueryResult, Value};

const BOOKS: &str = r#"{"books": [
 {"title": "Iliad", "price": 12},
 {"title": "Odyssey", "price": 15},
 {"title": "Histories", "price": 20},
 {"title": "Anna Karenina", "price": 8}
]}"#;

/// The answers and the diagnostics of a query, each as its text.
fn outcome(q: &str) -> (Vec<String>, Vec<String>) {
    let doc = quarb_json::JsonAdapter::parse(BOOKS).unwrap();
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

/// The warning of `command` after `pipe` over the four books' `prop`.
fn warning(command: &str, pipe: &str, prop: &str, told: &str) -> String {
    format!(
        "warning NOT_A_VALUE (pipeline): '{command}' reads a value: 4 threads stand on a node \
         with nothing projected (the first: /books/1/{prop}) and {told}; project the value \
         first: ':: {pipe} {command}'. Spell it another way: qua man NOT_A_VALUE"
    )
}

#[test]
fn a_value_command_on_an_unprojected_node_warns() {
    let nulls = ["null"; 4].map(String::from);
    let (values, diagnostics) = outcome("/books/*/title | cc");
    assert_eq!(values, nulls);
    assert_eq!(diagnostics, [warning("cc", "|", "title", "answer null")]);
    let (_, diagnostics) = outcome("/books/*/title | upper");
    assert_eq!(diagnostics, [warning("upper", "|", "title", "answer null")]);
    let (_, diagnostics) = outcome("/books/*/price | sqrt");
    assert_eq!(diagnostics, [warning("sqrt", "|", "price", "answer null")]);
    // a command that spreads answers no thread
    let (values, diagnostics) = outcome("/books/*/title | words");
    assert!(values.is_empty(), "{values:?}");
    assert_eq!(
        diagnostics,
        [warning("words", "|", "title", "answer nothing")]
    );
    // the bare command in a step's predicate is the same read
    let (values, diagnostics) = outcome("/books/*/title[cc > 4]");
    assert!(values.is_empty(), "{values:?}");
    assert_eq!(diagnostics, [warning("cc", "|", "title", "answer null")]);
    // one thread: the singular
    let (_, diagnostics) = outcome("/books/1/title | cc");
    assert_eq!(
        diagnostics,
        [
            "warning NOT_A_VALUE (pipeline): 'cc' reads a value: 1 thread stands on a node with \
          nothing projected (/books/1/title) and answers null; project the value first: \
          ':: | cc'. Spell it another way: qua man NOT_A_VALUE"
        ]
    );
    // the projection written: the answers, and nothing told
    let (values, diagnostics) = outcome("/books/*/title:: | cc");
    assert_eq!(values, ["5", "7", "9", "13"]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let (values, diagnostics) = outcome("/books/*/title[(:: | cc) < 10]::");
    assert_eq!(values, [r#""Iliad""#, r#""Odyssey""#, r#""Histories""#]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_stage_headed_by_the_topic_warns() {
    // the operator at the head, the topic left out or written: one
    // form to the engine, named as it prints, the opener alone
    // (ruling IM25, 2026-12-09)
    for q in ["/books/*/price | + 2", "/books/*/price | $_ + 2"] {
        let (values, diagnostics) = outcome(q);
        assert_eq!(values, ["null"; 4], "{q}");
        assert_eq!(
            diagnostics,
            [warning("+ 2", "|", "price", "answer null")],
            "{q}"
        );
    }
    // a comparison answers false
    let (values, diagnostics) = outcome("/books/*/price | > 10");
    assert_eq!(values, ["false"; 4]);
    assert_eq!(diagnostics, [warning("> 10", "|", "price", "answer false")]);
    let (_, diagnostics) = outcome(r#"/books/*/price | ++ "x""#);
    assert_eq!(
        diagnostics,
        [warning(r#"++ "x""#, "|", "price", "answer null")]
    );
    // the topic read anywhere else is told nothing
    let (values, diagnostics) = outcome("/books/*/price | %(a = $_)");
    assert_eq!(values, ["%(a = null)"; 4]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // and a projected thread is no case
    let (values, diagnostics) = outcome("/books/*/price:: | + 2");
    assert_eq!(values, ["14", "17", "22", "10"]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_reducer_of_values_warns_after_either_pipe() {
    let (values, diagnostics) = outcome("/books/*/price @| sum");
    assert_eq!(values, ["null"]);
    assert_eq!(
        diagnostics,
        [warning("sum", "@|", "price", "are read as null")]
    );
    let (values, diagnostics) = outcome("/books/*/price @| mean");
    assert_eq!(values, ["null"]);
    assert_eq!(
        diagnostics,
        [warning("mean", "@|", "price", "are read as null")]
    );
    // a join answers the separators of four nulls
    let (values, diagnostics) = outcome(r#"/books/*/title @| join(", ")"#);
    assert_eq!(values, [r#"", , , ""#]);
    assert_eq!(
        diagnostics,
        [warning(r#"join(", ")"#, "@|", "title", "are read as null")]
    );
    // after a plain pipe each thread is reduced alone
    let (values, diagnostics) = outcome("/books/*/price | sum");
    assert_eq!(values, ["null"; 4]);
    assert_eq!(diagnostics, [warning("sum", "|", "price", "answer null")]);
    // projected, the sums
    let (values, diagnostics) = outcome("/books/*/price:: @| sum");
    assert_eq!(values, ["55"]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_command_that_reads_the_node_is_told_nothing() {
    // the row record, the serializers, the count of threads, the kind
    // of the (null) topic and its default
    for (q, first) in [
        ("/books/* | %", r#"%(title = "Iliad"; price = 12)"#),
        ("/books/*/price @| count", "4"),
        ("/books/*/price | type", r#""null""#),
        ("/books/*/price | default(0)", "0"),
    ] {
        let (values, diagnostics) = outcome(q);
        assert_eq!(values.first().map(String::as_str), Some(first), "{q}");
        assert!(diagnostics.is_empty(), "{q}: {diagnostics:?}");
    }
}

/// A reshape after the aggregation pipe reads the topics of the
/// context, and a thread standing on a node has none: the gathered
/// list of nulls stays as it was, and the run tells it. A container's
/// bare projection is null as well, so the warning names the record
/// of each node first. (Through 0.79 the gathering was told nothing,
/// "the threads as they are, nodes among them"; lang's reading of
/// 2026-12-18, fix F29 of the review of 2026-12-17.)
#[test]
fn a_gather_of_bare_nodes_warns_and_names_the_record() {
    let (values, diagnostics) = outcome("/books/*/price @| @");
    assert_eq!(values, ["@(null; null; null; null)"]);
    assert_eq!(
        diagnostics,
        [
            "warning NOT_A_VALUE (pipeline): '@' reads a value: 4 threads stand on a node \
             with nothing projected (the first: /books/1/price) and are read as null; read \
             each node as its record first: '| % @| @'; else project the value first: ':: @| \
             @'. Spell it another way: qua man NOT_A_VALUE"
        ]
    );
    // projected, the list of the values and no word
    let (values, diagnostics) = outcome("/books/*/price:: @| @");
    assert_eq!(values, ["@(12; 15; 20; 8)"]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A value command whose first written operand is a read (the
/// piped-read remedy, 2026-12-09): from 0.79 the head of a field
/// reads the pipe as the head of a stage does, so `t = lpad(::title;
/// 20)` in a record after a pipe reads the node and takes the title
/// for the width, and this warning is all a writer of 0.78's form is
/// told. It printed the call with its operands already read, so the
/// read was gone from it, and proposed `:: | lpad(…)`, which projects
/// the node. The call is told as written, with the piped read before
/// the general remedy; at a stage and in a field alike.
#[test]
fn a_read_written_first_is_named_and_piped() {
    let piped = "warning NOT_A_VALUE (pipeline): 'lpad(::title; 20)' reads a value: 4 threads \
                 stand on a node with nothing projected (the first: /books/1) and answer null; \
                 '::title' is an operand here: where it is the input, pipe it, '::title | \
                 lpad(20)'; else project the value first: ':: | lpad(::title; 20)'. Spell it \
                 another way: qua man NOT_A_VALUE";
    let (values, diagnostics) = outcome("/books/* | lpad(::title; 20)");
    assert_eq!(values, ["null"; 4].map(String::from));
    assert_eq!(diagnostics, [piped]);
    let (values, diagnostics) = outcome("/books/* | %(t = lpad(::title; 20))");
    assert_eq!(values, ["%(t = null)"; 4].map(String::from));
    assert_eq!(diagnostics, [piped]);
    // the piped read is what the warning says it is
    let (values, diagnostics) = outcome("/books/1 | %(t = ::title | lpad(8))");
    assert_eq!(values, [r#"%(t = "   Iliad")"#]);
    assert_eq!(diagnostics, Vec::<String>::new());
    // a literal first keeps the general remedy alone, and so does a
    // projection its writer marked as an operand
    let (_, diagnostics) = outcome("/books/* | lpad(20)");
    assert_eq!(
        diagnostics,
        [
            "warning NOT_A_VALUE (pipeline): 'lpad(20)' reads a value: 4 threads stand on a node \
          with nothing projected (the first: /books/1) and answer null; project the value \
          first: ':: | lpad(20)'. Spell it another way: qua man NOT_A_VALUE"
        ]
    );
    let (_, diagnostics) = outcome("/books/* | %(d = levenshtein(&::title))");
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0].contains("project the value first: ':: | levenshtein(")
            && !diagnostics[0].contains("is an operand here"),
        "{diagnostics:?}"
    );
}
