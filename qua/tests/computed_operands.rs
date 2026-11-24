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

/// Whether the run answered, its output, its diagnostics.
fn qua(q: &str, file: &str) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args([q, file])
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
    assert_eq!(err, "", "{q}");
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
const TWINS: [(&str, &str); 22] = [
    ("first(1 + 1)", "first(2)"),
    ("last(1 + 1)", "last(2)"),
    ("top(1 + 1; $_)", "top(2; $_)"),
    ("bottom(1 + 1; $_)", "bottom(2; $_)"),
    ("shift(1 + 1)", "shift(2)"),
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
    // what stands on the whole context alone
    assert_eq!(
        answer("/rows/*::n @| window(1 + 1) | $_", f),
        answer("/rows/*::n @| window(2) | $_", f)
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
    // after the plain pipe: the first n of each row's list
    assert_eq!(
        answer("/rows/* | ::v | first(::n)", f),
        "@(10)\n@(60; 70)\n@(1; 2; 3)\n@(null)\n@(7)\n"
    );
    assert_eq!(
        answer("/rows/* | .k(::n) | ::v | first($.k)", f),
        answer("/rows/* | ::v | first(::n)", f)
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
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args([
            "/rows/*::w @| jaccard((^/rows/*::w @| unique))",
            file.to_str().unwrap(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            child.kill().unwrap();
            panic!("the operand is read for each thread: no answer in 30 s");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "1.0\n");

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
