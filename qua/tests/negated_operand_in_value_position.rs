//! A negation written bare before a comparison binds to the atom,
//! "the comparison then standing between a boolean and a number, and
//! the run says so in a warning (NEGATED_OPERAND)" (spec: Logical
//! Operators). The sentence limits the warning to no bracket, and the
//! conditional tells it.
//!
//! In value position the comparison was judged with the first of the
//! predicate's two tellings and not this one: `= 5 | (!$_ > 1)`
//! answered false with no word, where `= 5 @| [!$_ > 1]` is told (the
//! review of 2026-12-17, evaluation W4). The answers are unchanged.

/// Standard output and standard error, each without its last line
/// end.
fn qua(query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

const TOLD: &str = "warning NEGATED_OPERAND (!$_ > 1): '!$_ > 1' negates '$_' alone, '!' taking \
                    what stands right after it, and the comparison is made on that truth value: \
                    the comparison negated is written '!($_ > 1)' or '$_ !> 1'. Spell it another \
                    way: qua man NEGATED_OPERAND";

#[test]
fn the_negation_is_told_where_the_comparison_is_a_value() {
    for (query, answer) in [
        ("= 5 | (!$_ > 1)", "false"),
        ("= 5 | %(a = (!$_ > 1))", "%(a = false)"),
        ("= 5 | .b(!$_ > 1) | $.b", "false"),
        ("= 5 | !$_ > 1", "false"),
    ] {
        assert_eq!(
            qua(query),
            (answer.to_string(), TOLD.to_string()),
            "{query}"
        );
    }
    // as it was told in a bracket and in the conditional
    assert_eq!(qua("= 5 @| [!$_ > 1]"), (String::new(), TOLD.to_string()));
    assert_eq!(
        qua(r#"= 5 | (!$_ > 1 ? "y" : "n")"#),
        ("n".to_string(), TOLD.to_string())
    );
    // the two forms the warning names say nothing
    assert_eq!(
        qua("= 5 | (!($_ > 1))"),
        ("false".to_string(), String::new())
    );
    assert_eq!(qua("= 5 | ($_ !> 1)"), ("false".to_string(), String::new()));
}
