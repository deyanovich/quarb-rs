//! The adapter trait and its forwarding macro under the names they
//! had until 0.80, `AstAdapter` and `forward_ast_adapter!`, which
//! stay for one release (the user's word of 2026-12-23 on the
//! rename, "Yes, schedule it"): an adapter written against the old
//! names compiles as it is, and is an `ArborAdapter`.
#![allow(deprecated)]

use quarb::{AstAdapter, NodeId, QueryResult, run};

struct Empty;

impl AstAdapter for Empty {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _: NodeId) -> Vec<NodeId> {
        vec![]
    }
    fn name(&self, _: NodeId) -> Option<String> {
        None
    }
}

struct Wrapped(Empty);

impl AstAdapter for Wrapped {
    quarb::forward_ast_adapter!(0);
}

fn takes(adapter: &impl quarb::ArborAdapter) -> usize {
    adapter.children(adapter.root()).len()
}

#[test]
fn the_old_names_name_the_trait_and_the_macro() {
    let hits = run("//*.rs", &Wrapped(Empty)).unwrap();
    assert!(matches!(hits, QueryResult::Nodes(ns) if ns.is_empty()));
    assert_eq!(takes(&Wrapped(Empty)), 0);
    assert_eq!(takes(&Empty), 0);
}
