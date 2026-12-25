//! Google Cloud Datastore (Firestore in Datastore mode) adapter
//! for the Quarb query engine.
//!
//! Datastore is kinds and entities — the closest of the document
//! stores to a relational shape: `/tracks/mars::title`, kinds as
//! the root's children, entities named by their key (name or
//! numeric id). Entity properties are typed values; `keyValue`
//! properties are *native references*, so `-->` needs neither a
//! schema nor a refs file: `::album-->::title` follows the key,
//! and `->` enumerates every key property as a labeled edge.
//!
//! Loading is lazy: the kind list comes from a `__kind__` query,
//! a kind's entities from a `runQuery` (cursor-paginated), one
//! kind on first touch, cached. Reads bill per entity — the lazy
//! model is the cost model. Read-only.
//!
//! **Auth and target**: `datastore://PROJECT[/DATABASE][?account=EMAIL]`
//! (omit the database for `(default)`). Token from
//! `QUARB_GCP_TOKEN`, else `gcloud auth print-access-token
//! [account]`. Named databases route via `x-goog-request-params`;
//! the adapter sends it always.

use quarb::{ArborAdapter, NodeId, Value};
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading a database.
#[derive(Debug, thiserror::Error)]
pub enum DatastoreError {
    #[error("datastore: {0}")]
    Api(String),
    #[error("datastore target: {0} (expected datastore://PROJECT[/DATABASE][?account=EMAIL])")]
    Target(quarb::target::Quoted),
}

fn gcp_token(account: Option<&str>) -> Result<String, String> {
    if let Ok(t) = std::env::var("QUARB_GCP_TOKEN")
        && !t.trim().is_empty()
    {
        return Ok(t.trim().to_string());
    }
    // under the offline switch gcloud is not run for a token
    quarb_http::check_tool(
        "gcloud",
        None,
        Some("QUARB_GCP_TOKEN holds a token to send"),
    )?;
    let mut cmd = std::process::Command::new("gcloud");
    cmd.args(["auth", "print-access-token"]);
    if let Some(a) = account {
        cmd.arg(a);
    }
    let out = cmd.output().map_err(|e| format!("running gcloud: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "gcloud auth print-access-token failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A decoded property value.
#[derive(Clone)]
enum Prop {
    Scalar(Value),
    /// A key reference: `(kind, name-or-id)`.
    Key(String, String),
    Array(Vec<Prop>),
    /// A nested entity's properties.
    Entity(Vec<(String, Prop)>),
}

fn decode_key(k: &Json) -> Option<(String, String)> {
    let path = k.pointer("/path")?.as_array()?;
    let last = path.last()?;
    let kind = last.pointer("/kind")?.as_str()?.to_string();
    let ident = |e: &Json| -> Option<String> {
        e.pointer("/name")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| {
                e.pointer("/id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
    };
    // A root entity is identified by its own name/id; an entity
    // with ancestors is identified by its whole path, so two
    // entities sharing kind+name under different ancestors keep
    // distinct identities (and their key references still resolve,
    // since a `keyValue` carries the referent's full path too).
    let key = if path.len() == 1 {
        ident(last)?
    } else {
        let mut parts = Vec::with_capacity(path.len());
        for e in path {
            let ekind = e.pointer("/kind").and_then(|v| v.as_str())?;
            let eid = ident(e)?;
            parts.push(format!("{ekind}:{eid}"));
        }
        parts.join("/")
    };
    Some((kind, key))
}

/// A timestamp of the store, RFC 3339, as an instant (the user's
/// ruling of 2026-12-05, AS101: as MongoDB's dates and the log
/// adapters' timestamps are; the cell was the text of it, so it
/// compared as a text and no date arithmetic read it). A text that
/// does not read as one stays a text.
fn timestamp(s: &str) -> Value {
    match quarb::temporal::parse_iso(s) {
        Some((secs, nanos, offset_min)) => Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        },
        None => Value::Str(s.to_string()),
    }
}

fn decode(v: &Json) -> Prop {
    let get = |k: &str| v.pointer(&format!("/{k}"));
    if let Some(s) = get("stringValue").and_then(|v| v.as_str()) {
        return Prop::Scalar(Value::Str(s.to_string()));
    }
    if let Some(s) = get("integerValue").and_then(|v| v.as_str()) {
        return Prop::Scalar(s.parse().map(Value::Int).unwrap_or(Value::Null));
    }
    if let Some(f) = get("doubleValue").and_then(|v| v.as_f64()) {
        return Prop::Scalar(Value::Float(f));
    }
    if let Some(b) = get("booleanValue").and_then(|v| v.as_bool()) {
        return Prop::Scalar(Value::Bool(b));
    }
    if let Some(s) = get("timestampValue").and_then(|v| v.as_str()) {
        return Prop::Scalar(timestamp(s));
    }
    if let Some(k) = get("keyValue")
        && let Some((kind, name)) = decode_key(k)
    {
        return Prop::Key(kind, name);
    }
    if let Some(a) = get("arrayValue")
        .and_then(|v| v.pointer("/values"))
        .and_then(|v| v.as_array())
    {
        return Prop::Array(a.iter().map(decode).collect());
    }
    if let Some(e) = get("entityValue")
        .and_then(|v| v.pointer("/properties"))
        .and_then(|v| v.as_object())
    {
        return Prop::Entity(e.iter().map(|(k, v)| (k.clone(), decode(v))).collect());
    }
    Prop::Scalar(Value::Null)
}

#[allow(clippy::enum_variant_names)]
enum Kind {
    Root,
    KindDir { name: String },
    Entity { kind: String, key: String },
    Field { value: Prop },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A Datastore database, exposed as an arbor.
/// The service's address.
const ENDPOINT: &str = "https://datastore.googleapis.com";

pub struct DatastoreAdapter {
    project: String,
    database: String,
    token: String,
    /// The service's address: Google's, and in this crate's tests a
    /// listener on this machine.
    endpoint: String,
    nodes: RefCell<Vec<Node>>,
    /// (kind, key) → properties.
    #[allow(clippy::type_complexity)]
    entities: RefCell<HashMap<(String, String), Vec<(String, Prop)>>>,
    /// (kind, key) → node.
    entity_nodes: RefCell<HashMap<(String, String), NodeId>>,
    /// kind → its directory node.
    kind_nodes: RefCell<HashMap<String, NodeId>>,
}

impl DatastoreAdapter {
    /// Connect to `datastore://PROJECT[/DATABASE][?account=EMAIL]`.
    pub fn connect(target: &str) -> Result<Self, DatastoreError> {
        let rest = target
            .strip_prefix("datastore://")
            .ok_or_else(|| DatastoreError::Target(quarb::target::Quoted::of(target)))?;
        let (path, query) = match rest.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (rest, None),
        };
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(query, &["account"]) {
            return Err(DatastoreError::Target(quarb::target::Quoted::of(&why)));
        }
        let (project, database) = match path.split_once('/') {
            Some((p, d)) => (p, d.to_string()),
            None => (path, String::new()),
        };
        if project.is_empty() {
            return Err(DatastoreError::Target(quarb::target::Quoted::of(target)));
        }
        let account = query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix("account=").map(str::to_string))
        });
        let token = gcp_token(account.as_deref()).map_err(DatastoreError::Api)?;
        let adapter = DatastoreAdapter::at(ENDPOINT, project, database, token);
        adapter.kinds()?; // probe
        Ok(adapter)
    }

    /// The adapter over a database of the service at `endpoint`,
    /// nothing asked of it yet.
    fn at(endpoint: &str, project: &str, database: String, token: String) -> Self {
        DatastoreAdapter {
            project: project.to_string(),
            database,
            token,
            endpoint: endpoint.to_string(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            entities: RefCell::new(HashMap::new()),
            entity_nodes: RefCell::new(HashMap::new()),
            kind_nodes: RefCell::new(HashMap::new()),
        }
    }

    /// A human-readable locator: `/kind/key`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    /// The names from the root down as the source writes them,
    /// with no quotes: what `:::path` answers.
    fn name_path(&self, node: NodeId) -> String {
        let nodes = self.nodes.borrow();
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(name) = &nodes[n.0 as usize].name {
                parts.push(name.clone());
            }
            cur = nodes[n.0 as usize].parent;
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }

    fn run_query(&self, query: Json) -> Result<Json, DatastoreError> {
        let url = format!("{}/v1/projects/{}:runQuery", self.endpoint, self.project);
        let mut body = json!({"query": query});
        if !self.database.is_empty() {
            body["databaseId"] = json!(self.database);
        }
        let routing = format!("project_id={}&database_id={}", self.project, self.database);
        quarb_http::agent()
            .post(&url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("x-goog-request-params", &routing)
            .send_json(body)
            .map_err(|e| DatastoreError::Api(e.to_string()))?
            .into_json()
            .map_err(|e| DatastoreError::Api(format!("decoding response: {e}")))
    }

    /// The kind names, via a `__kind__` query.
    fn kinds(&self) -> Result<Vec<String>, DatastoreError> {
        let resp = self.run_query(json!({"kind": [{"name": "__kind__"}]}))?;
        if let Some(err) = resp.pointer("/error/message").and_then(|v| v.as_str()) {
            return Err(DatastoreError::Api(err.to_string()));
        }
        let mut out = Vec::new();
        if let Some(results) = resp
            .pointer("/batch/entityResults")
            .and_then(|v| v.as_array())
        {
            for r in results {
                if let Some((_, name)) = r.pointer("/entity/key").and_then(decode_key)
                    && !name.starts_with("__")
                {
                    out.push(name);
                }
            }
        }
        Ok(out)
    }

    fn push_node(&self, kind: Kind, name: Option<String>, parent: Option<NodeId>) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind,
            name,
            parent,
            children: RefCell::new(None),
        });
        id
    }

    /// A kind's entities via runQuery, following cursors. `None`
    /// where a query fails, the first or a later one: the listing is
    /// refused in words ([`quarb::fetched_opt`]: "a failed read never
    /// answers as an empty one"), and the caller returns before it
    /// caches. (A failed query ended the loop: the kind was empty, or
    /// cut where the failure fell, cached so, with no word said. The
    /// review of 2026-12-17.)
    fn list_entities(&self, parent: NodeId, kind: &str) -> Option<Vec<NodeId>> {
        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut q = json!({"kind": [{"name": kind}]});
            if let Some(c) = &cursor {
                q["startCursor"] = json!(c);
            }
            let resp = quarb::fetched_opt(
                || self.run_query(q),
                || format!("datastore: listing the entities of kind {kind}"),
            )?;
            let batch = resp.pointer("/batch");
            if let Some(results) = batch
                .and_then(|b| b.pointer("/entityResults"))
                .and_then(|v| v.as_array())
            {
                for r in results {
                    let Some(entity) = r.pointer("/entity") else {
                        continue;
                    };
                    let Some((k, key)) = entity.pointer("/key").and_then(decode_key) else {
                        continue;
                    };
                    let props: Vec<(String, Prop)> = entity
                        .pointer("/properties")
                        .and_then(|v| v.as_object())
                        .map(|m| m.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
                        .unwrap_or_default();
                    ids.push(self.intern_entity(k, key, props, parent));
                }
            }
            let more = batch
                .and_then(|b| b.pointer("/moreResults"))
                .and_then(|v| v.as_str())
                .unwrap_or("NO_MORE_RESULTS");
            if more != "NOT_FINISHED" {
                break;
            }
            cursor = batch
                .and_then(|b| b.pointer("/endCursor"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
        }
        Some(ids)
    }

    /// The node of the entity `(kind, key)`, made under `parent`
    /// with `props` where the entity is not known yet. A listing
    /// that fails at a later page is left unkept and read again by
    /// the next run, and an entity of its earlier pages keeps its
    /// node then. (Each reading made a node: the entity was two
    /// nodes, the one a reference had found and the one under the
    /// kind. The cloud review of 2026-12-18.)
    fn intern_entity(
        &self,
        kind: String,
        key: String,
        props: Vec<(String, Prop)>,
        parent: NodeId,
    ) -> NodeId {
        let at = (kind, key);
        if let Some(&id) = self.entity_nodes.borrow().get(&at) {
            return id;
        }
        self.entities.borrow_mut().insert(at.clone(), props);
        let id = self.push_node(
            Kind::Entity {
                kind: at.0.clone(),
                key: at.1.clone(),
            },
            Some(at.1.clone()),
            Some(parent),
        );
        self.entity_nodes.borrow_mut().insert(at, id);
        id
    }

    /// The node for `(kind, key)`, loading its kind if needed.
    fn entity_node(&self, kind: &str, key: &str) -> Option<NodeId> {
        let k = (kind.to_string(), key.to_string());
        if let Some(&id) = self.entity_nodes.borrow().get(&k) {
            return Some(id);
        }
        // Touch the kind's directory (loads all its entities).
        let dir = *self.kind_nodes.borrow().get(kind)?;
        self.children(dir);
        self.entity_nodes.borrow().get(&k).copied()
    }

    fn props_of(&self, node: NodeId) -> Option<Vec<(String, Prop)>> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Entity { kind, key } => self
                .entities
                .borrow()
                .get(&(kind.clone(), key.clone()))
                .cloned(),
            _ => None,
        }
    }
}

impl ArborAdapter for DatastoreAdapter {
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
            Root,
            KindDir(String),
            Entity,
            Field(Prop),
        }
        let plan = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => Plan::Root,
            Kind::KindDir { name } => Plan::KindDir(name.clone()),
            Kind::Entity { .. } => Plan::Entity,
            Kind::Field { value } => Plan::Field(value.clone()),
        };
        let ids = match plan {
            Plan::Root => {
                // (refused and left uncached: a listing of the kinds
                // that failed was a database with no kind in it)
                let Some(kinds) = quarb::fetched_opt(
                    || self.kinds(),
                    || "datastore: listing the kinds".to_string(),
                ) else {
                    return Vec::new();
                };
                kinds
                    .into_iter()
                    .map(|k| {
                        let id = self.push_node(
                            Kind::KindDir { name: k.clone() },
                            Some(k.clone()),
                            Some(node),
                        );
                        self.kind_nodes.borrow_mut().insert(k, id);
                        id
                    })
                    .collect()
            }
            Plan::KindDir(name) => match self.list_entities(node, &name) {
                Some(ids) => ids,
                None => return Vec::new(),
            },
            Plan::Entity => {
                let props = self.props_of(node).unwrap_or_default();
                props
                    .iter()
                    .map(|(k, v)| {
                        self.push_node(
                            Kind::Field { value: v.clone() },
                            Some(k.clone()),
                            Some(node),
                        )
                    })
                    .collect()
            }
            Plan::Field(value) => match value {
                Prop::Array(items) => items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        self.push_node(
                            Kind::Field { value: v.clone() },
                            Some(quarb::item_name(i)),
                            Some(node),
                        )
                    })
                    .collect(),
                Prop::Entity(entries) => entries
                    .iter()
                    .map(|(k, v)| {
                        self.push_node(
                            Kind::Field { value: v.clone() },
                            Some(k.clone()),
                            Some(node),
                        )
                    })
                    .collect(),
                _ => Vec::new(),
            },
        };
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(ids.clone());
        ids
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The kinds are a set under their names, a kind's entities a set
    /// under their keys, and an entity's properties a set under their
    /// names (spec: Digests, "The chain and the nesting"): the same
    /// data in the store and in a JSON file nests alike.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::KindDir { .. } | Kind::Entity { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
            _ => None,
        }
    }

    /// The entity the node is, or stands in: its kind and its key, an
    /// entity with ancestors by the whole key path, as the store
    /// identifies it. The project and the database are the mount's.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        let mut dpid = None;
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            dpid = match &n.kind {
                Kind::Entity { kind, key } => Some(format!(
                    "{}/{}",
                    quarb::step_name(kind),
                    quarb::step_name(key)
                )),
                _ => None,
            };
            if dpid.is_some() {
                break;
            }
            at = n.parent;
        }
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    /// `<kind>`, `<entity>`, `<key>`, `<list>`, or the scalar's JSON
    /// kind. An entity that is a property's value carries no trait: the
    /// container that holds its members under names is a node and
    /// nothing more, so its kind reads `node` and `<!*>` selects it
    /// (the user's ruling of 2026-12-22, AT9: "In quarb, arrays are
    /// @-prefixed, scalars are properties, and objects are nodes",
    /// which lang reads as of the container and of no format). It
    /// carried `map` until 0.80. An entity of a kind keeps `<entity>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let t = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => "database",
            Kind::KindDir { .. } => "kind",
            Kind::Entity { .. } => "entity",
            Kind::Field { value } => match value {
                Prop::Key(..) => "key",
                Prop::Array(_) => "list",
                Prop::Entity(_) => return Vec::new(),
                Prop::Scalar(Value::Str(_)) => "string",
                Prop::Scalar(Value::Int(_) | Value::Float(_)) => "number",
                Prop::Scalar(Value::Bool(_)) => "boolean",
                Prop::Scalar(Value::Instant { .. }) => "instant",
                Prop::Scalar(_) => "null",
            },
        };
        vec![t.to_string()]
    }

    /// An entity's scalar properties; a key property answers
    /// `kind/name`.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let props = self.props_of(node)?;
        match props.iter().find(|(k, _)| k == name)? {
            (_, Prop::Scalar(v)) => match v {
                Value::Null => None,
                other => Some(other.clone()),
            },
            (_, Prop::Key(kind, key)) => Some(Value::Str(format!("{kind}/{key}"))),
            _ => None,
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field {
                value: Prop::Scalar(v),
            } => Some(v.clone()),
            Kind::Field {
                value: Prop::Key(kind, key),
            } => Some(Value::Str(format!("{kind}/{key}"))),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["path", "n-entities"]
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
        match key {
            "path" => Some(Value::Str(self.name_path(node))),
            "n-entities" => match &self.nodes.borrow()[node.0 as usize].kind {
                Kind::KindDir { .. } => Some(Value::Int(self.children(node).len() as i64)),
                _ => None,
            },
            _ => None,
        }
    }

    /// `::prop-->` follows a native `keyValue` — no schema, no refs
    /// file; the key knows its kind.
    fn resolve(&self, node: NodeId, property: &str, _hint: Option<&str>) -> Option<NodeId> {
        let props = self.props_of(node)?;
        let (kind, key) = match props.iter().find(|(k, _)| k == property)? {
            (_, Prop::Key(kind, key)) => (kind.clone(), key.clone()),
            _ => return None,
        };
        // Make sure the kind directories exist.
        self.children(NodeId(0));
        self.entity_node(&kind, &key)
    }

    /// The links are read off the node they leave, and nothing here
    /// records what points at an entity: the step back is refused rather
    /// than answered empty (spec: The adapter contract).
    fn backlinks_unsupported(&self, node: NodeId, _label: Option<&str>) -> bool {
        matches!(
            self.nodes.borrow()[node.0 as usize].kind,
            Kind::Entity { .. }
        )
    }

    /// Every key property is an outgoing crosslink, labeled by the
    /// property name.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let Some(props) = self.props_of(node) else {
            return Vec::new();
        };
        self.children(NodeId(0));
        props
            .into_iter()
            .filter_map(|(k, v)| match v {
                Prop::Key(kind, key) => self.entity_node(&kind, &key).map(|n| (k, n)),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A timestamp is an instant (ruling 2026-12-05, AS101), and a
    /// text that reads as no timestamp stays a text.
    #[test]
    fn a_timestamp_is_an_instant() {
        let at = |v: Json| match decode(&v) {
            Prop::Scalar(value) => value.to_string(),
            _ => panic!("no scalar"),
        };
        assert_eq!(
            at(json!({"timestampValue": "2026-01-05T09:00:00.250Z"})),
            "2026-01-05T09:00:00.25Z"
        );
        assert_eq!(at(json!({"timestampValue": "soon"})), "soon");
        assert_eq!(
            at(json!({"stringValue": "2026-01-05T09:00:00Z"})),
            "2026-01-05T09:00:00Z"
        );
        assert!(matches!(
            decode(&json!({"timestampValue": "2026-01-05T09:00:00Z"})),
            Prop::Scalar(Value::Instant { .. })
        ));
        assert!(matches!(
            decode(&json!({"stringValue": "2026-01-05T09:00:00Z"})),
            Prop::Scalar(Value::Str(_))
        ));
    }

    #[test]
    fn decode_key_root_entity_is_bare_name() {
        // A single-element path is unchanged: bare name/id.
        let by_name = json!({"path": [{"kind": "Task", "name": "todo"}]});
        assert_eq!(
            decode_key(&by_name),
            Some(("Task".to_string(), "todo".to_string()))
        );
        let by_id = json!({"path": [{"kind": "Task", "id": "42"}]});
        assert_eq!(
            decode_key(&by_id),
            Some(("Task".to_string(), "42".to_string()))
        );
    }

    #[test]
    fn decode_key_disambiguates_shared_ancestor_paths() {
        // Task("todo") under two different parents must not collide.
        let alice = json!({"path": [
            {"kind": "User", "name": "alice"},
            {"kind": "Task", "name": "todo"},
        ]});
        let bob = json!({"path": [
            {"kind": "User", "name": "bob"},
            {"kind": "Task", "name": "todo"},
        ]});
        let a = decode_key(&alice).expect("alice key decodes");
        let b = decode_key(&bob).expect("bob key decodes");
        // Both live under the same kind directory...
        assert_eq!(a.0, "Task");
        assert_eq!(b.0, "Task");
        // ...but hold distinct identities, so neither map entry
        // overwrites the other.
        assert_ne!(a.1, b.1);
    }

    /// A service on this machine: it answers the requests in the
    /// order they come, each with the next status and body of
    /// `script`, and any request past the script with a status 500.
    fn service(script: Vec<(u16, String)>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut script = script.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                // the request: its head, then the body its length names
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut wanted: Option<usize> = None;
                loop {
                    let n = match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    request.extend_from_slice(&chunk[..n]);
                    if wanted.is_none()
                        && let Some(i) = request.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        let head = String::from_utf8_lossy(&request[..i]).to_ascii_lowercase();
                        let body: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        wanted = Some(i + 4 + body);
                    }
                    if wanted.is_some_and(|w| request.len() >= w) {
                        break;
                    }
                }
                let (status, body) = script.next().unwrap_or((500, String::new()));
                let response = format!(
                    "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    if status == 200 {
                        "OK"
                    } else {
                        "Internal Server Error"
                    },
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn count(query: &str, a: &impl quarb::ArborAdapter) -> Result<String, String> {
        match quarb::run(query, a) {
            Ok(quarb::QueryResult::Values(vs)) => Ok(vs
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" ")),
            Ok(other) => Err(format!("{other:?}")),
            Err(e) => Err(e.to_string()),
        }
    }

    fn ok(body: Json) -> (u16, String) {
        (200, body.to_string())
    }

    fn kinds() -> (u16, String) {
        ok(json!({"batch": {"entityResults": [
            {"entity": {"key": {"path": [{"kind": "__kind__", "name": "Poet"}]}}},
        ]}}))
    }

    fn poet(name: &str, work: &str) -> Json {
        json!({"entity": {
            "key": {"path": [{"kind": "Poet", "name": name}]},
            "properties": {"work": {"stringValue": work}},
        }})
    }

    /// A kind whose listing fails at a later query is refused in
    /// words, and what the queries before it held is no answer: the
    /// next run asks again and has the kind whole. (A failed query
    /// ended the loop: the kind was cut where the failure fell, kept
    /// so for as long as the mount lived, with no word said. The
    /// review of 2026-12-17.)
    #[test]
    fn a_listing_that_fails_at_a_later_query_is_refused_and_asked_again() {
        let first = json!({"batch": {
            "entityResults": [poet("homer", "Iliad")],
            "moreResults": "NOT_FINISHED",
            "endCursor": "c1",
        }});
        let a = DatastoreAdapter::at(
            &service(vec![
                kinds(),
                ok(first.clone()),
                (500, String::new()),
                ok(first),
                ok(json!({"batch": {
                    "entityResults": [poet("dante", "Commedia")],
                    "moreResults": "NO_MORE_RESULTS",
                }})),
            ]),
            "p",
            String::new(),
            "t".to_string(),
        );
        let e = count("/Poet/* @| count", &a).unwrap_err();
        assert!(
            e.contains("datastore: listing the entities of kind Poet") && e.contains("500"),
            "{e}"
        );
        assert_eq!(count("/Poet/* @| count", &a).as_deref(), Ok("2"));
        assert_eq!(count("/Poet/*/work::", &a).as_deref(), Ok("Iliad Commedia"));
    }

    /// One that fails at its first query is no empty kind, and a
    /// listing of the kinds that fails is no database with no kind
    /// in it.
    #[test]
    fn a_listing_that_fails_at_its_first_query_is_no_empty_answer() {
        let a = DatastoreAdapter::at(
            &service(vec![
                (500, String::new()),
                kinds(),
                (500, String::new()),
                ok(json!({"batch": {"entityResults": [poet("homer", "Iliad")]}})),
            ]),
            "p",
            String::new(),
            "t".to_string(),
        );
        let e = count("/* @| count", &a).unwrap_err();
        assert!(
            e.contains("datastore: listing the kinds") && e.contains("500"),
            "{e}"
        );
        let e = count("/Poet/* @| count", &a).unwrap_err();
        assert!(
            e.contains("datastore: listing the entities of kind Poet") && e.contains("500"),
            "{e}"
        );
        assert_eq!(count("/Poet/* @| count", &a).as_deref(), Ok("1"));
    }

    /// An entity that is a property's value carries no trait: it is a
    /// node and nothing more, so its kind reads `node`, a word that is
    /// no trait, and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). A list keeps `list`, a scalar its
    /// type, and an entity of a kind `entity`. It carried `map` until
    /// 0.80: `:kind` answered "map", `<map>` selected it and `<!*>`
    /// selected nothing.
    #[test]
    fn an_embedded_entity_carries_no_trait() {
        let a = DatastoreAdapter::at(
            &service(vec![
                kinds(),
                ok(json!({"batch": {"entityResults": [{"entity": {
                    "key": {"path": [{"kind": "Poet", "name": "homer"}]},
                    "properties": {
                        "shelf": {"entityValue": {"properties": {
                            "title": {"stringValue": "Iliad"},
                            "lines": {"integerValue": "15693"},
                        }}},
                        "authors": {"arrayValue": {"values": [
                            {"stringValue": "Homer"},
                            {"entityValue": {"properties": {
                                "name": {"stringValue": "Herodotus"},
                            }}},
                        ]}},
                    },
                }}]}})),
            ]),
            "p",
            String::new(),
            "t".to_string(),
        );
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // an entity under a property and an entity in an array
        for map in ["/Poet/homer/shelf", "/Poet/homer/authors/2"] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(
            run("//*<!*>"),
            ["/Poet/homer/shelf", "/Poet/homer/authors/2"]
        );
        // a list keeps `list`, a scalar its type, an entity of a kind its
        // word
        assert_eq!(
            run("/Poet/homer/authors | @(:kind; :traits)"),
            [r#"@("list"; @("list"))"#]
        );
        assert_eq!(
            run("/Poet/homer/shelf/* | @(:kind; :traits)"),
            [r#"@("string"; @("string"))"#, r#"@("number"; @("number"))"#]
        );
        assert_eq!(
            run("/Poet/homer | @(:kind; :traits)"),
            [r#"@("entity"; @("entity"))"#]
        );
        // the old word and the kind's word are no traits
        assert_eq!(run("//*<map> @| count"), ["0"]);
        assert_eq!(run("//*<node> @| count"), ["0"]);
        // How the nodes hold their children (spec: Digests, "The chain
        // and the nesting"): the catalog, its collection and the
        // document are sets under their names; a map among the fields
        // and a list say nothing.
        let top = a.children(a.root())[0];
        let document = a.children(top)[0];
        for node in [a.root(), top, document] {
            assert_eq!(
                a.children_stand(node),
                Some(quarb::adapter::ChildrenStand::Members)
            );
        }
        for field in a.children(document) {
            assert_eq!(a.children_stand(field), None);
        }
    }
}
