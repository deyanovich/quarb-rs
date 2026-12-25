//! The table of mounts gives "for each name a source is mounted
//! under, its mount string … without the credentials a target
//! carries, and an apex mount stands in it under the empty name"
//! (spec: The Provenance Layer). The readings, the path and every
//! option stay: they say how the source is read. Until 0.80 the table
//! of an APEX mount held the path after its options were taken off,
//! the web level what follows `web:` and a quoted path without its
//! quotes, so a source read from the table was another one. A source
//! under a name was written whole. The review of 2026-12-17,
//! frontends B9.
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-mounts-table-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site")).unwrap();
    std::fs::write(
        dir.join("semi.csv"),
        "title;year\nThe Iliad;-750\nThe Odyssey;-725\n",
    )
    .unwrap();
    std::fs::write(dir.join("notes.txt"), "title: The Aeneid\nyear: -19\n").unwrap();
    std::fs::write(dir.join("q?x.json"), r#"{"works":[{"title":"Faust"}]}"#).unwrap();
    std::fs::write(
        dir.join("site/index.html"),
        "<html><head><title>Works</title></head><body><p>Candide</p></body></html>",
    )
    .unwrap();
    dir
}

/// The answer and the table of mounts of a run that asks the layer
/// as one document, each as its JSON text, and standard error.
fn told(dir: &Path, query: &str, source: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(["--reproducible", "--json", "--prov", query, source])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let doc: serde_json::Value = match serde_json::from_str(&text) {
        Ok(doc) => doc,
        Err(e) => return format!("no document ({e}): {text} !! {err}"),
    };
    let line = format!("{} mounts {}", doc["results"], doc["mounts"]);
    if err.is_empty() {
        line
    } else {
        format!("{line} !! {err}")
    }
}

#[test]
fn an_apex_mount_is_written_as_the_command_line_wrote_it() {
    let d = fixture("apex");
    let mut wrong = Vec::new();
    for (query, source, want) in [
        (
            "/*[1]::title",
            "semi.csv?delimiter=semicolon",
            "[\"The Iliad\"] mounts {\"semi\":\"semi.csv?delimiter=semicolon\"}",
        ),
        (
            "/x/*[1]::title",
            "x=semi.csv?delimiter=semicolon",
            "[\"The Iliad\"] mounts {\"x\":\"semi.csv?delimiter=semicolon\"}",
        ),
        (
            "/title::",
            "notes.txt?format=yaml",
            "[\"The Aeneid\"] mounts {\"notes\":\"notes.txt?format=yaml\"}",
        ),
        (
            "/works/*[1]::title",
            "\"q?x.json\"",
            "[\"Faust\"] mounts {\"q?x\":\"\\\"q?x.json\\\"\"}",
        ),
        (
            "/sites/*",
            "web:site",
            "[\"/sites/localhost\"] mounts {\"site\":\"web:site\"}",
        ),
        (
            "/*[1]::title",
            "semi.csv",
            "no document (EOF while parsing a value at line 1 column 0):  !! error SOURCE_NOT_OPENED (mount): mount 'semi.csv': parsing CSV: the header has no ',' but ';' throughout; say the delimiter with ?delimiter=semicolon. Check the source: qua man SOURCE_NOT_OPENED",
        ),
        (
            "/*[1]::title",
            "csv:semi.csv?delimiter=semicolon",
            "no document (EOF while parsing a value at line 1 column 0):  !! error SYNTAX (mount): parse error: the mount string 'csv:semi.csv?delimiter=semicolon': 'csv:' is no reading: a format is an option of the target, written after it, 'semi.csv?delimiter=semicolon&format=csv'",
        ),
    ] {
        let got = told(&d, query, source);
        if got != want {
            wrong.push(format!(
                "{query}  {source}\n    got:  {got}\n    want: {want}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The export's header names the file alone, as before.
#[test]
fn the_export_names_the_file_alone() {
    let d = fixture("export");
    let mut wrong = Vec::new();
    for (query, source, want) in [
        (
            "/*[1]::title",
            "semi.csv?delimiter=semicolon",
            ".?q semi.csv",
        ),
        ("/title::", "notes.txt?format=yaml", ".?q notes.txt"),
        ("/works/*[1]::title", "\"q?x.json\"", ".?q q?x.json"),
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .env("HOME", &d)
            .current_dir(&d)
            .args(["--reproducible", "--kaiv", query, source])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let got = text
            .lines()
            .filter(|l| l.starts_with(".?"))
            .collect::<Vec<_>>()
            .join(" | ");
        if got != want {
            wrong.push(format!(
                "{query}  {source}\n    got:  {got}\n    want: {want}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
