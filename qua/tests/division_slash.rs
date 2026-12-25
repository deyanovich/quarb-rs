//! The slash between white space is the division where a value
//! stands before it, and `div` stays the canonical word, the one
//! the printer writes (ruling AS174, 2026-12-08: "a slash followed
//! by white space after a value is div", "glued forms after a value
//! stay refused naming the spaced one", "a path's slash before white
//! space refused naming the glued form", "div stays and stays the
//! printed form"). White space stands on both sides, as it does for
//! every binary operator of the value grammar (spec: Spacing).
//!
//! Before it `/` was no division anywhere, and a path's step could
//! be written with white space after its slash (`/books / 1` read
//! `/books/1`).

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

#[test]
fn the_spaced_slash_divides_as_the_word_does() {
    for (slash, word) in [
        ("= 6 / 2", "= 6 div 2"),
        ("= 6 / 2 / 3", "= 6 div 2 div 3"),
        ("= 1 + 6 / 2", "= 1 + 6 div 2"),
        ("= (1 + 6) / 2", "= (1 + 6) div 2"),
        ("= -6 / 2", "= -6 div 2"),
        ("= 10 / 0", "= 10 div 0"),
        ("= 3_km / 2_h", "= 3_km div 2_h"),
        ("= 2h / 2", "= 2h div 2"),
        ("= 6 / 2 > 2", "= 6 div 2 > 2"),
        ("= 1 / 3 | round(2)", "= 1 div 3 | round(2)"),
    ] {
        assert_eq!(answer(slash), answer(word), "{slash}");
    }
    assert_eq!(answer("= 6 / 2"), "3.0");
    assert_eq!(answer("= 1 + 6 / 2"), "4.0");
    assert_eq!(answer("= 3_km / 2_h"), "1.5_km/h");
    assert_eq!(answer("= 1 / 3 | round(2)"), "0.33");
}

#[test]
fn it_divides_after_every_kind_of_value() {
    // a read, the topic, a capsa read, a parenthesis, an item
    assert_eq!(answer("= %(lines = 444) | :lines / 2"), "222.0");
    assert_eq!(answer("= 444 | $_ / 2"), "222.0");
    assert_eq!(answer("= 444 | .n($_) | $.n / 2"), "222.0");
    assert_eq!(answer("= 444 | ($_ + 1) / 2"), "222.5");
    assert_eq!(answer("= @(4; 6)[1] / 2"), "2.0");
    // a field of a record, an item of a list
    assert_eq!(
        answer("= %(lines = 444) | %(half = :lines / 2)"),
        "%(half = 222.0)"
    );
    assert_eq!(answer("= 444 | @($_ / 2; $_ / 4)"), "@(222.0; 111.0)");
    // a predicate
    assert_eq!(
        answer("= @(444; 434; 497) | ... | [$_ / 2 > 220]"),
        "444\n497"
    );
    // a command at the head of a stage, and after the aggregation
    // pipe two reducers
    assert_eq!(answer("= 444.4 | round / 2"), "222.0");
    assert_eq!(
        answer("= @(444; 434; 497) | ... @| sum / count"),
        answer("= @(444; 434; 497) | ... @| mean")
    );
    // an interpolation
    assert_eq!(answer(r#"= 444 | "${$_ / 2}""#), "222.0");
    // the line may break after the slash
    assert_eq!(answer("= 444 | $_ /\n  2"), "222.0");
}

#[test]
fn the_printer_writes_the_word() {
    assert_eq!(canonical("= 6 / 2"), "= 6 div 2");
    assert_eq!(
        canonical("= 444 | %(half = $_ / 2)"),
        "= 444 | %(half = $_ div 2)"
    );
}

#[test]
fn a_unit_is_no_division_of_two_words() {
    // `km / h` in a unit's place is the unit, as it was
    assert_eq!(answer("= 444 | unit(km / h)"), answer("= 444 | unit(km/h)"));
    assert_eq!(answer("= 444 | unit(km / h)"), "444_km/h");
}

#[test]
fn glued_on_either_side_it_is_refused_with_the_spaced_form() {
    for q in [
        "= 6/2",
        "= 6 /2",
        "= 6/ 2",
        "= 444 | $_/2",
        "= 444 | $_/ 2",
        "= 444 | ($_ + 1)/2",
    ] {
        let e = refusal(q);
        assert!(
            e.contains("'/' divides with a space on both sides")
                && e.contains("'3 / 4'")
                && e.contains("'3 div 4'"),
            "{q}: {e}"
        );
    }
    // `//` is no division in either spacing: the word is `idiv`
    for q in ["= 7 // 2", "= 7//2"] {
        let e = refusal(q);
        assert!(
            e.contains("'//' is no division") && e.contains("'idiv'"),
            "{q}: {e}"
        );
    }
}

#[test]
fn a_sign_glued_to_the_number_before_it_names_the_spaced_form() {
    // `6+ 2` read the word `6+` and said "unexpected trailing input
    // at '2'", where `6 +2` named the spaced form
    for (q, op) in [
        ("= 6+ 2", '+'),
        ("= 6 +2", '+'),
        ("= 6* 2", '*'),
        ("= 6 *2", '*'),
        ("= 6- 2", '-'),
        ("= 6 -2", '-'),
        ("= 6.5+ 2", '+'),
    ] {
        let e = refusal(q);
        assert!(
            e.contains(&format!(
                "'{op}' is an operator and takes a space on both sides: write ' {op} '"
            )),
            "{q}: {e}"
        );
    }
    // the word alone is a word still
    assert_eq!(answer("= 6- | type"), "text");
}

#[test]
fn it_opens_a_stage_as_the_word_does() {
    // `| / 2` divides the topic, as `| div 2`, `| * 2` and `| + 1`
    // apply to it (the user's ruling of 2026-12-09, IM24: "I would
    // allow | / 2 but make | div 2 canonical"). Until 0.79 it read
    // a step, `| /2` written with a space.
    assert_eq!(answer("= 6 | / 2"), "3.0");
    assert_eq!(answer("= 6 | / 2"), answer("= 6 | div 2"));
    assert_eq!(answer("= 6 |/ 2"), answer("= 6 |div 2"));
    assert_eq!(answer("= 6 | / 2 + 1"), answer("= 6 | div 2 + 1"));
    assert_eq!(answer("= @(6; 8) $| / 2"), "@(3.0; 4.0)");
    assert_eq!(
        answer("= @(6; 8) | map(/ 2)"),
        answer("= @(6; 8) | map(div 2)")
    );
    // the printer writes the word, and the stage as it was opened:
    // an operator that opens a stage prints with no topic before it
    // (ruling IM25, 2026-12-09)
    assert_eq!(canonical("= 6 | / 2"), "= 6 | div 2");
    assert_eq!(canonical("= 6 | / 2"), canonical("= 6 | div 2"));
    // what follows it is an operand, no step's name: a command on
    // the topic as after the word (`title` is one), and a word that
    // is none refused as after the word (the place apart)
    assert_eq!(answer("= 6 | / title"), answer("= 6 | div title"));
    let told = |q: &str| {
        let e = refusal(q);
        e.split(" (at character").next().unwrap_or(&e).to_string()
    };
    assert_eq!(told("= 6 | / nosuchword"), told("= 6 | div nosuchword"));
    assert!(!told("= 6 | / nosuchword").contains("is no step"));
}

/// The slash divides wherever the word does and a value may stand:
/// after a push over a value, at the head of a definition's pipeline
/// and at the head of a quarq's body. The parser's static mode says
/// navigation in the three, by its default, and the slash asked the
/// mode alone: each was refused as a step with no name (the review of
/// 2026-12-17, syntax B4).
#[test]
fn it_divides_where_the_mode_is_only_assumed() {
    for (slash, word) in [
        ("= 3 | .x | / 2", "= 3 | .x | div 2"),
        ("= 3 | .x | .y($_) | / 2", "= 3 | .x | .y($_) | div 2"),
        ("= 3 | .x | [$_ > 1] | / 2", "= 3 | .x | [$_ > 1] | div 2"),
        ("def &h: | / 2; = 3 | &h", "def &h: | div 2; = 3 | &h"),
        (
            "def &h: | .x | / 2; = 3 | &h",
            "def &h: | .x | div 2; = 3 | &h",
        ),
        ("= 3 | .f(q(/ 2)) | &$.f", "= 3 | .f(q(div 2)) | &$.f"),
    ] {
        assert_eq!(answer(slash), "1.5", "{slash}");
        assert_eq!(answer(slash), answer(word), "{slash}");
    }
}

#[test]
fn on_a_node_with_nothing_projected_the_step_was_meant() {
    // `/books | / 1` read the first book until 0.79. A division
    // there has no value to divide and could only answer null: the
    // step's refusal, naming the glued form.
    for q in [
        "/books | / 1",
        "/books/1 | / title",
        "/books/1 | .n(::x) | / 2",
    ] {
        let e = refusal(q);
        assert!(
            e.contains("'/' before a space is no step") && e.contains("'/name'"),
            "{q}: {e}"
        );
    }
}

#[test]
fn a_step_is_glued_to_its_name() {
    // Where a glued slash is a step the slash before white space is
    // refused, naming the glued form: it read the path, and would
    // now divide a node in silence.
    for q in [
        "/books / 1",
        "/ books/1",
        "/books/ 1",
        "= /books/1 / 2",
        "/books/*[::lines > 440] / title",
    ] {
        let e = refusal(q);
        assert!(
            e.contains("'/' before a space is no step") && e.contains("'/name'"),
            "{q}: {e}"
        );
    }
    // at a query's head no expression stands, with either spelling
    for q in ["/books/1::lines / 2", "/books/1::lines div 2"] {
        let e = refusal(q);
        assert!(e.contains("unexpected trailing input"), "{q}: {e}");
    }
}
