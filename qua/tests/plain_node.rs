//! The container that holds its members under names carries no trait
//! (the user's rulings of 2026-12-22): a JSON object, a YAML mapping
//! and a TOML table are the plain node, in both readings. `:kind`
//! answers `node` for it, as for any node with no trait; `<node>` is
//! no trait; `<!*>` selects such nodes. A list keeps `list`, a
//! scalar node its type and `scalar`. The container carried
//! `object` in the three formats, which is JSON's word for it and
//! `:::type`'s alone now (qua/tests/container_types.rs).

use std::path::{Path, PathBuf};

const JSON: &str = r#"{
  "library": "Alexandria",
  "founded": -283,
  "keeper": {"name": "Callimachus"},
  "shelves": [
    {"subject": "epic", "scrolls": ["Iliad", "Odyssey"]},
    {"subject": "lyric", "scrolls": []}
  ],
  "empty": {}
}
"#;

const YAML: &str = "\
library: Alexandria
founded: -283
keeper:
  name: Callimachus
shelves:
  - subject: epic
    scrolls: [Iliad, Odyssey]
  - subject: lyric
    scrolls: []
empty: {}
";

const TOML: &str = "\
library = \"Alexandria\"
founded = -283

[keeper]
name = \"Callimachus\"

[[shelves]]
subject = \"epic\"
scrolls = [\"Iliad\", \"Odyssey\"]

[[shelves]]
subject = \"lyric\"
scrolls = []

[empty]
";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-plain-node-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("room.json"), JSON).unwrap();
    std::fs::write(dir.join("room.yaml"), YAML).unwrap();
    std::fs::write(dir.join("room.toml"), TOML).unwrap();
    dir
}

/// What a run prints and what it says, the run having succeeded.
fn run(dir: &Path, query: &str, source: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, source])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim_end().to_string();
    assert!(out.status.success(), "qua {query:?} {source}: {err}");
    (
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        err,
    )
}

/// The lines a run prints, the run having said nothing.
fn lines(dir: &Path, query: &str, source: &str) -> Vec<String> {
    let (out, err) = run(dir, query, source);
    assert!(err.is_empty(), "qua {query:?} {source}: {err}");
    out.lines().map(str::to_string).collect()
}

const FILES: [(&str, &str); 3] = [
    ("room.json", "json2:room.json"),
    ("room.yaml", "yaml2:room.yaml"),
    ("room.toml", "toml2:room.toml"),
];

#[test]
fn the_keyed_container_carries_no_trait_and_its_kind_is_node() {
    let d = fixture("kind");
    for (file, second) in FILES {
        for source in [file, second] {
            // the root, a container under a key, one in a list, an
            // empty one
            for q in ["^", "/keeper", "/shelves/1", "/empty"] {
                assert_eq!(
                    lines(&d, &format!("{q} | :traits"), source),
                    ["@()"],
                    "{source} {q}"
                );
                assert_eq!(
                    lines(&d, &format!("{q} | :kind"), source),
                    ["node"],
                    "{source} {q}"
                );
            }
            // a list keeps its trait
            assert_eq!(
                lines(&d, "/shelves | :traits", source),
                [r#"@("list")"#],
                "{source}"
            );
            assert_eq!(lines(&d, "/shelves | :kind", source), ["list"], "{source}");
        }
        // a scalar node, where a scalar is a node: its type and `scalar`
        assert_eq!(
            lines(&d, "/* | %(:name; :kind; :traits)", file),
            [
                r#"%(name = "library"; kind = "string"; traits = @("string"; "scalar"))"#,
                r#"%(name = "founded"; kind = "number"; traits = @("number"; "scalar"))"#,
                r#"%(name = "keeper"; kind = "node"; traits = @())"#,
                r#"%(name = "shelves"; kind = "list"; traits = @("list"))"#,
                r#"%(name = "empty"; kind = "node"; traits = @())"#,
            ],
            "{file}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The kinds drawn: the plain node has no word beside it, where it
/// had `<object>`.
#[test]
fn a_drawing_of_the_kinds_leaves_the_plain_node_bare() {
    let d = fixture("drawn");
    let json = lines(&d, "^ @| tree(-d=1 -k)", "room.json");
    assert_eq!(
        json,
        [
            "/",
            "├── library <string>",
            "├── founded <number>",
            "├── keeper",
            "├── shelves <list>",
            "└── empty",
        ]
    );
    assert_eq!(lines(&d, "^ @| tree(-d=1 -k)", "room.yaml"), json);
    assert_eq!(lines(&d, "^ @| tree(-d=1 -k)", "room.toml"), json);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_drawing_of_the_kinds_under_the_property_reading() {
    let d = fixture("drawn2");
    let json = lines(&d, "^ @| tree(-d=1 -k)", "json2:room.json");
    assert_eq!(json, ["/", "├── keeper", "├── shelves <list>", "└── empty"]);
    assert_eq!(lines(&d, "^ @| tree(-d=1 -k)", "yaml2:room.yaml"), json);
    assert_eq!(lines(&d, "^ @| tree(-d=1 -k)", "toml2:room.toml"), json);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_absence_of_a_trait_selects_the_keyed_containers_alone() {
    let d = fixture("absence");
    let keyed = ["/", "/keeper", "/shelves/1", "/shelves/2", "/empty"];
    for (file, second) in FILES {
        // the node reading: every value a node
        assert_eq!(lines(&d, "*//*<!*>:name-path", file), keyed, "{file}");
        // (the complement: the lists and the scalars)
        assert_eq!(
            lines(&d, "*//*<*>:name-path", file),
            [
                "/library",
                "/founded",
                "/keeper/name",
                "/shelves",
                "/shelves/1/subject",
                "/shelves/1/scrolls",
                "/shelves/1/scrolls/1",
                "/shelves/1/scrolls/2",
                "/shelves/2/subject",
                "/shelves/2/scrolls",
            ],
            "{file}"
        );
        assert_eq!(
            lines(&d, "*//*<!list && !scalar>:name-path", file),
            keyed,
            "{file}"
        );
        assert_eq!(
            lines(&d, "*//*[:kind = \"node\"]:name-path", file),
            keyed,
            "{file}"
        );
        // the property reading: the containers alone are nodes
        assert_eq!(lines(&d, "*//*<!*>:name-path", second), keyed, "{second}");
        assert_eq!(
            lines(&d, "*//*<*>:name-path", second),
            ["/shelves"],
            "{second}"
        );
        assert_eq!(
            lines(&d, "*//*<!list>:name-path", second),
            keyed,
            "{second}"
        );
        // `node` is the kind's word and no trait; the old word is no
        // trait any more
        for source in [file, second] {
            for q in ["*//*<node> @| count", "*//*<object> @| count"] {
                assert_eq!(run(&d, q, source).0, "0", "{source} {q}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}
