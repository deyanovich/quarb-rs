//! A node's place in the document: where it stands in the arbor's
//! own order.
//!
//! "Without a collation sort orders by class, null first, then
//! booleans, numbers, instants, quantities, text and lists, each
//! class in its own order, and nodes in document order" (spec: Lists).
//! Nothing in the engine could say where a node stands: an adapter
//! gives a node's children in document order and its parent, node ids
//! promise no order (a graft's ids are handed out as it is opened, a
//! site's pages order by rank and not by key), and a node reference
//! carries its id and its locator's text alone. So references ordered
//! as their locators read, `/items/10` before `/items/2`, and threads
//! standing on bare nodes did not order at all (lang's finding,
//! 2026-11-26).
//!
//! The place of a node is the ordinal of each node on the way from the
//! root down to it, among the children its parent lists: two places
//! compare as the nodes stand in the document, a node before what is
//! under it. It is read through the adapter where a comparison asks
//! for it, and nowhere else: a run that orders no node pays nothing,
//! and one that does lists each parent's children once.

use super::adapter::{AstAdapter, NodeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The ordinal of a node its parent does not list among its children
/// (none should be so; an adapter that gives a parent to a node it
/// keeps out of the listing), and the leading ordinal of a node that
/// is in no tree: both stand after everything that has a place, and
/// are told apart by the node itself where the place is one.
const UNLISTED: u32 = u32::MAX;

/// The longest way up from a node that is followed: an adapter whose
/// parents formed a cycle must not trap a comparison.
const DEEPEST: usize = 4096;

/// The places of an arbor's nodes for one run, read as they are asked
/// for.
pub(crate) struct Places<'a, A: AstAdapter + ?Sized> {
    adapter: &'a A,
    /// A parent's children, each with its ordinal: listed once.
    ordinals: RefCell<HashMap<NodeId, Rc<HashMap<NodeId, u32>>>>,
    /// The places answered so far, `None` for a node that has none.
    known: RefCell<HashMap<u64, Option<Rc<[u32]>>>>,
}

impl<'a, A: AstAdapter + ?Sized> Places<'a, A> {
    pub(crate) fn of(adapter: &'a A) -> Self {
        Places {
            adapter,
            ordinals: RefCell::new(HashMap::new()),
            known: RefCell::new(HashMap::new()),
        }
    }

    /// The place of the node `id` names: the ordinals from the root
    /// down, empty for the root. `None` for an id the adapter never
    /// minted (a reference kept from another arbor), which has no
    /// place here.
    pub(crate) fn place(&self, id: u64) -> Option<Rc<[u32]>> {
        if let Some(known) = self.known.borrow().get(&id) {
            return known.clone();
        }
        let place = self.read(NodeId(id));
        self.known.borrow_mut().insert(id, place.clone());
        place
    }

    fn read(&self, node: NodeId) -> Option<Rc<[u32]>> {
        let root = self.adapter.root();
        if node != root && !self.adapter.has_node(node) {
            return None;
        }
        // from the node up, then turned round
        let mut up: Vec<u32> = Vec::new();
        let mut at = node;
        while at != root {
            if up.len() >= DEEPEST {
                return None;
            }
            match self.adapter.parent(at) {
                Some(parent) => {
                    up.push(self.ordinal(parent, at));
                    at = parent;
                }
                // in no tree (joined to the arbor by crosslinks
                // alone): after the tree
                None => {
                    up.push(UNLISTED);
                    break;
                }
            }
        }
        up.reverse();
        Some(up.into())
    }

    /// The ordinal of `child` among the children `parent` lists.
    fn ordinal(&self, parent: NodeId, child: NodeId) -> u32 {
        let listed = self.ordinals.borrow().get(&parent).cloned();
        let listed = match listed {
            Some(listed) => listed,
            None => {
                let listed: Rc<HashMap<NodeId, u32>> = Rc::new(
                    self.adapter
                        .children(parent)
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| (c, i.min(UNLISTED as usize - 1) as u32))
                        .collect(),
                );
                self.ordinals.borrow_mut().insert(parent, listed.clone());
                listed
            }
        };
        listed.get(&child).copied().unwrap_or(UNLISTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small tree by parent links: 0 is the root, 1 and 2 its
    /// children, 3 and 4 the children of 2, 9 in no tree.
    struct Tree;

    impl AstAdapter for Tree {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            match node.0 {
                0 => vec![NodeId(1), NodeId(2)],
                // listed against their ids' order
                2 => vec![NodeId(4), NodeId(3)],
                _ => Vec::new(),
            }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            Some(format!("n{}", node.0))
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            match node.0 {
                1 | 2 => Some(NodeId(0)),
                3 | 4 => Some(NodeId(2)),
                _ => None,
            }
        }
        fn has_node(&self, node: NodeId) -> bool {
            matches!(node.0, 0..=4 | 9)
        }
    }

    #[test]
    fn a_place_is_the_ordinals_from_the_root_down() {
        let places = Places::of(&Tree);
        let place = |id: u64| places.place(id).map(|p| p.to_vec());
        assert_eq!(place(0), Some(vec![]));
        assert_eq!(place(1), Some(vec![0]));
        assert_eq!(place(2), Some(vec![1]));
        // the children as their parent lists them, whatever their ids
        assert_eq!(place(4), Some(vec![1, 0]));
        assert_eq!(place(3), Some(vec![1, 1]));
        // in no tree: after the tree
        assert_eq!(place(9), Some(vec![UNLISTED]));
        // an id the adapter never minted has no place
        assert_eq!(place(77), None);
        // document order: a node before what is under it
        let mut ids = vec![3u64, 9, 4, 0, 2, 1];
        ids.sort_by_key(|&id| place(id));
        assert_eq!(ids, [0, 1, 2, 4, 3, 9]);
    }
}
