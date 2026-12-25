//! `$NTHREADS` and `$nthreads` (the user's rulings of 2026-12-01:
//! "It would be nice to have $NTHREADS (= count(@_))", and the twin in
//! lower case; and of 2026-12-02: "always pair $NTHREADS with
//! $THREAD"): the numbers `$THREAD` and `$thread` run up to, the
//! number of values the ordinal takes where it stands.
//!
//! After a pipe `$NTHREADS` is the count of the context the command
//! at the top of the query stands in, what `(@_ | count)` answers
//! there, and it is that number from inside parentheses and under a
//! map pipe too, as `$THREAD` stays the top thread's ordinal. Where
//! the ordinal numbers something else the count is of that: the
//! threads taking a step, in the step's condition; the groups of a
//! fold and the partitions of a push, in what is computed for one;
//! the whole context, in a window's body. `$nthreads` is the same of
//! `$thread`. Where the count is not at hand the read is refused in
//! so many words.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-thread-counts-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("ctx.json"),
        r#"{"a": [10, 20, 30, 40], "b": [[1, 2], [3], [4, 5, 6]]}"#,
    )
    .unwrap();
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

fn run(dir: &Path, query: &str) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(command_line(&[query, "ctx.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

fn ok(dir: &Path, query: &str) -> String {
    let (ok, out, err) = run(dir, query);
    assert!(ok && err.is_empty(), "{query}: {out}\n{err}");
    out
}

fn refused(dir: &Path, query: &str) -> String {
    let (ok, out, err) = run(dir, query);
    assert!(!ok, "{query} answered: {out}");
    err
}

#[test]
fn the_count_of_the_querys_context() {
    let d = dir("top");
    assert_eq!(ok(&d, "/a/* | $NTHREADS"), "4 4 4 4");
    // what `(@_ | count)` answers, in every position of a command
    // that runs on each thread
    for (word, written) in [
        ("/a/* | $NTHREADS", "/a/* | (@_ | count)"),
        (
            "/a/* | $THREAD * 10 + $NTHREADS",
            "/a/* | $THREAD * 10 + (@_ | count)",
        ),
    ] {
        assert_eq!(ok(&d, word), ok(&d, written), "{word}");
    }
    assert_eq!(
        ok(&d, "/a/* | %(v = ::; i = $THREAD; n = $NTHREADS)"),
        "%(v = 10; i = 1; n = 4) %(v = 20; i = 2; n = 4) %(v = 30; i = 3; n = 4) \
         %(v = 40; i = 4; n = 4)"
    );
    assert_eq!(
        ok(&d, r#"/a/* | "${THREAD} of ${NTHREADS}""#),
        "1 of 4 2 of 4 3 of 4 4 of 4"
    );
    // the topic one place on, wrapped at the end: the ruling's own use
    assert_eq!(
        ok(&d, "/a/* | :: | @_[($THREAD mod $NTHREADS) + 1]"),
        "20 30 40 10"
    );
    // at the calculator's head the context is the one thread
    assert_eq!(ok(&d, "= 5 | $NTHREADS"), "1");
    // a held quarq applied to each thread reads the context it is
    // applied in
    assert_eq!(ok(&d, "/a/* | .f(q($NTHREADS)) | &$.f"), "4 4 4 4");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_count_in_brackets_is_a_number() {
    let d = dir("brackets");
    // the last thread, and the one before it
    assert_eq!(ok(&d, "/a/* | [$THREAD = $NTHREADS] | ::"), "40");
    assert_eq!(ok(&d, "/a/* @| [$NTHREADS] | ::"), "40");
    assert_eq!(ok(&d, "/a/* @| [$NTHREADS - 1] | ::"), "30");
    assert_eq!(ok(&d, "/a/* @| [1..($NTHREADS - 2)] | ::"), "10 20");
    // a condition on it holds for every thread or for none
    assert_eq!(ok(&d, "/a/* | [$NTHREADS > 3] | ::"), "10 20 30 40");
    // on a value's brackets
    assert_eq!(ok(&d, "/a/* | :: | @_[$NTHREADS]"), "40 40 40 40");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn inside_parentheses_each_word_counts_its_own_context() {
    let d = dir("inside");
    // `$thread` runs up to `$nthreads`, thread by thread that entered
    assert_eq!(
        ok(&d, "/b/* | (/* | $thread * 10 + $nthreads)"),
        "12 22 11 13 23 33"
    );
    assert_eq!(
        ok(&d, "/b/* | (/* | $nthreads)"),
        ok(&d, "/b/* | (/* | (@_ | count))")
    );
    // `$NTHREADS` stays the count at the top, as `$THREAD` stays the
    // top thread's ordinal
    assert_eq!(ok(&d, "/b/* | (/* | $NTHREADS)"), "3 3 3 3 3 3");
    assert_eq!(ok(&d, "/b/* | (/* | $THREAD)"), "1 1 2 3 3 3");
    // the last node of each thread's own
    assert_eq!(ok(&d, "/b/* | (/* @| [$nthreads] | ::)"), "2 3 6");
    let _ = std::fs::remove_dir_all(&d);
}

/// Under a map pipe the items are one thread's, and the words count
/// threads: the context that thread stands in, as `$THREAD` stays its
/// ordinal. (The first build answered the number of items.)
#[test]
fn under_a_map_pipe_the_threads_are_counted_not_the_items() {
    let d = dir("items");
    assert_eq!(ok(&d, "= @(1; 2; 3) $| $NTHREADS"), "@(1; 1; 1)");
    assert_eq!(
        ok(&d, "/b/* | @(1; 2) $| $THREAD * 10 + $NTHREADS"),
        "@(13; 13) @(23; 23) @(33; 33)"
    );
    assert_eq!(
        ok(&d, "/b/* | (/* | @(7; 8) $| $thread * 10 + $nthreads)"),
        "@(12; 12) @(22; 22) @(11; 11) @(13; 13) @(23; 23) @(33; 33)"
    );
    assert_eq!(
        ok(&d, "/b/* | (/* | @(7; 8) $| $NTHREADS)"),
        "@(3; 3) @(3; 3) @(3; 3) @(3; 3) @(3; 3) @(3; 3)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Where the ordinal numbers a part of the context, the count is of
/// the parts (the user's ruling of 2026-12-02): under a fold the
/// groups, 1 where the whole context is the one group; in a push by
/// a regula the partitions; in a window's body, where `$THREAD` is
/// the thread's ordinal in the whole context, that context's count.
/// The number of threads folded is `count`'s to say. (The first build
/// counted the part the body is fed, what `(@_ | count)` answers
/// there.)
#[test]
fn the_count_goes_with_the_ordinal_in_a_part_of_the_context() {
    let d = dir("parts");
    // a = 10 20 30 40 by `mod 30`: 10 (two members), 20, 0
    assert_eq!(
        ok(
            &d,
            "/a/* | :: | .k($_ mod 30) @|{.k} %(k = $.k; t = $THREAD; n = $NTHREADS; c = count)"
        ),
        "%(k = 10; t = 1; n = 3; c = 2) %(k = 20; t = 2; n = 3; c = 1) \
         %(k = 0; t = 3; n = 3; c = 1)"
    );
    assert_eq!(
        ok(&d, "/a/* | :: @| %(t = $THREAD; n = $NTHREADS; c = count)"),
        "%(t = 1; n = 1; c = 4)"
    );
    assert_eq!(ok(&d, "/a/* | :: @| ($NTHREADS)"), "1");
    assert_eq!(ok(&d, "/a/* | :: @| .n($NTHREADS) | $.n"), "1");
    assert_eq!(ok(&d, "/a/* | :: | .n@($NTHREADS) | $.n"), "1 1 1 1");
    assert_eq!(
        ok(
            &d,
            "/a/* | :: | .k($_ mod 30) | .w@{.k}(%(t = $THREAD; n = $NTHREADS)) | $.w"
        ),
        "%(t = 1; n = 3) %(t = 2; n = 3) %(t = 3; n = 3) %(t = 1; n = 3)"
    );
    assert_eq!(
        ok(
            &d,
            "/a/* | :: | .w@[-1..0](%(t = $THREAD; n = $NTHREADS)) | $.w"
        ),
        "%(t = 1; n = 4) %(t = 2; n = 4) %(t = 3; n = 4) %(t = 4; n = 4)"
    );
    // what picks among the threads after the aggregation pipe reads
    // the count of the threads it picks among: the context's, under
    // a selector the partition's
    assert_eq!(ok(&d, "/a/* | :: @| [$THREAD = $NTHREADS]"), "40");
    assert_eq!(ok(&d, "/a/* | :: @| first($NTHREADS - 1)"), "10 20 30");
    assert_eq!(
        ok(&d, "/a/* | :: | .k($_ mod 30) @|{.k} [$NTHREADS]"),
        "40 20 30"
    );
    // after a fold the context is the fold's answer
    assert_eq!(ok(&d, "/a/* | :: @| count | $NTHREADS"), "1");
    // inside parentheses a fold's groups are the subcontext's, and
    // the capital word stays the count at the top
    assert_eq!(
        ok(
            &d,
            "/b/* | (/* | :: @| %(t = $thread; n = $nthreads; T = $THREAD; N = $NTHREADS))"
        ),
        "%(t = 1; n = 1; T = 1; N = 3) %(t = 1; n = 1; T = 2; N = 3) \
         %(t = 1; n = 1; T = 3; N = 3)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// In a step's condition the ordinal is the thread's that takes the
/// step, and the count the number of threads taking it (the user's
/// ruling of 2026-12-02; the first build refused the read there, no
/// context standing): the walk holds them at every step.
#[test]
fn in_a_steps_condition_the_stepping_threads_are_counted() {
    let d = dir("step");
    // three threads take the last step: the children of the last
    assert_eq!(ok(&d, "/b/*/*[$THREAD = $NTHREADS]::"), "4 5 6");
    // one thread steps from the root: every node passes
    assert_eq!(ok(&d, "/a/*[$THREAD = $NTHREADS]::"), "10 20 30 40");
    // a number in brackets: the third node of each thread's
    assert_eq!(ok(&d, "/b/*/*[$NTHREADS]::"), "6");
    // parentheses in the condition have the stepping thread at their
    // top, and a path in it reads the judged step's
    assert_eq!(ok(&d, "/b/*/*[(:: | $NTHREADS) = 3]::"), "1 2 3 4 5 6");
    assert_eq!(ok(&d, "/b/*[/*[$THREAD = $NTHREADS]]/*::"), "1 2 3 4 5 6");
    assert_eq!(ok(&d, "/b/*[/*[$NTHREADS = 3]]/*::"), "");
    // a path resumed after a pipe: at its first step the context's
    // threads take it
    assert_eq!(ok(&d, "/b/* | /*[$THREAD = $NTHREADS]::"), "4 5 6");
    assert_eq!(ok(&d, "/b/* | /*[$NTHREADS = 3]::"), "1 2 3 4 5 6");
    // inside parentheses the walk is the subcontext's own: one thread
    // on its first step, and the capital word the count at the top
    assert_eq!(ok(&d, "/b/* | (/*[$thread = $nthreads]::)"), "1 2 3 4 5 6");
    assert_eq!(ok(&d, "/b/* | (/*[$NTHREADS = 3]::)"), "1 2 3 4 5 6");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn where_the_count_is_not_at_hand_the_read_is_refused() {
    let d = dir("refused");
    // past the first step of a path resumed after a pipe: the path is
    // walked one thread at a time
    assert_eq!(
        refused(&d, "/b | /*/*[$NTHREADS = 1]::"),
        "error REFUSED (query): refused: '$NTHREADS' is the number of threads taking the step, \
         and a path resumed after a pipe is walked one thread at a time: past its first step \
         the threads of the walks still to come are not counted. Write the path with no pipe \
         before it, or read the count after the path ('… @| [$NTHREADS]')"
    );
    // `$nthreads` with no parentheses around it, as `$thread`
    for query in ["/a/* | $nthreads", "/b/*/*[$nthreads = 1]::"] {
        let err = refused(&d, query);
        assert!(
            err.starts_with(
                "error SYNTAX (query): parse error: '$nthreads' counts the threads of a \
                 subcontext around it, and none encloses it here; the query's context is \
                 counted by '$NTHREADS'"
            ),
            "{query}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_words_read_back_as_written() {
    let d = dir("written");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .args([
            "--expand",
            "/b/* | (/* | $thread + $nthreads) | $THREAD + $NTHREADS",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "/b/* | (/* | $thread + $nthreads) | $THREAD + $NTHREADS"
    );
    let _ = std::fs::remove_dir_all(&d);
}
