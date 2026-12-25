//! ArangoDB adapter for the Quarb query engine.
//!
//! ArangoDB's multi-model is almost embarrassingly arboreal:
//! **document collections** are tables of `_key`-named JSON
//! documents, and **edge collections** — documents with `_from`
//! and `_to` — are a typed crosslink fabric. The adapter maps
//! exactly that: the root holds one child per document
//! collection, documents descend as JSON subtrees (the
//! dual-exposure doctrine applies), and each edge collection's
//! name becomes a link label: `->works_in` follows its edges
//! out, `<-works_in` back, with edge-document attributes
//! answering the `$-` accessor.
//!
//! System fields stay out of the tree and surface as metadata
//! (`:::id`, `:::rev`; the `_key` is the node's name). Resolve
//! follows the `_id` convention: a value like `cities/oslo`
//! resolves hint-less; a bare key resolves with the collection
//! hint (`::city-->cities`).
//!
//! Listings are `_key`-sorted (deterministic); documents load
//! lazily per collection; only read AQL is ever sent.
//!
//! **Target**: `arango://[USER:PASS@]HOST[:8529]/DB` — basic
//! auth; a password may also come from `QUARB_ARANGO_PASS`.

use quarb::base64;
use quarb::{ArborAdapter, NodeId, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading ArangoDB.
#[derive(Debug, thiserror::Error)]
pub enum ArangoError {
    #[error("arangodb: {0}")]
    Api(String),
    #[error("arangodb target: {0} (expected arango://[USER:PASS@]HOST[:8529]/DB)")]
    Target(quarb::target::Quoted),
}

fn api<E: std::fmt::Display>(e: E) -> ArangoError {
    ArangoError::Api(e.to_string())
}

/// The kind word of a JSON value held by a field node (spec: Traits):
/// `list` for an array, and a scalar's type. An object has none: the
/// container that holds its members under names is a node and nothing
/// more, so it carries no trait, its kind reads `node` and `<!*>`
/// selects it (the user's ruling of 2026-12-22, AT9: "In quarb, arrays
/// are @-prefixed, scalars are properties, and objects are nodes",
/// which lang reads as of the container and of no format). The word
/// was `map` until 0.80.
fn json_kind(v: &Json) -> Option<&'static str> {
    match v {
        Json::Object(_) => None,
        Json::Array(_) => Some("list"),
        v => Some(quarb::adapter::value_kind(&cell_value(v))),
    }
}

/// A JSON scalar as a Quarb value.
fn cell_value(v: &Json) -> Value {
    match v {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(s) => Value::Str(s.clone()),
        Json::Array(items) => Value::list(items.iter().map(cell_value).collect()),
        Json::Object(_) => Value::Str(v.to_string()),
    }
}

fn is_system(key: &str) -> bool {
    key.starts_with('_')
}

enum Kind {
    Root,
    Collection {
        index: usize,
    },
    /// A document: its `_id`, collection, and body.
    Doc {
        id: String,
        rev: String,
        collection: String,
        body: Json,
    },
    /// A node inside a document's JSON subtree.
    Field {
        value: Json,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// An ArangoDB database, exposed as an arbor.
pub struct ArangoAdapter {
    base: String,
    auth: Option<String>,
    collections: Vec<String>,
    edge_collections: Vec<String>,
    nodes: RefCell<Vec<Node>>,
    by_id: RefCell<HashMap<String, NodeId>>,
    edge_props: RefCell<HashMap<(NodeId, String, NodeId), Vec<(String, Value)>>>,
}

impl ArangoAdapter {
    /// Connect to `arango://…`; the collection catalog doubles as
    /// the probe.
    pub fn connect(target: &str) -> Result<Self, ArangoError> {
        // `arango+s://` is the same over TLS; credentials ride in a
        // Basic header and never leave the machine in clear otherwise.
        let (rest, scheme) = match target
            .strip_prefix("arango://")
            .map(|r| (r, "http"))
            .or_else(|| target.strip_prefix("arango+s://").map(|r| (r, "https")))
        {
            Some(x) => x,
            None => return Err(ArangoError::Target(quarb::target::Quoted::of(target))),
        };
        // (the login as every adapter parts one,
        // `quarb::target::userinfo_of`: cut at the last `@` of the
        // address, an `@` in a path took the host for a password's
        // tail, and the switch that keeps a run on this machine read
        // another host than the one connected to)
        let (creds, rest) = quarb::target::userinfo_of(rest);
        let (hostport, db) = rest
            .split_once('/')
            .filter(|(h, d)| !h.is_empty() && !d.is_empty())
            .ok_or_else(|| ArangoError::Target(quarb::target::Quoted::of(target)))?;
        let hostport = if hostport.contains(':') {
            hostport.to_string()
        } else {
            format!("{hostport}:8529")
        };
        let auth = creds.map(|c| {
            let full = match c.split_once(':') {
                Some(_) => c.to_string(),
                None => format!(
                    "{c}:{}",
                    std::env::var("QUARB_ARANGO_PASS").unwrap_or_default()
                ),
            };
            format!("Basic {}", base64(full.as_bytes()))
        });
        let adapter = ArangoAdapter {
            base: format!("{scheme}://{hostport}/_db/{db}"),
            auth,
            collections: Vec::new(),
            edge_collections: Vec::new(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            by_id: RefCell::new(HashMap::new()),
            edge_props: RefCell::new(HashMap::new()),
        };
        let json = adapter.get("/_api/collection?excludeSystem=true")?;
        let mut collections = Vec::new();
        let mut edge_collections = Vec::new();
        if let Some(cs) = json.pointer("/result").and_then(|v| v.as_array()) {
            for c in cs {
                let name = c
                    .pointer("/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                match c.pointer("/type").and_then(|v| v.as_i64()) {
                    Some(2) => collections.push(name),
                    Some(3) => edge_collections.push(name),
                    _ => {}
                }
            }
        }
        collections.sort();
        edge_collections.sort();
        let mut adapter = adapter;
        for (i, c) in collections.iter().enumerate() {
            adapter.nodes.get_mut().push(Node {
                kind: Kind::Collection { index: i },
                name: Some(c.clone()),
                parent: Some(NodeId(0)),
                children: RefCell::new(None),
            });
        }
        adapter.collections = collections;
        adapter.edge_collections = edge_collections;
        Ok(adapter)
    }

    /// A human-readable locator: `/collection/_key…`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    fn get(&self, path: &str) -> Result<Json, ArangoError> {
        let mut req = quarb_http::agent().get(&format!("{}{path}", self.base));
        if let Some(a) = &self.auth {
            req = req.set("Authorization", a);
        }
        req.call()
            .map_err(|e| api(e))?
            .into_json()
            .map_err(|e| api(e))
    }

    /// Run an AQL query (with bind vars), draining the cursor.
    fn aql(&self, query: &str, binds: Json) -> Result<Vec<Json>, ArangoError> {
        let mut req = quarb_http::agent().post(&format!("{}/_api/cursor", self.base));
        if let Some(a) = &self.auth {
            req = req.set("Authorization", a);
        }
        let mut json: Json = req
            .send_json(serde_json::json!({
                "query": query,
                "bindVars": binds,
                "batchSize": 1000,
            }))
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => {
                    let text = quarb::source::text_from_reader(r.into_reader()).unwrap_or_default();
                    let msg = serde_json::from_str::<Json>(&text)
                        .ok()
                        .and_then(|v| {
                            v.pointer("/errorMessage")
                                .and_then(|m| m.as_str())
                                .map(str::to_string)
                        })
                        .unwrap_or(text);
                    ArangoError::Api(format!("{code}: {msg}"))
                }
                other => api(other),
            })?
            .into_json()
            .map_err(|e| api(e))?;
        let mut out: Vec<Json> = json
            .pointer("/result")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        while json.pointer("/hasMore").and_then(|v| v.as_bool()) == Some(true) {
            let id = json
                .pointer("/id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let mut req = quarb_http::agent().put(&format!("{}/_api/cursor/{id}", self.base));
            if let Some(a) = &self.auth {
                req = req.set("Authorization", a);
            }
            json = req
                .call()
                .map_err(|e| api(e))?
                .into_json()
                .map_err(|e| api(e))?;
            out.extend(
                json.pointer("/result")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        Ok(out)
    }

    /// Intern one fetched document.
    fn intern(&self, doc: &Json) -> Option<NodeId> {
        let id = doc.pointer("/_id")?.as_str()?.to_string();
        if let Some(&n) = self.by_id.borrow().get(&id) {
            return Some(n);
        }
        let key = doc.pointer("/_key")?.as_str()?.to_string();
        let rev = doc
            .pointer("/_rev")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let collection = id.split_once('/').map(|(c, _)| c.to_string())?;
        let parent = self
            .collections
            .iter()
            .position(|c| c == &collection)
            .map(|i| NodeId(i as u64 + 1));
        let mut nodes = self.nodes.borrow_mut();
        let nid = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: Kind::Doc {
                id: id.clone(),
                rev,
                collection,
                body: doc.clone(),
            },
            name: Some(key),
            parent,
            children: RefCell::new(None),
        });
        drop(nodes);
        self.by_id.borrow_mut().insert(id, nid);
        Some(nid)
    }

    /// The JSON children of a value (system fields hidden at the
    /// document's top level).
    fn json_children(&self, v: &Json, parent: NodeId, top: bool) -> Vec<NodeId> {
        match v {
            Json::Object(o) => o
                .iter()
                .filter(|(k, _)| !(top && is_system(k)))
                .map(|(k, vv)| {
                    self.push(Node {
                        kind: Kind::Field { value: vv.clone() },
                        name: Some(k.clone()),
                        parent: Some(parent),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            Json::Array(items) => items
                .iter()
                // (an item is named by its place, as every list's is:
                // `quarb::item_name`)
                .enumerate()
                .map(|(i, vv)| {
                    self.push(Node {
                        kind: Kind::Field { value: vv.clone() },
                        name: Some(quarb::item_name(i)),
                        parent: Some(parent),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    /// One document's edges, outgoing or incoming, across every
    /// edge collection.
    fn edges(&self, node: NodeId, incoming: bool) -> Vec<(String, NodeId)> {
        let id = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { id, .. } => id.clone(),
            _ => return Vec::new(),
        };
        let (this_end, other_end) = if incoming {
            ("_to", "_from")
        } else {
            ("_from", "_to")
        };
        let mut out = Vec::new();
        for ec in &self.edge_collections {
            let query = format!(
                "FOR e IN @@ec FILTER e.{this_end} == @id SORT e._key \
                 RETURN {{ e: e, t: DOCUMENT(e.{other_end}) }}"
            );
            let rows = quarb::fetched(
                || self.aql(&query, serde_json::json!({ "@ec": ec, "id": id })),
                || format!("arangodb: reading the edges of {id} in {ec}"),
            );
            for row in rows {
                let Some(t) = row.pointer("/t").filter(|t| !t.is_null()) else {
                    continue;
                };
                let Some(other) = self.intern(t) else {
                    continue;
                };
                let (source, target) = if incoming {
                    (other, node)
                } else {
                    (node, other)
                };
                let props: Vec<(String, Value)> = row
                    .pointer("/e")
                    .and_then(|e| e.as_object())
                    .map(|m| {
                        m.iter()
                            .filter(|(k, _)| !is_system(k))
                            .map(|(k, v)| (k.clone(), cell_value(v)))
                            .collect()
                    })
                    .unwrap_or_default();
                self.edge_props
                    .borrow_mut()
                    .entry((source, ec.clone(), target))
                    .or_insert(props);
                out.push((ec.clone(), other));
            }
        }
        out
    }
}

impl ArborAdapter for ArangoAdapter {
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
        enum Plan {
            Tables,
            Coll(String),
            Doc(Json),
            Field(Json),
            Leaf,
        }
        let plan = {
            match &self.nodes.borrow()[node.0 as usize].kind {
                Kind::Root => Plan::Tables,
                Kind::Collection { index } => Plan::Coll(self.collections[*index].clone()),
                Kind::Doc { body, .. } => Plan::Doc(body.clone()),
                Kind::Field { value } => match value {
                    Json::Object(_) | Json::Array(_) => Plan::Field(value.clone()),
                    _ => Plan::Leaf,
                },
            }
        };
        let made = match plan {
            Plan::Tables => {
                return (1..=self.collections.len())
                    .map(|i| NodeId(i as u64))
                    .collect();
            }
            Plan::Leaf => Vec::new(),
            Plan::Coll(name) => {
                // Refused and left uncached.
                let rows = match self.aql(
                    "FOR d IN @@c SORT d._key RETURN d",
                    serde_json::json!({ "@c": name }),
                ) {
                    Ok(rows) => rows,
                    Err(e) => {
                        quarb::record_refusal(format!("arangodb: listing collection {name}: {e}"));
                        return Vec::new();
                    }
                };
                rows.iter().filter_map(|d| self.intern(d)).collect()
            }
            Plan::Doc(body) => self.json_children(&body, node, true),
            Plan::Field(value) => self.json_children(&value, node, false),
        };
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(made.clone());
        made
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The collections are a set under their names, a collection's
    /// documents a set under their `_key`s, which are the data's own
    /// keys, and a document's fields a set under their names (spec:
    /// Digests, "The chain and the nesting"): the same data in the
    /// store and in a JSON file nests alike.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::Collection { .. } | Kind::Doc { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
            _ => None,
        }
    }

    /// The document the node is, or stands in: its `_id`,
    /// `collection/key`, the form the store itself gives it, as two
    /// steps, the collection and the key, parted at the first slash
    /// and each written as a step writes a name, so a key that a
    /// bare name does not spell stands in quotes,
    /// `library/"homer:iliad"` (the user's ruling of 2026-12-23,
    /// L123: "An identifier is steps, and every step is written as a
    /// step writes a name, in quotes where a bare name does not spell
    /// it, whatever the source and whoever made the identifier").
    /// Until 0.80 the `_id` stood as the store writes it.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Doc { id, .. } = &n.kind {
                let dpid = match id.split_once('/') {
                    Some((collection, key)) => {
                        format!("{}/{}", quarb::step_name(collection), quarb::step_name(key))
                    }
                    None => quarb::step_name(id),
                };
                return quarb::Provenance {
                    dpid: Some(dpid),
                    ..quarb::Provenance::default()
                };
            }
            at = n.parent;
        }
        quarb::Provenance::default()
    }

    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["database".to_string()],
            Kind::Collection { .. } => vec!["collection".to_string()],
            Kind::Doc { collection, .. } => {
                let mut t = vec!["document".to_string()];
                if collection != "document" {
                    t.push(collection.clone());
                }
                t
            }
            // (an object among a document's fields carries no trait:
            // `json_kind`)
            Kind::Field { value } => json_kind(value).map(String::from).into_iter().collect(),
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { body, .. } => body
                .pointer(&format!("/{name}"))
                .filter(|v| !v.is_null() && !is_system(name))
                .map(cell_value),
            Kind::Field {
                value: Json::Object(o),
            } => o.get(name).filter(|v| !v.is_null()).map(cell_value),
            _ => None,
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field { value } => match value {
                Json::Object(_) | Json::Array(_) => None,
                v => Some(cell_value(v)),
            },
            _ => None,
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        // (the trait a keyed container carried until 0.80, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(|| quarb::adapter::keyed_trait_renamed("map"));
        }
        // (the trait a list node carried until 0.79, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(quarb::adapter::list_trait_renamed);
        }
        let nodes = self.nodes.borrow();
        match (&nodes[node.0 as usize].kind, key) {
            (Kind::Root, "collections") => Some(Value::list(
                self.collections
                    .iter()
                    .map(|c| Value::Str(c.clone()))
                    .collect(),
            )),
            (Kind::Root, "edge-collections") => Some(Value::list(
                self.edge_collections
                    .iter()
                    .map(|c| Value::Str(c.clone()))
                    .collect(),
            )),
            (Kind::Collection { index }, "n-rows") => {
                let name = self.collections[*index].clone();
                drop(nodes);
                let rows = quarb::fetched_opt(
                    || self.aql("RETURN LENGTH(@@c)", serde_json::json!({ "@c": name })),
                    || "arangodb: counting a collection".to_string(),
                )?;
                rows.first().map(cell_value)
            }
            (Kind::Doc { id, .. }, "id") => Some(Value::Str(id.clone())),
            (Kind::Doc { rev, .. }, "rev") => Some(Value::Str(rev.clone())),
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

    /// `_id`-convention resolution: hint-less when the value is a
    /// full `collection/key`, hinted (`-->cities`) for a bare key.
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let value = self.property(node, property)?.to_string();
        let id = match hint {
            Some(h) => format!("{h}/{value}"),
            None => value,
        };
        if !id.contains('/') {
            return None;
        }
        if let Some(&n) = self.by_id.borrow().get(&id) {
            return Some(n);
        }
        let rows = quarb::fetched_opt(
            || self.aql("RETURN DOCUMENT(@id)", serde_json::json!({ "id": id })),
            || format!("arangodb: reading document {id}"),
        )?;
        let doc = rows.first().filter(|d| !d.is_null())?;
        self.intern(doc)
    }

    /// `$-::prop` — an edge document's own attribute.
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
    fn helpers() {
        assert_eq!(base64(b"root:pw"), "cm9vdDpwdw==");
        assert!(is_system("_key"));
        assert!(!is_system("name"));
        assert_eq!(cell_value(&serde_json::json!(42)), Value::Int(42));
    }

    #[test]
    fn target_scheme() {
        assert!(ArangoAdapter::connect("http://x/db").is_err());
        let err = match ArangoAdapter::connect("arango://ada:secret@") {
            Err(e) => e.to_string(),
            Ok(_) => unreachable!("an empty host"),
        };
        assert!(err.contains("ada:***@") && !err.contains("secret"), "{err}");
        assert!(ArangoAdapter::connect("arango://hostonly").is_err());
    }

    /// A database whose one collection and one document are read
    /// already, so that no step of a query asks the server: a
    /// collection whose documents are kept is not listed again.
    fn read() -> ArangoAdapter {
        let node = |kind: Kind, name: Option<&str>, parent: Option<u64>| Node {
            kind,
            name: name.map(str::to_string),
            parent: parent.map(NodeId),
            children: RefCell::new(None),
        };
        let a = ArangoAdapter {
            base: String::new(),
            auth: None,
            collections: vec!["library".to_string()],
            edge_collections: Vec::new(),
            nodes: RefCell::new(vec![
                node(Kind::Root, None, None),
                node(Kind::Collection { index: 0 }, Some("library"), Some(0)),
            ]),
            by_id: RefCell::new(HashMap::new()),
            edge_props: RefCell::new(HashMap::new()),
        };
        let epic = a
            .intern(&serde_json::json!({
                "_id": "library/epic", "_key": "epic", "_rev": "1",
                "shelf": {"title": "Iliad", "lines": 15693},
                "authors": ["Homer", {"name": "Herodotus"}],
            }))
            .unwrap();
        *a.nodes.borrow()[1].children.borrow_mut() = Some(vec![epic]);
        a
    }

    /// An object among a document's fields carries no trait: it is a
    /// node and nothing more, so its kind reads `node`, a word that is
    /// no trait, and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). A list keeps `list`, a scalar its
    /// type, and a document `document` with its collection. It carried
    /// `map` until 0.80: `:kind` answered "map", `<map>` selected it
    /// and `<!*>` selected nothing.
    #[test]
    fn an_embedded_object_carries_no_trait() {
        let a = read();
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // an object under a key and an object in a list
        for map in ["/library/epic/shelf", "/library/epic/authors/2"] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(
            run("//*<!*>"),
            ["/library/epic/shelf", "/library/epic/authors/2"]
        );
        // a list keeps `list`, a scalar its type, a document its words
        assert_eq!(
            run("/library/epic/authors | @(:kind; :traits)"),
            [r#"@("list"; @("list"))"#]
        );
        assert_eq!(
            run("/library/epic/shelf/* | @(:kind; :traits)"),
            [r#"@("string"; @("string"))"#, r#"@("number"; @("number"))"#]
        );
        assert_eq!(
            run("/library/epic | @(:kind; :traits)"),
            [r#"@("document"; @("document"; "library"))"#]
        );
        // the old word and the kind's word are no traits
        assert_eq!(run("//*<map> @| count"), ["0"]);
        assert_eq!(run("//*<node> @| count"), ["0"]);
    }

    /// How the nodes hold their children (spec: Digests, "The chain
    /// and the nesting"): the collections, a collection's documents
    /// and a document's fields are sets under their names. An object
    /// among the fields and a list say nothing: their traits decide.
    #[test]
    fn the_children_stand_as_the_store_holds_them() {
        use quarb::adapter::ChildrenStand;
        let a = read();
        let epic = a.children(NodeId(1))[0];
        // the database, the collection, the document
        for node in [NodeId(0), NodeId(1), epic] {
            assert_eq!(a.children_stand(node), Some(ChildrenStand::Members));
        }
        let fields = a.children(epic);
        assert!(!fields.is_empty());
        for field in fields {
            assert_eq!(a.children_stand(field), None);
        }
    }

    /// A document answers its collection and its key, a step each,
    /// written as a step writes a name: a key that a bare step does
    /// not spell stands in quotes, as the second's here, which holds
    /// a colon (the user's ruling of 2026-12-23, L123: "An identifier
    /// is steps, and every step is written as a step writes a name,
    /// in quotes where a bare name does not spell it, whatever the
    /// source and whoever made the identifier"). Until 0.80 the
    /// `_id` stood as the store writes it, `library/homer:iliad`. A
    /// node below a document answers the document's, and a
    /// collection none.
    #[test]
    fn a_document_answers_its_collection_and_its_key() {
        let a = read();
        let epic = a.children(NodeId(1))[0];
        let keyed = a
            .intern(&serde_json::json!({
                "_id": "library/homer:iliad", "_key": "homer:iliad", "_rev": "1",
                "title": "Iliad",
            }))
            .unwrap();
        *a.nodes.borrow()[1].children.borrow_mut() = Some(vec![epic, keyed]);
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        assert_eq!(
            run("/library/* | :dpid"),
            ["library/epic", r#"library/"homer:iliad""#]
        );
        assert_eq!(run("/library/epic/shelf | :dpid"), ["library/epic"]);
        assert_eq!(run("/library | :dpid"), [""]);
    }
}
