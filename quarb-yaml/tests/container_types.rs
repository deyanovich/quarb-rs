//! `:::type` answers a YAML container by YAML's own word (the user's
//! ruling of 2026-12-22, "the table as given"): `mapping` for the
//! container that holds its members under names, `sequence` for the
//! one that holds them in order. Both answered JSON's words,
//! `object` and `array`, the document being read on the JSON
//! adapter.

use quarb_json::{JsonAdapter, Reading};

const ROOM: &str = "\
library: Alexandria
keeper:
  name: Callimachus
shelves:
  - subject: epic
    scrolls: [Iliad, Odyssey]
  - subject: lyric
    scrolls: []
";

fn values(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("{query}: expected values"),
    }
}

#[test]
fn a_yaml_container_is_a_mapping_or_a_sequence() {
    for reading in [Reading::Node, Reading::Property] {
        let a = quarb_yaml::parse_as(ROOM, reading).unwrap();
        assert_eq!(values(&a, "^ | :::type"), ["mapping"], "{reading:?}");
        assert_eq!(values(&a, "/keeper:::type"), ["mapping"], "{reading:?}");
        assert_eq!(values(&a, "/shelves:::type"), ["sequence"], "{reading:?}");
        assert_eq!(
            values(&a, "/shelves/*:::type"),
            ["mapping", "mapping"],
            "{reading:?}"
        );
    }
    // a sequence of scalars is a node under the node reading, and a
    // scalar keeps the type it has in every format
    let node = quarb_yaml::parse(ROOM).unwrap();
    assert_eq!(
        values(&node, "/shelves/*/scrolls:::type"),
        ["sequence", "sequence"]
    );
    assert_eq!(values(&node, "/library:::type"), ["string"]);
    assert_eq!(values(&node, "/shelves/1/scrolls/1:::type"), ["string"]);
}

/// A file of several documents has the list of them at its root: the
/// container that holds its members in order, in a YAML source.
#[test]
fn the_root_of_several_documents_is_the_one_that_holds_them_in_order() {
    let a = quarb_yaml::parse("kind: Deployment\n---\nkind: Service\n").unwrap();
    assert_eq!(values(&a, "^ | :::type"), ["sequence"]);
    assert_eq!(values(&a, "/*:::type"), ["mapping", "mapping"]);
}
