//! Apache AGE adapter for the Quarb query engine.
//!
//! AGE puts an openCypher property graph *inside PostgreSQL* —
//! the graph lives in your relational database, one extension
//! away. The adapter maps it exactly as the Neo4j adapter maps
//! its graph: the root holds one child per **vertex label** (the
//! tables), a label holds its vertices, and **edge labels become
//! typed crosslinks** — `->LIVES_IN` outgoing, `<-LIVES_IN`
//! incoming, `->*` any — with edge properties answering the `$-`
//! accessor.
//!
//! `?key=PROP[,PROP…]` names vertices by a property (first
//! present wins); without it a vertex is named by its graph id.
//! Loading is catalog-eager, rows-lazy; only read statements are
//! ever sent.
//!
//! **Transport**: the ordinary PostgreSQL wire (tokio-postgres,
//! text protocol — agtype values arrive in their text form and
//! are parsed here). Each connection runs `LOAD 'age'` and sets
//! the `ag_catalog` search path.
//!
//! **Target**:
//! `age://[USER[:PASS]@]HOST[:PORT]/DB/GRAPH[?key=PROP]` — the
//! user defaults to `postgres`, the port to 5432; a password may
//! also come from `QUARB_AGE_PASS` or `PGPASSWORD`. `sslmode` and
//! `sslrootcert` are among the options, as the PostgreSQL adapter
//! takes them ([`quarb_postgres::tls`]).

use quarb::{ArborAdapter, NodeId, Value};
use quarb_cypher::{bt, literal as cypher_literal};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading an AGE graph.
#[derive(Debug, thiserror::Error)]
pub enum AgeError {
    #[error("age: {0}")]
    Api(String),
    #[error("age target: {0} (expected age://[USER[:PASS]@]HOST[:PORT]/DB/GRAPH[?key=PROP])")]
    Target(quarb::target::Quoted),
}

fn api<E: std::fmt::Display>(e: E) -> AgeError {
    AgeError::Api(e.to_string())
}

/// A client error in the server's own words. For an error the server
/// sent, the client displays the two words "db error" and keeps the
/// sentence behind them: a refused statement read "age: listing
/// label Person: age: db error", with nothing of what PostgreSQL
/// said (lang's finding of 2026-11-29, on AGE 1.8.0).
fn server(e: tokio_postgres::Error) -> AgeError {
    AgeError::Api(quarb_postgres::tls::sentence(&e))
}

/// The order a label's vertices are listed in: by the key's first
/// property that is there, else by the vertex's id, as a text. The
/// id stood bare beside the properties, `coalesce(m.name, id(m))`,
/// and AGE 1.8.0 refuses that mix ("cannot cast agtype string to
/// type graphid"), so every query over a keyed graph was refused
/// there.
fn listing_order(key: &[String]) -> String {
    if key.is_empty() {
        return "id(m)".to_string();
    }
    let props: Vec<String> = key.iter().map(|k| format!("m.{}", bt(k))).collect();
    format!("coalesce({}, toString(id(m)))", props.join(", "))
}

/// A parsed `age://` target.
#[derive(Debug, PartialEq)]
struct Target {
    host: String,
    port: u16,
    database: String,
    graph: String,
    user: String,
    pass: Option<String>,
    key: Option<String>,
    tls: quarb_postgres::tls::Options,
}

fn parse_target(target: &str) -> Result<Target, AgeError> {
    let bad = || AgeError::Target(quarb::target::Quoted::of(target));
    let rest = target.strip_prefix("age://").ok_or_else(bad)?;
    // (the options open after the userinfo: a `?` in a password
    // is the password's)
    let (rest, query) = quarb::target::address_and_options(rest);
    // an option the scheme does not take is refused, naming the
    // ones it takes (ruling 2026-11-29, decision 10): it was read
    // as absent, a misspelt option with it
    if let Some(why) = quarb::target::unknown_option(query, &["key", "sslmode", "sslrootcert"]) {
        return Err(AgeError::Target(quarb::target::Quoted::of(&why)));
    }
    // (the login as every adapter parts one,
    // `quarb::target::userinfo_of`: cut at the last `@` of the
    // address, an `@` in a path took the host for a password's
    // tail, and the switch that keeps a run on this machine read
    // another host than the one connected to)
    let (creds, rest) = quarb::target::userinfo_of(rest);
    let (user, pass) = match creds {
        Some(c) => match c.split_once(':') {
            Some((u, p)) => (u.to_string(), Some(p.to_string())),
            None => (c.to_string(), None),
        },
        None => ("postgres".to_string(), None),
    };
    let mut parts = rest.splitn(3, '/');
    let hostport = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let database = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let graph = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
        None => (hostport.to_string(), 5432),
    };
    let option = |name: &str| {
        query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
        })
    };
    let key = option("key").map(str::to_string);
    let tls = quarb_postgres::tls::Options::read(
        option("sslmode"),
        option("sslrootcert")
            .map(quarb_postgres::tls::percent_decoded)
            .as_deref(),
    )
    .map_err(|why| AgeError::Target(quarb::target::Quoted::of(&why)))?;
    let pass = pass
        .or_else(|| {
            std::env::var("QUARB_AGE_PASS")
                .ok()
                .filter(|p| !p.is_empty())
        })
        .or_else(|| std::env::var("PGPASSWORD").ok().filter(|p| !p.is_empty()));
    Ok(Target {
        host,
        port,
        database: database.to_string(),
        graph: graph.to_string(),
        user,
        pass,
        key,
        tls,
    })
}

/// Strip an agtype annotation suffix (`::vertex`, `::edge`,
/// `::numeric`, …) and parse the remaining JSON.
fn agtype_json(text: &str) -> Option<Json> {
    let t = text.trim();
    let t = match t.rfind("::") {
        Some(i)
            if t[i + 2..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            &t[..i]
        }
        _ => t,
    };
    serde_json::from_str(t).ok()
}

/// A JSON property value as a Quarb value.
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

fn cypher_sql(graph: &str, stmt: &str, as_list: &str) -> String {
    let mut tag = String::from("$quarb$");
    let mut n = 0u32;
    while stmt.contains(&tag) {
        n += 1;
        tag = format!("$quarb{n}$");
    }
    format!(
        "SELECT * FROM ag_catalog.cypher('{}', {tag}{stmt}{tag}) AS ({as_list})",
        graph.replace('\'', "''").replace('\\', "\\\\"),
    )
}

enum Kind {
    Root,
    Label {
        index: usize,
    },
    /// A vertex: its graph id, label, and decoded properties.
    Entity {
        gid: i64,
        label: String,
        props: Vec<(String, Value)>,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// An AGE graph, exposed as an arbor.
pub struct AgeAdapter {
    rt: tokio::runtime::Runtime,
    client: tokio_postgres::Client,
    graph: String,
    key: Vec<String>,
    labels: Vec<String>,
    edge_labels: Vec<String>,
    nodes: RefCell<Vec<Node>>,
    by_gid: RefCell<HashMap<i64, NodeId>>,
    edge_props: RefCell<HashMap<(NodeId, String, NodeId), Vec<(String, Value)>>>,
    /// A node's relationships once read, per direction.
    edge_cache: quarb_cypher::EdgeCache,
}

impl AgeAdapter {
    /// Connect to `age://…`; the label catalog doubles as the
    /// probe.
    pub fn connect(target: &str) -> Result<Self, AgeError> {
        let t = parse_target(target)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(api)?;
        let mut config = tokio_postgres::Config::new();
        config
            .host(&t.host)
            .port(t.port)
            .dbname(&t.database)
            .user(&t.user);
        if let Some(p) = &t.pass {
            config.password(p);
        }
        let client = rt.block_on(async {
            let client = quarb_postgres::tls::connect(&config, &t.tls)
                .await
                .map_err(|e| match e {
                    quarb_postgres::tls::ConnectError::Server(e) => server(e),
                    quarb_postgres::tls::ConnectError::Options(why) => AgeError::Api(why),
                })?;
            client
                .batch_execute("LOAD 'age'; SET search_path = ag_catalog, \"$user\", public;")
                .await
                .map_err(server)?;
            Ok::<_, AgeError>(client)
        })?;
        let adapter = AgeAdapter {
            edge_cache: Default::default(),
            rt,
            client,
            graph: t.graph.clone(),
            key: t
                .key
                .map(|k| k.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
            labels: Vec::new(),
            edge_labels: Vec::new(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            by_gid: RefCell::new(HashMap::new()),
            edge_props: RefCell::new(HashMap::new()),
        };
        // The label catalog (internal `_…` labels hidden).
        let sql = format!(
            "SELECT name, kind FROM ag_catalog.ag_label WHERE graph = \
             (SELECT graphid FROM ag_catalog.ag_graph WHERE name = '{}') \
             AND name NOT LIKE '\\_%' ORDER BY name",
            t.graph.replace('\'', "''")
        );
        let rows = adapter.simple(&sql)?;
        let mut labels = Vec::new();
        let mut edge_labels = Vec::new();
        for r in &rows {
            match (r.first().map(String::as_str), r.get(1).map(String::as_str)) {
                (Some(n), Some("v")) => labels.push(n.to_string()),
                (Some(n), Some("e")) => edge_labels.push(n.to_string()),
                _ => {}
            }
        }
        if labels.is_empty() && edge_labels.is_empty() && rows.is_empty() {
            // Distinguish "empty graph" from "no such graph".
            let probe = adapter.simple(&format!(
                "SELECT 1 FROM ag_catalog.ag_graph WHERE name = '{}'",
                t.graph.replace('\'', "''")
            ))?;
            if probe.is_empty() {
                return Err(AgeError::Api(format!("no graph named '{}'", t.graph)));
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
        adapter.edge_labels = edge_labels;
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

    /// Run SQL over the text protocol; rows come back as strings.
    fn simple(&self, sql: &str) -> Result<Vec<Vec<String>>, AgeError> {
        let messages = self
            .rt
            .block_on(self.client.simple_query(sql))
            .map_err(server)?;
        Ok(messages
            .into_iter()
            .filter_map(|m| match m {
                tokio_postgres::SimpleQueryMessage::Row(r) => Some(
                    (0..r.len())
                        .map(|i| r.get(i).unwrap_or_default().to_string())
                        .collect(),
                ),
                _ => None,
            })
            .collect())
    }

    /// Run a Cypher statement through `cypher()`, `cols` agtype
    /// columns per row.
    fn cypher(&self, stmt: &str, cols: usize) -> Result<Vec<Vec<String>>, AgeError> {
        let as_list: Vec<String> = (0..cols).map(|i| format!("c{i} agtype")).collect();
        self.simple(&cypher_sql(&self.graph, stmt, &as_list.join(", ")))
    }

    /// Intern one vertex from its agtype JSON.
    fn intern(&self, j: &Json) -> Option<NodeId> {
        let gid = j.pointer("/id")?.as_i64()?;
        if let Some(&id) = self.by_gid.borrow().get(&gid) {
            return Some(id);
        }
        let label = j.pointer("/label")?.as_str()?.to_string();
        let props: Vec<(String, Value)> = j
            .pointer("/properties")
            .and_then(|p| p.as_object())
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
            .unwrap_or_else(|| gid.to_string());
        let parent = self
            .labels
            .iter()
            .position(|l| l == &label)
            .map(|i| NodeId(i as u64 + 1));
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: Kind::Entity { gid, label, props },
            name: Some(name),
            parent,
            children: RefCell::new(None),
        });
        drop(nodes);
        self.by_gid.borrow_mut().insert(gid, id);
        Some(id)
    }

    /// One vertex's edges, outgoing or incoming.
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
        let arrow = if incoming { "<-[r]-" } else { "-[r]->" };
        let stmt = format!("MATCH (n){arrow}(m) WHERE id(n) = {gid} RETURN r, m ORDER BY id(r)");
        let rows = quarb::fetched_opt(
            || self.cypher(&stmt, 2),
            || format!("age: reading the edges of vertex {gid}"),
        )?;
        let out = rows
            .iter()
            .filter_map(|row| {
                let edge = agtype_json(row.first()?)?;
                let vert = agtype_json(row.get(1)?)?;
                let label = edge.pointer("/label")?.as_str()?.to_string();
                let other = self.intern(&vert)?;
                let (source, target) = if incoming {
                    (other, node)
                } else {
                    (node, other)
                };
                let props: Vec<(String, Value)> = edge
                    .pointer("/properties")
                    .and_then(|p| p.as_object())
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), cell_value(v))).collect())
                    .unwrap_or_default();
                self.edge_props
                    .borrow_mut()
                    .entry((source, label.clone(), target))
                    .or_insert(props);
                Some((label, other))
            })
            .collect();
        Some(out)
    }
}

impl ArborAdapter for AgeAdapter {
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
        let order = listing_order(&self.key);
        let stmt = format!("MATCH (m:{}) RETURN m ORDER BY {order}", bt(&label));
        // A failed listing is refused and left uncached.
        let rows = match self.cypher(&stmt, 1) {
            Ok(rows) => rows,
            Err(e) => {
                quarb::record_refusal(format!("age: listing label {label}: {e}"));
                return Vec::new();
            }
        };
        let ids: Vec<NodeId> = rows
            .iter()
            .filter_map(|row| self.intern(&agtype_json(row.first()?)?))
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

    /// The labels are a set under their names. A label's vertices are
    /// a set under the value of a `?key=` property where the mount
    /// names one, a name that belongs to the datum. With no key a
    /// vertex is named by the store's own id of it, which is the
    /// store's handle and no datum, "which another load of the same
    /// data would give otherwise": the vertices bear no name and stand
    /// by their digests (spec: Digests, "The chain and the nesting").
    /// Under a key, a vertex that has none of the key's properties is
    /// named by the store's id all the same, and says so
    /// ([`quarb::adapter::NAME_IS_HANDLE`], in `metadata`): its line
    /// bears no name among the lines of the vertices that the key
    /// names.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        use quarb::adapter::ChildrenStand;
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => Some(ChildrenStand::Members),
            Kind::Label { .. } if self.key.is_empty() => Some(ChildrenStand::Unordered),
            Kind::Label { .. } => Some(ChildrenStand::Members),
            _ => None,
        }
    }

    /// A vertex's graph id, the store's own id (the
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
            Kind::Entity { label, .. } => std::iter::once("node".to_string())
                .chain(std::iter::once(label.clone()).filter(|l| l != "node"))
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
            (Kind::Root, "rel-types") => Some(Value::list(
                self.edge_labels
                    .iter()
                    .map(|l| Value::Str(l.clone()))
                    .collect(),
            )),
            (Kind::Label { index }, "n-rows") => {
                let stmt = format!("MATCH (m:{}) RETURN count(m)", bt(&self.labels[*index]));
                drop(nodes);
                let rows = quarb::fetched_opt(
                    || self.cypher(&stmt, 1),
                    || "age: counting a label".to_string(),
                )?;
                agtype_json(rows.first()?.first()?).map(|j| cell_value(&j))
            }
            (Kind::Entity { gid, .. }, "id") => Some(Value::Int(*gid)),
            (Kind::Entity { label, .. }, "label") => Some(Value::Str(label.clone())),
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

    /// Hint-form resolution: `::city-->City` matches the property's
    /// value against the target label's `?key=` property (or the
    /// graph id without one).
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let label = hint?;
        let value = self.property(node, property)?;
        let cond = match self.key.first() {
            Some(k) => format!("m.{} = {}", bt(k), cypher_literal(&value)),
            None => format!("id(m) = {}", cypher_literal(&value)),
        };
        let stmt = format!("MATCH (m:{}) WHERE {cond} RETURN m LIMIT 1", bt(&label));
        let rows = quarb::fetched_opt(
            || self.cypher(&stmt, 1),
            || format!("age: resolving into label {label}"),
        )?;
        self.intern(&agtype_json(rows.first()?.first()?)?)
    }

    /// `$-::prop` — an edge's own property, from the cache the edge
    /// fetch filled; a cold read refetches the source's edges.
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
    fn a_keyed_listing_orders_by_the_key_and_then_the_id_as_a_text() {
        assert_eq!(listing_order(&[]), "id(m)");
        assert_eq!(
            listing_order(&["name".to_string()]),
            "coalesce(m.`name`, toString(id(m)))"
        );
        assert_eq!(
            listing_order(&["name".to_string(), "code".to_string()]),
            "coalesce(m.`name`, m.`code`, toString(id(m)))"
        );
    }

    #[test]
    fn target_forms() {
        let t = parse_target("age://localhost/postgres/office").unwrap();
        assert_eq!(
            (
                t.host.as_str(),
                t.port,
                t.database.as_str(),
                t.graph.as_str()
            ),
            ("localhost", 5432, "postgres", "office")
        );
        assert_eq!(t.user, "postgres");

        let t = parse_target("age://ada:pw@db:15432/app/social?key=name").unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.user.as_str(), t.pass.as_deref()),
            ("db", 15432, "ada", Some("pw"))
        );
        assert_eq!(t.key.as_deref(), Some("name"));

        assert!(parse_target("age://localhost/onlydb").is_err());
        assert!(parse_target("postgres://x/y/z").is_err());
    }

    #[test]
    fn agtype_parsing() {
        let v =
            agtype_json(r#"{"id": 42, "label": "City", "properties": {"name": "Oslo"}}::vertex"#)
                .unwrap();
        assert_eq!(v.pointer("/properties/name").unwrap(), "Oslo");
        assert_eq!(agtype_json("3").unwrap(), serde_json::json!(3));
        assert_eq!(agtype_json("1.5::numeric").unwrap(), serde_json::json!(1.5));
        // a `::` inside a string is not an annotation
        assert_eq!(agtype_json(r#""a::b""#).unwrap(), serde_json::json!("a::b"));
    }

    #[test]
    fn the_dollar_quote_cannot_be_closed_from_inside() {
        let sql = cypher_sql("g", "MATCH (n) RETURN n", "c0 agtype");
        assert!(sql.contains("$quarb$MATCH (n) RETURN n$quarb$"), "{sql}");
        // a statement that carries the tag (a stored value, a name)
        // gets another, and only the cypher() call runs
        let hostile = "MATCH (n {name: '$quarb$) AS (c0 agtype); DROP TABLE x; --'}) RETURN n";
        let sql = cypher_sql("g", hostile, "c0 agtype");
        assert!(sql.contains("$quarb1$MATCH"), "{sql}");
        assert!(sql.ends_with("$quarb1$) AS (c0 agtype)"), "{sql}");
        assert_eq!(sql.matches("$quarb1$").count(), 2);
        // a tag of any order
        let sql = cypher_sql("g", "$quarb$ $quarb1$ $quarb2$", "c0 agtype");
        assert!(
            sql.contains("$quarb3$$quarb$ $quarb1$ $quarb2$$quarb3$"),
            "{sql}"
        );
        // the graph name is a plain SQL string
        assert!(cypher_sql("o'g", "RETURN 1", "c0 agtype").contains("cypher('o''g'"));
    }

    #[test]
    fn literals_escape() {
        assert_eq!(cypher_literal(&Value::Int(7)), "7");
        assert_eq!(cypher_literal(&Value::Str("O'Slo".into())), r"'O\'Slo'");
    }
}
