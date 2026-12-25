//! One document numbers its nodes alike whichever door builds it:
//! `json2:`, `yaml2:` and `toml2:` over the same document answer the
//! same `:id` for every node, as the three plain readings do.
//!
//! Under the property reading a list under a key was numbered
//! before its items by the door of the YAML and TOML readers, where
//! the door that reads a JSON text numbers it after the first
//! container among them: `/teams/1/members/1:id` answered 4 under
//! `yaml2:` and `toml2:`, and 2 under `json2:` (found on
//! 2026-12-10). The JSON text's numbering is the one kept.

use std::path::{Path, PathBuf};

const JSON: &str = r#"{
  "founded": -283,
  "teams": [
    {"name": "epic", "members": [{"name": "Homer"}, {"name": "Hesiod"}]},
    {"name": "history", "members": [{"name": "Herodotus"}], "tags": ["prose"]}
  ],
  "keeper": {
    "name": "Callimachus",
    "since": -260,
    "mixed": [1, {"x": 2}, "s", [3, 4], {"y": {"z": [5, {"w": 6}]}}],
    "none": []
  },
  "empty": {}
}
"#;

const YAML: &str = "\
founded: -283
teams:
  - name: epic
    members:
      - name: Homer
      - name: Hesiod
  - name: history
    members:
      - name: Herodotus
    tags: [prose]
keeper:
  name: Callimachus
  since: -260
  mixed:
    - 1
    - x: 2
    - s
    - [3, 4]
    - y:
        z:
          - 5
          - w: 6
  none: []
empty: {}
";

const TOML: &str = "\
founded = -283

[[teams]]
name = \"epic\"
members = [{name = \"Homer\"}, {name = \"Hesiod\"}]

[[teams]]
name = \"history\"
members = [{name = \"Herodotus\"}]
tags = [\"prose\"]

[keeper]
name = \"Callimachus\"
since = -260
mixed = [1, {x = 2}, \"s\", [3, 4], {y = {z = [5, {w = 6}]}}]
none = []

[empty]
";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-doors-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("org.json"), JSON).unwrap();
    std::fs::write(dir.join("org.yaml"), YAML).unwrap();
    std::fs::write(dir.join("org.toml"), TOML).unwrap();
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

/// Every node of the document: where it stands, and its id.
const EVERY_NODE: &str = "*//* | %(:name-path; :id)";

#[test]
fn the_three_notations_number_one_document_alike() {
    let d = fixture("alike");
    // the property reading: the door of a JSON text, and the door of
    // a parsed value that the YAML and TOML readers build through
    // (a list under a key is numbered when the first container among
    // its items has been read, after every node of that item: `teams`
    // after the whole first team, `mixed` after its second item)
    let json = lines(&d, EVERY_NODE, "json2:org.json");
    assert_eq!(
        json,
        [
            r#"%(name-path = "/"; id = 0)"#,
            r#"%(name-path = "/teams"; id = 5)"#,
            r#"%(name-path = "/teams/1"; id = 1)"#,
            r#"%(name-path = "/teams/1/members"; id = 3)"#,
            r#"%(name-path = "/teams/1/members/1"; id = 2)"#,
            r#"%(name-path = "/teams/1/members/2"; id = 4)"#,
            r#"%(name-path = "/teams/2"; id = 6)"#,
            r#"%(name-path = "/teams/2/members"; id = 8)"#,
            r#"%(name-path = "/teams/2/members/1"; id = 7)"#,
            r#"%(name-path = "/keeper"; id = 9)"#,
            r#"%(name-path = "/keeper/mixed"; id = 11)"#,
            r#"%(name-path = "/keeper/mixed/2"; id = 10)"#,
            r#"%(name-path = "/keeper/mixed/4"; id = 12)"#,
            r#"%(name-path = "/keeper/mixed/5"; id = 13)"#,
            r#"%(name-path = "/keeper/mixed/5/y"; id = 14)"#,
            r#"%(name-path = "/keeper/mixed/5/y/z"; id = 16)"#,
            r#"%(name-path = "/keeper/mixed/5/y/z/2"; id = 15)"#,
            r#"%(name-path = "/empty"; id = 17)"#,
        ]
    );
    assert_eq!(lines(&d, EVERY_NODE, "yaml2:org.yaml"), json);
    assert_eq!(lines(&d, EVERY_NODE, "toml2:org.toml"), json);
    // the finding, by the query that showed it: 4 under `yaml2:` and
    // `toml2:` where `json2:` answered 2
    for source in ["json2:org.json", "yaml2:org.yaml", "toml2:org.toml"] {
        assert_eq!(
            lines(&d, "/teams/1/members/1:id", source),
            ["2"],
            "{source}"
        );
        assert_eq!(lines(&d, "/teams/1/members:id", source), ["3"], "{source}");
        assert_eq!(lines(&d, "/teams:id", source), ["5"], "{source}");
    }
    // the node reading numbered alike before, and does: every value
    // a node there, each numbered as a walk from the root meets it
    let plain = lines(&d, EVERY_NODE, "org.json");
    assert!(plain.len() > json.len(), "{plain:?}");
    assert_eq!(lines(&d, EVERY_NODE, "org.yaml"), plain);
    assert_eq!(lines(&d, EVERY_NODE, "org.toml"), plain);
    let _ = std::fs::remove_dir_all(&d);
}
