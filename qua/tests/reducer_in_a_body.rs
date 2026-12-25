//! A reducer that reads nodes with nothing projected is told where
//! it stands in a field of a record, an item of a list or the body
//! of a push after the aggregation pipe, once, under its own name
//! and in the words it has at the pipe (NOT_A_VALUE), and no result
//! moves (the user's ruling of 2026-12-24 on L7, "(a)"; the
//! specification's "The command after the aggregation pipe is told
//! wherever it stands there"). Through the pin dev-63cb29bc
//! `/books/* @| sum` was told and `/books/* @| %(n = sum)` printed
//! `%(n = null)` with no word.
//!
//! Every text held here is what the tool printed when this was
//! built.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn shelf(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-reducer-body-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.json"),
        r#"{"books": [
  {"title": "The Iliad", "pages": 704},
  {"title": "Emma", "pages": 474},
  {"title": "Hamlet", "pages": 342}
]}"#,
    )
    .unwrap();
    dir
}

fn qua(dir: &PathBuf, query: &str) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg(query)
        .arg("shelf.json")
        .current_dir(dir)
        .env("QUARB_LOCALE", "C")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

/// The line of NOT_A_VALUE for a reducer after the aggregation pipe
/// over the three books.
fn told(call: &str) -> String {
    format!(
        "warning NOT_A_VALUE (pipeline): '{call}' reads a value: 3 threads stand on a node with \
         nothing projected (the first: /books/1) and are read as null; project the value first: \
         ':: @| {call}'. Spell it another way: qua man NOT_A_VALUE"
    )
}

#[test]
fn a_reducer_in_a_field_an_item_and_a_pushs_body_is_told_as_at_the_pipe() {
    let d = shelf("told");
    assert_eq!(
        qua(&d, "/books/* @| sum"),
        ("null".to_string(), told("sum"))
    );
    assert_eq!(
        qua(&d, "/books/* @| %(n = sum)"),
        ("%(n = null)".to_string(), told("sum"))
    );
    // the count reads no topic and is told nothing
    assert_eq!(
        qua(&d, "/books/* @| @(sum; count)"),
        ("@(null; 3)".to_string(), told("sum"))
    );
    assert_eq!(
        qua(&d, "/books/* @| .s(sum) | $.s"),
        ("null".to_string(), told("sum"))
    );
    // each reducer once, under its own name
    assert_eq!(
        qua(&d, "/books/* @| %(a = sum; b = mean)"),
        (
            "%(a = null; b = null)".to_string(),
            format!("{}\n{}", told("sum"), told("mean"))
        )
    );
    assert_eq!(
        qua(&d, "/books/* @| %(n = (sum))"),
        ("%(n = null)".to_string(), told("sum"))
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_reducer_that_has_its_values_is_told_nothing() {
    let d = shelf("quiet");
    for q in [
        "/books/* @| %(n = sum(::pages))",
        "/books/*::pages @| %(n = sum)",
    ] {
        assert_eq!(
            qua(&d, q),
            ("%(n = 1520)".to_string(), String::new()),
            "{q}"
        );
    }
    assert_eq!(
        qua(&d, "/books/* @| %(n = count)"),
        ("%(n = 3)".to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `ngrams(n)` after the aggregation pipe reads the topics of the
/// context as `bigrams` and `trigrams` do, and is told as they are.
#[test]
fn ngrams_is_told_as_trigrams_is() {
    let d = shelf("ngrams");
    assert_eq!(
        qua(&d, "/books/* @| trigrams"),
        ("@(null; null; null)".to_string(), told("trigrams"))
    );
    assert_eq!(
        qua(&d, "/books/* @| ngrams(3)"),
        ("@(null; null; null)".to_string(), told("ngrams(3)"))
    );
    let _ = std::fs::remove_dir_all(&d);
}
