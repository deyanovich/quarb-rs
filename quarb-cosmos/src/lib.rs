//! Azure Cosmos DB adapter for the Quarb query engine.
//!
//! A database's containers at the root, their documents below —
//! Cosmos documents are plain JSON, so the arbor mapping is the
//! JSON adapter's, with the document's `id` as its name. System
//! fields (`_rid`, `_etag`, `_ts`, …) stay out of the tree and
//! surface as adapter metadata instead: `:::ts` (the epoch
//! last-modified), `:::rid`, `:::etag`.
//!
//! **References.** Cosmos declares no typed pointers, so `->`
//! enumerates nothing; resolve with a hint naming the target
//! container follows by-convention ids —
//! `::artist_id-->artists` runs one cross-partition
//! `SELECT * FROM c WHERE c.id = @v`. Hint-less resolution tries
//! the property's `_id` stem, pluralized bare.
//!
//! Everything loads lazily: container names at connect, a
//! container's documents on first descent (paginated, id-sorted
//! for deterministic listings). Read-only, as always.
//!
//! **Target**: `cosmos://ACCOUNT/DATABASE[?endpoint=URL]` — the
//! master (or read-only) key comes from `AZURE_COSMOS_KEY`
//! (base64, as the portal hands it out); `endpoint=URL` points
//! at an emulator or mock.

use quarb::{ArborAdapter, NodeId, Value};
use std::cell::RefCell;

/// An error connecting to or reading Cosmos DB.
#[derive(Debug, thiserror::Error)]
pub enum CosmosError {
    #[error("cosmos: {0}")]
    Api(String),
    #[error("cosmos target: {0} (expected cosmos://ACCOUNT/DATABASE[?endpoint=URL])")]
    Target(quarb::target::Quoted),
    #[error("cosmos: AZURE_COSMOS_KEY is not set (the account's base64 key)")]
    NoKey,
}

enum Kind {
    Root,
    /// A container, with the paths of its partition key as its own
    /// description gives them (`/customerId`; none where it gives
    /// none).
    Container {
        name: String,
        key: Vec<String>,
    },
    Doc {
        body: serde_json::Value,
    },
    Field {
        value: serde_json::Value,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A Cosmos database, exposed as an arbor.
pub struct CosmosAdapter {
    key: Vec<u8>,
    endpoint: String,
    database: String,
    nodes: RefCell<Vec<Node>>,
}

impl CosmosAdapter {
    /// Connect to `cosmos://ACCOUNT/DATABASE`; one collection
    /// listing probes the account.
    pub fn connect(target: &str) -> Result<Self, CosmosError> {
        let rest = target
            .strip_prefix("cosmos://")
            .ok_or_else(|| CosmosError::Target(quarb::target::Quoted::of(target)))?;
        let (path, query) = match rest.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (rest, None),
        };
        let (account, database) = path
            .split_once('/')
            .filter(|(a, d)| !a.is_empty() && !d.is_empty())
            .ok_or_else(|| CosmosError::Target(quarb::target::Quoted::of(target)))?;
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(query, &["endpoint"]) {
            return Err(CosmosError::Target(quarb::target::Quoted::of(&why)));
        }
        let param = |k: &str| {
            query.and_then(|q| {
                q.split('&')
                    .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
            })
        };
        let endpoint = param("endpoint")
            .map(|e| e.trim_end_matches('/').to_string())
            .unwrap_or_else(|| format!("https://{account}.documents.azure.com"));
        let key = std::env::var("AZURE_COSMOS_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .and_then(|k| quarb::base64_decode(k.trim()))
            .ok_or(CosmosError::NoKey)?;
        let adapter = CosmosAdapter {
            key,
            endpoint,
            database: database.to_string(),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
        };
        let db = adapter.database.clone();
        let resp = adapter.get(
            &format!("dbs/{db}/colls"),
            "colls",
            &format!("dbs/{db}"),
            &[],
        )?;
        let mut names: Vec<(String, Vec<String>)> = resp
            .pointer("/DocumentCollections")
            .and_then(|v| v.as_array())
            .map(|cs| {
                cs.iter()
                    .filter_map(|c| {
                        let name = c.pointer("/id")?.as_str()?.to_string();
                        let key = c
                            .pointer("/partitionKey/paths")
                            .and_then(|paths| paths.as_array())
                            .map(|paths| {
                                paths
                                    .iter()
                                    .filter_map(|path| path.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some((name, key))
                    })
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        let ids: Vec<NodeId> = names
            .into_iter()
            .map(|(name, key)| {
                adapter.push(Node {
                    kind: Kind::Container {
                        name: name.clone(),
                        key,
                    },
                    name: Some(name),
                    parent: Some(NodeId(0)),
                    children: RefCell::new(None),
                })
            })
            .collect();
        *adapter.nodes.borrow()[0].children.borrow_mut() = Some(ids);
        Ok(adapter)
    }

    /// A human-readable locator: `/container/id…`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    /// The master-key authorization for one request.
    fn auth(&self, verb: &str, resource_type: &str, resource_link: &str, date: &str) -> String {
        let string_to_sign = format!(
            "{}\n{}\n{}\n{}\n\n",
            verb.to_lowercase(),
            resource_type,
            resource_link,
            date.to_lowercase()
        );
        let sig = quarb::base64(&hmac_sha256(&self.key, string_to_sign.as_bytes()));
        // The header value is the URL-encoded token triple.
        let raw = format!("type=master&ver=1.0&sig={sig}");
        let mut out = String::new();
        for b in raw.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char)
                }
                other => out.push_str(&format!("%{other:02X}")),
            }
        }
        out
    }

    fn get(
        &self,
        path: &str,
        resource_type: &str,
        resource_link: &str,
        extra: &[(&str, &str)],
    ) -> Result<serde_json::Value, CosmosError> {
        self.request("GET", path, resource_type, resource_link, None, extra)
    }

    fn request(
        &self,
        verb: &str,
        path: &str,
        resource_type: &str,
        resource_link: &str,
        body: Option<&str>,
        extra: &[(&str, &str)],
    ) -> Result<serde_json::Value, CosmosError> {
        let date = rfc1123_now();
        let auth = self.auth(verb, resource_type, resource_link, &date);
        let url = format!("{}/{path}", self.endpoint);
        let mut req = match verb {
            "POST" => quarb_http::agent().post(&url),
            _ => quarb_http::agent().get(&url),
        };
        req = req
            .set("authorization", &auth)
            .set("x-ms-date", &date)
            .set("x-ms-version", "2018-12-31");
        for (k, v) in extra {
            req = req.set(k, v);
        }
        let result = match body {
            Some(b) => req.send_string(b),
            None => req.call(),
        };
        let resp = match result {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let text = quarb::source::text_from_reader(r.into_reader()).unwrap_or_default();
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v.pointer("/message")
                            .and_then(|m| m.as_str())
                            .map(str::to_string)
                    })
                    .unwrap_or(text);
                return Err(CosmosError::Api(format!("{verb} {path}: {code}: {msg}")));
            }
            Err(e) => return Err(CosmosError::Api(format!("{verb} {path}: {e}"))),
        };
        let continuation = resp.header("x-ms-continuation").map(str::to_string);
        let mut v: serde_json::Value = serde_json::from_str(
            &quarb::source::text_from_reader(resp.into_reader())
                .map_err(|e| CosmosError::Api(format!("{verb} {path}: reading: {e}")))?,
        )
        .map_err(|e| CosmosError::Api(format!("{verb} {path}: parsing: {e}")))?;
        if let (Some(c), Some(obj)) = (continuation, v.as_object_mut()) {
            obj.insert("__continuation".into(), c.into());
        }
        Ok(v)
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    fn kids_of(&self, node: NodeId) -> Vec<NodeId> {
        enum Plan {
            Done(Vec<NodeId>),
            Leaf,
            Container(String),
            Doc(serde_json::Value),
            Field(serde_json::Value),
        }
        let plan = {
            let nodes = self.nodes.borrow();
            let n = &nodes[node.0 as usize];
            if let Some(k) = &*n.children.borrow() {
                Plan::Done(k.clone())
            } else {
                match &n.kind {
                    Kind::Root => Plan::Leaf,
                    Kind::Container { name, .. } => Plan::Container(name.clone()),
                    Kind::Doc { body, .. } => Plan::Doc(body.clone()),
                    Kind::Field { value } => Plan::Field(value.clone()),
                }
            }
        };
        let made = match plan {
            Plan::Done(k) => return k,
            Plan::Leaf => Vec::new(),
            Plan::Container(name) => self.docs_of(&name, node).unwrap_or_default(),
            Plan::Doc(body) => self.json_children(&body, node, true),
            Plan::Field(value) => self.json_children(&value, node, false),
        };
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(made.clone());
        made
    }

    fn json_children(
        &self,
        v: &serde_json::Value,
        parent: NodeId,
        skip_system: bool,
    ) -> Vec<NodeId> {
        match v {
            serde_json::Value::Object(o) => o
                .iter()
                .filter(|(k, _)| !(skip_system && k.starts_with('_')))
                .map(|(k, val)| {
                    self.push(Node {
                        kind: Kind::Field { value: val.clone() },
                        name: Some(k.clone()),
                        parent: Some(parent),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            serde_json::Value::Array(a) => a
                .iter()
                // (an item is named by its place, as every list's is:
                // `quarb::item_name`)
                .enumerate()
                .map(|(i, val)| {
                    self.push(Node {
                        kind: Kind::Field { value: val.clone() },
                        name: Some(quarb::item_name(i)),
                        parent: Some(parent),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// One container's documents (paginated, id-sorted).
    fn docs_of(&self, container: &str, parent: NodeId) -> Result<Vec<NodeId>, CosmosError> {
        let db = &self.database;
        let link = format!("dbs/{db}/colls/{container}");
        let mut docs: Vec<serde_json::Value> = Vec::new();
        let mut continuation: Option<String> = None;
        loop {
            let mut extra: Vec<(&str, &str)> = Vec::new();
            let c = continuation.clone();
            if let Some(c) = &c {
                extra.push(("x-ms-continuation", c.as_str()));
            }
            let resp = self.get(&format!("{link}/docs"), "docs", &link, &extra)?;
            if let Some(ds) = resp.pointer("/Documents").and_then(|v| v.as_array()) {
                docs.extend(ds.iter().cloned());
            }
            continuation = resp
                .pointer("/__continuation")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if continuation.is_none() {
                break;
            }
        }
        docs.sort_by_key(|d| {
            d.pointer("/id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        });
        Ok(docs
            .into_iter()
            .map(|d| {
                let id = d
                    .pointer("/id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                self.push(Node {
                    kind: Kind::Doc { body: d },
                    name: Some(id),
                    parent: Some(parent),
                    children: RefCell::new(None),
                })
            })
            .collect())
    }

    /// One document by id, via a cross-partition query.
    fn fetch(&self, container: &str, id_value: &Value) -> Option<NodeId> {
        let db = &self.database;
        let link = format!("dbs/{db}/colls/{container}");
        let body = serde_json::json!({
            "query": "SELECT * FROM c WHERE c.id = @v",
            "parameters": [{ "name": "@v", "value": id_value.to_string() }],
        })
        .to_string();
        let resp = self
            .request(
                "POST",
                &format!("{link}/docs"),
                "docs",
                &link,
                Some(&body),
                &[
                    ("x-ms-documentdb-isquery", "true"),
                    ("content-type", "application/query+json"),
                    ("x-ms-documentdb-query-enablecrosspartition", "true"),
                ],
            )
            .ok()?;
        let doc = resp.pointer("/Documents/0").cloned()?;
        let id = doc
            .pointer("/id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        // (the document stands under its container, as one reached
        // by steps does: with no parent its path left the container
        // out)
        let parent = {
            let nodes = self.nodes.borrow();
            let containers = nodes[0].children.borrow();
            containers
                .iter()
                .flatten()
                .copied()
                .find(|id| nodes[id.0 as usize].name.as_deref() == Some(container))
        };
        Some(self.push(Node {
            kind: Kind::Doc { body: doc },
            name: Some(id),
            parent,
            children: RefCell::new(None),
        }))
    }
}

/// The kind word of a JSON value held by a field node (spec: Traits):
/// `list` for an array, and a scalar's type. An object has none: the
/// container that holds its members under names is a node and nothing
/// more, so it carries no trait, its kind reads `node` and `<!*>`
/// selects it (the user's ruling of 2026-12-22, AT9: "In quarb, arrays
/// are @-prefixed, scalars are properties, and objects are nodes",
/// which lang reads as of the container and of no format). The word
/// was `map` until 0.80.
fn json_kind(v: &serde_json::Value) -> Option<&'static str> {
    match v {
        serde_json::Value::Object(_) => None,
        serde_json::Value::Array(_) => Some("list"),
        v => Some(
            scalar(v)
                .map(|s| quarb::adapter::value_kind(&s))
                .unwrap_or("null"),
        ),
    }
}

fn scalar(v: &serde_json::Value) -> Option<Value> {
    match v {
        serde_json::Value::String(s) => Some(Value::Str(s.clone())),
        serde_json::Value::Bool(b) => Some(Value::Bool(*b)),
        serde_json::Value::Number(n) => Some(if let Some(i) = n.as_i64() {
            Value::Int(i)
        } else {
            Value::Float(n.as_f64().unwrap_or(f64::NAN))
        }),
        serde_json::Value::Null => Some(Value::Null),
        _ => None,
    }
}

impl ArborAdapter for CosmosAdapter {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.kids_of(node)
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The containers are a set under their names, a container's
    /// documents a set under their `id`s, which are the data's own
    /// keys, and a document's fields a set under their names (spec:
    /// Digests, "The chain and the nesting"): the same data in the
    /// store and in a JSON file nests alike.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::Container { .. } | Kind::Doc { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
            _ => None,
        }
    }

    /// The siblings of a node were read with it, so the names that
    /// repeat among them are told apart for nothing.
    fn siblings_held(&self, parent: NodeId) -> bool {
        self.nodes.borrow()[parent.0 as usize]
            .children
            .borrow()
            .is_some()
    }

    /// The document the node is, or stands in: its container and its
    /// `id`, `orders/o-1`, the levels between the mount and the datum
    /// (the mount names the account and the database). An `id` is one
    /// of a partition alone: where the container's partition key is
    /// another field, its value stands before the `id`,
    /// `orders/ada/o-1`, as a DynamoDB item's sort key stands after
    /// its partition key. The `_rid` is at `:::rid`.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let nodes = self.nodes.borrow();
        let text = |v: &serde_json::Value| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Null => None,
            other => Some(other.to_string()),
        };
        let mut at = Some(node);
        let mut dpid = None;
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Doc { body } = &n.kind {
                let container = n.parent.and_then(|p| match &nodes[p.0 as usize].kind {
                    Kind::Container { name, key } => Some((name, key)),
                    _ => None,
                });
                dpid = container.and_then(|(name, key)| {
                    let id = body.pointer("/id").and_then(text)?;
                    let partition = key
                        .iter()
                        .filter(|path| path.as_str() != "/id")
                        .filter_map(|path| body.pointer(path).and_then(text));
                    Some(
                        std::iter::once(name.clone())
                            .chain(partition)
                            .chain(std::iter::once(id))
                            .map(|step| quarb::step_name(&step))
                            .collect::<Vec<_>>()
                            .join("/"),
                    )
                });
                break;
            }
            at = n.parent;
        }
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    /// `<container>`, `<document>`, `<list>`, or the scalar's kind.
    /// An object among a document's fields carries no trait
    /// ([`json_kind`]); a document keeps `<document>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["database".into()],
            Kind::Container { .. } => vec!["container".into()],
            Kind::Doc { .. } => vec!["document".into()],
            Kind::Field { value } => json_kind(value).map(String::from).into_iter().collect(),
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { body, .. } => {
                if name.starts_with('_') {
                    return None;
                }
                body.pointer(&format!("/{name}")).and_then(scalar)
            }
            Kind::Field { value } => value.pointer(&format!("/{name}")).and_then(scalar),
            _ => None,
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field { value } => scalar(value),
            _ => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["ts", "rid", "etag"]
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
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Doc { body, .. } => match key {
                "ts" => body.pointer("/_ts").and_then(scalar),
                "rid" => body.pointer("/_rid").and_then(scalar),
                "etag" => body.pointer("/_etag").and_then(scalar),
                _ => None,
            },
            _ => None,
        }
    }

    /// With no label written, a referrer's property is also read as
    /// a key into the container the asked-about node stands in.
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        self.parent(target).and_then(|p| self.name(p))
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        let value = self.property(node, property)?;
        let candidates: Vec<String> = match hint {
            Some(h) => vec![h.to_string()],
            None => {
                let stem = property.strip_suffix("_id").unwrap_or(property);
                vec![format!("{stem}s"), stem.to_string()]
            }
        };
        let containers: Vec<String> = {
            let nodes = self.nodes.borrow();
            let root_kids = nodes[0].children.borrow().clone().unwrap_or_default();
            root_kids
                .iter()
                .filter_map(|id| nodes[id.0 as usize].name.clone())
                .collect()
        };
        for c in candidates {
            if containers.iter().any(|t| t == &c)
                && let Some(id) = self.fetch(&c, &value)
            {
                return Some(id);
            }
        }
        None
    }
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&quarb::sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let inner = quarb::sha256(&[ipad.as_slice(), msg].concat());
    quarb::sha256(&[opad.as_slice(), &inner].concat())
}

/// The current instant as an RFC 1123 date, for `x-ms-date`.
fn rfc1123_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock before 1970")
        .as_secs();
    let days = (secs / 86400) as i64;
    let (h, mi, sec) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    let weekday =
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][((days + 4).rem_euclid(7)) as usize];
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(mo - 1) as usize];
    format!("{weekday}, {d:02} {month} {y} {h:02}:{mi:02}:{sec:02} GMT")
}
