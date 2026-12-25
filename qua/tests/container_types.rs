//! `:::type` says each format's own word for a container (the user's
//! ruling of 2026-12-22, "the table as given"). For the container
//! that holds its members under names and for the one that holds
//! them in order:
//!
//! - JSON: `object`, `array`
//! - YAML: `mapping`, `sequence`
//! - TOML: `table`, `array`
//!
//! YAML and TOML answered JSON's two words, both being read on the
//! JSON adapter. One document in the three notations, under each
//! reading.

use std::path::{Path, PathBuf};

const JSON: &str = r#"{
  "library": "Alexandria",
  "keeper": {"name": "Callimachus"},
  "shelves": [
    {"subject": "epic", "scrolls": ["Iliad", "Odyssey"]},
    {"subject": "lyric", "scrolls": []}
  ]
}
"#;

const YAML: &str = "\
library: Alexandria
keeper:
  name: Callimachus
shelves:
  - subject: epic
    scrolls: [Iliad, Odyssey]
  - subject: lyric
    scrolls: []
";

const TOML: &str = "\
library = \"Alexandria\"

[keeper]
name = \"Callimachus\"

[[shelves]]
subject = \"epic\"
scrolls = [\"Iliad\", \"Odyssey\"]

[[shelves]]
subject = \"lyric\"
scrolls = []
";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-container-types-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("room.json"), JSON).unwrap();
    std::fs::write(dir.join("room.yaml"), YAML).unwrap();
    std::fs::write(dir.join("room.toml"), TOML).unwrap();
    dir
}

/// The lines a run prints, the run having succeeded and said nothing.
fn lines(dir: &Path, query: &str, source: &str) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, source])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && err.is_empty(),
        "qua {query:?} {source}: {err}"
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn each_format_says_its_own_word_for_a_container() {
    let d = fixture("words");
    for (file, second, keyed, ordered) in [
        ("room.json", "json2:room.json", "object", "array"),
        ("room.yaml", "yaml2:room.yaml", "mapping", "sequence"),
        ("room.toml", "toml2:room.toml", "table", "array"),
    ] {
        // under the node reading and under the property reading
        for source in [file, second] {
            assert_eq!(lines(&d, "^ | :::type", source), [keyed], "{source}");
            assert_eq!(lines(&d, "/keeper:::type", source), [keyed], "{source}");
            assert_eq!(lines(&d, "/shelves:::type", source), [ordered], "{source}");
            assert_eq!(
                lines(&d, "/shelves/*:::type", source),
                [keyed, keyed],
                "{source}"
            );
            // the word selects, as any metadata value does
            assert_eq!(
                lines(&d, &format!("*//*[:::type = \"{keyed}\"] @| count"), source),
                ["4"],
                "{source}"
            );
        }
        // a list of scalars is a node under the node reading alone,
        // and a scalar's type is the same word in the three formats
        assert_eq!(
            lines(&d, "/shelves/*/scrolls:::type", file),
            [ordered, ordered],
            "{file}"
        );
        assert_eq!(lines(&d, "/library:::type", file), ["string"], "{file}");
        assert_eq!(
            lines(&d, "/shelves/1/scrolls/*:::type", file),
            ["string", "string"],
            "{file}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
