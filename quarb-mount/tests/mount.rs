//! End-to-end tests: one query spanning several mounted documents.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_csv::CsvAdapter;
use quarb_json::JsonAdapter;
use quarb_mount::{Mount, MountAdapter, Shared};

fn mounted() -> MountAdapter {
    let people = CsvAdapter::parse("name,city\nAda,Paris\nBo,London\n").unwrap();
    let cities = JsonAdapter::parse(
        r#"{"cities": [
            {"city": "Paris", "country": "FR"},
            {"city": "London", "country": "UK"}
        ]}"#,
    )
    .unwrap();
    MountAdapter::new(vec![
        Mount {
            name: "people".into(),
            target: Some("data/people.csv".into()),
            adapter: Box::new(people),
        },
        Mount {
            name: "cities".into(),
            target: None,
            adapter: Box::new(cities),
        },
    ])
}

fn values(query: &str) -> Vec<String> {
    let adapter = mounted();
    match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

#[test]
fn mounts_are_named_children() {
    assert_eq!(values("/*:name"), vec!["people", "cities"]);
    assert_eq!(values("/people/row::name"), vec!["Ada", "Bo"]);
    assert_eq!(values("/cities/cities/*/country::"), vec!["FR", "UK"]);
}

/// The round-2 pandas gap: a merge across two documents — here even
/// across two *formats* — as a correlation.
#[test]
fn cross_document_join() {
    // Driver-first: the rows drive, each joined to its city (the
    // ON clause reaching the driver as `$$`), and the witness's
    // country projects in the pipeline.
    assert_eq!(
        values(r#"//people/row <=> //cities/cities/*[/city:: = $$0::city] | $$1/country::"#),
        vec!["FR", "UK"]
    );
}

/// A tiny property graph exercising the two forwards a mount must not
/// drop: an aliasing `children_named` fast path (node `a` also answers
/// to `alias`, a name no child edge carries) and an edge property
/// (`a --knows--> b` with `since = 2016`). Nodes: root 0, a 1, b 2.
struct Graph;

impl ArborAdapter for Graph {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            vec![NodeId(1), NodeId(2)]
        } else {
            Vec::new()
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        match node.0 {
            1 => Some("a".into()),
            2 => Some("b".into()),
            _ => None,
        }
    }
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        // The fast-path alias the default (name-filtered) enumeration
        // could never produce.
        if node.0 == 0 && name == "alias" {
            return vec![NodeId(1)];
        }
        self.children(node)
            .into_iter()
            .filter(|&c| self.name(c).as_deref() == Some(name))
            .collect()
    }
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if node.0 == 1 {
            vec![("knows".into(), NodeId(2))]
        } else {
            Vec::new()
        }
    }
    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        if source.0 == 1 && label == "knows" && target.0 == 2 && name == "since" {
            Some(Value::Int(2016))
        } else {
            None
        }
    }
}

fn graph_values(query: &str) -> Vec<String> {
    // Wrapped in `Shared` to mirror how the CLI mounts a concrete
    // adapter (`open_mount`), so both `Shared` and `MountAdapter` must
    // forward the calls.
    let adapter = MountAdapter::new(vec![Mount {
        name: "g".into(),
        target: None,
        adapter: Box::new(Shared(std::rc::Rc::new(Graph))),
    }]);
    match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

/// A mounted adapter's aliasing `children_named` must survive the
/// mount: the default name-filtered enumeration would find nothing
/// named `alias`.
#[test]
fn mount_forwards_children_named_alias() {
    assert_eq!(graph_values("/g/alias:name"), vec!["a"]);
}

/// A mounted adapter's edge properties (`$-::prop`) must survive the
/// mount: without forwarding, the predicate reads null and the edge is
/// dropped.
#[test]
fn mount_forwards_link_property() {
    assert_eq!(
        graph_values("/g/a->knows[$-::since = 2016]:name"),
        vec!["b"]
    );
}

/// The mount answers `:source` for every node beneath it: its NAME,
/// whatever its target (the user's ruling of 2026-12-05, D19; until
/// 0.78 the target where one was recorded). An inner adapter's own
/// instant and identifier win, and its path is filled here.
#[test]
fn mount_fills_provenance_source() {
    // The name, with a target recorded and with none.
    assert_eq!(values("/people/row[1]:source"), vec!["people"]);
    assert_eq!(values("/cities:source"), vec!["cities"]);
    // The path is the node's under the mount, with the ordinal where
    // a name repeats, and the line is the locator: the two together.
    assert_eq!(values("/people/row[1]:path"), vec!["/row[1]"]);
    assert_eq!(values("/people/row[1]:provenance"), vec!["?people:/row[1]"]);
    assert_eq!(values("/cities:provenance"), vec!["?cities:/"]);

    // The mount's name stands whatever source an adapter names: the
    // source has one meaning, and what an adapter says is the data's
    // own claim.
    struct Sourced;
    impl ArborAdapter for Sourced {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            if node.0 == 0 { vec![NodeId(1)] } else { vec![] }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            (node.0 == 1).then(|| "leaf".to_string())
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            (node.0 == 1).then_some(NodeId(0))
        }
        fn provenance(&self, node: NodeId) -> quarb::Provenance {
            quarb::Provenance {
                source: (node.0 == 1).then(|| "sensor://23".to_string()),
                ..Default::default()
            }
        }
    }
    let adapter = MountAdapter::new(vec![Mount {
        name: "s".into(),
        target: Some("bundle.tar".into()),
        adapter: Box::new(Sourced),
    }]);
    let got = match quarb::run("/s/leaf:source", &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(got, vec!["s"]);
    let claim = match quarb::run("/s/leaf:claim", &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(claim, vec!["sensor://23"]);
    // The mount's root answers the name as well.
    let got = match quarb::run("/s:source", &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(got, vec!["s"]);
}

/// A path the adapter says of a node is the node's path under the
/// mount, where the adapter records nothing else of it: a log's
/// entries are all named `entry`, and the adapter knows the place of
/// each among those it fetched. Until 0.78 the list form made the
/// path of the names, and the third entry's line said `/s/entry`.
#[test]
fn a_path_the_adapter_says_is_kept_under_the_mount() {
    struct Placed;
    impl ArborAdapter for Placed {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            if node.0 == 0 {
                vec![NodeId(1), NodeId(2), NodeId(3)]
            } else {
                vec![]
            }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            (node.0 != 0).then(|| "entry".to_string())
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            (node.0 != 0).then_some(NodeId(0))
        }
        fn provenance(&self, node: NodeId) -> quarb::Provenance {
            quarb::Provenance {
                path: (node.0 != 0).then(|| format!("/entry[{}]", node.0)),
                ..Default::default()
            }
        }
    }
    let adapter = MountAdapter::new(vec![Mount {
        name: "s".into(),
        target: None,
        adapter: Box::new(Placed),
    }]);
    let values = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(
        values("/s/entry:path"),
        vec!["/entry[1]", "/entry[2]", "/entry[3]"]
    );
    assert_eq!(
        values("/s/entry:provenance"),
        vec!["?s:/entry[1]", "?s:/entry[2]", "?s:/entry[3]"]
    );
    // the source is the mount's all the same
    assert_eq!(values("/s/entry[3]:source"), vec!["s"]);
}

/// Finding 19: the mount index rides the id's high byte, so more
/// than 254 mounts are refused by `try_new` (and `new` panics)
/// rather than mis-routing nodes.
#[test]
fn too_many_mounts_are_refused() {
    let mounts = |n: usize| {
        (0..n)
            .map(|i| Mount {
                name: format!("m{i}"),
                target: None,
                adapter: Box::new(CsvAdapter::parse("a\n1\n").unwrap()),
            })
            .collect::<Vec<_>>()
    };
    assert!(MountAdapter::try_new(mounts(254)).is_ok());
    let err = MountAdapter::try_new(mounts(255)).err().unwrap();
    assert!(err.contains("255 mounts"), "{err}");
}

/// A source declaring a graph over its pages with a stored measure.
struct Declaring;

impl ArborAdapter for Declaring {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, n: NodeId) -> Vec<NodeId> {
        match n.0 {
            0 => vec![NodeId(1), NodeId(2)],
            _ => Vec::new(),
        }
    }
    fn name(&self, n: NodeId) -> Option<String> {
        match n.0 {
            1 => Some("a".into()),
            2 => Some("b".into()),
            _ => None,
        }
    }
    fn parent(&self, n: NodeId) -> Option<NodeId> {
        (n.0 > 0).then_some(NodeId(0))
    }
    fn answers_to(&self, n: NodeId, name: &str) -> bool {
        (n.0 == 1 || n.0 == 2) && name == "page" || self.name(n).as_deref() == Some(name)
    }
    fn links(&self, n: NodeId) -> Vec<(String, NodeId)> {
        match n.0 {
            1 => vec![("link".into(), NodeId(2))],
            _ => Vec::new(),
        }
    }
    fn graph_declarations(&self) -> Vec<quarb::GraphDeclaration> {
        vec![quarb::GraphDeclaration {
            scope: "//page".into(),
            step: "->link".into(),
            measures: vec!["pagerank".into()],
        }]
    }
    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        assert_eq!((scope, step, measure), ("//page", "->link", "pagerank"));
        Some(
            nodes
                .iter()
                .map(|n| Value::Float(if n.0 == 2 { 0.75 } else { 0.25 }))
                .collect(),
        )
    }
}

#[test]
fn declared_graphs_read_through_a_mount() {
    let m = MountAdapter::new(vec![Mount {
        name: "site".into(),
        target: None,
        adapter: Box::new(Declaring),
    }]);
    // the mount's root must be opened for the declaration to show
    let _ = m.children(m.root());
    let decls = m.graph_declarations();
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].scope, "/site//page");
    assert_eq!(decls[0].step, "->link");
    // the stored measure, through the mount's ids
    let pages: Vec<NodeId> = m.children(m.children(m.root())[0]);
    assert_eq!(pages.len(), 2);
    let got = m
        .graph_measure("/site//page", "->link", "pagerank", &pages)
        .unwrap();
    assert_eq!(got, vec![Value::Float(0.25), Value::Float(0.75)]);
    // another scope is nobody's
    assert!(
        m.graph_measure("//page", "->link", "pagerank", &pages)
            .is_none()
    );
    // the engine reads the stored column under the mount
    let a = m;
    let out = quarb::run("/site//page @| graph:pagerank(->link)", &a).unwrap();
    let vs = match out {
        quarb::QueryResult::Values(v) => v,
        _ => panic!(),
    };
    assert_eq!(vs, vec![Value::Float(0.25), Value::Float(0.75)]);
}

/// Every method of the adapter's trait is answered here for the
/// mounted sources but those named: the catalogue of metadata keys
/// is read through `metadata_keys`, which goes to the mount that
/// holds the node; and the two that say a node was made from a value
/// and from which origins (`elevated`, `elevated_from`) are a
/// model's, which stands over the mounts and is mounted under none.
/// A method added to the trait fails this test until it is
/// forwarded, or named here with its reason.
#[test]
fn every_method_of_the_trait_is_forwarded() {
    assert_eq!(
        quarb::adapter::methods_left_to_defaults(
            include_str!("../src/lib.rs"),
            "impl ArborAdapter for MountAdapter {"
        ),
        ["metadata_catalogue", "elevated", "elevated_from"]
    );
}

/// A square lattice of cells under the root, each linked to the cell
/// at its right (`r`) and to the one below (`d`), the two labels
/// promised acyclic: every cell off the first row and column is
/// reached by many histories.
struct Lattice(u64);

impl ArborAdapter for Lattice {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            (1..=self.0 * self.0).map(NodeId).collect()
        } else {
            Vec::new()
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        (node.0 > 0).then(|| format!("c{}", node.0))
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        (node.0 > 0).then_some(NodeId(0))
    }
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if node.0 == 0 {
            return Vec::new();
        }
        let (at, side) = (node.0 - 1, self.0);
        let mut out = Vec::new();
        if at % side + 1 < side {
            out.push(("r".to_string(), NodeId(node.0 + 1)));
        }
        if at / side + 1 < side {
            out.push(("d".to_string(), NodeId(node.0 + side)));
        }
        out
    }
    fn acyclic_link(&self, _node: NodeId, label: &str) -> Option<String> {
        matches!(label, "r" | "d").then(|| "the lattice (a link leads right or down)".to_string())
    }
}

/// A source's promise about its own links holds under its mount's
/// name (spec: Model Files, Acyclic links). The walk to the far
/// corner of the lattice folds by node under it; history by history
/// 705,432 walks lead there, and the frontier bound refuses the walk
/// long before. The source mounted beside the lattice is promised
/// nothing.
#[test]
fn a_mounted_sources_promise_is_kept() {
    let a = MountAdapter::new(vec![
        Mount {
            name: "grid".into(),
            target: None,
            adapter: Box::new(Lattice(12)),
        },
        Mount {
            name: "cities".into(),
            target: None,
            adapter: Box::new(JsonAdapter::parse(r#"{"city": "Paris"}"#).unwrap()),
        },
    ]);
    let far = match quarb::run("/grid/c1(->r|->d){22} @| collapse | :name", &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(far, ["c144"]);
    let mounts = a.children(a.root());
    let cell = a.children(mounts[0])[0];
    assert!(a.acyclic_link(cell, "r").is_some());
    assert_eq!(a.acyclic_link(cell, "up"), None);
    assert_eq!(a.acyclic_link(mounts[1], "r"), None);
    assert_eq!(a.acyclic_link(a.root(), "r"), None);
}

static HINTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A source that withholds a property and a table from its caller,
/// declares a leaf's notation, sets its own graph bound and counts
/// the hint of a frontier's reads.
struct Guarded;

impl ArborAdapter for Guarded {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            vec![NodeId(1)]
        } else {
            Vec::new()
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        (node.0 == 1).then(|| "row".to_string())
    }
    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        node.0 == 1 && name == "salary"
    }
    fn withheld_properties(&self) -> Vec<String> {
        vec!["salary".to_string()]
    }
    fn nodes_withheld(&self) -> bool {
        true
    }
    fn graph_bound(&self) -> usize {
        20_000_000
    }
    fn declared_notation(&self, node: NodeId) -> Option<String> {
        (node.0 == 1).then(|| "json".to_string())
    }
    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        HINTED.store(
            nodes.len() * 10 + names.len(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
}

/// What a source says of itself and of its nodes is said under its
/// mount's name too: what it withholds (spec: omitted data), its
/// graph bound, a leaf's declared notation, and the hint of a
/// frontier's reads, which each mount is handed for its own nodes.
#[test]
fn a_mounted_sources_own_word_is_kept() {
    let a = MountAdapter::new(vec![
        Mount {
            name: "staff".into(),
            target: None,
            adapter: Box::new(Guarded),
        },
        Mount {
            name: "cities".into(),
            target: None,
            adapter: Box::new(JsonAdapter::parse(r#"{"city": "Paris"}"#).unwrap()),
        },
    ]);
    let mounts = a.children(a.root());
    let row = a.children(mounts[0])[0];
    let city = a.children(mounts[1])[0];
    assert!(a.property_withheld(row, "salary"));
    assert!(!a.property_withheld(row, "name"));
    assert!(!a.property_withheld(city, "salary"));
    assert!(!a.property_withheld(a.root(), "salary"));
    assert_eq!(a.withheld_properties(), ["salary"]);
    assert!(a.nodes_withheld());
    assert_eq!(a.graph_bound(), 20_000_000);
    assert_eq!(a.declared_notation(row).as_deref(), Some("json"));
    assert_eq!(a.declared_notation(city), None);
    a.prefetch_properties(&[row, city, a.root()], &["name", "salary"]);
    assert_eq!(HINTED.load(std::sync::atomic::Ordering::SeqCst), 12);
}
