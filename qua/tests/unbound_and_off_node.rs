//! Two warnings of 0.78 (the user's rulings of 2026-12-07, AS146 and
//! AS149; spec: Match captures, A value where a step is taken).
//! UNBOUND_CAPTURE: a capture read on a thread on which no match has
//! bound a group answers null, as it did, and the run says so when
//! it ends, once for the capture with the count of the reads.
//! NOT_A_NODE: an arrow step evaluated inside an expression where
//! the thread stands on no node, after a reduction or at the
//! expression head, matches nothing, and the run says so, naming the
//! negation where the incoming arrow was written by its alias, the
//! glued `-:name`. No answer moves.

use std::path::{Path, PathBuf};

const ROWS_JSON: &str = r#"{"row":[
 {"Sex":"male","Class":1,"Age":22,"Fare":7.25},
 {"Sex":"female","Class":1,"Age":38,"Fare":71.5},
 {"Sex":"male","Class":2,"Age":26,"Fare":8.75},
 {"Sex":"female","Class":2,"Age":35,"Fare":53.1},
 {"Sex":"male","Class":1,"Age":null,"Fare":8.05}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-off-node-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rows.json"), ROWS_JSON).unwrap();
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

/// `$N` and `%+:name` are counted, each capture once with its reads;
/// `%+` alone answers the empty record and is told nothing, and a
/// capture a match bound is told nothing.
#[test]
fn a_capture_no_match_bound_is_told() {
    let d = fixture("a-capture-no-match-bound-is-told");
    held(
        &d,
        &["= 1 | $1"],
        "null",
        "warning UNBOUND_CAPTURE ($1): 1 read of '$1' met a thread on which no match has bound a group, and answered null; a match binds its groups where it keeps or drops a thread, in a step's predicate or after a pipe. Spell it another way: qua man UNBOUND_CAPTURE",
        true,
    );
    held(
        &d,
        &["= %+:year"],
        "null",
        "warning UNBOUND_CAPTURE (%+:year): 1 read of '%+:year' met a thread on which no match has bound a group, and answered null; a match binds its groups where it keeps or drops a thread, in a step's predicate or after a pipe. Spell it another way: qua man UNBOUND_CAPTURE",
        true,
    );
    held(
        &d,
        &["/row/* | $2", "rows.json"],
        r#"null
null
null
null
null"#,
        "warning UNBOUND_CAPTURE ($2): 5 reads of '$2' met threads on which no match has bound a group, and answered null; a match binds its groups where it keeps or drops a thread, in a step's predicate or after a pipe. Spell it another way: qua man UNBOUND_CAPTURE",
        true,
    );
    held(&d, &["= %+"], "%()", "", true);
    held(
        &d,
        &["/row/*[::Sex == (/^(f)/)] | $1", "rows.json"],
        r#"f
f"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/*::Sex | ($_ ?= (/^(?<first>.)/) ? %+:first : null) @| unique",
            "rows.json",
        ],
        r#"m
f"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// At the expression head and after a reduction, a table read from the
/// rows among them; the alias names the negation, the arrow written out
/// says that an arrow steps from a node.
#[test]
fn an_arrow_step_on_no_node_is_told() {
    let d = fixture("an-arrow-step-on-no-node-is-told");
    held(
        &d,
        &["= 1 | %(a = -:Age)"],
        "%(a = null)",
        "warning NOT_A_NODE (-:Age): the arrow step '-:Age' was evaluated once where the thread stands on no node and matched nothing; the glued '-:' is the alias of the incoming arrow, and the negation is written '-(:Age)'. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= %(a = <-knows)"],
        "%(a = null)",
        "warning NOT_A_NODE (<-knows): the arrow step '<-knows' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["= 1 | %(a = ->knows; b = --x)"],
        "%(a = null; b = null)",
        r#"warning NOT_A_NODE (->knows): the arrow step '->knows' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE
warning NOT_A_NODE (--x): the arrow step '--x' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE"#,
        true,
    );
    held(
        &d,
        &["/row/* @| # | %(a = -:Sex)", "rows.json"],
        "%(a = null)",
        "warning NOT_A_NODE (-:Sex): the arrow step '-:Sex' was evaluated once where the thread stands on no node and matched nothing; the glued '-:' is the alias of the incoming arrow, and the negation is written '-(:Sex)'. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["/row/*[..3] @| # | %(a = -:Sex)", "rows.json"],
        "%(a = null)",
        "warning NOT_A_NODE (-:Sex): the arrow step '-:Sex' was evaluated once where the thread stands on no node and matched nothing; the glued '-:' is the alias of the incoming arrow, and the negation is written '-(:Sex)'. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    held(
        &d,
        &["/row/* @| count | %(n = $_; a = ->x)", "rows.json"],
        "%(n = 5; a = null)",
        "warning NOT_A_NODE (->x): the arrow step '->x' was evaluated once where the thread stands on no node and matched nothing; an arrow steps from a node. Spell it another way: qua man NOT_A_NODE",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A thread that stands on a node walks, and a walk that reaches
/// nothing is no warning: on the node itself, on a thread that holds a
/// value read from its node, and after a push at the expression head
/// once the thread has navigated.
#[test]
fn an_arrow_step_from_a_node_is_told_nothing() {
    let d = fixture("an-arrow-step-from-a-node-is-told-nothing");
    held(
        &d,
        &["/row/*[1] | %(a = ->x; b = -:Age)", "rows.json"],
        "%(a = null; b = null)",
        "",
        true,
    );
    held(
        &d,
        &["/row/*[1] | ::Sex | %(s = $_; a = ->x)", "rows.json"],
        r#"%(s = "male"; a = null)"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | 1 | .t | /row/*[1] | %(t = $.t; a = <-x)", "rows.json"],
        "%(t = 1; a = null)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
