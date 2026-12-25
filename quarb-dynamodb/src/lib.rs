//! Amazon DynamoDB adapter for the Quarb query engine.
//!
//! An account's tables at the root, a table's items as its
//! children, and each item's attribute tree below it — DynamoDB
//! attribute values are already tree-shaped (maps and lists all
//! the way down), so the arbor mapping is the identity the
//! format was waiting for.
//!
//! **Naming.** Items are named by their partition (hash) key
//! value. Tables with a sort (range) key may repeat a name —
//! exactly as `/row` repeats in CSV — and the sort key stays a
//! property to filter on:
//! `/music/'Beatles'[::song = "Help!"]::year`. `:::hash-key` /
//! `:::range-key` on a table name the schema; `:index` is the
//! stable position within the (key-sorted, deterministic) scan. A
//! node's path tells two items of one name apart by their ordinal,
//! `/music/Beatles[2]`.
//!
//! **Identifier.** An item's `:dpid` is its table and its primary
//! key, the sort key where the table has one, `music/Beatles/Help!`;
//! what stands in its attributes answers the same.
//!
//! **References.** DynamoDB declares no foreign keys, so `->`
//! enumerates nothing; the by-convention pointers single-table
//! and multi-table designs use resolve with a hint naming the
//! target table: `::artist_id-->artists` fetches the item whose
//! partition key equals the value (a `GetItem`, not a scan).
//! Hint-less resolution falls back to the property name minus a
//! trailing `_id`, pluralized bare (`::artist_id-->` tries the
//! `artist` and `artists` tables).
//!
//! **Scalars are properties AND leaves** (the dual-exposure
//! doctrine): `::year` reads a top-level attribute; `/year` is
//! the same value as a leaf; maps and lists descend as
//! subtrees.
//!
//! Everything loads lazily: table names at connect, a table's
//! key schema on first touch, its items on first descent (one
//! paginated `Scan`, then sorted by key so listings are
//! deterministic). Read-only, as always.
//!
//! **Target**: `dynamodb://[REGION][?endpoint=URL]` — region
//! from the target, else the standard chain (`AWS_REGION`,
//! `~/.aws/config`, `us-east-1`); credentials from the standard
//! chain (see `quarb-aws`). `endpoint=URL` points at
//! DynamoDB Local or any compatible endpoint.

use quarb::{ArborAdapter, NodeId, Value};
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading DynamoDB.
#[derive(Debug, thiserror::Error)]
pub enum DynamodbError {
    #[error("dynamodb: {0}")]
    Api(String),
    #[error("dynamodb target: {0} (expected dynamodb://[REGION][?endpoint=URL])")]
    Target(quarb::target::Quoted),
    #[error(
        "dynamodb: no credentials in the chain (set AWS_ACCESS_KEY_ID / AWS_SECRET_ACCESS_KEY or ~/.aws/credentials)"
    )]
    NoCredentials,
}

/// One attribute value, decoded from the wire's tagged form.
#[derive(Clone)]
enum Field {
    Scalar(Value),
    Map(Vec<(String, Field)>),
    List(Vec<Field>),
}

enum Kind {
    Root,
    Table {
        name: String,
    },
    /// An item: its table, its display name (hash-key value),
    /// and its decoded attributes.
    Item {
        table: String,
        /// The primary key's values as texts, the hash key's first.
        key: Vec<String>,
        attrs: Vec<(String, Field)>,
    },
    /// A node inside an item's attribute tree.
    Field {
        value: Field,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A DynamoDB endpoint, exposed as an arbor.
pub struct DynamodbAdapter {
    creds: quarb_aws::Credentials,
    region: String,
    endpoint: String,
    nodes: RefCell<Vec<Node>>,
    /// table → (hash key, range key) once described.
    schema: RefCell<HashMap<String, (String, Option<String>)>>,
}

impl DynamodbAdapter {
    /// Connect to `dynamodb://…`; one `ListTables` probes the
    /// endpoint and fills the root.
    pub fn connect(target: &str) -> Result<Self, DynamodbError> {
        let rest = target
            .strip_prefix("dynamodb://")
            .or_else(|| target.strip_prefix("dynamodb:"))
            .ok_or_else(|| DynamodbError::Target(quarb::target::Quoted::of(target)))?;
        let (path, query) = match rest.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (rest, None),
        };
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(query, &["endpoint"]) {
            return Err(DynamodbError::Target(quarb::target::Quoted::of(&why)));
        }
        let param = |k: &str| {
            query.and_then(|q| {
                q.split('&')
                    .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
            })
        };
        let region = quarb_aws::region(if path.is_empty() { None } else { Some(path) });
        let endpoint = param("endpoint")
            .map(|e| e.trim_end_matches('/').to_string())
            .unwrap_or_else(|| format!("https://dynamodb.{region}.amazonaws.com"));
        let creds = quarb_aws::load_credentials().ok_or(DynamodbError::NoCredentials)?;
        let adapter = DynamodbAdapter {
            creds,
            region,
            endpoint,
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            schema: RefCell::new(HashMap::new()),
        };
        // Probe: list the tables now, so a bad endpoint fails at
        // connect rather than mid-query.
        let mut names = Vec::new();
        let mut start: Option<String> = None;
        loop {
            let mut body = serde_json::Map::new();
            if let Some(s) = &start {
                body.insert("ExclusiveStartTableName".into(), s.clone().into());
            }
            let resp = adapter.call("ListTables", &serde_json::Value::Object(body))?;
            if let Some(ts) = resp.pointer("/TableNames").and_then(|v| v.as_array()) {
                names.extend(ts.iter().filter_map(|t| t.as_str().map(str::to_string)));
            }
            start = resp
                .pointer("/LastEvaluatedTableName")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if start.is_none() {
                break;
            }
        }
        names.sort();
        let ids: Vec<NodeId> = names
            .into_iter()
            .map(|name| {
                adapter.push(Node {
                    kind: Kind::Table { name: name.clone() },
                    name: Some(name),
                    parent: Some(NodeId(0)),
                    children: RefCell::new(None),
                })
            })
            .collect();
        *adapter.nodes.borrow()[0].children.borrow_mut() = Some(ids);
        Ok(adapter)
    }

    /// A human-readable locator: `table/hash-key-value…`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    fn call(&self, op: &str, body: &serde_json::Value) -> Result<serde_json::Value, DynamodbError> {
        let payload = body.to_string();
        let target = format!("DynamoDB_20120810.{op}");
        let extra = [
            ("content-type", "application/x-amz-json-1.0"),
            ("x-amz-target", target.as_str()),
        ];
        let headers = quarb_aws::sign(
            &self.creds,
            "POST",
            &self.endpoint,
            &self.region,
            "dynamodb",
            payload.as_bytes(),
            &extra,
        );
        let mut req = quarb_http::agent().post(&self.endpoint);
        for (k, v) in &headers {
            if k != "host" {
                req = req.set(k, v);
            }
        }
        let resp = match req.send_string(&payload) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let text = quarb::source::text_from_reader(r.into_reader()).unwrap_or_default();
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v.pointer("/message")
                            .or_else(|| v.pointer("/Message"))
                            .and_then(|m| m.as_str())
                            .map(str::to_string)
                    })
                    .unwrap_or(text);
                return Err(DynamodbError::Api(format!("{op}: {code}: {msg}")));
            }
            Err(e) => return Err(DynamodbError::Api(format!("{op}: {e}"))),
        };
        serde_json::from_str(
            &quarb::source::text_from_reader(resp.into_reader())
                .map_err(|e| DynamodbError::Api(format!("{op}: reading response: {e}")))?,
        )
        .map_err(|e| DynamodbError::Api(format!("{op}: parsing response: {e}")))
    }

    /// The table's (hash, range) key names, described once.
    fn keys_of(&self, table: &str) -> Result<(String, Option<String>), DynamodbError> {
        if let Some(k) = self.schema.borrow().get(table) {
            return Ok(k.clone());
        }
        let resp = self.call("DescribeTable", &serde_json::json!({ "TableName": table }))?;
        let mut hash = String::new();
        let mut range = None;
        if let Some(ks) = resp.pointer("/Table/KeySchema").and_then(|v| v.as_array()) {
            for k in ks {
                let name = k
                    .pointer("/AttributeName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                match k.pointer("/KeyType").and_then(|v| v.as_str()) {
                    Some("HASH") => hash = name,
                    Some("RANGE") => range = Some(name),
                    _ => {}
                }
            }
        }
        let out = (hash, range);
        self.schema
            .borrow_mut()
            .insert(table.to_string(), out.clone());
        Ok(out)
    }

    fn push(&self, node: Node) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(node);
        id
    }

    /// Materialize a container's children, lazily. The plan is
    /// extracted first so the arena borrow is released before
    /// any child pushes re-borrow it mutably.
    fn kids_of(&self, node: NodeId) -> Vec<NodeId> {
        enum Plan {
            Done(Vec<NodeId>),
            Leaf,
            Table(String),
            Entries(Vec<(String, Field)>),
            List(Vec<Field>),
        }
        let plan = {
            let nodes = self.nodes.borrow();
            let n = &nodes[node.0 as usize];
            if let Some(k) = &*n.children.borrow() {
                Plan::Done(k.clone())
            } else {
                match &n.kind {
                    Kind::Root => Plan::Leaf, // filled at connect
                    Kind::Table { name } => Plan::Table(name.clone()),
                    Kind::Item { attrs, .. } => Plan::Entries(attrs.clone()),
                    Kind::Field { value } => match value {
                        Field::Map(entries) => Plan::Entries(entries.clone()),
                        Field::List(items) => Plan::List(items.clone()),
                        Field::Scalar(_) => Plan::Leaf,
                    },
                }
            }
        };
        let made = match plan {
            Plan::Done(k) => return k,
            Plan::Leaf => Vec::new(),
            // Refused and left uncached.
            Plan::Table(name) => match self.scan(name.clone(), node) {
                Ok(items) => items,
                Err(e) => {
                    quarb::record_refusal(format!("dynamodb: scanning table {name}: {e}"));
                    return Vec::new();
                }
            },
            Plan::Entries(entries) => self.field_children(&entries, node),
            Plan::List(items) => items
                .into_iter()
                // (an item is named by its place, as every list's is:
                // `quarb::item_name`)
                .enumerate()
                .map(|(i, f)| {
                    self.push(Node {
                        kind: Kind::Field { value: f },
                        name: Some(quarb::item_name(i)),
                        parent: Some(node),
                        children: RefCell::new(None),
                    })
                })
                .collect(),
        };
        *self.nodes.borrow()[node.0 as usize].children.borrow_mut() = Some(made.clone());
        made
    }

    fn field_children(&self, entries: &[(String, Field)], parent: NodeId) -> Vec<NodeId> {
        entries
            .iter()
            .map(|(k, f)| {
                self.push(Node {
                    kind: Kind::Field { value: f.clone() },
                    name: Some(k.clone()),
                    parent: Some(parent),
                    children: RefCell::new(None),
                })
            })
            .collect()
    }

    /// One full (paginated) scan of a table, key-sorted for
    /// deterministic listings.
    fn scan(&self, table: String, parent: NodeId) -> Result<Vec<NodeId>, DynamodbError> {
        let (hash, range) = self.keys_of(&table)?;
        let mut raw: Vec<serde_json::Value> = Vec::new();
        let mut start: Option<serde_json::Value> = None;
        loop {
            let mut body = serde_json::Map::new();
            body.insert("TableName".into(), table.clone().into());
            if let Some(s) = &start {
                body.insert("ExclusiveStartKey".into(), s.clone());
            }
            let resp = self.call("Scan", &serde_json::Value::Object(body))?;
            if let Some(items) = resp.pointer("/Items").and_then(|v| v.as_array()) {
                raw.extend(items.iter().cloned());
            }
            start = resp
                .pointer("/LastEvaluatedKey")
                .cloned()
                .filter(|v| v.as_object().map(|o| !o.is_empty()).unwrap_or(false));
            if start.is_none() {
                break;
            }
        }
        let key_of = |item: &serde_json::Value| {
            let h = item
                .pointer(&format!("/{hash}"))
                .map(decode_scalar_text)
                .unwrap_or_default();
            let r = range
                .as_ref()
                .and_then(|r| item.pointer(&format!("/{r}")))
                .map(decode_scalar_text)
                .unwrap_or_default();
            (h, r)
        };
        raw.sort_by_key(key_of);
        Ok(raw
            .into_iter()
            .map(|item| {
                let (h, r) = key_of(&item);
                let attrs = decode_map(&item);
                let mut key = vec![h.clone()];
                key.extend(range.is_some().then_some(r));
                self.push(Node {
                    kind: Kind::Item {
                        table: table.clone(),
                        key,
                        attrs,
                    },
                    name: Some(h),
                    parent: Some(parent),
                    children: RefCell::new(None),
                })
            })
            .collect())
    }

    /// Fetch one item by partition key (`GetItem` needs the full
    /// primary key, so tables with a range key resolve via a
    /// key-condition `Query` instead, taking the first item).
    fn fetch(&self, table: &str, key_value: &Value) -> Option<NodeId> {
        let (hash, range) = quarb::fetched_opt(
            || self.keys_of(table),
            || format!("dynamodb: describing table {table}"),
        )?;
        if hash.is_empty() {
            return None;
        }
        let attr = encode_scalar(key_value);
        let item = if range.is_none() {
            self.call(
                "GetItem",
                &serde_json::json!({ "TableName": table, "Key": { hash.clone(): attr } }),
            )
            .ok()?
            .pointer("/Item")
            .cloned()?
        } else {
            let resp = self
                .call(
                    "Query",
                    &serde_json::json!({
                        "TableName": table,
                        "KeyConditionExpression": "#k = :v",
                        "ExpressionAttributeNames": { "#k": hash },
                        "ExpressionAttributeValues": { ":v": attr },
                        "Limit": 1,
                    }),
                )
                .ok()?;
            resp.pointer("/Items/0").cloned()?
        };
        if !item.is_object() || item.as_object().is_some_and(|o| o.is_empty()) {
            return None;
        }
        let attrs = decode_map(&item);
        let name = item
            .pointer(&format!("/{hash}"))
            .map(decode_scalar_text)
            .unwrap_or_default();
        let mut key = vec![name.clone()];
        key.extend(range.as_ref().map(|r| {
            item.pointer(&format!("/{r}"))
                .map(decode_scalar_text)
                .unwrap_or_default()
        }));
        // (the item stands under its table, as one reached by steps
        // does: with no parent its path left the table out)
        let parent = {
            let nodes = self.nodes.borrow();
            let tables = nodes[0].children.borrow();
            tables
                .iter()
                .flatten()
                .copied()
                .find(|id| nodes[id.0 as usize].name.as_deref() == Some(table))
        };
        Some(self.push(Node {
            kind: Kind::Item {
                table: table.to_string(),
                key,
                attrs,
            },
            name: Some(name),
            parent,
            children: RefCell::new(None),
        }))
    }
}

/// Decode a wire attribute value (`{"S": …}`, `{"N": …}`, …).
fn decode(av: &serde_json::Value) -> Field {
    let Some(obj) = av.as_object() else {
        return Field::Scalar(Value::Null);
    };
    let Some((tag, inner)) = obj.iter().next() else {
        return Field::Scalar(Value::Null);
    };
    match tag.as_str() {
        "S" => Field::Scalar(Value::Str(inner.as_str().unwrap_or_default().into())),
        "N" => Field::Scalar(number(inner.as_str().unwrap_or_default())),
        "BOOL" => Field::Scalar(Value::Bool(inner.as_bool().unwrap_or(false))),
        "NULL" => Field::Scalar(Value::Null),
        "B" => Field::Scalar(Value::Str(inner.as_str().unwrap_or_default().into())),
        "M" => Field::Map(decode_map(inner)),
        "L" => Field::List(
            inner
                .as_array()
                .map(|a| a.iter().map(decode).collect())
                .unwrap_or_default(),
        ),
        "SS" | "BS" => Field::List(
            inner
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|s| Field::Scalar(Value::Str(s.as_str().unwrap_or_default().into())))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        "NS" => Field::List(
            inner
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|s| Field::Scalar(number(s.as_str().unwrap_or_default())))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        _ => Field::Scalar(Value::Null),
    }
}

fn decode_map(m: &serde_json::Value) -> Vec<(String, Field)> {
    let mut out: Vec<(String, Field)> = m
        .as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The display text of a wire scalar (for item names and sort
/// keys).
fn decode_scalar_text(av: &serde_json::Value) -> String {
    match decode(av) {
        Field::Scalar(v) => v.to_string(),
        _ => String::new(),
    }
}

/// Encode a Quarb value as the wire scalar for key lookups.
fn encode_scalar(v: &Value) -> serde_json::Value {
    match v {
        Value::Int(n) => serde_json::json!({ "N": n.to_string() }),
        Value::Float(f) => serde_json::json!({ "N": f.to_string() }),
        Value::Bool(b) => serde_json::json!({ "BOOL": b }),
        other => serde_json::json!({ "S": other.to_string() }),
    }
}

fn number(s: &str) -> Value {
    if let Ok(i) = s.parse::<i64>() {
        Value::Int(i)
    } else if let Ok(f) = s.parse::<f64>() {
        Value::Float(f)
    } else {
        Value::Str(s.to_string())
    }
}

impl Field {
    fn scalar(&self) -> Option<Value> {
        match self {
            Field::Scalar(v) => Some(v.clone()),
            _ => None,
        }
    }
}

impl ArborAdapter for DynamodbAdapter {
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

    /// The tables are a set under their names, a table's items a set
    /// under their keys, and an item's attributes a set under their
    /// names (spec: Digests, "The chain and the nesting"). An item is
    /// named by its partition key's value. Where the table has a sort
    /// key too, the items of one partition share a name and stand in
    /// the order of their sort keys, a table being listed in the order
    /// of its keys whatever order a scan gave.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::Table { .. } | Kind::Item { .. } => {
                Some(quarb::adapter::ChildrenStand::Members)
            }
            _ => None,
        }
    }

    /// A table's items are read whole before one of them is a node,
    /// so their repeated partition keys are told apart for nothing.
    fn siblings_held(&self, parent: NodeId) -> bool {
        self.nodes.borrow()[parent.0 as usize]
            .children
            .borrow()
            .is_some()
    }

    /// The item the node is, or stands in: `table/hash-key`, and the sort
    /// key after it where the table has one.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let nodes = self.nodes.borrow();
        let mut at = Some(node);
        while let Some(id) = at {
            let n = &nodes[id.0 as usize];
            if let Kind::Item { table, key, .. } = &n.kind {
                return quarb::Provenance {
                    dpid: Some(
                        std::iter::once(table)
                            .chain(key)
                            .map(|step| quarb::step_name(step))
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

    /// `<table>`, `<item>`, `<list>`, or the scalar's kind. A map among
    /// an item's attributes carries no trait: the container that holds
    /// its members under names is a node and nothing more, so its kind
    /// reads `node` and `<!*>` selects it (the user's ruling of
    /// 2026-12-22, AT9: "In quarb, arrays are @-prefixed, scalars are
    /// properties, and objects are nodes", which lang reads as of the
    /// container and of no format). It carried `map` until 0.80. An
    /// item keeps `<item>`.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["database".into()],
            Kind::Table { .. } => vec!["table".into()],
            Kind::Item { .. } => vec!["item".into()],
            Kind::Field { value } => match value {
                Field::Map(_) => Vec::new(),
                Field::List(_) => vec!["list".into()],
                Field::Scalar(v) => vec![quarb::adapter::value_kind(v).into()],
            },
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Item { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, f)| f.scalar()),
            Kind::Field {
                value: Field::Map(entries),
            } => entries
                .iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, f)| f.scalar()),
            _ => None,
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Field { value } => value.scalar(),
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
        let (table_name, item_table) = {
            let nodes = self.nodes.borrow();
            match &nodes[node.0 as usize].kind {
                Kind::Table { name } => (Some(name.clone()), None),
                Kind::Item { table, .. } => (None, Some(table.clone())),
                _ => (None, None),
            }
        };
        match (table_name, item_table, key) {
            (Some(t), _, "hash-key") => self.keys_of(&t).ok().map(|(h, _)| Value::Str(h)),
            (Some(t), _, "range-key") => self.keys_of(&t).ok().and_then(|(_, r)| r.map(Value::Str)),
            (_, Some(t), "table") => Some(Value::Str(t)),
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
        let tables: Vec<String> = {
            let nodes = self.nodes.borrow();
            let root_kids = nodes[0].children.borrow().clone().unwrap_or_default();
            root_kids
                .iter()
                .filter_map(|id| nodes[id.0 as usize].name.clone())
                .collect()
        };
        for c in candidates {
            if tables.iter().any(|t| t == &c) {
                if let Some(id) = self.fetch(&c, &value) {
                    return Some(id);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database whose one table and one item are read already, so
    /// that no step of a query asks the service: a table whose items
    /// are kept is not scanned again.
    fn read() -> DynamodbAdapter {
        let node =
            |kind: Kind, name: Option<&str>, parent: Option<u64>, kids: Option<Vec<u64>>| Node {
                kind,
                name: name.map(str::to_string),
                parent: parent.map(NodeId),
                children: RefCell::new(kids.map(|k| k.into_iter().map(NodeId).collect())),
            };
        let attrs = decode_map(&serde_json::json!({
            "id": {"S": "epic"},
            "shelf": {"M": {"title": {"S": "Iliad"}, "lines": {"N": "15693"}}},
            "authors": {"L": [{"S": "Homer"}, {"M": {"name": {"S": "Herodotus"}}}]},
        }));
        DynamodbAdapter {
            creds: quarb_aws::Credentials {
                access_key: String::new(),
                secret_key: String::new(),
                session_token: None,
            },
            region: String::new(),
            endpoint: String::new(),
            nodes: RefCell::new(vec![
                node(Kind::Root, None, None, Some(vec![1])),
                node(
                    Kind::Table {
                        name: "library".into(),
                    },
                    Some("library"),
                    Some(0),
                    Some(vec![2]),
                ),
                node(
                    Kind::Item {
                        table: "library".into(),
                        key: vec!["epic".into()],
                        attrs,
                    },
                    Some("epic"),
                    Some(1),
                    None,
                ),
            ]),
            schema: RefCell::new(HashMap::new()),
        }
    }

    /// A map among an item's attributes carries no trait: it is a node
    /// and nothing more, so its kind reads `node`, a word that is no
    /// trait, and `<!*>` selects it (the user's ruling of 2026-12-22,
    /// AT9: "In quarb, arrays are @-prefixed, scalars are properties,
    /// and objects are nodes", which lang reads as of the container and
    /// of no format). A list keeps `list`, a scalar its type, and an
    /// item `item`. It carried `map` until 0.80: `:kind` answered
    /// "map", `<map>` selected it and `<!*>` selected nothing.
    #[test]
    fn a_map_carries_no_trait() {
        let a = read();
        let run = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
        };
        // a map under a key and a map in a list
        for map in ["/library/epic/shelf", "/library/epic/authors/2"] {
            assert_eq!(
                run(&format!("{map} | @(:kind; :traits)")),
                [r#"@("node"; @())"#],
                "{map}"
            );
        }
        assert_eq!(
            run("//*<!*>"),
            ["/library/epic/authors/2", "/library/epic/shelf"]
        );
        // a list keeps `list`, a scalar its type (the attributes stand
        // in the order of their names), an item its word
        assert_eq!(
            run("/library/epic/authors | @(:kind; :traits)"),
            [r#"@("list"; @("list"))"#]
        );
        assert_eq!(
            run("/library/epic/shelf/* | @(:kind; :traits)"),
            [r#"@("number"; @("number"))"#, r#"@("string"; @("string"))"#]
        );
        assert_eq!(
            run("/library/epic | @(:kind; :traits)"),
            [r#"@("item"; @("item"))"#]
        );
        // the old word and the kind's word are no traits
        assert_eq!(run("//*<map> @| count"), ["0"]);
        assert_eq!(run("//*<node> @| count"), ["0"]);
    }

    /// How the nodes hold their children (spec: Digests, "The chain
    /// and the nesting"): the tables, a table's items and an item's
    /// attributes are sets under their names. A map among the
    /// attributes and a list say nothing: their traits decide.
    #[test]
    fn the_children_stand_as_the_store_holds_them() {
        use quarb::adapter::ChildrenStand;
        let a = read();
        // the database, the table, the item
        for node in [NodeId(0), NodeId(1), NodeId(2)] {
            assert_eq!(a.children_stand(node), Some(ChildrenStand::Members));
        }
        let attributes = a.children(NodeId(2));
        assert_eq!(attributes.len(), 3);
        for attribute in attributes {
            assert_eq!(a.children_stand(attribute), None);
        }
    }

    /// A parsed document under an item: a map among the attributes
    /// carries no trait, so its members stand as a set under their
    /// names, and a list carries `list`, so its items stand in their
    /// order with no name (spec: Digests, "The chain and the
    /// nesting"). The same item written under two orders of its
    /// attributes, and of the members of the map among them, gives
    /// one digest; the list turned gives another.
    #[test]
    fn an_item_digests_alike_in_any_order_of_its_members() {
        let a = read();
        let item = |attrs: serde_json::Value| {
            a.push(Node {
                kind: Kind::Item {
                    table: "library".into(),
                    key: vec!["epic".into()],
                    attrs: decode_map(&attrs),
                },
                name: Some("epic".into()),
                parent: Some(NodeId(1)),
                children: RefCell::new(None),
            })
        };
        // the item of `read`, its attributes and the map's members
        // the other way round
        let turned = item(serde_json::json!({
            "authors": {"L": [{"S": "Homer"}, {"M": {"name": {"S": "Herodotus"}}}]},
            "shelf": {"M": {"lines": {"N": "15693"}, "title": {"S": "Iliad"}}},
            "id": {"S": "epic"},
        }));
        // and with the list's items the other way round
        let other = item(serde_json::json!({
            "id": {"S": "epic"},
            "shelf": {"M": {"title": {"S": "Iliad"}, "lines": {"N": "15693"}}},
            "authors": {"L": [{"M": {"name": {"S": "Herodotus"}}}, {"S": "Homer"}]},
        }));
        *a.nodes.borrow()[1].children.borrow_mut() = Some(vec![NodeId(2), turned, other]);
        let digests = |q: &str| match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(_) => Vec::new(),
        };
        // the items as the table lists them
        let items = digests("/library/* | :subtree-digest");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].len(), 64, "{items:?}");
        assert_eq!(items[0], items[1]);
        assert_ne!(items[0], items[2]);
        // the map under each, its members in two orders
        let shelves = digests("/library/*/shelf | :subtree-digest");
        assert_eq!(shelves.len(), 3);
        assert!(shelves.iter().all(|s| *s == shelves[0]), "{shelves:?}");
        // the list under each: the third is turned
        let authors = digests("/library/*/authors | :subtree-digest");
        assert_eq!(authors[0], authors[1]);
        assert_ne!(authors[0], authors[2]);
    }
}
