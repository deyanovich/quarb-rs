//! UNKNOWN_UNIT, the warning (the user's rulings of 2026-12-01): a
//! number glued to letters that name no unit the run knows is a text,
//! arithmetic over it and the commands that read a quantity answer
//! null, and the run says which letters it did not know. It was
//! silent: `= 3U + 2in` answered null and nothing else. Of the
//! query's own literal alone: a text that reaches the operator from
//! the data is the data's matter. And a model's unit statements hold
//! with no source ("qua and qc should read the model file for unit
//! definitions regardless of the source").

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-unknown-unit-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rack.model"), "unit U = 44.45 mm;\n").unwrap();
    std::fs::write(
        dir.join("parts.json"),
        r#"{"height": "3U", "depth": "2in"}"#,
    )
    .unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (String, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .map(str::to_string)
            .collect(),
    )
}

const SAID: &str = "'3U' is the text \"3U\": 'U' is no unit this run knows, and what reads it \
                    answers null; write a unit the run knows, or declare this one in a model \
                    ('unit U = …;'). Declare the unit: qua man UNKNOWN_UNIT";

#[test]
fn arithmetic_over_an_unknown_unit_is_told_of() {
    let d = dir("arith");
    for (query, site) in [
        ("= 3U + 2in", r#""3U" + 2in"#),
        ("= 2in + 3U", r#"2in + "3U""#),
        ("= 3U * 2", r#""3U" * 2"#),
    ] {
        let (out, err) = run(&d, &[query]);
        assert_eq!(out, "null", "{query}");
        assert_eq!(
            err,
            [format!("warning UNKNOWN_UNIT ({site}): {SAID}")],
            "{query}"
        );
    }
    // each text is told of, and the letters are the text's own
    let (out, err) = run(&d, &["= 12abc * 2in"]);
    assert_eq!(out, "null");
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].starts_with(
            r#"warning UNKNOWN_UNIT ("12abc" * 2in): '12abc' is the text "12abc": 'abc' is no unit"#
        ),
        "{}",
        err[0]
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_commands_that_read_a_quantity_tell_of_it() {
    let d = dir("commands");
    let (out, err) = run(&d, &["= 3U | magnitude"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [format!("warning UNKNOWN_UNIT (3U | magnitude): {SAID}")]
    );
    let (out, err) = run(&d, &["= 3U | convert(mm)"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [format!(
            r#"warning UNKNOWN_UNIT (3U | convert("mm")): {SAID}"#
        )]
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_known_and_what_is_the_datas_is_not_told_of() {
    let d = dir("silent");
    // a unit the run knows
    let (out, err) = run(&d, &["= 3in + 2in"]);
    assert_eq!(out, "5_in");
    assert!(err.is_empty(), "{err:?}");
    // a text that is no number glued to letters
    let (out, err) = run(&d, &[r#"= "x" + 2"#]);
    assert_eq!(out, "null");
    assert!(err.is_empty(), "{err:?}");
    // a text of the data: the query wrote no such literal
    let (out, err) = run(&d, &["^ | ::height + 2in", "parts.json"]);
    assert_eq!(out, "null");
    assert!(!err.iter().any(|l| l.contains("UNKNOWN_UNIT")), "{err:?}");
    // a unit a model declares is known
    let (out, err) = run(&d, &["--model", "rack.model", "= 3U + 2in"]);
    assert_eq!(out, "4.14285714285714_U");
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A model's units hold with no source, as they hold over one: the
/// model was read and its units were not installed where the run had
/// no arbor (`= 3U + 2in` under `--model rack.model` answered null).
#[test]
fn a_models_units_hold_with_no_source() {
    let d = dir("model");
    let (out, err) = run(&d, &["--model", "rack.model", "= 3U | convert(mm)"]);
    assert_eq!(out, "133.35_mm");
    assert!(err.is_empty(), "{err:?}");
    // and over a source, the data's text reads under them
    let (out, err) = run(
        &d,
        &["--model", "rack.model", "^ | ::height + 2in", "parts.json"],
    );
    assert_eq!(out, "4.14285714285714_U");
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The underscore of a quantity literal changes nothing: a number and
/// a word that holds a digit, `1_m2`, is a text as `12ab` is, and the
/// operator that reads nothing from it says so. It answered null with
/// no word. Where the digits are a power's the literal with its caret
/// is named (lang's finding of 2026-12-18, fix F51).
#[test]
fn an_underscored_literal_is_told_of_too() {
    let d = dir("underscored");
    let (out, err) = run(&d, &["= 1_m2 * 2"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning UNKNOWN_UNIT (\"1_m2\" * 2): '1_m2' is the text \"1_m2\": 'm2' is no unit \
             this run knows (a power takes a caret, '1_m^2'), and what reads it answers null; \
             write a unit the run knows, or declare this one in a model ('unit m2 = …;'). \
             Declare the unit: qua man UNKNOWN_UNIT"
        ]
    );
    // the caret's form is a quantity
    let (out, err) = run(&d, &["= 1_m^2 * 2"]);
    assert_eq!((out.as_str(), err.len()), ("2_m^2", 0), "{err:?}");
    // a word with a digit that no power explains names no caret
    let (out, err) = run(&d, &["= 5_ab2 * 2"]);
    assert_eq!(out, "null");
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].contains("'ab2' is no unit this run knows, and what reads it answers null"),
        "{}",
        err[0]
    );
    let _ = std::fs::remove_dir_all(&d);
}
