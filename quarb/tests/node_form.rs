//! The form a node's value takes in `| json` and the writers that
//! share its decision (ruling 2026-12-22): "A node is written as an
//! array where it carries `list` and nowhere else. A table is then
//! an object keyed by its rows' names whatever the keys are. The
//! array of the rows is asked for." Nothing is inferred from the
//! names of a node's children. Until then a node whose children were
//! named one to their count was written as an array unless its traits
//! said `object` or `map`: a table keyed 1, 2, 3 was an array and one
//! keyed 1, 2, 4 an object.

use quarb::{ArborAdapter, NodeId, Value};

/// A node of the fixture: its name, its parent, its traits, its own
/// value and the properties it enumerates.
struct Node {
    name: &'static str,
    parent: Option<u64>,
    traits: &'static [&'static str],
    value: Option<Value>,
    properties: Vec<(&'static str, Value)>,
}

/// A library of scrolls, each shelf a node of another kind.
struct Library(Vec<Node>);

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

impl Library {
    fn add(
        &mut self,
        name: &'static str,
        parent: u64,
        traits: &'static [&'static str],
        value: Option<Value>,
        properties: Vec<(&'static str, Value)>,
    ) -> u64 {
        self.0.push(Node {
            name,
            parent: Some(parent),
            traits,
            value,
            properties,
        });
        self.0.len() as u64 - 1
    }

    /// A leaf that is its own text.
    fn leaf(&mut self, name: &'static str, parent: u64, value: &str) {
        self.add(name, parent, &["string"], Some(text(value)), Vec::new());
    }

    /// A row: a title and the count of its books, no value of its
    /// own.
    fn row(&mut self, name: &'static str, parent: u64, title: &str, books: i64) {
        self.add(
            name,
            parent,
            &["row"],
            None,
            vec![("title", text(title)), ("books", Value::Int(books))],
        );
    }

    fn new() -> Self {
        let mut l = Library(vec![Node {
            name: "",
            parent: None,
            traits: &[],
            value: None,
            properties: Vec::new(),
        }]);
        // a table whose rows are keyed 1, 2, 3
        let scrolls = l.add("scrolls", 0, &["table"], None, Vec::new());
        l.row("1", scrolls, "Iliad", 24);
        l.row("2", scrolls, "Odyssey", 24);
        l.row("3", scrolls, "Histories", 9);
        // a table with a row gone: keyed 1, 2, 4
        let gaps = l.add("gaps", 0, &["table"], None, Vec::new());
        l.row("1", gaps, "Iliad", 24);
        l.row("2", gaps, "Odyssey", 24);
        l.row("4", gaps, "Histories", 9);
        // a list whose items are named by their places
        let epics = l.add("epics", 0, &["list"], None, Vec::new());
        l.leaf("1", epics, "Iliad");
        l.leaf("2", epics, "Odyssey");
        // a list whose items share a name
        let shelf = l.add("shelf", 0, &["list"], None, Vec::new());
        l.leaf("scroll", shelf, "Iliad");
        l.leaf("scroll", shelf, "Odyssey");
        // a list that keeps its scalars off the tree: the items at
        // the places 2 and 4 are properties, 1 and 3 children
        let mixed = l.add(
            "mixed",
            0,
            &["list"],
            None,
            vec![("2", text("Odyssey")), ("4", text("Histories"))],
        );
        l.row("1", mixed, "Iliad", 24);
        l.row("3", mixed, "Aeneid", 12);
        // a node with no trait, its children named 1, 2
        let plain = l.add("plain", 0, &[], None, Vec::new());
        l.leaf("1", plain, "Iliad");
        l.leaf("2", plain, "Odyssey");
        // a node with no trait whose children are named 2, then 1
        let turned = l.add("turned", 0, &[], None, Vec::new());
        l.leaf("2", turned, "Odyssey");
        l.leaf("1", turned, "Iliad");
        // the nodes that hold nothing
        let empty = l.add("empty", 0, &["shelves"], None, Vec::new());
        l.add("list", empty, &["list"], None, Vec::new());
        l.add("bare", empty, &[], None, Vec::new());
        l.add("word", empty, &[], Some(text("Iliad")), Vec::new());
        l.add("element", empty, &["element"], Some(text("")), Vec::new());
        l.add("table", empty, &["table"], None, Vec::new());
        l.add("object", empty, &["object"], None, Vec::new());
        l.add("map", empty, &["map"], None, Vec::new());
        l
    }
}

impl ArborAdapter for Library {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        (0..self.0.len() as u64)
            .filter(|&i| self.0[i as usize].parent == Some(node.0))
            .map(NodeId)
            .collect()
    }
    fn name(&self, node: NodeId) -> Option<String> {
        (node.0 != 0).then(|| self.0[node.0 as usize].name.to_string())
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0[node.0 as usize].parent.map(NodeId)
    }
    fn traits(&self, node: NodeId) -> Vec<String> {
        self.0[node.0 as usize]
            .traits
            .iter()
            .map(|t| t.to_string())
            .collect()
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        self.0[node.0 as usize]
            .properties
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        self.0[node.0 as usize]
            .properties
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.0[node.0 as usize].value.clone()
    }
}

fn values(query: &str) -> Vec<String> {
    match quarb::run(query, &Library::new()).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("node:{}", n.0)).collect(),
    }
}

fn one(query: &str) -> String {
    let mut vs = values(query);
    assert_eq!(vs.len(), 1, "{query}: {vs:?}");
    vs.remove(0)
}

/// A table whose rows are keyed 1, 2, 3 was an array of its rows,
/// `[{"title": "Iliad", "books": 24}, …]`, where the table with a row
/// gone was an object already. A node with no trait whose children
/// are named 1, 2 was the array `["Iliad", "Odyssey"]`, and one whose
/// children come as 2, then 1 was that same array, put in the order
/// of the names: a record keeps the order its entries come in.
#[test]
fn a_table_is_an_object_keyed_by_its_rows_names() {
    assert_eq!(
        one("/scrolls | json"),
        r#"{"1": {"title": "Iliad", "books": 24}, "2": {"title": "Odyssey", "books": 24}, "3": {"title": "Histories", "books": 9}}"#
    );
    assert_eq!(
        one("/gaps | json"),
        r#"{"1": {"title": "Iliad", "books": 24}, "2": {"title": "Odyssey", "books": 24}, "4": {"title": "Histories", "books": 9}}"#
    );
    assert_eq!(one("/plain | json"), r#"{"1": "Iliad", "2": "Odyssey"}"#);
    assert_eq!(one("/turned | json"), r#"{"2": "Odyssey", "1": "Iliad"}"#);
}

/// The array of a table's rows is the rows asked for, as it was.
#[test]
fn the_array_of_the_rows_is_asked_for() {
    assert_eq!(
        one("/scrolls/* | % @| json"),
        r#"[{"title": "Iliad", "books": 24}, {"title": "Odyssey", "books": 24}, {"title": "Histories", "books": 9}]"#
    );
    assert_eq!(
        values("/scrolls/* | json"),
        [
            r#"{"title": "Iliad", "books": 24}"#,
            r#"{"title": "Odyssey", "books": 24}"#,
            r#"{"title": "Histories", "books": 9}"#
        ]
    );
}

/// A list is an array whatever its items are named: the list whose
/// two items share the name `scroll` was the object
/// `{"scroll": "Iliad", "scroll": "Odyssey"}`. A list that keeps its
/// scalars off the tree comes back in the order of the places, as it
/// did.
#[test]
fn a_node_that_carries_list_is_an_array() {
    assert_eq!(one("/epics | json"), r#"["Iliad", "Odyssey"]"#);
    assert_eq!(one("/shelf | json"), r#"["Iliad", "Odyssey"]"#);
    assert_eq!(
        one("/mixed | json"),
        r#"[{"title": "Iliad", "books": 24}, "Odyssey", {"title": "Aeneid", "books": 12}, "Histories"]"#
    );
}

/// A node that holds nothing: a list is `[]`; a node with no trait
/// at all is `{}` (it was null) unless it has a value of its own,
/// which it then is; a node of another kind stays its own value, the
/// empty text of an element and the null of a table with no rows.
/// The two words the keyed container carried until 0.80 (`object`,
/// `map`) are traits as any other to the writer, which asks for
/// `list` alone: a node that carries one and holds nothing is its own
/// value. (It was `{}` by the word. No reader of the JSON data model
/// says either word of that container any more, and the object
/// store's `object`, a stored object, is its content.)
#[test]
fn a_node_that_holds_nothing() {
    assert_eq!(one("/empty/list | json"), "[]");
    assert_eq!(one("/empty/bare | json"), "{}");
    assert_eq!(one("/empty/word | json"), r#""Iliad""#);
    assert_eq!(one("/empty/element | json"), r#""""#);
    assert_eq!(one("/empty/table | json"), "null");
    assert_eq!(one("/empty/object | json"), "null");
    assert_eq!(one("/empty/map | json"), "null");
    assert_eq!(
        one("/empty | json"),
        r#"{"list": [], "bare": {}, "word": "Iliad", "element": "", "table": null, "object": null, "map": null}"#
    );
}

/// `| kaiv` writes the same value of a node, and `@| #` reads a node
/// as the same record. The table keyed 1, 2, 3 was written to kaiv as
/// a list (`/@results/0/@value/0::title=Iliad`), the list whose items
/// share a name was refused there (a record with one name twice), and
/// the node with no trait whose children are named 1, 2 was the list
/// `/@results/0/@value;=Iliad;Odyssey` and read under `@| #` as that
/// list, `#(@("Iliad"; "Odyssey"))`.
#[test]
fn the_other_writers_share_the_decision() {
    assert_eq!(
        one("/scrolls | kaiv"),
        ".!kaiv\n\n/@results/0/1::title=Iliad\n!int\n/@results/0/1::books=24\n\
         /@results/0/2::title=Odyssey\n!int\n/@results/0/2::books=24\n\
         /@results/0/3::title=Histories\n!int\n/@results/0/3::books=9\n"
    );
    assert_eq!(
        one("/epics | kaiv"),
        ".!kaiv\n\n/@results/0/@value;=Iliad;Odyssey\n"
    );
    assert_eq!(
        one("/shelf | kaiv"),
        ".!kaiv\n\n/@results/0/@value;=Iliad;Odyssey\n"
    );
    assert_eq!(
        one("/plain | kaiv"),
        ".!kaiv\n\n/@results/0::1=Iliad\n/@results/0::2=Odyssey\n"
    );
    assert_eq!(
        values("/plain @| #"),
        [r#"#(@("1"; "2"); %("Iliad"; "Odyssey"))"#]
    );
    assert_eq!(values("/epics @| #"), [r#"#(@("Iliad"; "Odyssey"))"#]);
    assert_eq!(
        values("/mixed/* @| #"),
        [r#"#(@(title; books); %("Iliad"; 24); %("Aeneid"; 12))"#]
    );
}

/// The whole library, each node in its form.
#[test]
fn the_whole_library() {
    assert_eq!(
        one("^ | json"),
        concat!(
            r#"{"scrolls": {"1": {"title": "Iliad", "books": 24}, "2": {"title": "Odyssey", "books": 24}, "3": {"title": "Histories", "books": 9}}, "#,
            r#""gaps": {"1": {"title": "Iliad", "books": 24}, "2": {"title": "Odyssey", "books": 24}, "4": {"title": "Histories", "books": 9}}, "#,
            r#""epics": ["Iliad", "Odyssey"], "shelf": ["Iliad", "Odyssey"], "#,
            r#""mixed": [{"title": "Iliad", "books": 24}, "Odyssey", {"title": "Aeneid", "books": 12}, "Histories"], "#,
            r#""plain": {"1": "Iliad", "2": "Odyssey"}, "turned": {"2": "Odyssey", "1": "Iliad"}, "#,
            r#""empty": {"list": [], "bare": {}, "word": "Iliad", "element": "", "table": null, "object": null, "map": null}}"#
        )
    );
}
