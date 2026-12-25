//! One document numbers its nodes alike whichever door builds it.
//!
//! The adapter has two doors: the one that reads a text, streamed
//! from the deserializer ([`JsonAdapter::parse_as`], `json2:` under
//! the property reading), and the one handed a parsed value
//! ([`JsonAdapter::from_json_value_as`], which the YAML and TOML
//! readers build through, `yaml2:` and `toml2:`). Under the property
//! reading the two numbered a list under a key apart: the text door
//! makes its node when the first container among its items has been
//! read, after every node of that item, and the value door made it
//! before its items. `/teams/1/members/1:id` answered 2 through the
//! one and 4 through the other (found on 2026-12-10).
//!
//! The text door's numbering is kept, the one `json2:` has always
//! shown, and the value door follows it. Node ids promise no order
//! (the engine's `place` reads a node's place through its parent's
//! children), so neither numbering is the wrong one.

use quarb::ArborAdapter;
use quarb_json::{JsonAdapter, Reading};

const DOCUMENTS: &[&str] = &[
    // the finding's shape: a list of records under a key, twice over
    r#"{"teams": [
        {"name": "epic", "members": [{"name": "Homer"}, {"name": "Hesiod"}]},
        {"name": "history", "members": [{"name": "Herodotus"}]}
    ], "founded": -283}"#,
    // a scalar before the first container of a list, and after it
    r#"{"mixed": [1, {"x": 2}, "s", [3, 4], {"y": {"z": [5, {"w": 6}]}}]}"#,
    // a list whose first container is a list
    r#"{"rows": [[1, 2], [3, {"k": [4, [5]]}], {"last": true}], "n": 3}"#,
    // lists of scalars alone are fields, an empty list and an empty
    // record among them
    r#"{"tags": ["a", "b"], "none": [], "empty": {}, "deep": {"list": [[], {}]}}"#,
    // a root that is a list, of records, of lists and of scalars
    r#"[{"a": [{"b": 1}]}, [{"c": 2}], 3, [4, 5]]"#,
    r#"[1, 2, 3]"#,
    r#"[]"#,
    r#"{}"#,
    r#""Iliad""#,
    r#"null"#,
];

/// Every node of the document with its id, in the order a walk from
/// the root meets them: the path, the id, the traits, the
/// properties and the value.
fn numbered(a: &JsonAdapter) -> Vec<String> {
    fn walk(a: &JsonAdapter, node: quarb::NodeId, out: &mut Vec<String>) {
        out.push(format!(
            "{} #{} {:?} {:?} {:?}",
            a.pointer(node),
            node.0,
            a.traits(node),
            a.properties(node),
            a.default_value(node)
        ));
        for child in a.children(node) {
            assert_eq!(a.parent(child), Some(node), "{}", a.pointer(child));
            walk(a, child, out);
        }
    }
    let mut out = Vec::new();
    walk(a, a.root(), &mut out);
    out
}

#[test]
fn the_two_doors_number_a_document_alike() {
    for reading in [Reading::Node, Reading::Property] {
        for text in DOCUMENTS {
            let read = JsonAdapter::parse_as(text, reading).unwrap();
            let handed =
                JsonAdapter::from_json_value_as(serde_json::from_str(text).unwrap(), reading);
            let (read, handed) = (numbered(&read), numbered(&handed));
            assert_eq!(read, handed, "{reading:?}: {text}");
            // every id from zero is a node's, each once
            let mut ids: Vec<u64> = read
                .iter()
                .map(|line| {
                    let id = line.split(" #").nth(1).unwrap();
                    id.split(' ').next().unwrap().parse().unwrap()
                })
                .collect();
            ids.sort_unstable();
            assert_eq!(
                ids,
                (0..read.len() as u64).collect::<Vec<_>>(),
                "{reading:?}: {text}"
            );
        }
    }
}

/// The finding itself, by the query that showed it.
#[test]
fn the_member_of_the_finding_has_one_id() {
    let text = DOCUMENTS[0];
    let id = |a: &JsonAdapter, q: &str| match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("{q}: expected values"),
    };
    let read = JsonAdapter::parse_as(text, Reading::Property).unwrap();
    let handed =
        JsonAdapter::from_json_value_as(serde_json::from_str(text).unwrap(), Reading::Property);
    for q in [
        "/teams/1/members/1:id",
        "/teams/1/members:id",
        "/teams/1:id",
        "/teams:id",
        "/teams/2/members/1:id",
    ] {
        assert_eq!(id(&read, q), id(&handed, q), "{q}");
    }
    // (it answered 2 through the text door and 4 through the other;
    // the list that holds it is numbered after it, and the list of
    // the teams after the whole first team)
    assert_eq!(id(&read, "/teams/1/members/1:id"), ["2"]);
    assert_eq!(id(&read, "/teams/1/members:id"), ["3"]);
    assert_eq!(id(&read, "/teams:id"), ["5"]);
}
