//! `:::type` answers a container by the word its format has for it
//! (the user's ruling of 2026-12-22, "the table as given"): for the
//! container that holds its members under names and for the one that
//! holds them in order, `object` and `array` in JSON, `mapping` and
//! `sequence` in YAML, `table` and `array` in TOML. This file holds
//! JSON's two cells, in both readings and through both doors, and
//! the door a reader of another format names its own two by; the
//! YAML reader's cells are held in quarb-yaml, and all three formats
//! through the tool in qua/tests/container_types.rs.

use quarb_json::{JsonAdapter, Reading};

const ROOM: &str = r#"{
  "library": "Alexandria",
  "keeper": {"name": "Callimachus"},
  "shelves": [
    {"subject": "epic", "scrolls": ["Iliad", "Odyssey"]},
    {"subject": "lyric", "scrolls": []}
  ]
}"#;

fn values(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("{query}: expected values"),
    }
}

/// The two words of each container of the document, and a scalar's.
fn types(adapter: &JsonAdapter) -> Vec<(&'static str, Vec<String>)> {
    [
        "^ | :::type",
        "/keeper:::type",
        "/shelves:::type",
        "/shelves/*:::type",
    ]
    .into_iter()
    .map(|q| (q, values(adapter, q)))
    .collect()
}

fn words(keyed: &str, ordered: &str) -> Vec<(&'static str, Vec<String>)> {
    vec![
        ("^ | :::type", vec![keyed.to_string()]),
        ("/keeper:::type", vec![keyed.to_string()]),
        ("/shelves:::type", vec![ordered.to_string()]),
        (
            "/shelves/*:::type",
            vec![keyed.to_string(), keyed.to_string()],
        ),
    ]
}

#[test]
fn a_json_container_is_an_object_or_an_array() {
    for reading in [Reading::Node, Reading::Property] {
        // the door that reads the text, and the one handed a value
        let text = JsonAdapter::parse_as(ROOM, reading).unwrap();
        let value = JsonAdapter::from_json_value_as(serde_json::from_str(ROOM).unwrap(), reading);
        assert_eq!(types(&text), words("object", "array"), "{reading:?}");
        assert_eq!(types(&value), words("object", "array"), "{reading:?}");
    }
    // a list of scalars is a node under the node reading, and a
    // scalar keeps its JSON type
    let node = JsonAdapter::parse(ROOM).unwrap();
    assert_eq!(values(&node, "/shelves/1/scrolls:::type"), ["array"]);
    assert_eq!(values(&node, "/library:::type"), ["string"]);
    // JSON Lines: the root is the list of the lines
    let lines = JsonAdapter::parse_lines("{\"subject\": \"epic\"}\n[1, 2]\n").unwrap();
    assert_eq!(values(&lines, "^ | :::type"), ["array"]);
    assert_eq!(values(&lines, "/*:::type"), ["object", "array"]);
}

#[test]
fn a_reader_of_another_format_names_its_own_two() {
    for reading in [Reading::Node, Reading::Property] {
        let a = JsonAdapter::from_json_value_as(serde_json::from_str(ROOM).unwrap(), reading)
            .with_container_types("mapping", "sequence");
        assert_eq!(types(&a), words("mapping", "sequence"), "{reading:?}");
    }
    // the words are `:::type`'s alone: a scalar's type, the traits
    // and the kind are what they are in every format
    let json = JsonAdapter::parse(ROOM).unwrap();
    let named = JsonAdapter::parse(ROOM)
        .unwrap()
        .with_container_types("table", "array");
    assert_eq!(values(&named, "/keeper:::type"), ["table"]);
    assert_eq!(values(&named, "/shelves:::type"), ["array"]);
    for q in [
        "/library:::type",
        "//*:kind",
        "//* | (:traits | join(\" \"))",
        "/shelves:::length",
    ] {
        assert_eq!(values(&named, q), values(&json, q), "{q}");
    }
}
