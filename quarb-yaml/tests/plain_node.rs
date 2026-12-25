//! A YAML mapping carries no trait, as a JSON object carries none
//! (the user's rulings of 2026-12-22: no trait for the container
//! that holds its members under names, in both readings; it is the
//! plain node). Its `:kind` is `node`, `<!*>` selects it, a sequence
//! keeps `list`, a scalar node its type and `scalar`. The mapping
//! carried `object`.

use quarb_json::{JsonAdapter, Reading};

const ROOM: &str = "\
library: Alexandria
founded: -283
note: ~
keeper:
  name: Callimachus
shelves:
  - subject: epic
    scrolls: [Iliad, Odyssey]
  - subject: lyric
    scrolls: []
empty: {}
";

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

#[test]
fn a_mapping_carries_no_trait_and_its_kind_is_node() {
    for reading in [Reading::Node, Reading::Property] {
        let a = quarb_yaml::parse_as(ROOM, reading).unwrap();
        for q in ["^", "/keeper", "/shelves/1", "/shelves/2", "/empty"] {
            assert_eq!(values(&a, &format!("{q} | :traits")), ["@()"], "{q}");
            assert_eq!(texts(&a, &format!("{q} | :kind")), ["node"], "{q}");
            assert_eq!(texts(&a, &format!("{q} | :::type")), ["mapping"], "{q}");
        }
        assert_eq!(values(&a, "/shelves | :traits"), ["@(\"list\")"]);
        assert_eq!(texts(&a, "/shelves | :kind"), ["list"]);
        assert_eq!(texts(&a, "/shelves | :::type"), ["sequence"]);
    }
    let a = quarb_yaml::parse(ROOM).unwrap();
    assert_eq!(
        texts(&a, "/* | (:traits | join(\" \"))"),
        [
            "string scalar",
            "number scalar",
            "null scalar",
            "",
            "list",
            ""
        ]
    );
}

#[test]
fn the_absence_of_a_trait_selects_the_mappings_and_nothing_else() {
    let a = quarb_yaml::parse(ROOM).unwrap();
    assert_eq!(
        nodes(&a, "*//*<!*>"),
        ["/", "/keeper", "/shelves/1", "/shelves/2", "/empty"]
    );
    assert_eq!(nodes(&a, "*//*<!list && !scalar>"), nodes(&a, "*//*<!*>"));
    assert_eq!(nodes(&a, "*//*<node>"), Vec::<String>::new());
    assert_eq!(nodes(&a, "*//*<object>"), Vec::<String>::new());
    assert_eq!(nodes(&a, "*//*<mapping>"), Vec::<String>::new());
    assert_eq!(
        nodes(&a, "*//*[:::type = \"mapping\"]"),
        nodes(&a, "*//*<!*>")
    );
    let a = quarb_yaml::parse_as(ROOM, Reading::Property).unwrap();
    assert_eq!(
        nodes(&a, "*//*<!*>"),
        ["/", "/keeper", "/shelves/1", "/shelves/2", "/empty"]
    );
    assert_eq!(nodes(&a, "*//*<!list>"), nodes(&a, "*//*<!*>"));
}
