//! A binder made fresh inside a macro that another macro's quarq
//! invokes: its name where a value shows it. The name bears a number
//! for each of the two expansions, and it showed the inner one raw:
//! `%($.v)` was `%("\u{3}1\u{3}v" = 9)`, and `%.*` named its keys
//! with the mark in quotes.

use std::path::PathBuf;
use std::process::Command;

fn shelf(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-nested-fresh-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.json"),
        r#"{"books":[{"title":"The Iliad","year":-750}]}"#,
    )
    .unwrap();
    dir
}

fn run(dir: &PathBuf, query: &str) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg(query)
        .arg(dir.join("shelf.json"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_record_names_its_field_as_the_binder_was_written() {
    let dir = shelf("field");
    let (out, err) = run(
        &dir,
        "macro &inner: q(| .v(9) | %($.v)); macro &outer: q(| ::title | &inner); /books/1 | &outer",
    );
    assert_eq!((out.as_str(), err.as_str()), ("%(v = 9)", ""));
    // as the macro invoked alone answers
    let (alone, _) = run(&dir, "macro &inner: q(| .v(9) | %($.v)); /books/1 | &inner");
    assert_eq!(out, alone);
}

#[test]
fn the_table_of_the_regulae_names_each_by_its_numbers() {
    let dir = shelf("table");
    let (out, err) = run(
        &dir,
        "macro &inner: q(| .v(9) | $.v + 1); macro &outer: q(| ::title | &inner | &inner); \
         /books/1 | &outer | &outer | %.*",
    );
    assert_eq!(
        (out.as_str(), err.as_str()),
        (
            r#"%("v·1·3" = 9; "v·2·3" = 9; "v·1·4" = 9; "v·2·4" = 9)"#,
            ""
        )
    );
    assert!(!out.contains('\u{3}'), "{out}");
}
