//! `$thread` inside a quantified group over a link graph: the number
//! of each walk among those in flight in one repetition, the exact
//! walk's, one walk per history, in the walk's order (rulings
//! 2026-11-23). The engine has three shorter forms of a walk, each
//! with fewer walks in flight: the set walk (one arrival per node),
//! the merge under an acyclic promise, the search by total under a
//! cost budget. A group whose body reads the word is walked in none
//! of them, so the number does not depend on the form.
//!
//! The graph: A to B and C; B and C to D; D to E and F; E to G. Two
//! walks reach D, so four stand at E and F after three repetitions
//! and two reach G. Every edge costs 10 EUR.

use std::path::{Path, PathBuf};

const GRAPH: &str = r#"{"nodes": [{"name": "A"}, {"name": "B"}, {"name": "C"}, {"name": "D"},
           {"name": "E"}, {"name": "F"}, {"name": "G"}],
 "links": [{"from": "A", "to": "B", "kind": "x", "fare": 10},
           {"from": "A", "to": "C", "kind": "x", "fare": 10},
           {"from": "B", "to": "D", "kind": "x", "fare": 10},
           {"from": "C", "to": "D", "kind": "x", "fare": 10},
           {"from": "D", "to": "E", "kind": "x", "fare": 10},
           {"from": "D", "to": "F", "kind": "x", "fare": 10},
           {"from": "E", "to": "G", "kind": "x", "fare": 10}]}"#;

const REFS: &str = "ref /links/*::from --> /nodes/*[::name = $];\n\
                    ref /links/*::to --> /nodes/*[::name = $];\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-walkord-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("g.json"), GRAPH).unwrap();
    // the same graph with the way through C dearer: one lightest
    // walk to every node, no tie
    let dearer = GRAPH.replacen(
        r#"{"from": "A", "to": "C", "kind": "x", "fare": 10}"#,
        r#"{"from": "A", "to": "C", "kind": "x", "fare": 20}"#,
        1,
    );
    assert_ne!(dearer, GRAPH);
    std::fs::write(dir.join("dearer.json"), dearer).unwrap();
    let edge = "edge /links/*: ::from -- ::to as ::kind weights(::fare<_EUR>)";
    std::fs::write(dir.join("plain.model"), format!("{REFS}{edge};\n")).unwrap();
    std::fs::write(
        dir.join("acyclic.model"),
        format!("{REFS}{edge} acyclic;\n"),
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, model: &str, query: &str) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--model", model, query, "g.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The answer under a frontier bound of one, or the refusal. The
/// exact walk of this graph has four walks in flight over two nodes
/// after three repetitions and is refused by name; a form that holds
/// one walk per node answers.
fn bounded(dir: &Path, model: &str, data: &str, query: &str) -> Result<String, String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--frontier-bound", "1", "--model", model, query, data])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    match out.status.success() {
        true => Ok(String::from_utf8(out.stdout).unwrap().trim().to_string()),
        false => Err(String::from_utf8_lossy(&out.stderr).to_string()),
    }
}

/// The answer's lines.
fn lines(dir: &Path, model: &str, query: &str) -> Vec<String> {
    let (success, out, err) = qua(dir, model, query);
    assert!(success, "{query}: {err}");
    out.lines().map(str::to_string).collect()
}

const FROM_A: &str = r#"/nodes/*[::name = "A"]"#;

/// The walks are numbered as they stand before each element: the push
/// after the step numbers the walks the step made. Two, two, four.
#[test]
fn a_push_shows_each_walks_number_in_its_repetition() {
    let d = fixture("push");
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{FROM_A}(->* .t($thread)){{1;3}} | %(::name; t = $.t)")
        ),
        [
            r#"%(name = "B"; t = 1)"#,
            r#"%(name = "C"; t = 2)"#,
            r#"%(name = "D"; t = 1)"#,
            r#"%(name = "D"; t = 2)"#,
            r#"%(name = "E"; t = 1)"#,
            r#"%(name = "F"; t = 2)"#,
            r#"%(name = "E"; t = 3)"#,
            r#"%(name = "F"; t = 4)"#,
        ]
    );
    // the thread that entered is one thread through every repetition
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{FROM_A}(->* .t($THREAD)){{1;3}} | $.t")
        ),
        ["1"; 8]
    );
}

/// An open quantifier with the proximal reach is the set walk's form:
/// one arrival per node, so one walk would stand at D where the exact
/// walk has two. The body reads `$thread`, and the answer is the
/// counted form's (it was nothing: no walk was number 2).
#[test]
fn an_open_quantifier_numbers_the_exact_walks() {
    let d = fixture("open");
    let counted = format!(r#"{FROM_A}(->*[$iter < 3 || $thread = 2]){{1;3}}[::name = "E"]?::name"#);
    let open = format!(r#"{FROM_A}(->*[$iter < 3 || $thread = 2])+[::name = "E"]?::name"#);
    assert_eq!(lines(&d, "plain.model", &counted), ["E"]);
    assert_eq!(lines(&d, "plain.model", &open), ["E"]);
    // looked at, the two walks that reach E are the first and the
    // third of the four in flight
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}(->* .t($thread))+[::name = "E"]? | $.t"#)
        ),
        ["1", "3"]
    );
}

/// An acyclic promise changes no answer: its merge of the histories
/// that arrive at one node by one edge is not made where the body
/// reads `$thread` (the two walks at E were one, and no walk was
/// number 3).
#[test]
fn an_acyclic_promise_changes_no_number() {
    let d = fixture("promise");
    let q = format!(r#"{FROM_A}(->*[$iter < 4 || $thread = 3]){{1;4}}[::name = "G"]?::name"#);
    assert_eq!(lines(&d, "plain.model", &q), ["G"]);
    assert_eq!(lines(&d, "acyclic.model", &q), ["G"]);
}

/// Under a cost budget the walks of a repetition are numbered as
/// under a count (ruling 2026-11-23: "drop the special case"); the
/// lightest reach is then not searched by total, which takes its
/// walks one at a time and never makes the dearer ones.
#[test]
fn a_cost_budget_numbers_its_walks() {
    let d = fixture("budget");
    // the first walk of every repetition goes on: one way to each
    // node, the start at no cost with it
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{FROM_A}(->*[$thread = 1]){{;300_EUR}}::name")
        ),
        ["A", "B", "C", "D", "E", "F", "G"]
    );
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}(->*[$iter < 3 || $thread = 2]){{;300_EUR}}[::name = "E"]?::name"#)
        ),
        ["E"]
    );
    // the two lightest walks to E tie; each shows its number
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(
                r#"{FROM_A}(->* .t($thread)){{;300_EUR}}[::name = "E"]? | %(t = $.t; fare = $total)"#
            )
        ),
        ["%(t = 1; fare = 30_EUR)", "%(t = 3; fare = 30_EUR)"]
    );
    // without the word the search answers the same two walks
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}(->*){{;300_EUR}}[::name = "E"]? | $total"#)
        ),
        ["30_EUR", "30_EUR"]
    );
}

/// What the exact walk is refused with under a frontier bound of one.
const EXACT: &str = "4 expansion paths in flight over 2 nodes";

#[track_caller]
fn exact(answer: Result<String, String>) {
    match answer {
        Ok(out) => panic!("a shorter form ran: {out}"),
        Err(e) => assert!(e.contains("FRONTIER_BOUND") && e.contains(EXACT), "{e}"),
    }
}

/// The set walk still runs for a group that does not read `$thread`,
/// and for one that reads the other two ordinals, a nested group's
/// own `$thread` included; the word in the group's own body, in a
/// condition or in a push, is what turns it off.
#[test]
fn only_the_word_turns_the_set_walk_off() {
    let d = fixture("set");
    let nearest = |body: &str| {
        bounded(
            &d,
            "plain.model",
            "g.json",
            &format!(r#"{FROM_A}({body})+[::name = "G"]?::name"#),
        )
    };
    for body in [
        "->*",
        "->*[$THREAD = 1]",
        "->*[$ord > 0]",
        "->*(->*[$thread > 0]){1;1}",
    ] {
        assert_eq!(nearest(body), Ok("G".to_string()), "{body}");
    }
    exact(nearest("->*[$thread > 0]"));
    exact(nearest("->* .t($thread)"));
}

/// The merge under an acyclic promise still runs without the word:
/// the same query is refused under the plain model, where no promise
/// merges the two histories at E.
#[test]
fn only_the_word_turns_the_promises_merge_off() {
    let d = fixture("merge");
    let within = |model: &str, body: &str| {
        bounded(
            &d,
            model,
            "g.json",
            &format!(r#"{FROM_A}({body}){{1;4}}[::name = "G"]?::name"#),
        )
    };
    assert_eq!(within("acyclic.model", "->*"), Ok("G".to_string()));
    assert_eq!(
        within("acyclic.model", "->*[$THREAD = 1]"),
        Ok("G".to_string())
    );
    exact(within("plain.model", "->*"));
    exact(within("acyclic.model", "->*[$thread > 0]"));
}

/// The search by total still runs without the word: it settles each
/// node at its least total and never holds the dearer walk through
/// C. A group that records its way is searched too, so the word in a
/// push turns the search off as the word in a condition does.
#[test]
fn only_the_word_turns_the_search_by_total_off() {
    let d = fixture("search");
    let lightest = |body: &str| {
        bounded(
            &d,
            "plain.model",
            "dearer.json",
            &format!(r#"{FROM_A}({body}){{;300_EUR}}[::name = "G"]? | $total"#),
        )
    };
    for body in ["->*", "->*[$THREAD = 1]", "->* .t($THREAD)"] {
        assert_eq!(lightest(body), Ok("40_EUR".to_string()), "{body}");
    }
    exact(lightest("->*[$thread > 0]"));
    exact(lightest("->* .t($thread)"));
}

/// A group nested in another group's alternative is entered by a
/// walk of that group, and its guard stands in the outer group:
/// `$thread` there is the entering walk's number (it read the
/// entering thread's, so `[$thread = 2]` kept nothing).
#[test]
fn a_nested_groups_guard_reads_the_walk_that_entered() {
    let d = fixture("nested");
    let through = |number: usize| {
        lines(
            &d,
            "plain.model",
            &format!(
                "{FROM_A}(->* .f(::name) (->*){{1}}[$thread = {number}]){{1}} | @(::name; $.f)"
            ),
        )
    };
    // the first walk went through B, the second through C
    assert_eq!(through(1), [r#"@("D"; "B")"#]);
    assert_eq!(through(2), [r#"@("D"; "C")"#]);
    assert!(through(3).is_empty());
}

/// The counts in a group (the user's ruling of 2026-12-02): a group
/// is an element of the path, so `$NTHREADS` in it is the number of
/// threads taking it, as `$THREAD` is the thread that entered. The
/// walks of a repetition are numbered as they are taken, and their
/// count is not at hand while they are: `$nthreads` is refused there
/// when the query is parsed.
#[test]
fn a_group_is_counted_by_the_threads_that_take_it() {
    let d = fixture("counts");
    let from_two = r#"/nodes/*[::name = "A" || ::name = "D"]"#;
    // two threads enter: the walks of the second
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{from_two}(->*[$THREAD = $NTHREADS]){{1;1}}::name")
        ),
        ["E", "F"]
    );
    // one thread enters, whatever the repetition
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{FROM_A}(->* .t($NTHREADS)){{1;2}} | $.t")
        ),
        ["1", "1", "1", "1"]
    );
    for body in ["->*[$nthreads = 1]", "->* .t($nthreads)"] {
        let (success, out, err) = qua(&d, "plain.model", &format!("{FROM_A}({body}){{1;3}}::name"));
        assert!(!success, "{body} answered: {out}");
        assert!(
            err.starts_with(
                "error SYNTAX (query): parse error: '$nthreads' counts the threads a subcontext \
                 has in flight; in a repeated group of a path '$thread' numbers the walks of a \
                 repetition as they are taken, and their count is not at hand until the \
                 repetition is whole"
            ),
            "{body}: {err}"
        );
    }
}
