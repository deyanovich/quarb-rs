//! Firebase Realtime Database adapter for the Quarb query engine.
//!
//! An RTDB *is* a JSON tree, so the mapping is `quarb-json`'s —
//! objects' fields (and arrays' elements) as named children,
//! scalars carrying the value and their JSON type as a trait, a
//! container no trait, and `:::type` naming the JSON type of
//! either — but the tree lives on the other end of a REST API
//! and can be enormous (the public Hacker News database has tens
//! of millions of nodes), so nothing is ever fetched whole.
//!
//! **Loading model: everything lazy, one node at a time.** A node
//! materializes on first touch with a `?shallow=true` GET — a
//! scalar arrives as its value, a container as its key set — and
//! is cached for the adapter's lifetime. Two consequences to
//! respect: each newly-touched node is one HTTP request, and
//! *unanchored descent* (`//name`) over a large database walks
//! everything it touches — keep queries anchored the way you'd
//! keep BigQuery queries off `SELECT *`.
//!
//! **Properties are direct fetches.** `::field` on a node GETs
//! `path/field.json` — the cheapest possible request (one
//! scalar, no shallow walk of siblings). This is a deliberate
//! ergonomic divergence from `quarb-json` (where fields are only
//! child steps): on a remote tree, `/items/42::score` should cost
//! one tiny request, and does.
//!
//! **References resolve by hint.** RTDB has no schema, so `-->`
//! always takes a hint naming a root-relative container:
//! `::parent-->item` reads the `parent` field and lands on
//! `<base>/item/<value>` — the same convention as the relational
//! adapters' hint (the target "table"). Chains work.
//!
//! **Target syntax**: `firebase://HOST/BASE/PATH[?QUERY]` — e.g.
//! `firebase://hacker-news.firebaseio.com/v0`. HTTPS is assumed.
//! Anything in the query string is appended to every request:
//! `?auth=SECRET` (legacy tokens) or `?access_token=TOKEN`
//! (OAuth2) authenticate private databases; public ones need
//! nothing.
//!
//! **Declared references.** The database holds no schema, so the
//! reference schema can be supplied client-side: a *refs*
//! document mapping field names to root-relative target
//! containers —
//! `{"refs": {"parent": "item", "by": "user", "kids/*": "item"}}`
//! (the `field/*` form declares an array field whose *elements*
//! reference the target). With refs supplied, bare `-->` resolves
//! (`::parent-->`), and `->` crosslinks enumerate: every declared
//! field with a value becomes a labeled, probed edge, including
//! one edge per element for array fields. An inline hint always
//! overrides. The step back (`<-`, `<--`) is refused where
//! references are declared: nothing records what points at a node,
//! and finding out would require scanning the referrer container,
//! which is exactly what opaque containers refuse (a server-side
//! `.indexOn` query is the recorded v2 path). With no reference
//! declared the source has no links, and the step back is empty.
//!
//! The adapter only ever GETs; the language stays read-only.

use quarb::{ArborAdapter, NodeId, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading a database.
#[derive(Debug, thiserror::Error)]
pub enum FirebaseError {
    #[error("firebase: {0}")]
    Http(#[from] Box<ureq::Error>),
    #[error("firebase: {0}")]
    Api(String),
    #[error("firebase target: {0} (expected firebase://HOST/BASE/PATH[?QUERY])")]
    Target(quarb::target::Quoted),
}

/// What a fetched node turned out to be.
enum Kind {
    /// A scalar (string, number, boolean) — or JSON null.
    Scalar(Value),
    /// A container: children in deterministic order (numeric keys
    /// numerically, then the rest lexically — array-ish nodes read
    /// in element order).
    Container(Vec<NodeId>),
    /// A container that refuses enumeration (permission-scoped or
    /// unbounded — the database answered the shallow GET with a
    /// 401). Its children are reachable by *name* only: `/item/1`
    /// navigates, `/item/*` is empty. This is the true shape of
    /// databases like the public Hacker News API, whose `/v0/item`
    /// holds tens of millions of keys.
    Opaque,
}

struct Node {
    /// The RTDB path below the base, `""` for the root.
    path: String,
    name: Option<String>,
    parent: Option<NodeId>,
    /// `None` until first touch.
    kind: RefCell<Option<Kind>>,
}

/// A failed GET, classified so the caller can tell a
/// permission-denied container (an exact `401`) from a real
/// error — and so the request URL, which carries the `?auth=…`
/// secret, never enters the message.
enum GetError {
    /// A non-2xx HTTP status.
    Status(u16),
    /// A transport or decode failure. Built from ureq's error
    /// *kind* (and its higher-level detail: host, scheme), never
    /// its URL — so `?auth=…` / `access_token=…` cannot leak.
    Other(String),
}

impl std::fmt::Display for GetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GetError::Status(code) => write!(f, "status code {code}"),
            GetError::Other(msg) => f.write_str(msg),
        }
    }
}

/// A declared reference schema: field name (or `field/*` for
/// array elements) → root-relative target container.
pub type Refs = std::collections::HashMap<String, String>;

/// Parse a refs document: `{"refs": {"parent": "item", ...}}`.
pub fn parse_refs(text: &str) -> Result<Refs, FirebaseError> {
    let json: Json = serde_json::from_str(text)
        .map_err(|e| FirebaseError::Api(format!("refs document: {e}")))?;
    let map = json
        .get("refs")
        .and_then(|v| v.as_object())
        .ok_or_else(|| {
            FirebaseError::Api(
                "refs document: expected {\"refs\": {\"field\": \"container\"}}".into(),
            )
        })?;
    map.iter()
        .map(|(k, v)| {
            v.as_str()
                .map(|t| (k.clone(), t.to_string()))
                .ok_or_else(|| {
                    FirebaseError::Api(format!("refs document: '{k}' target must be a string"))
                })
        })
        .collect()
}

/// A Firebase Realtime Database (subtree), exposed as an arbor.
pub struct FirebaseAdapter {
    /// `https://HOST/BASE/PATH` (no trailing slash).
    base: String,
    /// The query string to append to every request (auth).
    query: String,
    nodes: RefCell<Vec<Node>>,
    /// path → node, so re-discovered nodes intern to the same id.
    by_path: RefCell<HashMap<String, NodeId>>,
    /// The declared reference schema (client-side; the database
    /// has none).
    refs: Refs,
}

impl FirebaseAdapter {
    /// Connect to `firebase://HOST/BASE/PATH[?QUERY]`. Verifies
    /// the target answers (one shallow GET of the root).
    pub fn connect(target: &str) -> Result<Self, FirebaseError> {
        Self::connect_with_refs(target, Refs::new())
    }

    /// [`connect`], with a declared reference schema (see the
    /// module doc): bare `-->` and `->` crosslinks work for the
    /// declared fields.
    pub fn connect_with_refs(target: &str, refs: Refs) -> Result<Self, FirebaseError> {
        let rest = target
            .strip_prefix("firebase://")
            .ok_or_else(|| FirebaseError::Target(quarb::target::Quoted::of(target)))?;
        let (path, query) = match rest.split_once('?') {
            Some((p, q)) => (p, q.to_string()),
            None => (rest, String::new()),
        };
        if path.is_empty() {
            return Err(FirebaseError::Target(quarb::target::Quoted::of(target)));
        }
        let adapter = FirebaseAdapter {
            base: format!("https://{}", path.trim_end_matches('/')),
            query,
            nodes: RefCell::new(vec![Node {
                path: String::new(),
                name: None,
                parent: None,
                kind: RefCell::new(None),
            }]),
            by_path: RefCell::new(HashMap::new()),
            refs,
        };
        // Touch the root: transport errors surface here, not
        // mid-query. A 401 is not fatal — it marks the root
        // opaque (readable by name, not enumerable), which is how
        // permission-scoped databases answer.
        adapter
            .fetch(NodeId(0))
            .map_err(|e| FirebaseError::Api(format!("probing the database root: {e}")))?;
        Ok(adapter)
    }

    /// A human-readable locator: the RTDB path.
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
        let path = &self.nodes.borrow()[node.0 as usize].path;
        if path.is_empty() {
            "/".to_string()
        } else {
            format!("/{path}")
        }
    }

    fn url(&self, path: &str, shallow: bool) -> String {
        let mut url = if path.is_empty() {
            format!("{}.json", self.base)
        } else {
            format!("{}/{path}.json", self.base)
        };
        let mut params = Vec::new();
        if shallow {
            params.push("shallow=true".to_string());
        }
        if !self.query.is_empty() {
            params.push(self.query.clone());
        }
        if !params.is_empty() {
            url.push('?');
            url.push_str(&params.join("&"));
        }
        url
    }

    fn get(&self, url: &str) -> Result<Json, GetError> {
        // Never stringify the ureq error itself: its `Display`
        // splices the full request URL — auth secret and all —
        // into the message. Classify structurally instead.
        let resp = match quarb_http::agent().get(url).call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, _)) => return Err(GetError::Status(code)),
            Err(ureq::Error::Transport(t)) => {
                let mut msg = t.kind().to_string();
                if let Some(detail) = t.message() {
                    msg.push_str(": ");
                    msg.push_str(detail);
                }
                return Err(GetError::Other(msg));
            }
        };
        resp.into_json()
            .map_err(|e| GetError::Other(format!("decoding response: {e}")))
    }

    /// Intern a child node under `parent`.
    fn intern(&self, parent: NodeId, key: &str) -> NodeId {
        let path = {
            let nodes = self.nodes.borrow();
            let ppath = &nodes[parent.0 as usize].path;
            if ppath.is_empty() {
                key.to_string()
            } else {
                format!("{ppath}/{key}")
            }
        };
        if let Some(&id) = self.by_path.borrow().get(&path) {
            return id;
        }
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            path: path.clone(),
            name: Some(key.to_string()),
            parent: Some(parent),
            kind: RefCell::new(None),
        });
        self.by_path.borrow_mut().insert(path, id);
        id
    }

    /// Materialize a node on first touch: one shallow GET. Errors
    /// degrade to an empty container with a warning on stderr (the
    /// adapter trait has no error channel mid-navigation).
    fn fetch(&self, node: NodeId) -> Result<(), String> {
        let (path, fetched) = {
            let nodes = self.nodes.borrow();
            let n = &nodes[node.0 as usize];
            (n.path.clone(), n.kind.borrow().is_some())
        };
        if fetched {
            return Ok(());
        }
        let json = match self.get(&self.url(&path, true)) {
            Ok(j) => j,
            // Permission-scoped or unbounded containers answer
            // enumeration with a 401: mark opaque, keep navigating
            // by name. Match the status structurally — a substring
            // test misfired on any error (e.g. a 500) whose URL or
            // message merely contained "401".
            Err(GetError::Status(401)) => {
                *self.nodes.borrow()[node.0 as usize].kind.borrow_mut() = Some(Kind::Opaque);
                return Ok(());
            }
            Err(e) => return Err(e.to_string()),
        };
        let kind = match &json {
            Json::Object(map) => {
                // Deterministic order: numeric keys numerically
                // (array-ish nodes in element order), the rest
                // lexically after them.
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_by(|a, b| match (a.parse::<i64>(), b.parse::<i64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => a.cmp(b),
                });
                let children = keys.iter().map(|k| self.intern(node, k)).collect();
                Kind::Container(children)
            }
            Json::Array(items) => {
                let children = (0..items.len())
                    .map(|i| self.intern(node, &i.to_string()))
                    .collect();
                Kind::Container(children)
            }
            other => Kind::Scalar(scalar_of(other)),
        };
        *self.nodes.borrow()[node.0 as usize].kind.borrow_mut() = Some(kind);
        Ok(())
    }

    fn touched(&self, node: NodeId) {
        if let Err(e) = self.fetch(node) {
            let path = self.name_path(node);
            eprintln!("quarb-firebase: fetching {path}: {e}");
            *self.nodes.borrow()[node.0 as usize].kind.borrow_mut() =
                Some(Kind::Container(Vec::new()));
        }
    }

    /// One field of a node, as a single direct GET (cached as an
    /// interned child).
    fn field(&self, node: NodeId, name: &str) -> Option<Value> {
        let child = self.intern(node, name);
        self.touched(child);
        let nodes = self.nodes.borrow();
        match &*nodes[child.0 as usize].kind.borrow() {
            Some(Kind::Scalar(v)) => match v {
                Value::Null => None,
                other => Some(other.clone()),
            },
            _ => None,
        }
    }
}

/// The JSON type of a fetched node, as `:::type` answers it:
/// `object` for a container, one whose listing the database refuses
/// among them, and a scalar's type.
fn json_type(kind: Option<&Kind>) -> &'static str {
    match kind {
        Some(Kind::Container(_) | Kind::Opaque) => "object",
        Some(Kind::Scalar(Value::Str(_))) => "string",
        Some(Kind::Scalar(Value::Int(_) | Value::Float(_))) => "number",
        Some(Kind::Scalar(Value::Bool(_))) => "boolean",
        _ => "null",
    }
}

/// The traits of a fetched node: a scalar's JSON type. A container
/// carries none, the one whose listing the database refuses among
/// them: the container that holds its members under names is a node
/// and nothing more (the user's ruling of 2026-12-22: "No trait for
/// this container in the four formats (JSON, YAML, TOML, CBOR, both
/// readings), and in the Firebase, Kubernetes and PDF readers
/// alike"). It carried `object` until 0.80, the word `:::type`
/// answers still.
fn traits_of(kind: Option<&Kind>) -> Vec<String> {
    match kind {
        Some(Kind::Container(_) | Kind::Opaque) => Vec::new(),
        scalar => vec![json_type(scalar).to_string()],
    }
}

/// The scalar value of a JSON primitive.
fn scalar_of(value: &Json) -> Value {
    match value {
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n
            .as_i64()
            .map(Value::Int)
            .or_else(|| n.as_f64().map(Value::Float))
            .unwrap_or(Value::Null),
        Json::String(s) => Value::Str(s.clone()),
        _ => Value::Null,
    }
}

impl ArborAdapter for FirebaseAdapter {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.touched(node);
        let nodes = self.nodes.borrow();
        match &*nodes[node.0 as usize].kind.borrow() {
            Some(Kind::Container(c)) => c.clone(),
            _ => Vec::new(),
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The node's path below the base of the mount, which is how the
    /// database names every value it holds: a step for each key of
    /// the path, written as a step writes a name, so a key that a
    /// bare name does not spell stands in quotes,
    /// `shelf/"iliad: book 1"` (the user's ruling of 2026-12-23, L123:
    /// "An identifier is steps, and every step is written as a step
    /// writes a name, in quotes where a bare name does not spell it,
    /// whatever the source and whoever made the identifier"). No key
    /// of the database holds a slash. Until 0.80 the keys stood as
    /// the database writes them.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let dpid = Some(
            self.nodes.borrow()[node.0 as usize]
                .path
                .trim_matches('/')
                .split('/')
                .filter(|key| !key.is_empty())
                .map(quarb::step_name)
                .collect::<Vec<_>>()
                .join("/"),
        )
        .filter(|path| !path.is_empty());
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    /// Name-addressed navigation — the path through opaque
    /// containers (one direct GET; no enumeration). Enumerated
    /// containers answer from their key set without a request.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        self.touched(node);
        {
            let nodes = self.nodes.borrow();
            match &*nodes[node.0 as usize].kind.borrow() {
                Some(Kind::Scalar(_)) => return Vec::new(),
                Some(Kind::Container(c)) => {
                    return c
                        .iter()
                        .copied()
                        .filter(|&c| nodes[c.0 as usize].name.as_deref() == Some(name))
                        .collect();
                }
                _ => {}
            }
        }
        // Opaque: probe the named child directly.
        let child = self.intern(node, name);
        self.touched(child);
        let nodes = self.nodes.borrow();
        match &*nodes[child.0 as usize].kind.borrow() {
            Some(Kind::Scalar(Value::Null)) | None => Vec::new(),
            _ => vec![child],
        }
    }

    /// A scalar's JSON type, once known: `<string>` / `<number>` /
    /// `<boolean>` / `<null>`. A container carries no trait
    /// ([`traits_of`]).
    fn traits(&self, node: NodeId) -> Vec<String> {
        self.touched(node);
        let nodes = self.nodes.borrow();
        traits_of(nodes[node.0 as usize].kind.borrow().as_ref())
    }

    /// `::field` — one direct GET of `path/field.json`.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        self.field(node, name)
    }

    /// A scalar projects to its value; a container has no default
    /// projection.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.touched(node);
        let nodes = self.nodes.borrow();
        match &*nodes[node.0 as usize].kind.borrow() {
            Some(Kind::Scalar(v)) => Some(v.clone()),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones
    /// a node answers).
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["path", "type", "length"]
    }

    /// `:::type`, `:::length` (children of a container), and
    /// `:::path` (the RTDB path — the node's address in the
    /// database).
    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        // (the trait a keyed container carried until 0.80, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(|| quarb::adapter::keyed_trait_renamed("object"));
        }
        match key {
            "path" => Some(Value::Str(self.name_path(node))),
            "type" => {
                self.touched(node);
                let nodes = self.nodes.borrow();
                let kind = nodes[node.0 as usize].kind.borrow();
                Some(Value::Str(json_type(kind.as_ref()).to_string()))
            }
            "length" => {
                self.touched(node);
                let nodes = self.nodes.borrow();
                match &*nodes[node.0 as usize].kind.borrow() {
                    Some(Kind::Container(c)) => Some(Value::Int(c.len() as i64)),
                    Some(Kind::Scalar(Value::Str(s))) => Some(Value::Int(s.chars().count() as i64)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// With no label written, a referrer's property is also read as
    /// a key into the container the asked-about node stands in.
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        self.parent(target).and_then(|p| self.name(p))
    }

    /// Hint-based only (RTDB has no schema): `::parent-->item`
    /// reads the `parent` field and lands on `<base>/item/<value>`
    /// — the hint names a root-relative container, like the
    /// relational adapters' target table.
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let container = hint.or_else(|| self.refs.get(property).map(String::as_str))?;
        let value = self.field(node, property)?;
        let root_child = self.intern(NodeId(0), container);
        let target = self.intern(root_child, &value.to_string());
        self.touched(target);
        let nodes = self.nodes.borrow();
        match &*nodes[target.0 as usize].kind.borrow() {
            Some(Kind::Scalar(Value::Null)) | None => None,
            _ => Some(target),
        }
    }

    /// The declared references are read off the node they leave,
    /// and nothing here records what points at a node: the step back
    /// is refused rather than answered empty (spec: The adapter
    /// contract). With no reference declared the source has no links
    /// at all, and the empty answer is the true one.
    fn backlinks_unsupported(&self, _node: NodeId, _label: Option<&str>) -> bool {
        !self.refs.is_empty()
    }

    /// Every declared field with a value is an outgoing crosslink,
    /// labeled by the field name without its `_id` suffix
    /// ([`quarb::adapter::reference_labels`]); a `field/*`
    /// declaration yields one edge per array element. Each edge is
    /// probed (one GET) so dangling references stay out.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let mut declared: Vec<(&String, &String)> = self.refs.iter().collect();
        declared.sort();
        let labels = quarb::adapter::reference_labels(
            declared
                .iter()
                .map(|(f, _)| f.strip_suffix("/*").unwrap_or(f.as_str())),
        );
        let mut out = Vec::new();
        for ((field, target), label) in declared.into_iter().zip(labels) {
            let root_child = self.intern(NodeId(0), target);
            if let Some(elem_field) = field.strip_suffix("/*") {
                let container = self.intern(node, elem_field);
                for elem in self.children(container) {
                    let Some(v) = self.default_value(elem) else {
                        continue;
                    };
                    let t = self.intern(root_child, &v.to_string());
                    self.touched(t);
                    let nodes = self.nodes.borrow();
                    if !matches!(
                        &*nodes[t.0 as usize].kind.borrow(),
                        Some(Kind::Scalar(Value::Null)) | None
                    ) {
                        out.push((label.clone(), t));
                    }
                }
            } else if let Some(v) = self.field(node, field) {
                let t = self.intern(root_child, &v.to_string());
                self.touched(t);
                let nodes = self.nodes.borrow();
                if !matches!(
                    &*nodes[t.0 as usize].kind.borrow(),
                    Some(Kind::Scalar(Value::Null)) | None
                ) {
                    out.push((label, t));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database whose nodes are all read already, so that no step
    /// of a query asks the network: a node is fetched at its first
    /// touch and never again. The tree is
    /// `{"item": …, "shelf": {"room": "east"}, "title": "Iliad",
    /// "lines": 15693, "lent": false}`, with `item` a container
    /// whose listing the database refuses.
    fn read() -> FirebaseAdapter {
        let node = |path: &str, parent: Option<u64>, kind: Kind| Node {
            path: path.to_string(),
            name: path
                .rsplit('/')
                .next()
                .filter(|n| !n.is_empty())
                .map(str::to_string),
            parent: parent.map(NodeId),
            kind: RefCell::new(Some(kind)),
        };
        let scalar = |value: Value| Kind::Scalar(value);
        let nodes = vec![
            node("", None, Kind::Container((1..=5).map(NodeId).collect())),
            node("item", Some(0), Kind::Opaque),
            node("shelf", Some(0), Kind::Container(vec![NodeId(6)])),
            node("title", Some(0), scalar(Value::Str("Iliad".into()))),
            node("lines", Some(0), scalar(Value::Int(15693))),
            node("lent", Some(0), scalar(Value::Bool(false))),
            node("shelf/room", Some(2), scalar(Value::Str("east".into()))),
        ];
        let by_path = nodes
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, n)| (n.path.clone(), NodeId(i as u64)))
            .collect();
        FirebaseAdapter {
            base: "https://127.0.0.1:1/none".to_string(),
            query: String::new(),
            nodes: RefCell::new(nodes),
            by_path: RefCell::new(by_path),
            refs: Refs::new(),
        }
    }

    fn values(a: &FirebaseAdapter, q: &str) -> Vec<String> {
        match quarb::run(q, a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
        }
    }

    /// A container carries no trait, one whose listing the database
    /// refuses among them: it is a node and nothing more, its kind
    /// reads `node`, a word that is no trait, and `<!*>` selects it
    /// (the user's ruling of 2026-12-22: "No trait for this container
    /// in the four formats (JSON, YAML, TOML, CBOR, both readings),
    /// and in the Firebase, Kubernetes and PDF readers alike"). A
    /// scalar keeps its JSON type, and `:::type` answers `object` for
    /// a container as it did. A container carried `object` until
    /// 0.80: `:kind` answered "object", `<object>` selected it and
    /// `<!*>` selected nothing.
    #[test]
    fn a_container_carries_no_trait() {
        let a = read();
        assert_eq!(
            values(&a, "/* | %(:name; :kind; :traits; :::type)"),
            [
                r#"%(name = "item"; kind = "node"; traits = @(); type = "object")"#,
                r#"%(name = "shelf"; kind = "node"; traits = @(); type = "object")"#,
                r#"%(name = "title"; kind = "string"; traits = @("string"); type = "string")"#,
                r#"%(name = "lines"; kind = "number"; traits = @("number"); type = "number")"#,
                r#"%(name = "lent"; kind = "boolean"; traits = @("boolean"); type = "boolean")"#,
            ]
        );
        assert_eq!(
            values(&a, "^ | @(:kind; :traits; :::type)"),
            [r#"@("node"; @(); "object")"#]
        );
        assert_eq!(values(&a, "/*<!*>"), ["/item", "/shelf"]);
        assert_eq!(
            values(&a, "//*<*>"),
            ["/shelf/room", "/title", "/lines", "/lent"]
        );
        // the old word and the kind's word are no traits
        assert_eq!(values(&a, "//*<object> @| count"), ["0"]);
        assert_eq!(values(&a, "//*<node> @| count"), ["0"]);
        assert_eq!(values(&a, "/*[:::type = \"object\"]"), ["/item", "/shelf"]);
    }

    /// A node answers its path below the base, a step for each key,
    /// written as a step writes a name: a key that a bare step does
    /// not spell stands in quotes, as the last's here, which holds a
    /// colon and a space (the user's ruling of 2026-12-23, L123: "An
    /// identifier is steps, and every step is written as a step
    /// writes a name, in quotes where a bare name does not spell it,
    /// whatever the source and whoever made the identifier"). Until
    /// 0.80 the keys stood as the database writes them,
    /// `shelf/iliad: book 1`. The root answers none.
    #[test]
    fn a_node_answers_its_keys_a_step_each() {
        let a = read();
        // a key under the shelf that holds a colon and a space
        let keyed = "shelf/iliad: book 1";
        a.nodes.borrow_mut().push(Node {
            path: keyed.to_string(),
            name: Some("iliad: book 1".to_string()),
            parent: Some(NodeId(2)),
            kind: RefCell::new(Some(Kind::Scalar(Value::Str("Sing, goddess".into())))),
        });
        *a.nodes.borrow()[2].kind.borrow_mut() = Some(Kind::Container(vec![NodeId(6), NodeId(7)]));
        a.by_path.borrow_mut().insert(keyed.to_string(), NodeId(7));
        let ids = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(_) => Vec::new(),
        };
        assert_eq!(ids("/shelf | :dpid"), ["shelf"]);
        assert_eq!(
            ids("/shelf/* | :dpid"),
            ["shelf/room", r#"shelf/"iliad: book 1""#]
        );
        assert_eq!(ids("^ | :dpid"), [""]);
    }
}
