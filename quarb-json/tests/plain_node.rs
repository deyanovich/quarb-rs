//! A JSON object carries no trait (the user's rulings of 2026-12-22:
//! no trait for the container that holds its members under names,
//! in both readings of the adapter; it is the plain node). `:kind`
//! answers `node` for it, as the engine answers for any node with no
//! trait, `<node>` is no trait and selects nothing, and `<!*>`
//! selects such nodes. A list keeps `list`, a scalar node its type
//! and `scalar`. The object carried `object`, which is `:::type`'s
//! word alone now.

use quarb_json::{JsonAdapter, Reading};

const ROOM: &str = r#"{
  "library": "Alexandria",
  "founded": -283,
  "open": true,
  "note": null,
  "keeper": {"name": "Callimachus"},
  "shelves": [
    {"subject": "epic", "scrolls": ["Iliad", "Odyssey"]},
    {"subject": "lyric", "scrolls": []}
  ],
  "empty": {}
}"#;

fn values(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.display_form()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("{query}: expected values"),
    }
}

/// The values as their bare texts.
fn texts(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("{query}: expected values"),
    }
}

fn nodes(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.pointer(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("{query}: expected nodes"),
    }
}

/// The two doors of each reading: the text read, and a value handed
/// in (the door of the YAML and TOML readers).
fn doors(reading: Reading) -> [JsonAdapter; 2] {
    [
        JsonAdapter::parse_as(ROOM, reading).unwrap(),
        JsonAdapter::from_json_value_as(serde_json::from_str(ROOM).unwrap(), reading),
    ]
}

#[test]
fn an_object_carries_no_trait_and_its_kind_is_node() {
    for reading in [Reading::Node, Reading::Property] {
        for a in doors(reading) {
            // the root, an object under a key, an object in a list,
            // an empty one
            for q in ["^", "/keeper", "/shelves/1", "/shelves/2", "/empty"] {
                assert_eq!(values(&a, &format!("{q} | :traits")), ["@()"], "{q}");
                assert_eq!(texts(&a, &format!("{q} | :kind")), ["node"], "{q}");
                assert_eq!(texts(&a, &format!("{q} | :::type")), ["object"], "{q}");
            }
            // a list keeps its trait
            assert_eq!(values(&a, "/shelves | :traits"), ["@(\"list\")"]);
            assert_eq!(texts(&a, "/shelves | :kind"), ["list"]);
        }
    }
    // a scalar node, where a scalar is a node: its type, and `scalar`
    let a = JsonAdapter::parse(ROOM).unwrap();
    assert_eq!(
        texts(&a, "/* | (:traits | join(\" \"))"),
        [
            "string scalar",
            "number scalar",
            "boolean scalar",
            "null scalar",
            "",
            "list",
            ""
        ]
    );
    assert_eq!(
        texts(&a, "/*:kind"),
        [
            "string", "number", "boolean", "null", "node", "list", "node"
        ]
    );
}

#[test]
fn the_absence_of_a_trait_selects_the_objects_and_nothing_else() {
    // the node reading: every value a node
    for a in doors(Reading::Node) {
        assert_eq!(
            nodes(&a, "*//*<!*>"),
            ["/", "/keeper", "/shelves/1", "/shelves/2", "/empty"]
        );
        // the complement: the lists and the scalars
        assert_eq!(
            nodes(&a, "*//*<*>"),
            [
                "/library",
                "/founded",
                "/open",
                "/note",
                "/keeper/name",
                "/shelves",
                "/shelves/1/subject",
                "/shelves/1/scrolls",
                "/shelves/1/scrolls/1",
                "/shelves/1/scrolls/2",
                "/shelves/2/subject",
                "/shelves/2/scrolls"
            ]
        );
        assert_eq!(nodes(&a, "*//*<!list && !scalar>"), nodes(&a, "*//*<!*>"));
        // `node` is the kind's word and no trait, and the old word
        // is no trait any more
        assert_eq!(nodes(&a, "*//*<node>"), Vec::<String>::new());
        assert_eq!(nodes(&a, "*//*<object>"), Vec::<String>::new());
        assert_eq!(nodes(&a, "*//*[:kind = \"node\"]"), nodes(&a, "*//*<!*>"));
        assert_eq!(
            nodes(&a, "*//*[:::type = \"object\"]"),
            nodes(&a, "*//*<!*>")
        );
    }
    // the property reading: the containers alone are nodes
    for a in doors(Reading::Property) {
        assert_eq!(
            nodes(&a, "*//*<!*>"),
            ["/", "/keeper", "/shelves/1", "/shelves/2", "/empty"]
        );
        assert_eq!(nodes(&a, "*//*<*>"), ["/shelves"]);
        assert_eq!(nodes(&a, "*//*<!list>"), nodes(&a, "*//*<!*>"));
        assert_eq!(nodes(&a, "*//*<node>"), Vec::<String>::new());
        assert_eq!(nodes(&a, "*//*<object>"), Vec::<String>::new());
    }
}
