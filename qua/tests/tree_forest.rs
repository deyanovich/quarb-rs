//! The root of several sources, or of one named mount, as the tree's
//! starting point. Such a root has no line of its own: the sources
//! are the top lines. As a starting point it is its sources, listed
//! one below the other, each to the depth given (the user's word of
//! 2026-11-26), what `/* @| tree` draws. (It stood under no top line
//! and hung from the last one as a stray, `└── /`, with nothing
//! below it: the first look, `^ | tree(--depth=2)`, drew no tree
//! under a named mount or beside a second source.) A source that
//! holds no starting point is no part of the drawing.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-forest-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "The Iliad"}, {"title": "Anna Karenina"}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("plays.json"),
        r#"{"title": "Hamlet", "acts": [{"scenes": 5}]}"#,
    )
    .unwrap();
    dir
}

fn tree(dir: &Path, query: &str, sources: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg(query)
        .args(sources)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {sources:?}: {err}");
    assert_eq!(err, "", "{query} {sources:?}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

#[test]
fn the_root_of_a_forest_is_its_sources() {
    let d = fixture("root");
    // one source, unnamed: its root is the top line, as ever
    assert_eq!(
        tree(&d, "^ | tree(--depth=2)", &["books.json"]),
        "/\n└── books\n    ├── 1\n    └── 2"
    );
    // a named mount: the same drawing under its name
    assert_eq!(
        tree(&d, "^ | tree(--depth=2)", &["b=books.json"]),
        "b\n└── books\n    ├── 1\n    └── 2"
    );
    // two sources: each under its name, to the depth given
    let both = "books\n└── books\n    ├── 1\n    └── 2\nplays\n├── title\n└── acts\n    └── 1";
    assert_eq!(
        tree(&d, "^ | tree(--depth=2)", &["books.json", "plays.json"]),
        both
    );
    // what the sources as starting points draw, on either pipe
    assert_eq!(
        tree(&d, "/* @| tree(--depth=2)", &["books.json", "plays.json"]),
        both
    );
    assert_eq!(
        tree(&d, "^ @| tree(--depth=2)", &["books.json", "plays.json"]),
        both
    );
    assert_eq!(
        tree(&d, "^ | tree(--depth=0)", &["books.json", "plays.json"]),
        "books\nplays"
    );
    // with no depth, every source whole (the second book draws as
    // the first, and a rest of one is drawn as itself)
    assert_eq!(
        tree(&d, "^ | tree", &["b=books.json"]),
        "b\n└── books\n    ├── 1\n    │   └── title\n    └── 2\n        └── title"
    );
}

/// A tree of one source of several draws that source: the other's
/// name was listed under it, a top line with nothing below.
#[test]
fn a_source_with_no_starting_point_is_not_drawn() {
    let d = fixture("one");
    assert_eq!(
        tree(
            &d,
            "/books | tree(--depth=1)",
            &["books.json", "plays.json"]
        ),
        "books\n└── books"
    );
    assert_eq!(
        tree(&d, "/plays/acts @| tree", &["books.json", "plays.json"]),
        "plays\n└── acts\n    └── 1\n        └── scenes"
    );
}
