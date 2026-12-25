//! A field of a row read whole keeps its property's name in the
//! provenance layer once the record is extended (the review of
//! 2026-12-17, graph W7).
//!
//! `| %` on a node is the record of its properties, one value with
//! one origin, and the layer names the property of each field:
//! `title  /books/1::title`. Extended by `++`, the record keeps a
//! part for each field, and a field kept of the row took the row's
//! whole origin for its part: the layer printed `/books/1` for it.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the layer of `| %` alone before it was kept.

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books": [
  {"title": "Faust", "year": 1808},
  {"title": "Emma", "year": 1815}
]}"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-row-extended-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("HOME", dir)
        .current_dir(dir)
        .args(["--reproducible", "--prov", query, "shelf.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn held(dir: &Path, query: &str, out: &str) {
    assert_eq!(
        qua(dir, query),
        (out.to_string(), String::new(), true),
        "{query}"
    );
}

#[test]
fn a_kept_field_of_a_whole_row_names_its_property() {
    let d = fixture("a-kept-field-names-its-property");
    held(&d, "/books/1 | %", WANT_ROW);
    held(&d, "/books/1 | % | ++ %(n = 1)", WANT_EXTENDED);
    // the left's field stays under `++?`, with its property
    held(
        &d,
        "/books/1 | % | ++? %(title = \"x\"; n = 1)",
        WANT_KEPT_LEFT,
    );
    // and the right's takes its place under `++!`, with no origin
    held(&d, "/books/1 | % | ++! %(title = \"x\")", WANT_REPLACED);
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_ROW: &str = r#"%(title = "Faust"; year = 1808)
    title  shelf:/books/1::title
    year   shelf:/books/1::year"#;
const WANT_EXTENDED: &str = r#"%(title = "Faust"; year = 1808; n = 1)
    title  shelf:/books/1::title
    year   shelf:/books/1::year
    n"#;
const WANT_KEPT_LEFT: &str = r#"%(title = "Faust"; year = 1808; n = 1)
    title  shelf:/books/1::title
    year   shelf:/books/1::year
    n"#;
const WANT_REPLACED: &str = r#"%(title = "x"; year = 1808)
    title
    year   shelf:/books/1::year"#;
