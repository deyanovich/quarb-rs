//! Google Firestore (native mode) adapter for the Quarb query
//! engine.
//!
//! Firestore alternates collections and documents: the database
//! root holds collections, a collection holds documents, and a
//! document holds typed fields *and* subcollections. The arbor
//! follows: `/tracks/mars::title`, with map and array fields
//! descending as child nodes and subcollections appearing beside
//! them.
//!
//! **References are native.** Firestore's `referenceValue` is a
//! typed document pointer, which makes this the first remote
//! adapter where `-->` needs neither a schema nor a declared refs
//! file: `::album-->::title` follows the field's own target, and
//! `->` enumerates every reference field as a labeled edge.
//!
//! Everything loads lazily — collection ids by `listCollectionIds`,
//! documents by paginated list, one level on first touch, cached.
//! Reads bill per document, so the lazy model is the cost model.
//! The adapter only ever GETs/POSTs list calls; it never writes.
//!
//! **Auth and target**: `firestore://PROJECT/DATABASE[?account=EMAIL]`
//! (`(default)` for the unnamed database). A bearer token comes
//! from `QUARB_GCP_TOKEN`, else `gcloud auth print-access-token
//! [account]`. Named databases need the `x-goog-request-params`
//! routing header; the adapter sends it always.

use quarb::{ArborAdapter, NodeId, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading a database.
#[derive(Debug, thiserror::Error)]
pub enum FirestoreError {
    #[error("firestore: {0}")]
    Api(String),
    #[error("firestore target: {0} (expected firestore://PROJECT/DATABASE[?account=EMAIL])")]
    Target(quarb::target::Quoted),
}

/// A bearer token: `QUARB_GCP_TOKEN`, else gcloud.
pub(crate) fn gcp_token(account: Option<&str>) -> Result<String, String> {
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

/// What a node is.
enum Kind {
    Root,
    /// A collection (or subcollection): `path` relative to the
    /// documents root, e.g. `tracks` or `tracks/mars/notes`.
    Collection {
        path: String,
    },
    /// A document: relative `path` plus its decoded fields.
    Doc {
        path: String,
    },
    /// A field value inside a document (scalar, map, or array
    /// element).
    Field {
        value: Field,
    },
}

/// A decoded Firestore value.
#[derive(Clone)]
enum Field {
    Scalar(Value),
    /// A document reference: the target's path relative to the
    /// documents root.
    Reference(String),
    Map(Vec<(String, Field)>),
    Array(Vec<Field>),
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

fn decode(v: &Json) -> Field {
    let obj = v.as_object();
    let get = |k: &str| obj.and_then(|o| o.get(k));
    if let Some(s) = get("stringValue").and_then(|v| v.as_str()) {
        return Field::Scalar(Value::Str(s.to_string()));
    }
    if let Some(s) = get("integerValue").and_then(|v| v.as_str()) {
        return Field::Scalar(s.parse().map(Value::Int).unwrap_or(Value::Null));
    }
    if let Some(f) = get("doubleValue").and_then(|v| v.as_f64()) {
        return Field::Scalar(Value::Float(f));
    }
    if let Some(b) = get("booleanValue").and_then(|v| v.as_bool()) {
        return Field::Scalar(Value::Bool(b));
    }
    if let Some(s) = get("timestampValue").and_then(|v| v.as_str()) {
        return Field::Scalar(timestamp(s));
    }
    if let Some(r) = get("referenceValue").and_then(|v| v.as_str()) {
        // ".../databases/DB/documents/coll/doc" → "coll/doc"
        let rel = r
            .split_once("/documents/")
            .map(|(_, p)| p.to_string())
            .unwrap_or_else(|| r.to_string());
        return Field::Reference(rel);
    }
    if let Some(m) = get("mapValue")
        .and_then(|v| v.pointer("/fields"))
        .and_then(|v| v.as_object())
    {
        return Field::Map(m.iter().map(|(k, v)| (k.clone(), decode(v))).collect());
    }
    if let Some(a) = get("arrayValue")
        .and_then(|v| v.pointer("/values"))
        .and_then(|v| v.as_array())
    {
        return Field::Array(a.iter().map(decode).collect());
    }
    Field::Scalar(Value::Null)
}

/// The fields of a document as the service writes it, decoded.
fn fields_of(document: &Json) -> Vec<(String, Field)> {
    document
        .pointer("/fields")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
        .unwrap_or_default()
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A Firestore database, exposed as an arbor.
/// The service's address.
const ENDPOINT: &str = "https://firestore.googleapis.com";

pub struct FirestoreAdapter {
    project: String,
    database: String,
    token: String,
    /// The service's address: Google's, and in this crate's tests a
    /// listener on this machine.
    endpoint: String,
    nodes: RefCell<Vec<Node>>,
    /// document path → decoded fields (fetched with the listing).
    docs: RefCell<HashMap<String, Vec<(String, Field)>>>,
    /// document path → node: one node a document, whether a listing
    /// met it first or a reference to it did.
    doc_nodes: RefCell<HashMap<String, NodeId>>,
    /// collection path → node, by the same rule.
    coll_nodes: RefCell<HashMap<String, NodeId>>,
}

impl FirestoreAdapter {
    /// Connect to `firestore://PROJECT/DATABASE[?account=EMAIL]`.
    pub fn connect(target: &str) -> Result<Self, FirestoreError> {
        let rest = target
            .strip_prefix("firestore://")
            .ok_or_else(|| FirestoreError::Target(quarb::target::Quoted::of(target)))?;
        let (path, query) = match rest.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (rest, None),
        };
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(query, &["account"]) {
            return Err(FirestoreError::Target(quarb::target::Quoted::of(&why)));
        }
        let (project, database) = path
            .split_once('/')
            .ok_or_else(|| FirestoreError::Target(quarb::target::Quoted::of(target)))?;
        let account = query.and_then(|q| {
            q.split('&')
                .find_map(|kv| kv.strip_prefix("account=").map(str::to_string))
        });
        let token = gcp_token(account.as_deref()).map_err(FirestoreError::Api)?;
        let adapter = FirestoreAdapter::at(ENDPOINT, project, database, token);
        // Probe (connection errors surface here, not mid-query).
        adapter.list_collections("")?;
        Ok(adapter)
    }

    /// The adapter over a database of the service at `endpoint`,
    /// nothing asked of it yet.
    fn at(endpoint: &str, project: &str, database: &str, token: String) -> Self {
        FirestoreAdapter {
            project: project.to_string(),
            database: database.to_string(),
            token,
            endpoint: endpoint.to_string(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            docs: RefCell::new(HashMap::new()),
            doc_nodes: RefCell::new(HashMap::new()),
            coll_nodes: RefCell::new(HashMap::new()),
        }
    }

    /// A human-readable locator: the document/field path.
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

    fn base(&self) -> String {
        format!(
            "{}/v1/projects/{}/databases/{}/documents",
            self.endpoint, self.project, self.database
        )
    }

    fn send(
        &self,
        method: &str,
        url: &str,
        body: Option<Json>,
    ) -> Result<ureq::Response, Box<ureq::Error>> {
        let routing = format!("project_id={}&database_id={}", self.project, self.database);
        let req = quarb_http::agent()
            .request(method, url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("x-goog-request-params", &routing);
        match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        }
        .map_err(Box::new)
    }

    fn call(&self, method: &str, url: &str, body: Option<Json>) -> Result<Json, FirestoreError> {
        self.send(method, url, body)
            .map_err(|e| FirestoreError::Api(e.to_string()))?
            .into_json()
            .map_err(|e| FirestoreError::Api(format!("decoding response: {e}")))
    }

    /// The collection ids under a document path (`""` = the root).
    fn list_collections(&self, doc_path: &str) -> Result<Vec<String>, FirestoreError> {
        let url = if doc_path.is_empty() {
            format!("{}:listCollectionIds", self.base())
        } else {
            format!("{}/{}:listCollectionIds", self.base(), doc_path)
        };
        let resp = self.call("POST", &url, Some(serde_json::json!({})))?;
        Ok(resp
            .pointer("/collectionIds")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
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

    /// List a collection's documents (paginated), caching fields.
    /// `None` where a request fails, the first or a later page's: the
    /// listing is refused in words ([`quarb::fetched_opt`]: "a failed
    /// read never answers as an empty one"), and the caller returns
    /// before it caches. (A failure at a later page ended the process
    /// on a `panic!`, for want of "an error channel" that the same
    /// file used fifty lines on; a failure at the first page was an
    /// empty collection, cached, with no word said. The review of
    /// 2026-12-17.)
    fn list_docs(&self, parent: NodeId, coll_path: &str) -> Option<Vec<NodeId>> {
        let mut ids = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut url = format!("{}/{}?pageSize=300", self.base(), coll_path);
            if let Some(p) = &page {
                url.push_str(&format!("&pageToken={p}"));
            }
            let resp = quarb::fetched_opt(
                || self.call("GET", &url, None),
                || format!("firestore: listing the documents of {coll_path}"),
            )?;
            if let Some(docs) = resp.pointer("/documents").and_then(|v| v.as_array()) {
                for d in docs {
                    let Some(full) = d.pointer("/name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let rel = full
                        .split_once("/documents/")
                        .map(|(_, p)| p.to_string())
                        .unwrap_or_default();
                    ids.push(self.intern_doc(&rel, fields_of(d), parent));
                }
            }
            page = resp
                .pointer("/nextPageToken")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if page.is_none() {
                break;
            }
        }
        Some(ids)
    }

    /// The node of the document at `path`, made under `parent` with
    /// `fields` where the document is not known yet. One a reference
    /// reached first keeps its node and what was read of it then: a
    /// second node of it was a second identity, and its fields read
    /// twice could differ within one mount.
    fn intern_doc(&self, path: &str, fields: Vec<(String, Field)>, parent: NodeId) -> NodeId {
        if let Some(&id) = self.doc_nodes.borrow().get(path) {
            return id;
        }
        self.docs.borrow_mut().insert(path.to_string(), fields);
        let name = path.rsplit('/').next().unwrap_or("").to_string();
        let id = self.push_node(
            Kind::Doc {
                path: path.to_string(),
            },
            Some(name),
            Some(parent),
        );
        self.doc_nodes.borrow_mut().insert(path.to_string(), id);
        id
    }

    /// The node of the collection at `path`, made under `parent`
    /// where the collection is not known yet.
    fn intern_coll(&self, path: &str, parent: NodeId) -> NodeId {
        if let Some(&id) = self.coll_nodes.borrow().get(path) {
            return id;
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let id = self.push_node(
            Kind::Collection {
                path: path.to_string(),
            },
            Some(name),
            Some(parent),
        );
        self.coll_nodes.borrow_mut().insert(path.to_string(), id);
        id
    }

    /// The node for a document path, fetching the document if it
    /// was not already listed. It stands where a walk by steps finds
    /// it, under its collection, and that under the root or under the
    /// document that holds it. (It was pushed with no parent: its
    /// path was the root's, `/`, and a listing of its collection made
    /// a second node of it. The review of 2026-12-17.)
    fn doc_node(&self, path: &str) -> Option<NodeId> {
        if let Some(&id) = self.doc_nodes.borrow().get(path) {
            return Some(id);
        }
        let url = format!("{}/{}", self.base(), path);
        let d = quarb::fetched_opt(
            || self.call("GET", &url, None),
            || format!("firestore: reading document {path}"),
        )?;
        d.pointer("/name")?;
        let (collection, _) = path.rsplit_once('/')?;
        let parent = self.coll_node(collection)?;
        Some(self.intern_doc(path, fields_of(&d), parent))
    }

    /// The node of the collection at `path`, with the nodes above it
    /// made where they are not known yet.
    fn coll_node(&self, path: &str) -> Option<NodeId> {
        if let Some(&id) = self.coll_nodes.borrow().get(path) {
            return Some(id);
        }
        let above = match path.rsplit_once('/') {
            None => NodeId(0),
            Some((document, _)) => self.holder(document)?,
        };
        Some(self.intern_coll(path, above))
    }

    /// The node of a document that holds a collection. The store
    /// keeps a collection under a document that does not exist, and
    /// such a holder is a document with no fields: the answer 404 is
    /// no failure here. Any other failed read is refused in words.
    fn holder(&self, path: &str) -> Option<NodeId> {
        if let Some(&id) = self.doc_nodes.borrow().get(path) {
            return Some(id);
        }
        let url = format!("{}/{}", self.base(), path);
        let fields = match self.send("GET", &url, None) {
            Ok(resp) => {
                let d: Json = quarb::fetched_opt(
                    || resp.into_json(),
                    || format!("firestore: reading document {path}"),
                )?;
                fields_of(&d)
            }
            Err(e) if matches!(*e, ureq::Error::Status(404, _)) => Vec::new(),
            Err(e) => {
                quarb::record_refusal(format!("firestore: reading document {path}: {e}"));
                return None;
            }
        };
        let (collection, _) = path.rsplit_once('/')?;
        let parent = self.coll_node(collection)?;
        Some(self.intern_doc(path, fields, parent))
    }

    fn field_children(&self, parent: NodeId, f: &Field) -> Vec<NodeId> {
        match f {
            Field::Map(entries) => entries
                .iter()
                .map(|(k, v)| {
                    self.push_node(
                        Kind::Field { value: v.clone() },
                        Some(k.clone()),
                        Some(parent),
                    )
                })
                .collect(),
            Field::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    self.push_node(
                        Kind::Field { value: v.clone() },
                        Some(quarb::item_name(i)),
                        Some(parent),
                    )
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl ArborAdapter for FirestoreAdapter {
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
        // Extract what we need before pushing nodes (which
        // borrows mutably).
        enum Plan {
            Root,
            Coll(String),
            Doc(String),
            Field(Field),
        }
        let plan = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => Plan::Root,
            Kind::Collection { path } => Plan::Coll(path.clone()),
            Kind::Doc { path } => Plan::Doc(path.clone()),
            Kind::Field { value } => Plan::Field(value.clone()),
        };
        let ids = match plan {
            Plan::Root => {
                // Refused and left uncached.
                let colls = match self.list_collections("") {
                    Ok(c) => c,
                    Err(e) => {
                        quarb::record_refusal(format!("firestore: listing collections: {e}"));
                        return Vec::new();
                    }
                };
                colls.iter().map(|c| self.intern_coll(c, node)).collect()
            }
            // (refused and left uncached, as the root's listing is)
            Plan::Coll(path) => match self.list_docs(node, &path) {
                Some(ids) => ids,
                None => return Vec::new(),
            },
            Plan::Doc(path) => {
                // Fields first, then subcollections.
                let fields = self.docs.borrow().get(&path).cloned().unwrap_or_default();
                let mut ids: Vec<NodeId> = fields
                    .iter()
                    .map(|(k, v)| {
                        self.push_node(
                            Kind::Field { value: v.clone() },
                            Some(k.clone()),
                            Some(node),
                        )
                    })
                    .collect();
                let subcollections = match self.list_collections(&path) {
                    Ok(c) => c,
                    Err(e) => {
                        quarb::record_refusal(format!(
                            "firestore: listing the collections under {path}: {e}"
                        ));
                        return Vec::new();
                    }
                };
                for c in subcollections {
                    ids.push(self.intern_coll(&format!("{path}/{c}"), node));
                }
                ids
            }
            Plan::Field(value) => self.field_children(node, &value),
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

    /// The collections are a set under their names, a collection's
    /// documents a set under their ids, the last step of the path the
    /// store itself gives each, and a document's fields, with the
    /// collections under it, a set under their names (spec: Digests,
    /// "The chain and the nesting"): the same data in the store and in
    /// a JSON file nests alike.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::Collection { .. } | Kind::Doc { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
            _ => None,
        }
    }

    /// The document the node is, or stands in: its path below the
    /// database's root, the form the store itself gives it, a step
    /// for each segment of the path, a collection's id and a
    /// document's by turns, each written as a step writes a name, so
    /// an id that a bare name does not spell stands in quotes,
    /// `poets/"homer@chios"` (the user's ruling of 2026-12-23, L123:
    /// "An identifier is steps, and every step is written as a step
    /// writes a name, in quotes where a bare name does not spell it,
    /// whatever the source and whoever made the identifier"). No id
    /// of the store holds a slash. Until 0.80 the path stood as the
    /// store writes it.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Doc { path } = &n.kind {
                return quarb::Provenance {
                    dpid: Some(
                        path.split('/')
                            .map(quarb::step_name)
                            .collect::<Vec<_>>()
                            .join("/"),
                    ),
                    ..quarb::Provenance::default()
                };
            }
            at = n.parent;
        }
        quarb::Provenance::default()
    }

    /// `<collection>`, `<document>`, `<list>`, `<reference>`, or the
    /// scalar's JSON kind. A map carries no trait: the container that
    /// holds its members under names is a node and nothing more, so its
    /// kind reads `node` and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). It carried `map` until 0.80. A
    /// document keeps `<document>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let t = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => "database",
            Kind::Collection { .. } => "collection",
            Kind::Doc { .. } => "document",
            Kind::Field { value } => match value {
                Field::Map(_) => return Vec::new(),
                Field::Array(_) => "list",
                Field::Reference(_) => "reference",
                Field::Scalar(Value::Str(_)) => "string",
                Field::Scalar(Value::Int(_) | Value::Float(_)) => "number",
                Field::Scalar(Value::Bool(_)) => "boolean",
                Field::Scalar(Value::Instant { .. }) => "instant",
                Field::Scalar(_) => "null",
            },
        };
        vec![t.to_string()]
    }

    /// A document's scalar fields (`::title`); a reference field
    /// answers its target path.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let path = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { path } => path.clone(),
            _ => return None,
        };
        let docs = self.docs.borrow();
        let fields = docs.get(&path)?;
        match fields.iter().find(|(k, _)| k == name)? {
            (_, Field::Scalar(v)) => match v {
                Value::Null => None,
                other => Some(other.clone()),
            },
            (_, Field::Reference(p)) => Some(Value::Str(p.clone())),
            _ => None,
        }
    }

    /// A scalar field node projects to its value; a reference to
    /// its target path.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field {
                value: Field::Scalar(v),
            } => Some(v.clone()),
            Kind::Field {
                value: Field::Reference(p),
            } => Some(Value::Str(p.clone())),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["path", "n-fields"]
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
            "n-fields" => match &self.nodes.borrow()[node.0 as usize].kind {
                Kind::Doc { path } => Some(Value::Int(self.docs.borrow().get(path)?.len() as i64)),
                _ => None,
            },
            _ => None,
        }
    }

    /// `::field-->` follows a native `referenceValue` — no schema,
    /// no refs file; the field knows its target.
    fn resolve(&self, node: NodeId, property: &str, _hint: Option<&str>) -> Option<NodeId> {
        let path = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { path } => path.clone(),
            _ => return None,
        };
        let target = {
            let docs = self.docs.borrow();
            let fields = docs.get(&path)?;
            match fields.iter().find(|(k, _)| k == property)? {
                (_, Field::Reference(p)) => p.clone(),
                _ => return None,
            }
        };
        self.doc_node(&target)
    }

    /// The links are read off the node they leave, and nothing here
    /// records what points at a document: the step back is refused rather
    /// than answered empty (spec: The adapter contract).
    fn backlinks_unsupported(&self, node: NodeId, _label: Option<&str>) -> bool {
        matches!(self.nodes.borrow()[node.0 as usize].kind, Kind::Doc { .. })
    }

    /// Every reference field is an outgoing crosslink, labeled by
    /// the field name.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let path = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { path } => path.clone(),
            _ => return Vec::new(),
        };
        let refs: Vec<(String, String)> = {
            let docs = self.docs.borrow();
            let Some(fields) = docs.get(&path) else {
                return Vec::new();
            };
            fields
                .iter()
                .filter_map(|(k, v)| match v {
                    Field::Reference(p) => Some((k.clone(), p.clone())),
                    _ => None,
                })
                .collect()
        };
        // labeled by the field without its `_id` suffix
        let labels = quarb::adapter::reference_labels(refs.iter().map(|(k, _)| k.as_str()));
        refs.into_iter()
            .zip(labels)
            .filter_map(|((_, p), label)| self.doc_node(&p).map(|n| (label, n)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A timestamp is an instant (ruling 2026-12-05, AS101), with the
    /// trait that says so. A string that writes a date stays a string:
    /// the store's own type decides.
    #[test]
    fn a_timestamp_is_an_instant() {
        assert!(matches!(
            decode(&json!({"timestampValue": "2026-01-05T09:00:00.250Z"})),
            Field::Scalar(Value::Instant { .. })
        ));
        match decode(&json!({"timestampValue": "2026-01-05T09:00:00.250Z"})) {
            Field::Scalar(value) => assert_eq!(value.to_string(), "2026-01-05T09:00:00.25Z"),
            _ => panic!("no scalar"),
        }
        assert!(matches!(
            decode(&json!({"stringValue": "2026-01-05T09:00:00Z"})),
            Field::Scalar(Value::Str(_))
        ));
        assert!(matches!(
            decode(&json!({"timestampValue": "soon"})),
            Field::Scalar(Value::Str(_))
        ));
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

    fn poet(name: &str, work: &str) -> Json {
        json!({
            "name": format!("projects/p/databases/d/documents/poets/{name}"),
            "fields": {"work": {"stringValue": work}},
        })
    }

    /// A listing that fails at a later page is refused in words, and
    /// what the pages before it held is no answer: the next run asks
    /// again and has the collection whole. (The failure ended the
    /// process on a `panic!`. The review of 2026-12-17.)
    #[test]
    fn a_listing_that_fails_at_a_later_page_is_refused_and_asked_again() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["poets"]})),
                ok(json!({"documents": [poet("homer", "Iliad")], "nextPageToken": "t2"})),
                (500, String::new()),
                ok(json!({"documents": [poet("homer", "Iliad")], "nextPageToken": "t2"})),
                ok(json!({"documents": [poet("dante", "Commedia")]})),
                // (a step under a document asks its collections too)
                ok(json!({"collectionIds": []})),
                ok(json!({"collectionIds": []})),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        let e = count("/poets/* @| count", &a).unwrap_err();
        assert!(
            e.contains("firestore: listing the documents of poets") && e.contains("500"),
            "{e}"
        );
        assert_eq!(count("/poets/* @| count", &a).as_deref(), Ok("2"));
        assert_eq!(
            count("/poets/*/work::", &a).as_deref(),
            Ok("Iliad Commedia")
        );
    }

    /// And one that fails at its first page is refused the same way:
    /// it was an empty collection, kept so for as long as the mount
    /// lived, with no word said.
    #[test]
    fn a_listing_that_fails_at_its_first_page_is_no_empty_collection() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["poets"]})),
                (500, String::new()),
                ok(json!({"documents": [poet("homer", "Iliad")]})),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        let e = count("/poets/* @| count", &a).unwrap_err();
        assert!(
            e.contains("firestore: listing the documents of poets") && e.contains("500"),
            "{e}"
        );
        assert_eq!(count("/poets/* @| count", &a).as_deref(), Ok("1"));
    }

    fn document(path: &str) -> Json {
        json!({"name": format!("projects/p/databases/d/documents/{path}")})
    }

    fn poem(name: &str, by: &str) -> Json {
        json!({
            "name": format!("projects/p/databases/d/documents/poems/{name}"),
            "fields": {"by": {
                "referenceValue": format!("projects/p/databases/d/documents/{by}"),
            }},
        })
    }

    /// A document a reference reaches before its collection is listed
    /// stands under that collection, and the listing that comes after
    /// makes no second node of it. (It was pushed with no parent: its
    /// path was the root's, and the listing made a second node. The
    /// review of 2026-12-17.)
    #[test]
    fn a_referenced_document_stands_under_its_collection() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["poems", "poets"]})),
                ok(json!({"documents": [poem("iliad", "poets/homer")]})),
                ok(poet("homer", "Iliad")),
                ok(json!({"documents": [poet("homer", "Iliad"), poet("dante", "Commedia")]})),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        let by = "/poems/iliad::by-->";
        assert_eq!(
            count(&format!("{by} | :path"), &a).as_deref(),
            Ok("/poets/homer")
        );
        assert_eq!(
            count(&format!("{by} | :dpid"), &a).as_deref(),
            Ok("poets/homer")
        );
        let reached = count(&format!("{by} | :id"), &a);
        assert_eq!(count("/poets/* @| count", &a).as_deref(), Ok("2"));
        assert_eq!(count("/poets/homer | :id", &a), reached);
        assert_eq!(count("/poets/homer/.. | :name", &a).as_deref(), Ok("poets"));
    }

    /// A document of a collection that a document holds: the
    /// collection stands under its holder. The store keeps a
    /// collection under a document that does not exist, and such a
    /// holder is a document with no fields. A holder whose read fails
    /// another way is refused in words.
    #[test]
    fn a_referenced_document_under_a_document() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["poems", "poets"]})),
                ok(json!({"documents": [
                    poem("first", "poets/homer/works/iliad"),
                    poem("second", "poets/nobody/works/lost"),
                    poem("third", "poets/dante/works/commedia"),
                ]})),
                ok(document("poets/homer/works/iliad")),
                ok(poet("homer", "Iliad")),
                ok(document("poets/nobody/works/lost")),
                (404, json!({"error": {"code": 404}}).to_string()),
                ok(document("poets/dante/works/commedia")),
                (500, String::new()),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        assert_eq!(
            count("/poems/first::by--> | @(:path; :depth)", &a).as_deref(),
            Ok("/poets/homer/works/iliad, 4")
        );
        assert_eq!(
            count("/poems/first::by-->/../.. | :::n-fields", &a).as_deref(),
            Ok("1")
        );
        // the identifier of a document under a document: a step for
        // each segment of its path
        assert_eq!(
            count("/poems/first::by--> | :dpid", &a).as_deref(),
            Ok("poets/homer/works/iliad")
        );
        assert_eq!(
            count("/poems/second::by--> | :path", &a).as_deref(),
            Ok("/poets/nobody/works/lost")
        );
        assert_eq!(
            count("/poems/second::by-->/../.. | :::n-fields", &a).as_deref(),
            Ok("0")
        );
        let e = count("/poems/third::by--> | :path", &a).unwrap_err();
        assert!(
            e.contains("firestore: reading document poets/dante") && e.contains("500"),
            "{e}"
        );
    }

    /// A map carries no trait: it is a node and nothing more, so its
    /// kind reads `node`, a word that is no trait, and `<!*>` selects
    /// it (the user's ruling of 2026-12-22, AT9: "In quarb, arrays are
    /// @-prefixed, scalars are properties, and objects are nodes",
    /// which lang reads as of the container and of no format). A list
    /// keeps `list`, a scalar its type, and a document `document`. It
    /// carried `map` until 0.80: `:kind` answered "map", `<map>`
    /// selected it and `<!*>` selected nothing.
    #[test]
    fn a_map_carries_no_trait() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["library"]})),
                ok(json!({"documents": [{
                    "name": "projects/p/databases/d/documents/library/epic",
                    "fields": {
                        "shelf": {"mapValue": {"fields": {
                            "title": {"stringValue": "Iliad"},
                            "lines": {"integerValue": "15693"},
                        }}},
                        "authors": {"arrayValue": {"values": [
                            {"stringValue": "Homer"},
                            {"mapValue": {"fields": {"name": {"stringValue": "Herodotus"}}}},
                        ]}},
                    },
                }]})),
                // (a step under a document asks its collections too)
                ok(json!({"collectionIds": []})),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // a map under a key and a map in an array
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
        // a list keeps `list`, a scalar its type, a document its word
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
            [r#"@("document"; @("document"))"#]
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

    /// A document answers its path below the database's root, a step
    /// for each segment, written as a step writes a name: an id that
    /// a bare step does not spell stands in quotes, as the first's
    /// here, which holds an at sign (the user's ruling of 2026-12-23,
    /// L123: "An identifier is steps, and every step is written as a
    /// step writes a name, in quotes where a bare name does not spell
    /// it, whatever the source and whoever made the identifier").
    /// Until 0.80 the path stood as the store writes it,
    /// `poets/homer@chios`. A collection answers none.
    #[test]
    fn a_document_answers_its_path_a_step_each_segment() {
        let a = FirestoreAdapter::at(
            &service(vec![
                ok(json!({"collectionIds": ["poets"]})),
                ok(json!({"documents": [
                    poet("homer@chios", "Iliad"),
                    poet("hesiod", "Works and Days"),
                ]})),
            ]),
            "p",
            "d",
            "t".to_string(),
        );
        assert_eq!(
            count("/poets/* | :dpid", &a).as_deref(),
            Ok(r#"poets/"homer@chios" poets/hesiod"#)
        );
        assert_eq!(count("/poets | :dpid", &a).as_deref(), Ok(""));
    }
}
