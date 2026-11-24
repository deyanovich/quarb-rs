//! The three ordinals (rulings 2026-11-23).
//!
//! `$THREAD` is a global: the ordinal of the thread at the top of
//! the query, read wherever a thread stands. After a pipe it is the
//! thread's number in the context; at a step it is the ordinal of
//! the thread taking the step, a node under test being no thread
//! until the predicates have passed it; inside parentheses, a group
//! or a subcontext, and in a join condition it is the ordinal of the
//! thread that entered, at every step and after a pipe inside.
//!
//! `$thread` is the ordinal among the threads that parentheses have
//! in flight, counted from one for each thread that entered. `$ord`
//! is the ordinal within a condition in brackets asked inside one
//! thread (a step's nodes, a value's items) or within an iteration
//! pipe. Each of the two is refused when the query is parsed where
//! nothing of its kind stands around it.
//!
//! Through 0.73 the one word was `$ORD`: it read null in a step's
//! predicate, numbered the items under `$|`, and inside a
//! subcontext's pipeline numbered the subcontext's own threads.

use quarb::{QueryResult, Value};

/// Two shelves, of three books and of two.
const SHELVES: &str = r#"{"shelves": [
  {"name": "epic", "books": [
    {"title": "Iliad", "year": -750},
    {"title": "Odyssey", "year": -725},
    {"title": "Aeneid", "year": -19}]},
  {"name": "history", "books": [
    {"title": "Histories", "year": -430},
    {"title": "History of the Peloponnesian War", "year": -400}]}]}"#;

fn rows(q: &str) -> Vec<String> {
    let doc = quarb_json::JsonAdapter::parse(SHELVES).unwrap();
    match quarb::run(q, &doc).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
        other => panic!("{q}: expected values, got {other:?}"),
    }
}

fn refused(q: &str) -> String {
    let doc = quarb_json::JsonAdapter::parse(SHELVES).unwrap();
    match quarb::run(q, &doc) {
        Ok(v) => panic!("{q}: expected a refusal, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

const EPIC: [&str; 3] = [r#""Iliad""#, r#""Odyssey""#, r#""Aeneid""#];
const HISTORY: [&str; 2] = [r#""Histories""#, r#""History of the Peloponnesian War""#];
const ALL: [&str; 5] = [
    r#""Iliad""#,
    r#""Odyssey""#,
    r#""Aeneid""#,
    r#""Histories""#,
    r#""History of the Peloponnesian War""#,
];

/// At a step `$THREAD` is the ordinal of the thread taking it: the
/// last step is taken by the two `books` threads, and the predicate
/// asks of every book which of them brought it there.
#[test]
fn at_a_step_the_thread_is_the_one_taking_it() {
    assert_eq!(rows("/shelves/*/books/*[$THREAD = 1]::title"), EPIC);
    assert_eq!(rows("/shelves/*/books/*[$THREAD = 2]::title"), HISTORY);
    assert_eq!(rows("/shelves/*/books[$THREAD = 2]/*::title"), HISTORY);
    // one thread takes the step from `shelves`, so every shelf holds
    assert_eq!(
        rows("/shelves/*[$THREAD = 1]::name"),
        [r#""epic""#, r#""history""#]
    );
    // written after the step is made, it chooses among the new
    // threads
    assert_eq!(rows("/shelves/* | [$THREAD = 1] | ::name"), [r#""epic""#]);
    assert_eq!(
        rows("/shelves/*/books/* @| [$THREAD <= 2] | %($THREAD; ::title)"),
        [
            r#"%(THREAD = 1; title = "Iliad")"#,
            r#"%(THREAD = 2; title = "Odyssey")"#,
        ]
    );
}

/// Navigation resumed after a pipe numbers its threads as the same
/// path written without the pipe does, though each thread's
/// continuation is walked by itself.
#[test]
fn navigation_after_a_pipe_numbers_across_its_threads() {
    assert_eq!(rows("/shelves/* | /books/*[$THREAD = 2]::title"), HISTORY);
    assert_eq!(rows("/shelves/* | /books[$THREAD = 1]/*::title"), EPIC);
}

/// Inside a group, quantified or not, every step and the guard
/// after it read the thread that entered; the same path written
/// flat numbers the threads in flight at each step.
#[test]
fn inside_a_group_the_thread_is_the_one_that_entered() {
    assert_eq!(rows("/shelves/*(/books/*[$THREAD = 2])::title"), HISTORY);
    assert_eq!(rows("/shelves/*(/*/*[$THREAD = 2])::title"), HISTORY);
    assert_eq!(rows("/shelves/*/*/*[$THREAD = 2]::title"), EPIC);
    assert_eq!(rows("/shelves/*(/*){2}[$THREAD = 2]::title"), HISTORY);
    assert_eq!(rows("/shelves/*(/*[$THREAD = 2]){2}::title"), HISTORY);
}

/// Inside a subcontext `$THREAD` is the thread that runs it, at
/// every step and after a pipe inside, and through parentheses
/// inside parentheses the thread at the top of the query.
#[test]
fn inside_a_subcontext_the_thread_is_the_one_that_runs_it() {
    assert_eq!(
        rows("/shelves/* | (/books/*[$THREAD = 1]::title)"),
        [r#""Iliad""#, r#""Odyssey""#, r#""Aeneid""#, "null"]
    );
    assert_eq!(
        rows("/shelves/* | (/books/* | [$THREAD = 1] | ::title)"),
        [r#""Iliad""#, r#""Odyssey""#, r#""Aeneid""#, "null"]
    );
    assert_eq!(
        rows("/shelves/* | (/books/* | (::title | %($THREAD; $thread; v = $_)))"),
        [
            r#"%(THREAD = 1; thread = 1; v = "Iliad")"#,
            r#"%(THREAD = 1; thread = 1; v = "Odyssey")"#,
            r#"%(THREAD = 1; thread = 1; v = "Aeneid")"#,
            r#"%(THREAD = 2; thread = 1; v = "Histories")"#,
            r#"%(THREAD = 2; thread = 1; v = "History of the Peloponnesian War")"#,
        ]
    );
}

/// A join condition reads the driver's ordinal: each shelf is
/// joined to a book that stands at its own number.
#[test]
fn a_join_condition_reads_the_driving_thread() {
    assert_eq!(
        rows("/shelves/* <=> ^/shelves/*/books/*[:index = $THREAD] | $$1::title"),
        [r#""Iliad""#, r#""Odyssey""#]
    );
}

/// `$thread` numbers a subcontext's own threads, from one for each
/// thread that entered: one on its first step, then the threads in
/// flight, and after a pipe inside the threads of its context.
#[test]
fn a_subcontexts_own_threads_are_numbered_from_one() {
    assert_eq!(rows("/shelves/* | (/books[$thread = 1]/*::title)"), ALL);
    // the second step is taken by the one `books` thread
    assert_eq!(
        rows("/shelves/* | (/books/*[$thread = 2]::title)"),
        ["null", "null"]
    );
    assert_eq!(
        rows("/shelves/* | (/books/* | [$thread = 1] | ::title)"),
        [r#""Iliad""#, r#""Histories""#]
    );
    assert_eq!(
        rows("/shelves/* | (/books/* | %($THREAD; $thread; t = ::title))"),
        [
            r#"%(THREAD = 1; thread = 1; t = "Iliad")"#,
            r#"%(THREAD = 1; thread = 2; t = "Odyssey")"#,
            r#"%(THREAD = 1; thread = 3; t = "Aeneid")"#,
            r#"%(THREAD = 2; thread = 1; t = "Histories")"#,
            r#"%(THREAD = 2; thread = 2; t = "History of the Peloponnesian War")"#,
        ]
    );
    // a path read as an operand is a subcontext, parentheses written
    // or not
    assert_eq!(
        rows("/shelves/* | %(n = ::name; t = /books[$thread = 1]/*[1]::title)"),
        [
            r#"%(n = "epic"; t = "Iliad")"#,
            r#"%(n = "history"; t = "Histories")"#,
        ]
    );
}

/// Inside a group `$thread` numbers the walks in flight at each
/// element, from one for each thread that entered.
#[test]
fn a_groups_walks_are_numbered_from_one() {
    // of each shelf's two children the second is `books`
    assert_eq!(rows("/shelves/*(/*/*[$thread = 2])::title"), ALL);
    assert_eq!(rows("/shelves/*(/books/*[$thread = 1])::title"), ALL);
    assert!(rows("/shelves/*(/books/*[$thread = 2])::title").is_empty());
    // a repetition begins with the walks the one before it left: the
    // first with the one that entered
    assert!(rows("/shelves/*(/*[$thread = 2]){2}::title").is_empty());
}

/// A push inside a group is made by the walk that stands there: it
/// reads the walk's number as `$thread` and the thread that entered
/// as `$THREAD`, the read to look at the numbers by (both were null
/// there in the first build of the three ordinals).
#[test]
fn a_push_inside_a_group_reads_the_two_thread_ordinals() {
    assert_eq!(
        rows("/shelves/*(/books/* .b($thread)) | %(t = ::title; b = $.b)"),
        [
            r#"%(t = "Iliad"; b = 1)"#,
            r#"%(t = "Odyssey"; b = 2)"#,
            r#"%(t = "Aeneid"; b = 3)"#,
            r#"%(t = "Histories"; b = 1)"#,
            r#"%(t = "History of the Peloponnesian War"; b = 2)"#,
        ]
    );
    assert_eq!(
        rows("/shelves/*(/books/* .b($THREAD)) | %(t = ::title; b = $.b)"),
        [
            r#"%(t = "Iliad"; b = 1)"#,
            r#"%(t = "Odyssey"; b = 1)"#,
            r#"%(t = "Aeneid"; b = 1)"#,
            r#"%(t = "Histories"; b = 2)"#,
            r#"%(t = "History of the Peloponnesian War"; b = 2)"#,
        ]
    );
    // the condition and the push of one group read one number
    assert_eq!(
        rows("/shelves/*(/books/*[$THREAD = 2] .b($THREAD)) | %(t = ::title; b = $.b)"),
        [
            r#"%(t = "Histories"; b = 2)"#,
            r#"%(t = "History of the Peloponnesian War"; b = 2)"#,
        ]
    );
}

/// `$thread` is refused with no parentheses around it (a group's
/// guard stands after its parentheses, outside them). Under a cost
/// budget it is read as under a count (ruling 2026-11-23; the walks
/// of a link graph are in qua's `walk_ordinals` tests).
#[test]
fn the_group_thread_is_refused_with_no_parentheses() {
    const WHY: &str = "'$thread' reads a group or a subcontext around it, and none encloses \
                       it here; the query's thread is '$THREAD'";
    for q in [
        "/shelves/* | $thread",
        "/shelves/*[$thread = 1]",
        "/shelves/*(/books|/name)[$thread = 1]",
        "/shelves/* | %(n = ::name; t = ($thread))",
    ] {
        let e = refused(q);
        assert!(e.contains(WHY), "{q}: {e}");
    }
    // the guard of a budgeted group stands outside it too
    let e = refused("/shelves/*(/books/*){;300_EUR}[$thread = 1]");
    assert!(e.contains(WHY), "{e}");
}

/// In a step's condition `$ord` is what a number in the brackets
/// counts: the step's nodes from one origin, after the predicates
/// to its left.
#[test]
fn a_steps_condition_counts_its_own_nodes() {
    assert_eq!(
        rows("/shelves/*/books/*[$ord = 2]::title"),
        rows("/shelves/*/books/*[2]::title")
    );
    assert_eq!(
        rows("/shelves/*/books/*[$ord = 2]::title"),
        [r#""Odyssey""#, r#""History of the Peloponnesian War""#]
    );
    assert_eq!(
        rows("/shelves/*/books/*[$ord mod 2 = 1]::title"),
        [r#""Iliad""#, r#""Aeneid""#, r#""Histories""#]
    );
    // it counts what the predicate before it kept, and the one after
    // it tests what it kept: the order of the brackets, as with a
    // number
    assert_eq!(
        rows("/shelves/*/books/*[::year > -740][$ord = 1]::title"),
        rows("/shelves/*/books/*[::year > -740][1]::title")
    );
    assert_eq!(
        rows("/shelves/*/books/*[::year > -740][$ord = 1]::title"),
        [r#""Odyssey""#, r#""Histories""#]
    );
    assert_eq!(
        rows("/shelves/*/books/*[$ord = 1][::year > -740]::title"),
        [r#""Histories""#]
    );
    // within one condition it is the node's number as the brackets
    // found it
    assert_eq!(
        rows("/shelves/*/books/*[$ord = 2 && ::year > -740]::title"),
        [r#""Odyssey""#, r#""History of the Peloponnesian War""#]
    );
    assert_eq!(
        rows(r#"/shelves/*/books/*[::title = "Odyssey" || $ord = 1]::title"#),
        [r#""Iliad""#, r#""Odyssey""#, r#""Histories""#]
    );
    // the two words in one condition: the first book of the first
    // thread, the second of the second
    assert_eq!(
        rows("/shelves/*/books/*[$ord = $THREAD]::title"),
        [r#""Iliad""#, r#""History of the Peloponnesian War""#]
    );
}

/// The counted walk tests its nodes one at a time and takes no step
/// whose condition reads an ordinal: the count is the ordinary
/// walk's.
#[test]
fn the_counted_walk_leaves_the_ordinals_to_the_ordinary_one() {
    assert_eq!(rows("/shelves/*/books/* @| count"), ["5"]);
    assert_eq!(rows("/shelves/*/books/*[$ord = 1] @| count"), ["2"]);
    assert_eq!(rows("/shelves/*/books/*[$THREAD = 1] @| count"), ["3"]);
}

/// On a value and under the iteration pipe `$ord` is the item's
/// number and `$THREAD` the ordinal of the thread that holds the
/// list.
#[test]
fn a_values_items_are_numbered_by_the_local_word() {
    assert_eq!(rows("= @(5; 6; 7) | $_[$ord = 2]"), ["@(6)"]);
    assert_eq!(rows("= @(5; 6; 7) | $_[$ord > 1]"), ["@(6; 7)"]);
    assert_eq!(rows("= @(5; 6; 7) $| [$ord > 1]"), ["@(6; 7)"]);
    assert_eq!(rows("= @(5; 6; 7) | $_[$THREAD = 1]"), ["@(5; 6; 7)"]);
    assert_eq!(rows("= @(5; 6; 7) $| [$THREAD = 2]"), ["@()"]);
    // a record names its field by the word
    assert_eq!(
        rows("= @(5; 6; 7) $| %($ord; v = $_)"),
        ["@%(@(ord; v); %(1; 5); %(2; 6); %(3; 7))"]
    );
    assert_eq!(
        rows("/shelves/* | ::name $| %($THREAD; $ord; v = $_)"),
        [
            r#"%(THREAD = 1; ord = 1; v = "epic")"#,
            r#"%(THREAD = 2; ord = 1; v = "history")"#,
        ]
    );
    // a pipeline nested in the pipe's command reads outward to the
    // item, past a bracket that chooses threads
    assert_eq!(rows("= @(5; 6; 7) $| ($_ | + $ord)"), ["@(6; 8; 10)"]);
    assert_eq!(rows("= @(5; 6; 7) $| ($_ | [$ord > 1])"), ["@(null; 6; 7)"]);
    // an ordinal computed there: the item before
    assert_eq!(rows("= @(5; 6; 7) $| (@_[$ord - 1])"), ["@(null; 5; 6)"]);
}

/// `$ord` is refused where nothing is asked inside one thread: with
/// no construct around it, and in a bracket after a pipe, which
/// chooses among threads.
#[test]
fn the_local_ordinal_is_refused_with_nothing_around_it() {
    const NONE: &str = "'$ord' reads a bracket's condition or an iteration pipe around it, and \
                        none encloses it here; the thread's ordinal is '$THREAD'";
    for q in [
        "/shelves/* | $ord",
        "/shelves/* | %(n = $ord)",
        "= @(5; 6) | $_[$ord + 1]",
    ] {
        let e = refused(q);
        assert!(e.contains(NONE), "{q}: {e}");
    }
    // the refusal names the threads' own word where the bracket
    // stands: at the top of the query, and inside parentheses
    const THREADS: &str = "'$ord' numbers the items or nodes inside one thread, and this bracket \
                           chooses threads: their ordinal is";
    for (q, word) in [
        ("/shelves/*/books/* @| [$ord = 1]", "'$THREAD'"),
        ("/shelves/*/books/* | [$ord = 1]", "'$THREAD'"),
        (
            "/shelves/* | (/books/* @| [$ord = 1] | ::title)",
            "'$thread'",
        ),
    ] {
        let e = refused(q);
        assert!(e.contains(&format!("{THREADS} {word}")), "{q}: {e}");
    }
}

/// An ordinal word alone in brackets is a number to choose by: the
/// bracket compares its own ordinal with it. Where the word is that
/// own ordinal the comparison holds for everything, and the form is
/// refused (ruling 2026-11-23: "refuse if tautology"). On a value
/// the thread's ordinal is a number to read by.
#[test]
fn a_lone_ordinal_word_is_refused_where_it_is_the_brackets_own() {
    // (the number that picks a thread is written after the
    // aggregation pipe: `| [2]` is itself refused, and the advice
    // named it)
    for (q, word, number) in [
        ("/shelves/*/books/*[$ord]", "$ord", "[2]"),
        ("= @(5; 6; 7) $| [$ord]", "$ord", "[2]"),
        ("/shelves/* @| [$THREAD]", "$THREAD", "@| [2]"),
        ("/shelves/* | [$THREAD]", "$THREAD", "@| [2]"),
        (
            "/shelves/* | (/books/* @| [$thread] | ::title)",
            "$thread",
            "@| [2]",
        ),
    ] {
        let e = refused(q);
        assert!(
            e.contains(&format!(
                "'[{word}]' compares the bracket's own ordinal with itself and holds for \
                 everything: compare it, '[{word} = 2]', or write the number, '{number}'"
            )),
            "{q}: {e}"
        );
    }
    // `$ord` is never the own ordinal of a bracket that chooses
    // threads: with no construct around the bracket it is refused as
    // a read of nothing, and inside one it is a number to pick a
    // thread by, `[$thread = $ord]`
    let e = refused("/shelves/*/books/* @| [$ord]");
    assert!(
        e.contains(
            "'$ord' numbers the items or nodes inside one thread, and this bracket chooses \
             threads: their ordinal is '$THREAD'"
        ),
        "{e}"
    );
    assert_eq!(rows("= @(5; 6; 7) $| ($_ | [$ord])"), ["@(5; null; null)"]);
    // each shelf's book at the shelf's own ordinal
    assert_eq!(
        rows("/shelves/* | (/books/*::title @| @)[$THREAD]"),
        [r#""Iliad""#, r#""History of the Peloponnesian War""#]
    );
    assert_eq!(rows("= @(5; 6; 7) | $_[$THREAD]"), ["5"]);
}

/// Where a number in the brackets is refused, a condition that
/// reads `$ord` is refused the same way: on a group, and after a
/// join condition.
#[test]
fn the_local_ordinal_is_refused_where_a_number_is() {
    let e = refused("/shelves/*(/books|/name)[$ord = 1]");
    assert!(
        e.contains("a group's condition has no ordinal of its own to read ('$ord')"),
        "{e}"
    );
    let e = refused("/shelves/* <=> ^/shelves/*/books/*[::year < $$0::x][$ord = 1] | $$1::title");
    assert!(
        e.contains("an ordinal predicate after a join condition is ambiguous"),
        "{e}"
    );
}

/// A number made of an ordinal word other than the bracket's own
/// picks by the bracket's own ordinal (ruling 2026-11-23: "This
/// feature does something, I don't see a compelling reason to ban
/// it"). At a step the own ordinal is `$ord`: `[$THREAD]` picks as
/// `[$ord = $THREAD]` does, the k-th node of the k-th thread. It is
/// an ordinal as a register in brackets is: arithmetic goes with it,
/// a negative number counts from the end, and it counts what the
/// brackets to its left kept.
#[test]
fn a_number_of_another_ordinal_picks_by_the_brackets_own() {
    const DIAGONAL: [&str; 2] = [r#""Iliad""#, r#""History of the Peloponnesian War""#];
    assert_eq!(rows("/shelves/*/books/*[$THREAD]::title"), DIAGONAL);
    assert_eq!(
        rows("/shelves/*/books/*[$THREAD]::title"),
        rows("/shelves/*/books/*[$ord = $THREAD]::title")
    );
    assert_eq!(
        rows("/shelves/*/books/*[$THREAD + 1]::title"),
        [r#""Odyssey""#]
    );
    // the first node of each odd thread; whole threads are kept by
    // the comparison
    assert_eq!(
        rows("/shelves/*/books/*[$THREAD mod 2]::title"),
        [r#""Iliad""#]
    );
    assert_eq!(rows("/shelves/*/books/*[$THREAD mod 2 = 1]::title"), EPIC);
    assert_eq!(
        rows("/shelves/*/books/*[-$THREAD]::title"),
        [r#""Aeneid""#, r#""Histories""#]
    );
    assert_eq!(
        rows("/shelves/* | .n(1) | /books/*[$.n + $THREAD]::title"),
        [r#""Odyssey""#]
    );
    // the order of the brackets, as with a number
    assert_eq!(
        rows("/shelves/*/books/*[::year < 0][$THREAD]::title"),
        DIAGONAL
    );
    assert_eq!(
        rows("/shelves/*/books/*[$THREAD][::year < -700]::title"),
        [r#""Iliad""#]
    );
    // inside a group both thread ordinals are other words
    assert_eq!(rows("/shelves/*(/books/*[$THREAD])::title"), DIAGONAL);
    assert_eq!(
        rows("/shelves/*(/books/*[$thread])::title"),
        [r#""Iliad""#, r#""Histories""#]
    );
}

/// After a pipe the bracket chooses threads. Inside parentheses its
/// own ordinal is `$thread`, so `$THREAD` there is a number to pick
/// by: `@| [$THREAD]` is `[$thread = $THREAD]`, after either pipe.
/// In an iteration pipe's bracket the own ordinal is the items'
/// `$ord`, and `$THREAD` picks the item.
#[test]
fn after_a_pipe_the_number_picks_among_the_threads() {
    const DIAGONAL: [&str; 2] = [r#""Iliad""#, r#""History of the Peloponnesian War""#];
    assert_eq!(
        rows("/shelves/* | (/books/* @| [$THREAD] | ::title)"),
        DIAGONAL
    );
    assert_eq!(
        rows("/shelves/* | (/books/* | [$THREAD] | ::title)"),
        DIAGONAL
    );
    assert_eq!(
        rows("/shelves/* | (/books/* @| [$THREAD] | ::title)"),
        rows("/shelves/* | (/books/* @| [$thread = $THREAD] | ::title)")
    );
    assert_eq!(
        rows("/shelves/* | (/books/* @| [-$THREAD] | ::title)"),
        [r#""Aeneid""#, r#""Histories""#]
    );
    // the second shelf has no third thread
    assert_eq!(
        rows("/shelves/* | (/books/* @| [$THREAD + 1] | ::title)"),
        [r#""Odyssey""#, "null"]
    );
    assert_eq!(rows("= @(5; 6; 7) $| [$THREAD]"), ["@(5)"]);
}

/// The bracket's own word is no such number, and arithmetic on it
/// alone is neither an ordinal nor a test (ruling 2026-11-24: "Refuse
/// any arithmetic that reads the candidate (unless turned into
/// boolean condition with an equation)"). `[$ord mod 2]` was read for
/// truth and kept the odd ones; it is refused when the query is
/// parsed, and the comparison answers what it answered.
#[test]
fn arithmetic_on_the_brackets_own_word_is_compared_or_refused() {
    for (bare, written) in [
        ("/shelves/*/books/*[$ord mod 2]::title", "$ord mod 2"),
        (
            "/shelves/*/books/* @| [$THREAD mod 2] | ::title",
            "$THREAD mod 2",
        ),
        (
            "/shelves/*/books/* | [$THREAD mod 2] | ::title",
            "$THREAD mod 2",
        ),
        (
            "/shelves/* | (/books/* @| [$thread mod 2] | ::title)",
            "$thread mod 2",
        ),
        ("= @(5; 6; 7) $| [$ord mod 2]", "$ord mod 2"),
        ("/shelves/*/books/*[$ord - 1]::title", "$ord - 1"),
    ] {
        let e = refused(bare);
        assert!(
            e.contains(&format!(
                "'[{written}]' is arithmetic on what the brackets are judging, neither an \
                 ordinal nor a test: compare it, '[{written} = 1]'"
            )),
            "{bare}: {e}"
        );
    }
    // the odd nodes of each thread
    assert_eq!(
        rows("/shelves/*/books/*[$ord mod 2 = 1]::title"),
        [r#""Iliad""#, r#""Aeneid""#, r#""Histories""#]
    );
    // the odd threads, at the top of the query and after either pipe
    for pipe in ["@|", "|"] {
        assert_eq!(
            rows(&format!(
                "/shelves/*/books/* {pipe} [$THREAD mod 2 = 1] | ::title"
            )),
            [
                r#""Iliad""#,
                r#""Aeneid""#,
                r#""History of the Peloponnesian War""#
            ],
            "{pipe}"
        );
    }
    // the odd threads of each subcontext
    assert_eq!(
        rows("/shelves/* | (/books/* @| [$thread mod 2 = 1] | ::title)"),
        [r#""Iliad""#, r#""Aeneid""#, r#""Histories""#]
    );
    assert_eq!(rows("= @(5; 6; 7) $| [$ord mod 2 = 1]"), ["@(5; 7)"]);
    // arithmetic that reads nothing of the candidate is an ordinal
    assert_eq!(
        rows("/shelves/* | .k(1) | /books/*[$.k + 1]::title"),
        rows("/shelves/*/books/*[2]::title")
    );
}

/// Where a number is refused the word is refused with it: on a
/// group, whose repetitions have no one order, and in a join's
/// joined step, where the word is the driving thread's and the
/// bracket would be an ordinal predicate and a join condition at once.
#[test]
fn the_number_is_refused_where_a_position_is() {
    let e = refused("/shelves/*(/books/*)[$THREAD]::title");
    assert!(
        e.contains("a group takes conditional predicates only"),
        "{e}"
    );
    for q in [
        "/shelves/* <=> ^/shelves/1/books/*[$THREAD] | $$1::title",
        "/shelves/* <=> ^/shelves/1/books/*[$ord = $THREAD] | $$1::title",
    ] {
        let e = refused(q);
        assert!(
            e.contains("an ordinal predicate after a join condition is ambiguous"),
            "{q}: {e}"
        );
    }
    // the driving thread's number in a comparison is the join
    // condition it was
    assert_eq!(
        rows("/shelves/* <=>* ^/shelves/1/books/*[:index = $THREAD] | $$1::title"),
        [r#""Iliad""#, r#""Odyssey""#]
    );
}

/// The thread ordinal's earlier spellings are refused naming it,
/// and no ordinal has an outer form.
#[test]
fn the_earlier_spellings_name_the_thread() {
    for old in ["$ORD", "$ordinal"] {
        let e = refused(&format!("/shelves/* | %({old})"));
        assert!(
            e.contains(&format!(
                "'{old}' is retired: the thread's ordinal is '$THREAD'"
            )),
            "{old}: {e}"
        );
    }
    let e = refused("/shelves/* | ($$THREAD)");
    assert!(
        e.contains("'$$THREAD': an ordinal has no outer form"),
        "{e}"
    );
}

/// The ordinals reach every scope a thread has (the review of
/// 2026-11-23: five places read 1 or null). A path read as an
/// operand inside a step's condition reads the thread that takes
/// that step.
#[test]
fn a_path_in_a_steps_condition_reads_the_stepping_thread() {
    assert_eq!(rows("/shelves/*/books[/*[$THREAD = 2]]/*::title"), HISTORY);
    assert_eq!(rows("/shelves/*/books[/*[$THREAD = 1]]/*::title"), EPIC);
    // the same question after a pipe
    assert_eq!(
        rows("/shelves/*/books | [/*[$THREAD = 2]] | /*::title"),
        HISTORY
    );
    // one thread takes the step from `shelves`: no shelf is judged
    // for a second one
    assert!(rows("/shelves/*[/books/*[$THREAD = 2]]::name").is_empty());
}

/// An expression argument of a command after a plain pipe reads the
/// thread's ordinals, as the same command in parentheses does (it
/// read null: `lpad($THREAD + 7; "*")` padded nothing).
#[test]
fn a_commands_argument_reads_the_ordinals() {
    assert_eq!(
        rows(r#"/shelves/* | ::name | lpad($THREAD + 7; "*")"#),
        [r#""****epic""#, r#""**history""#]
    );
    assert_eq!(
        rows(r#"/shelves/* | ::name | lpad($THREAD + 7; "*")"#),
        rows(r#"/shelves/* | ::name | ($_ | lpad($THREAD + 7; "*"))"#)
    );
    assert_eq!(
        rows("/shelves/* | ::missing | default($THREAD)"),
        ["1", "2"]
    );
    // under the iteration pipe the item's number is `$ord`
    assert_eq!(
        rows(r#"= @(5; 6; 7) $| lpad($ord + 1; "*")"#),
        [r#"@("*5"; "**6"; "***7")"#]
    );
}

/// A held quarq applied thread by thread runs its body on one
/// thread, which keeps its number in the context (it read 1 on
/// every thread).
#[test]
fn a_held_quarq_keeps_each_threads_number() {
    for applier in ["&$.f", "&$.f!"] {
        assert_eq!(
            rows(&format!("/shelves/* | .f(q($THREAD)) | {applier}")),
            ["1", "2"],
            "{applier}"
        );
    }
    // a template filled per thread makes the quarqs differ, so each
    // is read on its own
    assert_eq!(
        rows("/shelves/* | .f(q($THREAD * 10 + ${:index})) | &$.f"),
        ["11", "22"]
    );
    assert_eq!(
        rows("/shelves/* | .f(q([$THREAD = 2] | ::name)) | &$.f!"),
        [r#""history""#]
    );
}

/// The counted path tests its nodes with no thread behind them: a
/// condition that reads `$STEPS` takes the ordinary walk (it read
/// zero, and the count was 0). After an aggregation the word is
/// refused inside parentheses as at the top of the query.
#[test]
fn the_step_count_is_read_where_a_path_is_counted() {
    assert_eq!(rows("/shelves/*[$STEPS = 2] @| count"), ["2"]);
    assert_eq!(rows("/shelves/*/books/*[$STEPS = 4] @| count"), ["5"]);
    assert_eq!(
        rows("/shelves/*/books/*[$STEPS = 4][::year < -700] @| count"),
        ["2"]
    );
    for q in [
        "/shelves/* @| count | $STEPS",
        "/shelves/* | (/books/* @| count | $STEPS)",
    ] {
        let e = refused(q);
        assert!(e.contains("'$STEPS' after an aggregation"), "{q}: {e}");
    }
}

/// After a pipe every thread is counted at the first step, one whose
/// anchor answers nothing too: the fourth thread is the fourth.
#[test]
fn a_thread_whose_anchor_misses_is_counted() {
    // the two shelves carry no mark; the two `books` nodes do
    assert_eq!(
        rows("/shelves/* || /shelves/*/books .H | $$.H/*[$THREAD = 4]::title"),
        HISTORY
    );
    assert_eq!(
        rows("/shelves/* || /shelves/*/books .H | $$.H/*[$THREAD = 3]::title"),
        EPIC
    );
}

/// The refusal after `$` names the words the parser takes.
#[test]
fn the_refusal_after_the_dollar_names_the_three_words() {
    let e = refused("= 1 | $x");
    assert!(
        e.contains("'THREAD', 'thread', 'ord', 'STEPS'") && !e.contains("'ORD'"),
        "{e}"
    );
}
