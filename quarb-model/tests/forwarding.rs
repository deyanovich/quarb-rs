//! What the model's adapter hands down to the source below it: every
//! method of the adapter's trait is answered here or named, and a
//! source's own word about its links and about what it withholds is
//! kept for its nodes and for the role's nodes that stand for them.

use quarb::{ArborAdapter, NodeId};
use quarb_model::{ModelAdapter, parse_model};

/// Every method of the adapter's trait is answered by the model's
/// adapter but the one named: the catalogue of metadata keys is read
/// through `metadata_keys`, which the model answers for its own nodes
/// and hands down for the base's. A method added to the trait fails
/// this test until it is forwarded, or named here with its reason.
#[test]
fn every_method_of_the_trait_is_forwarded() {
    assert_eq!(
        quarb::adapter::methods_left_to_defaults(
            include_str!("../src/lib.rs"),
            "impl<A: ArborAdapter> ArborAdapter for ModelAdapter<A> {"
        ),
        ["metadata_catalogue"]
    );
}

static HINTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Two rows, the first linked to the second by `next`, a link the
/// source promises acyclic. The source withholds `salary`, declares
/// the first row's notation, sets its own graph bound and counts the
/// hint of a frontier's reads.
struct Guarded;

impl ArborAdapter for Guarded {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match node.0 {
            0 => vec![NodeId(1)],
            1 => vec![NodeId(2), NodeId(3)],
            _ => Vec::new(),
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        match node.0 {
            1 => Some("rows".to_string()),
            2 => Some("first".to_string()),
            3 => Some("second".to_string()),
            _ => None,
        }
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match node.0 {
            1 => Some(NodeId(0)),
            2 | 3 => Some(NodeId(1)),
            _ => None,
        }
    }
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if node.0 == 2 {
            vec![("next".to_string(), NodeId(3))]
        } else {
            Vec::new()
        }
    }
    fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
        (node.0 >= 2 && label == "next").then(|| "the rows (each leads to a later one)".to_string())
    }
    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        node.0 >= 2 && name == "salary"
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
        (node.0 == 2).then(|| "json".to_string())
    }
    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        HINTED.store(
            nodes.len() * 10 + names.len(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
}

fn nodes(a: &ModelAdapter<Guarded>, q: &str) -> Vec<NodeId> {
    match quarb::run(q, a).unwrap_or_else(|e| panic!("{q}: {e}")) {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(vs) => panic!("{q}: {vs:?}"),
    }
}

/// The base's word reaches the query under a model: for the base's
/// own node, and for a role's node, which stands for one. A container
/// of the model's is no node of the source and takes none of it.
#[test]
fn the_sources_own_word_is_kept_under_a_model() {
    let model =
        parse_model("node /staff/person: /rows/*;\nproperty /rows/*::grade = ::level;\n").unwrap();
    let a = ModelAdapter::new(Guarded, model);
    // the base's node keeps its id under the model, and the role's
    // node is reached by the tree
    let row = NodeId(2);
    let container = nodes(&a, "/staff")[0];
    let role = a.children(container)[0];
    assert_ne!(row, role);
    assert_eq!(a.intrinsic(role), row);

    // the promise, asked where the walk stands
    assert!(a.acyclic_link(row, "next").is_some());
    assert!(a.acyclic_link(role, "next").is_some());
    assert_eq!(a.acyclic_link(row, "other"), None);
    assert_eq!(a.acyclic_link(container, "next"), None);

    // what the source withholds
    assert!(a.property_withheld(row, "salary"));
    assert!(a.property_withheld(role, "salary"));
    assert!(!a.property_withheld(row, "name"));
    assert!(!a.property_withheld(container, "salary"));
    assert_eq!(a.withheld_properties(), ["salary"]);
    assert!(a.nodes_withheld());

    assert_eq!(a.graph_bound(), 20_000_000);
    assert_eq!(a.declared_notation(row).as_deref(), Some("json"));
    assert_eq!(a.declared_notation(container), None);

    // the hint: the base's node and the one the role's stands for,
    // and the one name the model does not declare
    a.prefetch_properties(&[row, role, container], &["level", "grade"]);
    assert_eq!(HINTED.load(std::sync::atomic::Ordering::SeqCst), 21);
}
