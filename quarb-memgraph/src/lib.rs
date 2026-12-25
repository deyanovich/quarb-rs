//! Memgraph adapter for the Quarb query engine.
//!
//! Memgraph is Cypher-compatible but speaks **only Bolt** — no
//! HTTP transaction endpoint — so this adapter carries the Neo4j
//! mapping over a Bolt driver (neo4rs, pure Rust): the root
//! holds one child per **label**, a label holds its nodes, and
//! **relationship types become typed crosslinks** (`->KNOWS`,
//! `<-KNOWS`, `->*`) with relationship properties answering the
//! `$-` edge accessor. `?key=PROP` names nodes by a property;
//! without it the internal id names the node.
//!
//! The catalog comes from a `DISTINCT labels(n)` sweep (portable
//! across Memgraph versions); rows load lazily per label; only
//! read statements are ever sent.
//!
//! **Target**:
//! `memgraph://[USER:PASS@]HOST[:7687][?key=PROP&db=NAME]` —
//! the Bolt port; anonymous when Memgraph runs without auth;
//! the database defaults to `memgraph`.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_cypher::{bt, literal as cypher_literal};
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading Memgraph.
#[derive(Debug, thiserror::Error)]
pub enum MemgraphError {
    #[error("memgraph: {0}")]
    Api(String),
    #[error("memgraph target: {0} (expected memgraph://[USER:PASS@]HOST[:7687][?key=PROP])")]
    Target(quarb::target::Quoted),
}

fn api<E: std::fmt::Display>(e: E) -> MemgraphError {
    MemgraphError::Api(e.to_string())
}

/// A JSON-decoded Bolt property as a Quarb value.
fn cell_value(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        serde_json::Value::String(s) => Value::Str(s.clone()),
        serde_json::Value::Array(items) => Value::list(items.iter().map(cell_value).collect()),
        serde_json::Value::Object(_) => Value::Str(v.to_string()),
    }
}

/// All of a Bolt entity's properties as (name, value) pairs.
fn props_of_node(n: &neo4rs::Node) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = n
        .keys()
        .into_iter()
        .filter_map(|k| {
            n.get::<serde_json::Value>(k)
                .ok()
                .map(|v| (k.to_string(), cell_value(&v)))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn props_of_rel(r: &neo4rs::Relation) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = r
        .keys()
        .into_iter()
        .filter_map(|k| {
            r.get::<serde_json::Value>(k)
                .ok()
                .map(|v| (k.to_string(), cell_value(&v)))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

enum Kind {
    Root,
    Label {
        index: usize,
    },
    Entity {
        gid: i64,
        labels: Vec<String>,
        props: Vec<(String, Value)>,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A Memgraph database, exposed as an arbor.
pub struct MemgraphAdapter {
    rt: tokio::runtime::Runtime,
    graph: neo4rs::Graph,
    key: Vec<String>,
    labels: Vec<String>,
    nodes: RefCell<Vec<Node>>,
    by_gid: RefCell<HashMap<i64, NodeId>>,
    edge_props: RefCell<HashMap<(NodeId, String, NodeId), Vec<(String, Value)>>>,
    /// A node's relationships once read, per direction.
    edge_cache: quarb_cypher::EdgeCache,
}

impl MemgraphAdapter {
    /// Connect to `memgraph://…`; the label sweep doubles as the
    /// probe.
    pub fn connect(target: &str) -> Result<Self, MemgraphError> {
        let rest = target
            .strip_prefix("memgraph://")
            .ok_or_else(|| MemgraphError::Target(quarb::target::Quoted::of(target)))?;
        // (the options open after the userinfo: a `?` in a password
        // is the password's)
        let (rest, query) = quarb::target::address_and_options(rest);
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(query, &["db", "key"]) {
            return Err(MemgraphError::Target(quarb::target::Quoted::of(&why)));
        }
        // (the login as every adapter parts one,
        // `quarb::target::userinfo_of`: cut at the last `@` of the
        // address, an `@` in a path took the host for a password's
        // tail, and the switch that keeps a run on this machine read
        // another host than the one connected to)
        let (creds, hostport) = quarb::target::userinfo_of(rest);
        if hostport.is_empty() {
            return Err(MemgraphError::Target(quarb::target::Quoted::of(target)));
        }
        let (user, pass) = match creds.map(|c| c.split_once(':')) {
            Some(Some((u, p))) => (u.to_string(), p.to_string()),
            Some(None) => (creds.unwrap_or_default().to_string(), String::new()),
            None => (String::new(), String::new()),
        };
        let uri = if hostport.contains(':') {
            hostport.to_string()
        } else {
            format!("{hostport}:7687")
        };
        let key = query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix("key=").map(str::to_string))
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(api)?;
        // Memgraph's default (and usually only) database is
        // "memgraph"; the driver would otherwise ask for "neo4j".
        let db = query
            .and_then(|q| {
                q.split('&')
                    .find_map(|kv| kv.strip_prefix("db=").map(str::to_string))
            })
            .unwrap_or_else(|| "memgraph".to_string());
        let config = neo4rs::ConfigBuilder::default()
            .uri(&uri)
            .user(&user)
            .password(&pass)
            .db(db.as_str())
            .build()
            .map_err(api)?;
        let graph = rt.block_on(neo4rs::Graph::connect(config)).map_err(api)?;
        let adapter = MemgraphAdapter {
            edge_cache: Default::default(),
            rt,
            graph,
            key: key
                .map(|k| k.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
            labels: Vec::new(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            by_gid: RefCell::new(HashMap::new()),
            edge_props: RefCell::new(HashMap::new()),
        };
        let mut labels: Vec<String> = Vec::new();
        {
            let rows =
                adapter.rows("MATCH (n) UNWIND labels(n) AS l RETURN DISTINCT l ORDER BY l")?;
            for row in rows {
                if let Ok(l) = row.get::<String>("l") {
                    labels.push(l);
                }
            }
        }
        let mut adapter = adapter;
        for (i, l) in labels.iter().enumerate() {
            adapter.nodes.get_mut().push(Node {
                kind: Kind::Label { index: i },
                name: Some(l.clone()),
                parent: Some(NodeId(0)),
                children: RefCell::new(None),
            });
        }
        adapter.labels = labels;
        Ok(adapter)
    }

    /// A human-readable locator: `/Label/name`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    /// Run one read statement, all rows collected.
    fn rows(&self, stmt: &str) -> Result<Vec<neo4rs::Row>, MemgraphError> {
        self.rt
            .block_on(async {
                let mut stream = self.graph.execute(neo4rs::query(stmt)).await?;
                let mut out = Vec::new();
                while let Some(row) = stream.next().await? {
                    out.push(row);
                }
                Ok::<_, neo4rs::Error>(out)
            })
            .map_err(api)
    }

    /// Intern one fetched Bolt node.
    fn intern(&self, n: &neo4rs::Node) -> Option<NodeId> {
        let gid = n.id();
        if let Some(&id) = self.by_gid.borrow().get(&gid) {
            return Some(id);
        }
        let labels: Vec<String> = n.labels().into_iter().map(str::to_string).collect();
        let props = props_of_node(n);
        let name = self
            .key
            .iter()
            .find_map(|k| {
                props
                    .iter()
                    .find(|(p, _)| p == k)
                    .map(|(_, v)| v.to_string())
            })
            .unwrap_or_else(|| gid.to_string());
        let parent = labels
            .first()
            .and_then(|l| self.labels.iter().position(|x| x == l))
            .map(|i| NodeId(i as u64 + 1));
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: Kind::Entity { gid, labels, props },
            name: Some(name),
            parent,
            children: RefCell::new(None),
        });
        drop(nodes);
        self.by_gid.borrow_mut().insert(gid, id);
        Some(id)
    }

    /// One node's relationships, outgoing or incoming.
    fn edges(&self, node: NodeId, incoming: bool) -> Vec<(String, NodeId)> {
        if let Some(cached) = self.edge_cache.get(node, incoming) {
            return cached;
        }
        // (a read that failed, or one not made in a run that stands
        // refused, is no answer to keep. It was put in the cache as
        // a node with no relationships, and the next run of the
        // session read that with no word said.)
        let Some(out) = self.edges_uncached(node, incoming) else {
            return Vec::new();
        };
        self.edge_cache.put(node, incoming, out.clone());
        out
    }

    /// `None` where the read failed or was not made
    /// ([`quarb::fetched_opt`]).
    fn edges_uncached(&self, node: NodeId, incoming: bool) -> Option<Vec<(String, NodeId)>> {
        let gid = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { gid, .. } => *gid,
            _ => return Some(Vec::new()),
        };
        let stmt = quarb_cypher::edges_stmt(&format!("id(n) = {gid}"), incoming);
        let rows = quarb::fetched_opt(
            || self.rows(&stmt),
            || format!("memgraph: reading the relationships of node {gid}"),
        )?;
        let out = rows
            .iter()
            .filter_map(|row| {
                let r: neo4rs::Relation = row.get("r").ok()?;
                let m: neo4rs::Node = row.get("m").ok()?;
                let label = r.typ().to_string();
                let other = self.intern(&m)?;
                let (source, target) = if incoming {
                    (other, node)
                } else {
                    (node, other)
                };
                self.edge_props
                    .borrow_mut()
                    .entry((source, label.clone(), target))
                    .or_insert_with(|| props_of_rel(&r));
                Some((label, other))
            })
            .collect();
        Some(out)
    }
}

impl ArborAdapter for MemgraphAdapter {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if let Some(c) = self.nodes.borrow()[node.0 as usize]
            .children
            .borrow()
            .as_ref()
        {
            return c.clone();
        }
        let label = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => {
                return (1..=self.labels.len()).map(|i| NodeId(i as u64)).collect();
            }
            Kind::Entity { .. } => return Vec::new(),
            Kind::Label { index } => self.labels[*index].clone(),
        };
        let order = if self.key.is_empty() {
            "id(m)".to_string()
        } else {
            self.key
                .iter()
                .map(|k| format!("m.{}", bt(k)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let stmt = format!("MATCH (m:{}) RETURN m ORDER BY {order}", bt(&label));
        // A failed listing is refused and left uncached.
        let rows = match self.rows(&stmt) {
            Ok(rows) => rows,
            Err(e) => {
                quarb::record_refusal(format!("memgraph: listing label {label}: {e}"));
                return Vec::new();
            }
        };
        let ids: Vec<NodeId> = rows
            .iter()
            .filter_map(|row| self.intern(&row.get::<neo4rs::Node>("m").ok()?))
            .collect();
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(ids.clone());
        ids
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The labels are a set under their names. A label's nodes are a
    /// set under the value of a `?key=` property where the mount names
    /// one, a name that belongs to the datum. With no key a node is
    /// named by the store's own id of it, which is the store's handle
    /// and no datum, "which another load of the same data would give
    /// otherwise": the nodes bear no name and stand by their digests
    /// (spec: Digests, "The chain and the nesting"). Under a key, a
    /// node that has none of the key's properties is named by the
    /// store's id all the same, and says so
    /// ([`quarb::adapter::NAME_IS_HANDLE`], in `metadata`): its line
    /// bears no name among the lines of the nodes that the key names.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => Some(ChildrenStand::Members),
            Kind::Label { .. } if self.key.is_empty() => Some(ChildrenStand::Unordered),
            Kind::Label { .. } => Some(ChildrenStand::Members),
            _ => None,
        }
    }

    /// A graph node's internal id, the store's own id (the
    /// user's ruling of 2026-12-16, IM33: a store may give a deleted
    /// node's id to another, so it is read with the instant). It is
    /// one step, written as a step writes a name (the user's ruling
    /// of 2026-12-23, L123: "one that a source keeps as a single
    /// text is one step"): an integer, which a bare step spells, so
    /// the answer is the one it was.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let dpid = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { gid, .. } => Some(quarb::step_name(&gid.to_string())),
            _ => None,
        };
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["graph".to_string()],
            Kind::Label { .. } => vec!["label".to_string()],
            Kind::Entity { labels, .. } => std::iter::once("node".to_string())
                .chain(labels.iter().filter(|l| l.as_str() != "node").cloned())
                .collect(),
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { props, .. } => props
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .filter(|v| !matches!(v, Value::Null)),
            _ => None,
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let nodes = self.nodes.borrow();
        match (&nodes[node.0 as usize].kind, key) {
            // A node that the mount's `?key=` could not name, having
            // none of the key's properties, is named by the store's
            // own id of it: a handle and no datum (spec: Digests),
            // so its line among its label's nodes bears no name.
            (Kind::Entity { props, .. }, quarb::adapter::NAME_IS_HANDLE) => (!self.key.is_empty()
                && !self.key.iter().any(|k| props.iter().any(|(p, _)| p == k)))
            .then_some(Value::Bool(true)),
            (Kind::Root, "labels") => Some(Value::list(
                self.labels.iter().map(|l| Value::Str(l.clone())).collect(),
            )),
            (Kind::Label { index }, "n-rows") => {
                let stmt = format!(
                    "MATCH (m:{}) RETURN count(m) AS c",
                    bt(&self.labels[*index])
                );
                drop(nodes);
                let rows = quarb::fetched_opt(
                    || self.rows(&stmt),
                    || "memgraph: counting a label".to_string(),
                )?;
                rows.first()?.get::<i64>("c").ok().map(Value::Int)
            }
            (Kind::Entity { gid, .. }, "id") => Some(Value::Int(*gid)),
            (Kind::Entity { labels, .. }, "labels") => Some(Value::list(
                labels.iter().map(|l| Value::Str(l.clone())).collect(),
            )),
            _ => None,
        }
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.edges(node, false)
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.edges(node, true)
    }

    /// With no label written, a referrer's property is also read as
    /// a key into the container the asked-about node stands in.
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        self.parent(target).and_then(|p| self.name(p))
    }

    /// A property names a node only under a node label
    /// (`::manager-->Person`): without one there is nothing to
    /// match the value against.
    fn resolve_needs_label(&self, _node: NodeId, _property: &str) -> bool {
        true
    }

    /// Hint-form resolution against the target label's `?key=`
    /// property (or the internal id without one).
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let label = hint?;
        let value = self.property(node, property)?;
        let cond = match self.key.first() {
            Some(k) => format!("m.{} = {}", bt(k), cypher_literal(&value)),
            None => format!("id(m) = {}", cypher_literal(&value)),
        };
        let stmt = format!("MATCH (m:{}) WHERE {cond} RETURN m LIMIT 1", bt(&label));
        let rows = quarb::fetched_opt(
            || self.rows(&stmt),
            || format!("memgraph: resolving into label {label}"),
        )?;
        self.intern(&rows.first()?.get::<neo4rs::Node>("m").ok()?)
    }

    /// `$-::prop` — a relationship's own property, from the cache
    /// the edge fetch filled; a cold read refetches.
    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        if let Some(props) = self
            .edge_props
            .borrow()
            .get(&(source, label.to_string(), target))
        {
            return props
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone());
        }
        self.edges(source, false);
        self.edge_props
            .borrow()
            .get(&(source, label.to_string(), target))?
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals() {
        assert_eq!(cypher_literal(&Value::Int(7)), "7");
        assert_eq!(cypher_literal(&Value::Str("O'Slo".into())), r"'O\'Slo'");
    }

    #[test]
    fn target_scheme() {
        assert!(MemgraphAdapter::connect("bolt://x").is_err());
    }
}
