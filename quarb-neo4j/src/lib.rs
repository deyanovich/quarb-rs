//! Neo4j property-graph adapter for the Quarb query engine.
//!
//! A property graph is the arbor model with the tree backbone left
//! implicit: nodes carry labels and properties, relationships are
//! typed edges. The adapter supplies the backbone — the root holds
//! one child per **label** (like a relational adapter's tables), a
//! label holds the nodes carrying it — and maps **relationships to
//! labeled crosslinks**: `->REPORTS_TO` follows outgoing
//! relationships of that type, `<-REPORTS_TO` incoming, `->*` any.
//! Properties are `::prop` projections, relational-style.
//!
//! A **multi-label node appears under each of its labels** (Cypher
//! `MATCH (n:Actor)` semantics — filtering to one label would
//! silently miss nodes), interned once by `elementId`; its canonical
//! parent (and locator) uses the first label in storage order, and
//! `traits()` carries all labels, so `<Employee>` filters work from
//! any path. Relationship **properties** answer the `$-` edge
//! accessor (`->FRIEND[$-::since > 2016]`): edges stay edges — the
//! adapter serves `link_property` from a cache filled as edges are
//! fetched, falling back to a direct lookup. Parallel edges sharing
//! source, type, and target collapse to one (documented limit).
//!
//! Loading is catalog-eager, rows-lazy: labels and relationship
//! types come from `CALL db.labels()` / `db.relationshipTypes()` at
//! connect (which doubles as the connection probe); a label's node
//! set materializes on first touch; links and backlinks are one
//! Cypher round-trip per node, targets interned on sight. The
//! adapter only ever sends read statements; it never writes.
//!
//! **Transport and target**: the HTTP transaction endpoint
//! (`POST /db/DBNAME/tx/commit`), same on Neo4j 4.x and 5.x.
//! `neo4j://[USER:PASS@]HOST[:7474][/DBNAME][?key=PROP]` — the
//! database defaults to `neo4j`, the port to 7474 (the HTTP port,
//! not Bolt's 7687). A password may also come from
//! `QUARB_NEO4J_PASS` (history-safe); a server started with
//! `NEO4J_AUTH=none` needs no credentials. `?key=PROP` names the
//! property whose value names each node (`/Person/42` by internal
//! id without it, `/Person/ada` with `?key=name`).

use quarb::base64;
use quarb::{ArborAdapter, NodeId, Value};
use quarb_cypher::bt;
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading a graph.
#[derive(Debug, thiserror::Error)]
pub enum Neo4jError {
    #[error("neo4j: {0}")]
    Api(String),
    #[error("neo4j target: {0} (expected neo4j://[USER:PASS@]HOST[:7474][/DBNAME][?key=PROP])")]
    Target(quarb::target::Quoted),
}

/// A parsed `neo4j://` target.
#[derive(Debug, PartialEq)]
struct Target {
    host: String,
    port: u16,
    database: String,
    user: Option<String>,
    pass: Option<String>,
    /// `?key=PROP[,PROP…]` — the properties that name a node, in
    /// fallback order (first present wins).
    key: Option<String>,
    /// `neo4j+s://`: the HTTP API over TLS (port 7473 unless given),
    /// as Neo4j's own `+s` schemes spell it. Credentials ride in a
    /// Basic header and never leave the machine in clear otherwise.
    tls: bool,
}

fn parse_target(target: &str) -> Result<Target, Neo4jError> {
    let bad = || Neo4jError::Target(quarb::target::Quoted::of(target));
    let (rest, tls) = match target
        .strip_prefix("neo4j://")
        .map(|r| (r, false))
        .or_else(|| target.strip_prefix("neo4j+s://").map(|r| (r, true)))
    {
        Some(x) => x,
        None => return Err(bad()),
    };
    // (the options open after the userinfo: a `?` in a password
    // is the password's)
    let (rest, query) = quarb::target::address_and_options(rest);
    // an option the scheme does not take is refused, naming the
    // ones it takes (ruling 2026-11-29, decision 10): it was read
    // as absent, a misspelt option with it
    if let Some(why) = quarb::target::unknown_option(query, &["key"]) {
        return Err(Neo4jError::Target(quarb::target::Quoted::of(&why)));
    }
    // (the login as every adapter parts one,
    // `quarb::target::userinfo_of`: cut at the last `@` of the
    // address, an `@` in a path took the host for a password's
    // tail, and the switch that keeps a run on this machine read
    // another host than the one connected to)
    let (creds, rest) = quarb::target::userinfo_of(rest);
    let (user, pass) = match creds {
        Some(c) => match c.split_once(':') {
            Some((u, p)) => (Some(u.to_string()), Some(p.to_string())),
            None => (Some(c.to_string()), None),
        },
        None => (None, None),
    };
    let (hostport, database) = match rest.split_once('/') {
        Some((hp, db)) if !db.is_empty() => (hp, db.to_string()),
        Some((hp, _)) => (hp, "neo4j".to_string()),
        None => (rest, "neo4j".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
        None => (hostport.to_string(), if tls { 7473 } else { 7474 }),
    };
    if host.is_empty() {
        return Err(bad());
    }
    let key = query.and_then(|q| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix("key=").map(str::to_string))
    });
    let pass = pass.or_else(|| {
        std::env::var("QUARB_NEO4J_PASS")
            .ok()
            .filter(|p| !p.is_empty())
    });
    Ok(Target {
        host,
        port,
        database,
        user,
        pass,
        key,
        tls,
    })
}

/// The HTTP transaction endpoint client: one auto-commit Cypher
/// statement per call, rows back as JSON.
struct Client {
    /// `http://HOST:PORT/db/DBNAME/tx/commit`
    url: String,
    /// The `Basic …` header value, when credentials were given.
    auth: Option<String>,
}

impl Client {
    fn cypher(&self, stmt: &str, params: Json) -> Result<Vec<Vec<Json>>, Neo4jError> {
        let body = serde_json::json!({
            "statements": [{ "statement": stmt, "parameters": params }]
        });
        let mut req = quarb_http::agent().post(&self.url);
        if let Some(a) = &self.auth {
            req = req.set("Authorization", a);
        }
        let resp = req
            .send_json(body)
            .map_err(|e| Neo4jError::Api(e.to_string()))?;
        let json: Json = resp
            .into_json()
            .map_err(|e| Neo4jError::Api(format!("decoding response: {e}")))?;
        if let Some(errors) = json.pointer("/errors").and_then(|v| v.as_array())
            && let Some(first) = errors.first()
        {
            let code = first
                .pointer("/code")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let msg = first
                .pointer("/message")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown error");
            return Err(Neo4jError::Api(format!("{code}: {msg}")));
        }
        Ok(json
            .pointer("/results/0/data")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| r.pointer("/row").and_then(|v| v.as_array()).cloned())
                    .collect()
            })
            .unwrap_or_default())
    }
}

/// A JSON result cell as a Quarb value. Maps (points, temporal
/// values) take the text posture: their JSON rendering as a string.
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

/// A Quarb value as a Cypher parameter, type-preserving (the inverse
/// of [`cell_value`]): an integer stays a JSON number, so a `?key=`
/// match against an integer-typed property compares like against
/// like. Temporal, durational, quantital, and record values fall back
/// to their text form.
fn value_to_json(v: &Value) -> Json {
    match v {
        Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(n) => Json::from(*n),
        Value::Float(f) => Json::from(*f),
        Value::Str(s) => Json::String(s.clone()),
        Value::List(items) => Json::Array(items.iter().map(value_to_json).collect()),
        _ => Json::String(v.to_string()),
    }
}

/// The short display form of an `elementId`: its last `:` segment
/// (`"4:abc…:42"` → `"42"`, the internal id).
fn short_id(eid: &str) -> String {
    eid.rsplit(':').next().unwrap_or(eid).to_string()
}

/// A graph node's identifier: its `elementId` whole, one step,
/// written as a step writes a name, so in quotes where the id holds
/// a colon, `"4:abc:12"` (the user's ruling of 2026-12-23, L123:
/// "An identifier is steps, and every step is written as a step
/// writes a name, in quotes where a bare name does not spell it,
/// whatever the source and whoever made the identifier: one that a
/// source keeps as a single text is one step"). Until 0.80 the id
/// stood as the store writes it, `4:abc:12`, which reads as no step.
fn identifier(eid: &str) -> String {
    quarb::step_name(eid)
}

/// What a node is.
enum Kind {
    Root,
    /// A label, indexed into the catalog.
    Label {
        index: usize,
    },
    /// A graph node: its `elementId`, labels in storage order, and
    /// decoded properties.
    Entity {
        eid: String,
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

/// A Neo4j database, exposed as an arbor.
pub struct Neo4jAdapter {
    client: Client,
    /// `?key=` — the node-naming properties, in fallback order
    /// (first present on a node wins; a label whose nodes carry
    /// none falls back to the internal id).
    key: Vec<String>,
    /// The label catalog, sorted; label i is node i + 1.
    labels: Vec<String>,
    rel_types: Vec<String>,
    nodes: RefCell<Vec<Node>>,
    /// elementId → interned entity node.
    by_eid: RefCell<HashMap<String, NodeId>>,
    /// Relationship properties, cached as edges are fetched:
    /// (source, type, target) → [(name, value)]. Parallel edges
    /// collapse to the first fetched (documented limit).
    edge_props: RefCell<HashMap<(NodeId, String, NodeId), Vec<(String, Value)>>>,
    /// A node's relationships once read, per direction: `edges`
    /// answers from here, and `prefetch_links` fills it for a whole
    /// step in one statement instead of one per node.
    edge_cache: RefCell<HashMap<(NodeId, bool), Vec<(String, NodeId)>>>,
}

impl Neo4jAdapter {
    /// Connect to `neo4j://[USER:PASS@]HOST[:7474][/DB][?key=PROP]`.
    pub fn connect(target: &str) -> Result<Self, Neo4jError> {
        let t = parse_target(target)?;
        let auth = t.user.as_ref().map(|u| {
            let creds = format!("{}:{}", u, t.pass.as_deref().unwrap_or(""));
            format!("Basic {}", base64(creds.as_bytes()))
        });
        let client = Client {
            url: format!(
                "{}://{}:{}/db/{}/tx/commit",
                if t.tls { "https" } else { "http" },
                t.host,
                t.port,
                t.database
            ),
            auth,
        };
        // The catalog doubles as the connection probe: errors
        // surface here, not mid-query.
        let mut labels: Vec<String> = client
            .cypher("CALL db.labels()", serde_json::json!({}))?
            .into_iter()
            .filter_map(|row| row.first().and_then(|v| v.as_str().map(str::to_string)))
            .collect();
        labels.sort();
        let mut rel_types: Vec<String> = client
            .cypher("CALL db.relationshipTypes()", serde_json::json!({}))?
            .into_iter()
            .filter_map(|row| row.first().and_then(|v| v.as_str().map(str::to_string)))
            .collect();
        rel_types.sort();
        let mut nodes = vec![Node {
            kind: Kind::Root,
            name: None,
            parent: None,
            children: RefCell::new(None),
        }];
        for (i, label) in labels.iter().enumerate() {
            nodes.push(Node {
                kind: Kind::Label { index: i },
                name: Some(label.clone()),
                parent: Some(NodeId(0)),
                children: RefCell::new(None),
            });
        }
        Ok(Neo4jAdapter {
            client,
            key: t
                .key
                .map(|k| k.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
            labels,
            rel_types,
            nodes: RefCell::new(nodes),
            by_eid: RefCell::new(HashMap::new()),
            edge_props: RefCell::new(HashMap::new()),
            edge_cache: RefCell::new(HashMap::new()),
        })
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

    /// The RETURN triple every node fetch shares.
    const NODE_ROW: &'static str = "elementId(m), labels(m), properties(m)";

    /// Intern one fetched node row (`elementId, labels, properties`),
    /// reusing the entity a previous fetch minted.
    fn intern(&self, row: &[Json]) -> Option<NodeId> {
        let eid = row.first()?.as_str()?.to_string();
        if let Some(&id) = self.by_eid.borrow().get(&eid) {
            return Some(id);
        }
        let labels: Vec<String> = row
            .get(1)?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let props: Vec<(String, Value)> = row
            .get(2)?
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), cell_value(v))).collect())
            .unwrap_or_default();
        let name = self
            .key
            .iter()
            .find_map(|k| {
                props
                    .iter()
                    .find(|(p, _)| p == k)
                    .map(|(_, v)| v.to_string())
            })
            .unwrap_or_else(|| short_id(&eid));
        // Canonical parent: the first label in storage order (the
        // node is still listed under every label it carries).
        let parent = labels
            .first()
            .and_then(|l| self.labels.iter().position(|x| x == l))
            .map(|i| NodeId(i as u64 + 1));
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: Kind::Entity {
                eid: eid.clone(),
                labels,
                props,
            },
            name: Some(name),
            parent,
            children: RefCell::new(None),
        });
        drop(nodes);
        self.by_eid.borrow_mut().insert(eid, id);
        Some(id)
    }

    /// One node's relationships, outgoing or incoming, as
    /// `(type, interned target)` pairs.
    fn edges(&self, node: NodeId, incoming: bool) -> Vec<(String, NodeId)> {
        if let Some(cached) = self.edge_cache.borrow().get(&(node, incoming)) {
            return cached.clone();
        }
        let eid = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { eid, .. } => eid.clone(),
            _ => return Vec::new(),
        };
        let arrow = if incoming { "<-[r]-" } else { "-[r]->" };
        let stmt = format!(
            "MATCH (n) WHERE elementId(n) = $eid MATCH (n){arrow}(m) \
             RETURN type(r), properties(r), {} ORDER BY type(r), id(m)",
            Self::NODE_ROW
        );
        let Some(rows) = quarb::fetched_opt(
            || self.client.cypher(&stmt, serde_json::json!({ "eid": eid })),
            || format!("neo4j: reading the relationships of {eid}"),
        ) else {
            return Vec::new();
        };
        let out: Vec<(String, NodeId)> = rows
            .iter()
            .filter_map(|row| {
                let label = row.first()?.as_str()?.to_string();
                let other = self.intern(&row[2..])?;
                let (source, target) = if incoming {
                    (other, node)
                } else {
                    (node, other)
                };
                let props: Vec<(String, Value)> = row
                    .get(1)
                    .and_then(|v| v.as_object())
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), cell_value(v))).collect())
                    .unwrap_or_default();
                self.edge_props
                    .borrow_mut()
                    .entry((source, label.clone(), target))
                    .or_insert(props);
                Some((label, other))
            })
            .collect();
        self.edge_cache
            .borrow_mut()
            .insert((node, incoming), out.clone());
        out
    }

    /// The relationships of many nodes in one statement per 500,
    /// into the edge cache — the step that follows reads them
    /// without a round trip per node.
    fn prefetch_edges(&self, nodes: &[NodeId], incoming: bool) {
        let mut wanted: Vec<(NodeId, String)> = Vec::new();
        {
            let cache = self.edge_cache.borrow();
            let all = self.nodes.borrow();
            for &n in nodes {
                if cache.contains_key(&(n, incoming)) {
                    continue;
                }
                if let Kind::Entity { eid, .. } = &all[n.0 as usize].kind {
                    wanted.push((n, eid.clone()));
                }
            }
        }
        if wanted.len() < 2 {
            return;
        }
        let arrow = if incoming { "<-[r]-" } else { "-[r]->" };
        let stmt = format!(
            "MATCH (n) WHERE elementId(n) IN $eids MATCH (n){arrow}(m) \
             RETURN elementId(n), type(r), properties(r), {} \
             ORDER BY elementId(n), type(r), id(m)",
            Self::NODE_ROW
        );
        for chunk in wanted.chunks(500) {
            let eids: Vec<&str> = chunk.iter().map(|(_, e)| e.as_str()).collect();
            let Some(rows) = quarb::fetched_opt(
                || {
                    self.client
                        .cypher(&stmt, serde_json::json!({ "eids": eids }))
                },
                || "neo4j: reading the relationships of a step".to_string(),
            ) else {
                return;
            };
            let by_node: HashMap<&str, NodeId> =
                chunk.iter().map(|(n, e)| (e.as_str(), *n)).collect();
            let mut found: HashMap<NodeId, Vec<(String, NodeId)>> = HashMap::new();
            for row in &rows {
                let (Some(src), Some(label)) = (
                    row.first().and_then(|v| v.as_str()),
                    row.get(1).and_then(|v| v.as_str()),
                ) else {
                    continue;
                };
                let Some(&node) = by_node.get(src) else {
                    continue;
                };
                let Some(other) = self.intern(&row[3..]) else {
                    continue;
                };
                let (source, target) = if incoming {
                    (other, node)
                } else {
                    (node, other)
                };
                let props: Vec<(String, Value)> = row
                    .get(2)
                    .and_then(|v| v.as_object())
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), cell_value(v))).collect())
                    .unwrap_or_default();
                self.edge_props
                    .borrow_mut()
                    .entry((source, label.to_string(), target))
                    .or_insert(props);
                found
                    .entry(node)
                    .or_default()
                    .push((label.to_string(), other));
            }
            let mut cache = self.edge_cache.borrow_mut();
            for (n, _) in chunk {
                cache.insert((*n, incoming), found.remove(n).unwrap_or_default());
            }
        }
    }
}

impl ArborAdapter for Neo4jAdapter {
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
            let props: Vec<String> = self.key.iter().map(|k| format!("m.{}", bt(k))).collect();
            format!("coalesce({}, toString(id(m)))", props.join(", "))
        };
        let stmt = format!(
            "MATCH (m:{}) RETURN {} ORDER BY {order}",
            bt(&label),
            Self::NODE_ROW
        );
        // A failed listing is refused and left uncached, so a
        // later query reads again instead of meeting an empty label.
        let rows = match self.client.cypher(&stmt, serde_json::json!({})) {
            Ok(rows) => rows,
            Err(e) => {
                quarb::record_refusal(format!("neo4j: listing label {label}: {e}"));
                return Vec::new();
            }
        };
        let ids: Vec<NodeId> = rows.iter().filter_map(|row| self.intern(row)).collect();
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

    /// A graph node's whole `elementId`, the store's own id (the
    /// user's ruling of 2026-12-16, IM33: a store may give a deleted
    /// node's id to another, so it is read with the instant), as one
    /// step ([`identifier`]).
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let dpid = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { eid, .. } => Some(identifier(eid)),
            _ => None,
        };
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    /// An entity's traits are its labels (all of them, so
    /// `<Employee>` filters work from any path); a label node is a
    /// `<label>`.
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

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["out-degree"]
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
            (Kind::Root, "rel-types") => Some(Value::list(
                self.rel_types
                    .iter()
                    .map(|t| Value::Str(t.clone()))
                    .collect(),
            )),
            (Kind::Label { index }, "n-rows") => {
                let stmt = format!("MATCH (m:{}) RETURN count(m)", bt(&self.labels[*index]));
                let rows = quarb::fetched_opt(
                    || self.client.cypher(&stmt, serde_json::json!({})),
                    || format!("neo4j: counting label {}", self.labels[*index]),
                )?;
                rows.first()?.first().map(cell_value)
            }
            (Kind::Label { .. }, "loaded") => Some(Value::Bool(
                nodes[node.0 as usize].children.borrow().is_some(),
            )),
            (Kind::Entity { eid, .. }, "element-id") => Some(Value::Str(eid.clone())),
            (Kind::Entity { labels, .. }, "labels") => Some(Value::list(
                labels.iter().map(|l| Value::Str(l.clone())).collect(),
            )),
            (Kind::Entity { labels, .. }, "label") => labels.first().map(|l| Value::Str(l.clone())),
            (Kind::Entity { eid, .. }, "out-degree" | "in-degree") => {
                let arrow = if key == "out-degree" { "-->" } else { "<--" };
                let stmt =
                    format!("MATCH (n) WHERE elementId(n) = $eid RETURN COUNT {{ (n){arrow}() }}");
                let eid = eid.clone();
                drop(nodes);
                let rows = quarb::fetched_opt(
                    || self.client.cypher(&stmt, serde_json::json!({ "eid": eid })),
                    || "neo4j: counting relationships".to_string(),
                )?;
                rows.first()?.first().map(cell_value)
            }
            _ => None,
        }
    }

    /// Outgoing relationships as `(type, target)` crosslinks.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.edges(node, false)
    }

    /// Incoming relationships as `(type, source)` crosslinks.
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.edges(node, true)
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        self.prefetch_edges(nodes, matches!(dir, quarb::LinkDir::In));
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

    /// Hint-form resolution: `::boss_id-->Person` matches the
    /// property's value against the target label's `?key=` property
    /// (or, without one, the internal id).
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let label = hint?;
        let value = self.property(node, property)?;
        let (cond, param) = match self.key.first() {
            Some(k) => (format!("m.{} = $v", bt(k)), value_to_json(&value)),
            None => (
                "id(m) = toInteger($v)".to_string(),
                Json::String(value.to_string()),
            ),
        };
        let stmt = format!(
            "MATCH (m:{}) WHERE {cond} RETURN {} LIMIT 1",
            bt(label),
            Self::NODE_ROW
        );
        let rows = quarb::fetched_opt(
            || self.client.cypher(&stmt, serde_json::json!({ "v": param })),
            || format!("neo4j: resolving into label {label}"),
        )?;
        self.intern(rows.first()?)
    }

    /// `$-::prop` — a relationship's own property. Served from the
    /// cache the edge fetch filled; a cold read (an edge never
    /// listed this session) asks the server directly.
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
        let (s_eid, t_eid) = {
            let nodes = self.nodes.borrow();
            let eid_of = |n: NodeId| match &nodes[n.0 as usize].kind {
                Kind::Entity { eid, .. } => Some(eid.clone()),
                _ => None,
            };
            (eid_of(source)?, eid_of(target)?)
        };
        let stmt = format!(
            "MATCH (a)-[r:{}]->(b) WHERE elementId(a) = $s AND elementId(b) = $t \
             RETURN properties(r) LIMIT 1",
            bt(label)
        );
        let rows = quarb::fetched_opt(
            || {
                self.client
                    .cypher(&stmt, serde_json::json!({ "s": s_eid, "t": t_eid }))
            },
            || format!("neo4j: reading the properties of a {label} relationship"),
        )?;
        let props: Vec<(String, Value)> = rows
            .first()?
            .first()?
            .as_object()?
            .iter()
            .map(|(k, v)| (k.clone(), cell_value(v)))
            .collect();
        let out = props
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone());
        self.edge_props
            .borrow_mut()
            .insert((source, label.to_string(), target), props);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_forms() {
        let t = parse_target("neo4j://localhost").unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.database.as_str()),
            ("localhost", 7474, "neo4j")
        );
        assert_eq!(t.user, None);
        assert_eq!(t.key, None);

        let t = parse_target("neo4j://ada:pw@db.example:7475/movies?key=id").unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.database.as_str()),
            ("db.example", 7475, "movies")
        );
        assert_eq!(t.user.as_deref(), Some("ada"));
        assert_eq!(t.pass.as_deref(), Some("pw"));
        assert_eq!(t.key.as_deref(), Some("id"));

        // trailing slash → default database
        let t = parse_target("neo4j://localhost/").unwrap();
        assert_eq!(t.database, "neo4j");

        assert!(parse_target("bolt://localhost").is_err());
        assert!(parse_target("neo4j://").is_err());
        assert!(parse_target("neo4j://host:port").is_err());

        // `+s`: TLS, on Neo4j's HTTPS port unless one is given
        let t = parse_target("neo4j+s://ada:pw@db.example/movies").unwrap();
        assert!(t.tls);
        assert_eq!(t.port, 7473);
        assert!(!parse_target("neo4j://localhost").unwrap().tls);
        // a refused target is quoted without its password
        let err = parse_target("neo4j://ada:secret@host:port")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("ada:***@host") && !err.contains("secret"),
            "{err}"
        );
    }

    #[test]
    fn cell_values() {
        assert_eq!(cell_value(&serde_json::json!(42)), Value::Int(42));
        assert_eq!(cell_value(&serde_json::json!(1.5)), Value::Float(1.5));
        assert_eq!(cell_value(&serde_json::json!(true)), Value::Bool(true));
        assert_eq!(
            cell_value(&serde_json::json!("x")),
            Value::Str("x".to_string())
        );
        assert_eq!(cell_value(&serde_json::json!(null)), Value::Null);
        assert_eq!(
            cell_value(&serde_json::json!([1, 2])),
            Value::list(vec![Value::Int(1), Value::Int(2)])
        );
        // maps take the text posture
        assert_eq!(
            cell_value(&serde_json::json!({"a": 1})),
            Value::Str("{\"a\":1}".to_string())
        );
    }

    #[test]
    fn value_params_preserve_type() {
        // A `?key=` reference must send its value under the source
        // type, not stringified: an integer boss_id has to reach the
        // server as JSON `42`, so `m.id = $v` matches an integer key.
        assert_eq!(value_to_json(&Value::Int(42)), serde_json::json!(42));
        assert!(value_to_json(&Value::Int(42)).is_number());
        assert_eq!(value_to_json(&Value::Float(1.5)), serde_json::json!(1.5));
        assert_eq!(value_to_json(&Value::Bool(true)), serde_json::json!(true));
        assert_eq!(
            value_to_json(&Value::Str("ada".to_string())),
            serde_json::json!("ada")
        );
        assert_eq!(value_to_json(&Value::Null), serde_json::json!(null));
    }

    #[test]
    fn helpers() {
        assert_eq!(short_id("4:abc-def:42"), "42");
        assert_eq!(short_id("plain"), "plain");
        // an element id is one step of the identifier, in quotes for
        // its colons
        assert_eq!(identifier("4:abc:12"), r#""4:abc:12""#);
        assert_eq!(identifier("12"), "12");
        assert_eq!(bt("Person"), "`Person`");
        assert_eq!(bt("od`d"), "`od``d`");
        assert_eq!(base64(b"neo4j:secret"), "bmVvNGo6c2VjcmV0");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }
}
