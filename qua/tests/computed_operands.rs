//! A value a command takes once is written as an expression too
//! (ruling 2026-11-24: "every operand that takes a number takes an
//! expression, read the way `sample` and `repeat` already read it.
//! Whatever the timing, 0.74 should have no silent case").
//!
//! Until then a count written as an expression was refused by most
//! commands that reduce, order or read a context, and taken for no
//! count by three: `bins(1 + 1)` answered ten bins, `histogram(1 +
//! 1)` a bar a value, `frequencies(0 + 1)` every row. Each call is
//! held here to the call that writes the number.

use std::path::PathBuf;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-computed-{}-{tag}", std::process::id()));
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

/// Whether the run answered, its output, its diagnostics.
fn qua(q: &str, file: &str) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(&[q, file]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The answer of a query that answers with nothing said beside it.
fn answer(q: &str, file: &str) -> String {
    let (ok, out, err) = qua(q, file);
    assert!(ok, "{q}: {err}");
    assert!(err.is_empty(), "{q}: {err}");
    out
}

/// The diagnostics of a query that is refused.
fn refused(q: &str, file: &str) -> String {
    let (ok, out, err) = qua(q, file);
    assert!(!ok, "{q}: expected a refusal, got {out:?}");
    err
}

/// The calls, each written with a computed value and with the
/// number it comes to.
const TWINS: [(&str, &str); 21] = [
    ("first(1 + 1)", "first(2)"),
    ("last(1 + 1)", "last(2)"),
    ("top(1 + 1; $_)", "top(2; $_)"),
    ("bottom(1 + 1; $_)", "bottom(2; $_)"),
    ("frequencies(0 + 1)", "frequencies(1)"),
    ("bins(1 + 1)", "bins(2)"),
    ("histogram(1 + 1)", "histogram(2)"),
    ("histogram(--width=2 + 3)", "histogram(--width=5)"),
    ("percentile(25 + 25)", "percentile(50)"),
    ("skipgrams(1 + 1; 0 + 1)", "skipgrams(2; 1)"),
    ("ngrams(1 + 1)", "ngrams(2)"),
    ("combinations(1 + 1)", "combinations(2)"),
    ("permutations(1 + 1)", "permutations(2)"),
    ("join(\"\" ++ \"-\")", "join(\"-\")"),
    ("mtld(0.5 + 0.2)", "mtld(0.7)"),
    ("flatten(0 + 1)", "flatten(1)"),
    ("sample(1 + 1; --seed=3)", "sample(2; --seed=3)"),
    ("sample(2; --seed=1 + 2)", "sample(2; --seed=3)"),
    ("shuffle(--seed=1 + 2)", "shuffle(--seed=3)"),
    ("jaccard(@(1; 2) ++ @(3))", "jaccard(@(1; 2; 3))"),
    ("first(^/rows/2::n)", "first(2)"),
];

/// After the aggregation pipe, over the threads, and after the plain
/// pipe, over a list: the computed call answers what the written one
/// answers.
#[test]
fn a_computed_value_answers_as_the_written_number() {
    let f = fixture("twins");
    let f = f.to_str().unwrap();
    for (computed, written) in TWINS {
        for before in ["/rows/*::n @| ", "/rows/1::v | "] {
            assert_eq!(
                answer(&format!("{before}{computed}"), f),
                answer(&format!("{before}{written}"), f),
                "{before}{computed}"
            );
        }
    }
    // the three that took a computed count for no count
    assert_eq!(answer("/rows/*::n @| bins(1 + 1) | dim", f), "@(2; 3)\n");
    assert_eq!(
        answer("/rows/*::n @| frequencies(0 + 1)", f),
        "%(value = 1; n = 1)\n"
    );
    assert_eq!(
        answer("/rows/*::n @| histogram(1 + 1) | lines @| count", f),
        "2\n"
    );
    // `shift` moves the items of a list (`@| shift` is retired at
    // 0.76): its distance is computed as any count is
    assert_eq!(
        answer("/rows/1::v | shift(0 + 1)", f),
        answer("/rows/1::v | shift(1)", f)
    );
    assert_eq!(
        answer("= #(@(a; b); %(1; 2); %(3; 4)) | cell(1 + 1; 0 + 1)", f),
        "3\n"
    );
    // a context of no thread
    assert_eq!(
        answer("/nothing/* @| first(1 + 1)", f),
        answer("/nothing/* @| first(2)", f)
    );
}

/// After the aggregation pipe one value serves the whole context: an
/// expression that reads a thread is read on every one, and the
/// command is refused where two disagree, the two values named.
/// After the plain pipe each thread reads its own.
#[test]
fn a_value_read_on_the_threads() {
    let f = fixture("threads");
    let f = f.to_str().unwrap();
    // every thread holds the same
    assert_eq!(answer("/rows/* | .k(2) @| first($.k) | ::n", f), "1\n2\n");
    assert_eq!(
        answer("/rows/* | .k(2) @| top($.k; ::n) | ::n", f),
        "5\n4\n"
    );
    // the threads disagree
    for q in [
        "/rows/* | .k(::n) @| first($.k) | ::n",
        "/rows/* @| first(::n) | ::n",
    ] {
        let e = refused(q, f);
        assert!(
            e.contains(
                "is read on each thread, and the threads disagree: 1 on the first, 2 on thread 2"
            ),
            "{q}: {e}"
        );
    }
    let e = refused("/rows/* @| first($THREAD) | ::n", f);
    assert!(e.contains("first: '$THREAD' is read on each thread"), "{e}");
    // after the plain pipe: the first n of each row's list. The
    // count read from the node is written dereferenced here, the
    // projector read once on the thread. Written bare it is the
    // same operand (its own tests are in projector_operand.rs)
    assert_eq!(
        answer("/rows/* | ::v | first(&::n)", f),
        "@(10)\n@(60; 70)\n@(1; 2; 3)\n@(null)\n@(7)\n"
    );
    assert_eq!(
        answer("/rows/* | .k(::n) | ::v | first($.k)", f),
        answer("/rows/* | ::v | first(&::n)", f)
    );
}

/// A computed value of the wrong kind meets what that literal meets,
/// where the command runs; and a count that reads nothing is the
/// empty list, refused, never taken for no count.
#[test]
fn a_computed_value_of_the_wrong_kind_is_refused_as_its_literal() {
    let f = fixture("kinds");
    let f = f.to_str().unwrap();
    for (q, what) in [
        (
            "/rows/*::n @| first(1.5 + 1)",
            "first: operand 1 takes a whole number: 2.5 has a fraction",
        ),
        (
            "/rows/*::n @| first(\"a\" ++ \"b\")",
            "first: operand 1 must be an integer, not text",
        ),
        (
            "/rows/*::n @| top(1.5 + 1; $_)",
            "top: operand 1 takes a whole number: 2.5 has a fraction",
        ),
        (
            "/rows/*::n @| ngrams(1 - 1)",
            "ngrams takes the size of the window: ngrams(2)",
        ),
        (
            "/rows/* @| first(/nothing::) | ::n",
            "first: operand 1 must be an integer, not a value",
        ),
    ] {
        let e = refused(q, f);
        assert!(e.contains(what), "{q}: {e}");
    }
    // one expression alone is a key with no count before it
    let e = refused("/rows/* @| top(::n) | ::n", f);
    assert!(e.contains("top takes a count or a rank range first"), "{e}");
}

/// A bound of a range operand is written as an expression too, in
/// parentheses as a bound of a range in brackets is (`v[..(n)]`,
/// `v[(n)..]`): `substr(..($.n))`, `first(2..($.k))`. Until then the
/// parse stopped at the parenthesis ("expected ')' to close the
/// command's operands"), and a range that opened with a parenthesized
/// start was taken for the list the range value yields and read by
/// its first number: `substr(($.n)..5)` answered the one character at
/// `$.n` (lang's finding of 2026-11-27, an offset read from a note's
/// callout that could not be handed to `substr`).
#[test]
fn a_range_operand_takes_a_computed_bound() {
    let f = fixture("ranges");
    let f = f.to_str().unwrap();
    // the text commands' range, each thread reading its own
    for (computed, written) in [
        ("substr(..($.n))", "substr(..3)"),
        ("substr(1..($.n))", "substr(1..3)"),
        ("substr(2..($.n + 1))", "substr(2..4)"),
        ("substr(($.n)..)", "substr(3..)"),
        ("substr(($.n)..5)", "substr(3..5)"),
        ("substr(($.n)..($.n + 2))", "substr(3..5)"),
        ("substr(($.n - 5)..)", "substr(-2..)"),
        ("substr(..(0 - $.n))", "substr(..-3)"),
        ("substr(..(6 div 2))", "substr(..3)"),
    ] {
        assert_eq!(
            answer(&format!("= \"abcdef\" | .n(3) | $_ | {computed}"), f),
            answer(&format!("= \"abcdef\" | {written}"), f),
            "{computed}"
        );
    }
    assert_eq!(
        answer("= \"abcdef\" | .n(3) | $_ | substr(($.n)..5)", f),
        "cde\n"
    );
    // inside an expression the call takes its input first
    assert_eq!(
        answer("= \"abcdef\" | .n(3) | (substr($_; ..($.n)))", f),
        "abc\n"
    );
    assert_eq!(
        answer("/rows/*::n | (substr(\"abcdef\"; ..($_)))", f),
        "a\nab\nabc\nabcd\nabcde\n"
    );
    // the rank ranges and the window's span, over the threads
    for (computed, written) in [
        ("first(2..(1 + 2))", "first(2..3)"),
        ("first((1 + 1)..(1 + 2))", "first(2..3)"),
        ("first((1 + 1)..)", "first(2..)"),
        ("first(..(1 + 1))", "first(..2)"),
        ("last(2..(1 + 2))", "last(2..3)"),
        ("last((0 - 2)..)", "last(-2..)"),
        ("top(2..(1 + 2); $_)", "top(2..3; $_)"),
        ("bottom((1 + 1)..(1 + 2); $_)", "bottom(2..3; $_)"),
        ("frequencies(1..(1 + 1))", "frequencies(1..2)"),
        // a range that lists nothing, written or computed
        ("first((1 + 2)..(1 + 1))", "first(3..2)"),
    ] {
        assert_eq!(
            answer(&format!("/rows/*::n @| {computed}"), f),
            answer(&format!("/rows/*::n @| {written}"), f),
            "{computed}"
        );
    }
    // the range `rnd` draws of, under one seed
    let seeded = |q: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .args(["--seed", "7", q, f])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{q}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        seeded("/rows/*::n | rnd(1..(3 + 3))"),
        seeded("/rows/*::n | rnd(1..6)")
    );
    // (each thread its own range: a range of one number draws it)
    assert_eq!(
        seeded("/rows/*::n | .k($_) | rnd(($.k)..($.k + 0))"),
        "1\n2\n3\n4\n5\n"
    );
    // a range that ENDS at 0 holds nothing, the text before the first
    // character (ruling 2026-11-27: "OK, return empty text instead of
    // refusing"): written, or computed from a place that opens its
    // block
    for q in [
        "= \"abcdef\" | substr(..0)",
        "= \"abcdef\" | substr(1..0)",
        "= \"abcdef\" | .n(0) | $_ | substr(..($.n))",
    ] {
        assert_eq!(answer(q, f), "\n", "{q}");
    }
    // a bound is read as a range's in brackets: a whole float its
    // integer, anything else refused, the command named
    assert_eq!(
        answer("/rows/*::n @| first(1..(4 div 2))", f),
        answer("/rows/*::n @| first(1..2)", f)
    );
    for (q, what) in [
        (
            "/rows/*::n @| first(1..(2.5))",
            "first: a range's end is a whole number, and 2.5 is not",
        ),
        (
            "= \"abcdef\" | substr(..(\"x\" ++ \"y\"))",
            "substr: a range's end is an integer, not text",
        ),
        (
            "= \"abcdef\" | substr((\"x\" ++ \"y\")..)",
            "substr: a range's start is an integer, not text",
        ),
        // after the aggregation pipe one range serves the context
        (
            "/rows/*::n | .k($_) @| first(1..($.k))",
            "first: '$.k' is read on each thread, and the threads disagree: 1 on the first, 2 \
             on thread 2",
        ),
        // the bound stands in parentheses
        (
            "= \"abcdef\" | .n(3) | $_ | substr(..$.n)",
            "a range's computed bound stands in parentheses: '..($.n)', '1..($.n)', '($.n)..'",
        ),
        // a zero is no position, and no start of a range
        (
            "= \"abcdef\" | .n(0) | $_ | substr(($.n)..3)",
            "substr(0): positions are 1-based",
        ),
        (
            "= \"abcdef\" | substr(0)",
            "substr(0): positions are 1-based",
        ),
        // a command that takes no range takes none computed
        (
            "/rows/*::n @| sum(1..(1 + 1))",
            "expected ')' to close the command's operands",
        ),
        // and a range value still needs its end outside brackets
        (
            "= ((1 + 1)..)",
            "a range's bound is an integer or a parenthesized expression",
        ),
    ] {
        let e = refused(q, f);
        assert!(e.contains(what), "{q}: {e}");
    }
}

/// An option that holds a number takes an expression as an operand
/// does, and one that holds a count is held to a count: a value of
/// another kind was taken for no option (`threads(--depth="x")`
/// answered the default depth). `@| pretty(--precision=n)` did not
/// parse at all, the option being read as a column that is no name.
#[test]
fn a_numeric_option_takes_an_expression() {
    let f = fixture("options");
    let f = f.to_str().unwrap();
    let t = "/rows/* | %(::n; x = ::n div 3) @| ";
    for (computed, written) in [
        (
            "/rows/* @| tree(--depth=0 + 1)",
            "/rows/* @| tree(--depth=1)",
        ),
        (
            "/rows/* @| tree(--sample=0 + 1)",
            "/rows/* @| tree(--sample=1)",
        ),
        ("/rows/1 | tree(-d=1 - 1)", "/rows/1 | tree(-d=0)"),
        (
            "/rows/*/v/* @| threads(--depth=0 + 1)",
            "/rows/*/v/* @| threads(--depth=1)",
        ),
    ] {
        assert_eq!(answer(computed, f), answer(written, f), "{computed}");
    }
    let drawn = "n    x\n-  ---\n1  0.3\n2  0.7\n3  1.0\n4  1.3\n5  1.7\n";
    for option in ["--precision=1", "-p=1", "--precision=0 + 1"] {
        assert_eq!(
            answer(&format!("{t}pretty({option})"), f),
            drawn,
            "{option}"
        );
    }
    for (q, what) in [
        (
            "/rows/*/v/* @| threads(--depth=\"x\")",
            "threads: --depth takes a whole number, zero or more: \"x\" is no number",
        ),
        (
            "/rows/*/v/* @| threads(--depth=1.5)",
            "threads: --depth takes a whole number, zero or more: 1.5 has a fraction",
        ),
        (
            "/rows/* @| tree(--sample=1.5)",
            "tree: --sample takes a whole number, zero or more: 1.5 has a fraction",
        ),
        (
            "/rows/* | %(::n) @| pretty(--precision=\"a\" ++ \"b\")",
            "pretty: --precision takes a whole number, zero or more: \"ab\" is no number",
        ),
    ] {
        let e = refused(q, f);
        assert!(e.contains(what), "{q}: {e}");
    }
}

/// The answer of a query that must come within `secs` seconds: the
/// run is killed and the test fails where it does not.
fn within(secs: u64, q: &str, file: &str) -> String {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(&[q, file]))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().unwrap();
            panic!("{q}: the operand is read for each thread: no answer in {secs} s");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{q}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// A pipe tail on a path from the root reads nothing of a thread, so
/// after the aggregation pipe it is read once for the context (spec:
/// "read once where it reads nothing of a thread"). It was taken to
/// read one and read on every thread: the comparison of two
/// vocabularies, `@| jaccard((^/b//… @| unique))`, read the other
/// text once for each word of this one and did not end. Four
/// thousand rows take a tenth of a second read once and minutes read
/// for each; the deadline is far from both.
#[test]
fn a_tail_on_a_root_path_is_read_once() {
    let dir = std::env::temp_dir().join(format!("quarb-computed-{}-once", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("words.json");
    let rows: Vec<String> = (0..4000)
        .map(|i| format!(r#"{{"w": "w{}"}}"#, i % 500))
        .collect();
    std::fs::write(&file, format!(r#"{{"rows": [{}]}}"#, rows.join(","))).unwrap();
    let file = file.to_str().unwrap();
    assert_eq!(
        within(30, "/rows/*::w @| jaccard((^/rows/*::w @| unique))", file),
        "1.0\n"
    );
    // After the plain pipe too (the user, 2026-11-24: "OK for reading
    // root sub-query once only"): each thread read the sub-query for
    // itself, four thousand times over four thousand rows. There are
    // 500 distinct words, so each thread takes the first one of its
    // own value.
    assert_eq!(
        within(
            30,
            "/rows/*::w | first((^/rows/*::w @| unique @| count) - 499) @| count",
            file
        ),
        "4000\n"
    );

    // read once, it answers as the number written: the greatest `n`
    // is 5, two rows have an `n` under 3
    let f = fixture("once");
    let f = f.to_str().unwrap();
    for (computed, written) in [
        ("first((^/rows/*::n @| max) - 3)", "first(2)"),
        ("first((^/rows/*[::n < 3] @| count))", "first(2)"),
        ("first((^/rows/* | ::n @| min))", "first(1)"),
    ] {
        assert_eq!(
            answer(&format!("/rows/* @| {computed} | ::n"), f),
            answer(&format!("/rows/* @| {written} | ::n"), f),
            "{computed}"
        );
    }
    // A tail that does read the thread is read on each, and two
    // threads that disagree refuse the command as before: a tail on
    // the current node, a recall inside a tail on a root path.
    for (q, operand) in [
        ("/rows/* @| first((::n | abs)) | ::n", "(::n | abs)"),
        (
            "/rows/* | .k(::n) @| first((^/rows/*::n @| first($.k) @| count)) | ::n",
            "(^/rows/*::n @| first($.k) @| count)",
        ),
    ] {
        let err = refused(q, f);
        assert!(
            err.contains(&format!(
                "first: '{operand}' is read on each thread, and the threads disagree: 1 on the \
                 first, 2 on thread 2"
            )),
            "{q}: {err}"
        );
    }
    // the recall that reads the same on every thread is one value
    assert_eq!(
        answer(
            "/rows/* | .k(2) @| first((^/rows/*::n @| first($.k) @| count)) | ::n",
            f
        ),
        "1\n2\n"
    );
}
