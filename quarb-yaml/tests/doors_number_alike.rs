//! A YAML document numbers its nodes as the same document in JSON
//! does, under each reading. The YAML reader builds through the
//! JSON adapter's door for a parsed value, which numbered a list
//! under a key before its items where the door that reads a JSON
//! text numbers it after the first container among them:
//! `/teams/1/members/1:id` answered 4 under `yaml2:` and 2 under
//! `json2:` (found on 2026-12-10). The text door's numbering is the
//! one kept (quarb-json/tests/doors_number_alike.rs).

use quarb::ArborAdapter;
use quarb_json::{JsonAdapter, Reading};

const JSON: &str = r#"{
  "teams": [
    {"name": "epic", "members": [{"name": "Homer"}, {"name": "Hesiod"}]},
    {"name": "history", "members": [{"name": "Herodotus"}], "tags": ["prose"]}
  ],
  "mixed": [1, {"x": 2}, "s", [3, 4], {"y": {"z": [5, {"w": 6}]}}],
  "keeper": {"name": "Callimachus", "since": -260},
  "none": [],
  "empty": {},
  "founded": -283
}"#;

const YAML: &str = "\
teams:
  - name: epic
    members:
      - name: Homer
      - name: Hesiod
  - name: history
    members:
      - name: Herodotus
    tags: [prose]
mixed:
  - 1
  - x: 2
  - s
  - [3, 4]
  - y:
      z:
        - 5
        - w: 6
keeper:
  name: Callimachus
  since: -260
none: []
empty: {}
founded: -283
";

/// Every node with its id, as a walk from the root meets them: the
/// path, the id, the traits, the properties and the value.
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
            walk(a, child, out);
        }
    }
    let mut out = Vec::new();
    walk(a, a.root(), &mut out);
    out
}

#[test]
fn a_yaml_document_is_numbered_as_its_json_twin_is() {
    for reading in [Reading::Node, Reading::Property] {
        let json = JsonAdapter::parse_as(JSON, reading).unwrap();
        let yaml = quarb_yaml::parse_as(YAML, reading).unwrap();
        assert_eq!(numbered(&yaml), numbered(&json), "{reading:?}");
    }
    // the finding, by the query that showed it
    let id = |a: &JsonAdapter| match quarb::run("/teams/1/members/1:id", a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    let json = JsonAdapter::parse_as(JSON, Reading::Property).unwrap();
    let yaml = quarb_yaml::parse_as(YAML, Reading::Property).unwrap();
    assert_eq!(id(&json), ["2"]);
    assert_eq!(id(&yaml), ["2"]);
}
