//! A CBOR document numbers its nodes as the same data in JSON does
//! (the user's ruling of 2026-12-10: "The node ids under the second
//! reading are the same for the same data, whichever of `json2:`,
//! `yaml2:`, `toml2:` and `cbor2:` reads it"). The CBOR reader has a
//! builder of its own, which made the node of a list under a key
//! before the nodes of its items, where the JSON adapter makes it
//! after the first container among them: `/teams/1/members/1:id`
//! answered 4 under `cbor2:` and 2 under `json2:`.

use ciborium::value::Value as Cbor;
use quarb::{ArborAdapter, NodeId};
use quarb_cbor::CborAdapter;
use quarb_json::{JsonAdapter, Reading};
use serde_json::Value as Json;

const DOCUMENT: &str = r#"{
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
  "empty": {},
  "rows": [[1, 2], [3, {"k": [4, [5]]}], {"last": true}]
}"#;

const SHAPES: &[&str] = &[
    r#"{"mixed": [1, {"x": 2}, "s", [3, 4], {"y": {"z": [5, {"w": 6}]}}]}"#,
    r#"{"rows": [[1, 2], [3, {"k": [4, [5]]}], {"last": true}], "n": 3}"#,
    r#"{"tags": ["a", "b"], "none": [], "empty": {}, "deep": {"list": [[], {}]}}"#,
    r#"[{"a": [{"b": 1}]}, [{"c": 2}], 3, [4, 5]]"#,
    r#"[1, 2, 3]"#,
    r#"[]"#,
    r#"{}"#,
    r#""Iliad""#,
    r#"null"#,
];

const ITEMS: &str = r#"[
  {"title": "Iliad", "books": [{"n": 1}, {"n": 2}], "lines": 15693},
  ["Homer", {"name": "Herodotus", "works": [{"title": "Histories"}]}],
  "Odyssey",
  [1, 2],
  {"shelves": [[{"room": "east"}], []]}
]"#;

fn cbor_of(value: &Json) -> Cbor {
    match value {
        Json::Null => Cbor::Null,
        Json::Bool(b) => Cbor::Bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Cbor::Integer(i.into()),
            None => Cbor::Float(n.as_f64().unwrap()),
        },
        Json::String(s) => Cbor::Text(s.clone()),
        Json::Array(items) => Cbor::Array(items.iter().map(cbor_of).collect()),
        Json::Object(members) => Cbor::Map(
            members
                .iter()
                .map(|(key, member)| (Cbor::Text(key.clone()), cbor_of(member)))
                .collect(),
        ),
    }
}

fn encode(value: &Cbor) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out).unwrap();
    out
}

fn cbor(text: &str) -> Vec<u8> {
    encode(&cbor_of(&serde_json::from_str(text).unwrap()))
}

fn tagged(value: &Cbor) -> Cbor {
    match value {
        Cbor::Array(items) => Cbor::Tag(
            258,
            Box::new(Cbor::Array(items.iter().map(tagged).collect())),
        ),
        Cbor::Map(entries) => Cbor::Tag(
            259,
            Box::new(Cbor::Map(
                entries
                    .iter()
                    .map(|(key, member)| (key.clone(), tagged(member)))
                    .collect(),
            )),
        ),
        scalar => scalar.clone(),
    }
}

fn numbered(a: &impl ArborAdapter) -> Vec<String> {
    fn walk<A: ArborAdapter>(a: &A, node: NodeId, path: &str, out: &mut Vec<String>) {
        let shown = if path.is_empty() { "/" } else { path };
        out.push(format!("{shown} #{}", node.0));
        for child in a.children(node) {
            assert_eq!(a.parent(child), Some(node), "{path}");
            let name = a.name(child).unwrap();
            walk(a, child, &format!("{path}/{name}"), out);
        }
    }
    let mut out = Vec::new();
    walk(a, a.root(), "", &mut out);
    out
}

fn answers(a: &impl ArborAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("{query}: expected values"),
    }
}

/// Every node's path and id are the JSON adapter's, under both
/// readings.
#[test]
fn a_document_numbers_its_nodes_as_its_json_twin_does() {
    let bytes = cbor(DOCUMENT);
    for reading in [Reading::Node, Reading::Property] {
        let c = CborAdapter::parse_as(&bytes, reading).unwrap();
        let j = JsonAdapter::parse_as(DOCUMENT, reading).unwrap();
        assert_eq!(numbered(&c), numbered(&j), "{reading:?}");
        for query in [
            "/teams/1/members/1:id",
            "/teams/1/members:id",
            "/teams/1:id",
            "/teams:id",
            "/teams/2/members/1:id",
        ] {
            assert_eq!(
                answers(&c, query),
                answers(&j, query),
                "{reading:?} {query}"
            );
        }
    }
    // the finding's own node: the first member of the first team is
    // made before the list that holds it
    let c = CborAdapter::parse_as(&bytes, Reading::Property).unwrap();
    let member: u64 = answers(&c, "/teams/1/members/1:id")[0].parse().unwrap();
    let list: u64 = answers(&c, "/teams/1/members:id")[0].parse().unwrap();
    assert!(member < list, "{member} {list}");
}

/// Each shape of a document: lists in lists, a list of scalars, an
/// empty map and an empty list, a scalar document.
#[test]
fn every_shape_numbers_alike() {
    for text in SHAPES {
        let bytes = cbor(text);
        for reading in [Reading::Node, Reading::Property] {
            let c = numbered(&CborAdapter::parse_as(&bytes, reading).unwrap());
            let j = numbered(&JsonAdapter::parse_as(text, reading).unwrap());
            assert_eq!(c, j, "{reading:?}: {text}");
        }
    }
}

/// A tag on a container moves no number.
#[test]
fn a_tag_moves_no_number() {
    let plain = cbor_of(&serde_json::from_str(DOCUMENT).unwrap());
    let bytes = encode(&plain);
    let under_tags = encode(&tagged(&plain));
    for reading in [Reading::Node, Reading::Property] {
        let c = CborAdapter::parse_as(&bytes, reading).unwrap();
        let t = CborAdapter::parse_as(&under_tags, reading).unwrap();
        assert_eq!(numbered(&c), numbered(&t), "{reading:?}");
    }
}

/// A file of several data items mounts as their list, and numbers
/// its nodes as the array of the same items does, and as the JSON
/// array.
#[test]
fn a_file_of_several_items_numbers_as_their_array() {
    let Json::Array(items) = serde_json::from_str(ITEMS).unwrap() else {
        panic!("a list of items");
    };
    let file: Vec<u8> = items.iter().flat_map(|i| encode(&cbor_of(i))).collect();
    let array = cbor(ITEMS);
    for reading in [Reading::Node, Reading::Property] {
        let f = numbered(&CborAdapter::parse_as(&file, reading).unwrap());
        let a = numbered(&CborAdapter::parse_as(&array, reading).unwrap());
        let j = numbered(&JsonAdapter::parse_as(ITEMS, reading).unwrap());
        assert_eq!(f, a, "{reading:?}: the file against the array");
        assert_eq!(a, j, "{reading:?}: the array against JSON");
    }
}
