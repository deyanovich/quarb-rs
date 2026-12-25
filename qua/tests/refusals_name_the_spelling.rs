//! Refusals that named another construct and now name what to write
//! (lang's reviews of 2026-11-28 and 2026-11-29; the backlog's
//! WI87). Every text held here is what the tool printed when this
//! was built.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn shelf(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-refusals-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.json"),
        r#"{"books": [{"title": "The Iliad", "year": -750}, {"title": "Emma", "year": 1815}]}"#,
    )
    .unwrap();
    dir
}

fn qua(dir: &PathBuf, query: &str) -> (String, String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg(query)
        .arg("shelf.json")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
        out.status.success(),
    )
}

/// A column read glued to the table's sigil (R6): told of the pipe,
/// and the spelling it names reads the column.
#[test]
fn a_column_glued_to_the_tables_sigil() {
    let d = shelf("column");
    let (out, err, good) = qua(&d, "/books/* @| #:title[1..3]");
    assert!(!good && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SYNTAX (query): parse error: ':title' is glued to the table's sigil: a column of the \
         table is read after a pipe, '# | :title' (at character 14)"
    );
    let (out, err, good) = qua(&d, "/books/* @| # | :title");
    assert_eq!(
        (out.as_str(), err.as_str(), good),
        (r#"@("The Iliad"; "Emma")"#, "", true)
    );
    // a core field that stands apart from its path is told as before
    let (_, err, good) = qua(&d, "/books/1 | % :title");
    assert!(!good && err.contains("stands apart from its path"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}
