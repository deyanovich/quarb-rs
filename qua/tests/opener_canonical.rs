//! An operator that opens a stage prints as the opener it is, with no
//! topic before it (ruling IM25, 2026-12-09, in the user's words
//! "drop the $_"): `| div 2`, `| > 3`, `| ?? 0`, written with the
//! topic or without. Through 0.78 the printer put the topic back,
//! `| $_ div 2`, and a comparison in parentheses, `| ($_ > 3)`.
//!
//! Only a whole stage has an opener. An expression inside a body, a
//! field, an item or a predicate keeps its topic, and so does a stage
//! whose left end is no bare topic.

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

/// The answer of an expression that reads no file.
fn answer(query: &str) -> String {
    let (success, out, err) = run(&[query]);
    assert!(success, "{query}: {err}");
    out
}

/// The refusal a query answers.
fn refusal(query: &str) -> String {
    let (success, _, err) = run(&[query]);
    assert!(!success, "{query} was taken");
    err
}

/// The canonical text of a query.
fn canonical(query: &str) -> String {
    let (success, out, err) = run(&["--expand", query]);
    assert!(success, "{query}: {err}");
    out
}

/// The canonical text of `query`, which must be its own canonical
/// text again and answer what the query answers.
fn printed(query: &str) -> String {
    let text = canonical(query);
    assert_eq!(canonical(&text), text, "no fixed point: {query}");
    assert_eq!(answer(&text), answer(query), "{query} against {text}");
    text
}

#[test]
fn an_arithmetic_opener_prints_without_the_topic() {
    for (written, text) in [
        ("= 6 | $_ div 2", "= 6 | div 2"),
        ("= 6 | div 2", "= 6 | div 2"),
        ("= 6 | / 2", "= 6 | div 2"),
        ("= 6 | $_ * 2 + 1", "= 6 | * 2 + 1"),
        ("= 6 | + 1", "= 6 | + 1"),
        ("= 6 | $_ - 2", "= 6 | - 2"),
        ("= 6 | $_ mod 4", "= 6 | mod 4"),
        ("= 6 | $_ idiv 4", "= 6 | idiv 4"),
        ("= \"a\" | $_ ++ \"b\"", "= \"a\" | ++ \"b\""),
        ("= 6 | $_ ?? 0", "= 6 | ?? 0"),
    ] {
        assert_eq!(printed(written), text, "{written}");
    }
}

#[test]
fn a_comparison_opener_prints_without_the_topic_or_parentheses() {
    for (written, text) in [
        ("= 6 | ($_ > 3)", "= 6 | > 3"),
        ("= 6 | > 3", "= 6 | > 3"),
        ("= 6 | ($_ = 6)", "= 6 | = 6"),
        ("= 6 | ($_ != 5)", "= 6 | != 5"),
        ("= 6 | ($_ > 3 && $_ < 9)", "= 6 | > 3 && $_ < 9"),
        ("= 6 | ($_ < 9 < 12)", "= 6 | < 9 < 12"),
        (
            "= 6 | ($_ > 3 ? \"a\" : \"b\")",
            "= 6 | > 3 ? \"a\" : \"b\"",
        ),
        ("= @(1; 2) | ($_ >>= 2)", "= @(1; 2) | >>= 2"),
    ] {
        assert_eq!(printed(written), text, "{written}");
    }
}

#[test]
fn the_map_pipe_and_a_mapped_body_open_the_same_way() {
    for (written, text) in [
        ("= @(6; 8) $| $_ div 2", "= @(6; 8) $| div 2"),
        ("= @(6; 8) $| $_ + 1", "= @(6; 8) $| + 1"),
        ("= @(6; 8) | map($_ div 2)", "= @(6; 8) | map(div 2)"),
        ("= @(6; 8) | map($_ > 6)", "= @(6; 8) | map(> 6)"),
        ("= @(6; 8) $| ($_ > 6)", "= @(6; 8) $| > 6"),
    ] {
        assert_eq!(printed(written), text, "{written}");
    }
    // a spaced comparison opens the map pipe's command as it opens a
    // stage (it was refused as a navigation, where `$| $_ > 6`
    // answered); glued, the sign is the sibling step and stays
    // refused there
    assert_eq!(answer("= @(6; 8) $| > 6"), "@(false; true)");
    assert_eq!(answer("= @(6; 8) $| > 6"), answer("= @(6; 8) $| $_ > 6"));
    assert_eq!(answer("= @(6; 8) $| <= 6"), "@(true; false)");
    let e = refusal("= @(6; 8) $| >x");
    assert!(
        e.contains("navigation does not stand after the map pipe"),
        "{e}"
    );
}

#[test]
fn what_is_no_opener_keeps_its_topic() {
    for q in [
        // a comparison over an arithmetic: the left end is no bare topic
        "= 6 | ($_ + 1 > 3)",
        // a chain that does not begin at the topic
        "= 6 | (3 < $_ <= 9)",
        // a parenthesis before the operator
        "= 6 | ($_ + 1) * 2",
        // an expression that is no whole stage: a push's body, a
        // record's field, a list's item, a predicate
        "= 6 | .n($_ + 1) | $.n",
        "= 6 | %(a = $_ + 1; b = ($_ > 3); c = ($_ ?? 0))",
        "= 6 | @($_ + 1; $_ * 2)",
        "= @(6; 8) | ... @| [$_ > 6]",
    ] {
        assert_eq!(printed(q), q);
    }
}

#[test]
fn a_quarq_prints_its_body_as_it_opens() {
    assert_eq!(answer("= q($_ + 3)"), "q(+ 3)");
    assert_eq!(answer("= q(+ 3)"), "q(+ 3)");
    assert_eq!(answer("= q($_ > 3)"), "q(> 3)");
    assert_eq!(answer("= q($_ = 3)"), "q(= 3)");
    // and applies as it did
    assert_eq!(answer("= q($_ + 3) | .f | 10 | &$.f"), "13");
    assert_eq!(answer("= q(= 3) | .f | 3 | &$.f"), "true");
    assert_eq!(answer("= q(> 3) | .f | 3 | &$.f"), "false");
}
