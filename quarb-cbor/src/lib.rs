//! CBOR adapter for Quarb.
//!
//! Maps a CBOR document (RFC 8949) onto the arbor model the way
//! the JSON adapter does, honoring what CBOR adds beyond JSON:
//!
//! - Maps, arrays, and primitives are nodes; a node's *name* is
//!   its map key or array index. CBOR map keys need not be text —
//!   integer and other scalar keys name their nodes by their
//!   canonical rendering (`42`, `true`), so `/42/name` addresses
//!   an integer-keyed entry. A float key is named as Quarb writes
//!   the float (`2.0`, `1e+16`, `nan`).
//! - Traits carry the CBOR type: `<map>`, `<list>`, `<string>`,
//!   `<number>`, `<boolean>`, `<bytes>`, `<null>`, `<instant>`.
//! - Byte strings are scalars whose value is the lowercase hex
//!   rendering (Quarb's `hex` built-in speaks the same), with
//!   `:::size` answering the raw byte count as a size in bytes.
//! - Standard time tags decode to *instants*: tag 0 (RFC 3339
//!   text) and tag 1 (epoch seconds, integer or float), so
//!   `[::when > 2026-01-01]` is a calendar comparison. Other
//!   tags are transparent — the node is its content — with the
//!   tag number answering as `:::tag`.
//! - `:::type` and `:::length` (a count) as in the JSON adapter.
//!
//! Map entries keep document order. A non-finite float is a float
//! (`nan`, `inf`). A bignum (tags 2 and 3) is its bytes in hex,
//! as any byte string, with the tag's number at `:::tag`.

use ciborium::value::Value as Cbor;
use quarb::{AstAdapter, NodeId, Value};

/// An error reading a CBOR document.
#[derive(Debug, thiserror::Error)]
pub enum CborError {
    #[error("cbor: {0}")]
    Decode(String),
}

/// The CBOR type of a node, used as its trait.
#[derive(Clone, Copy)]
enum Kind {
    Map,
    Array,
    String,
    Number,
    Boolean,
    Bytes,
    Null,
    Instant,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Map => "map",
            Kind::Array => "list",
            Kind::String => "string",
            Kind::Number => "number",
            Kind::Boolean => "boolean",
            Kind::Bytes => "bytes",
            Kind::Null => "null",
            Kind::Instant => "instant",
        }
    }

    /// The CBOR type, as `:::type` answers it: the source's own
    /// word, `array` where the node's trait is `list` (the trait
    /// was `array` too until 0.79).
    fn cbor_type(self) -> &'static str {
        match self {
            Kind::Array => "array",
            other => other.name(),
        }
    }
}

struct Node {
    name: Option<String>,
    kind: Kind,
    /// The scalar value for a primitive; `Value::Null` for
    /// containers.
    scalar: Value,
    /// Raw byte count for byte strings (`:::size`, a quantity).
    bytes_len: Option<usize>,
    /// The enclosing tag number, when one wrapped this node.
    tag: Option<u64>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// Property reading: a map's scalar entries (a list for an
    /// array of scalars), in document order.
    fields: Vec<(String, Value)>,
    /// Property reading: an array node's scalar elements, with
    /// their positions.
    items: Vec<(usize, Value)>,
}

/// How a document is read onto the arbor: the JSON adapter's two
/// readings, the same way here.
pub use quarb_json::Reading;

/// A Quarb adapter over a parsed CBOR document.
pub struct CborAdapter {
    nodes: Vec<Node>,
    root: NodeId,
    reading: Reading,
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The display name for a map key. Text keys name directly;
/// other scalar keys use their canonical rendering. A float key is
/// named as the engine writes that float (`2.0`, `1e+16`, `nan`:
/// the user's ruling AS251 (b) of 2026-12-11), so its name always
/// carries a point or an exponent, or is `nan` or `inf`, and a
/// whole number and the float of its value are two names.
fn key_name(k: &Cbor) -> String {
    match k {
        Cbor::Text(s) => s.clone(),
        Cbor::Integer(i) => i128::from(*i).to_string(),
        Cbor::Bool(b) => b.to_string(),
        Cbor::Float(f) => Value::Float(*f).to_string(),
        Cbor::Bytes(b) => hex(b),
        Cbor::Null => "null".to_string(),
        _ => "?".to_string(),
    }
}

/// Decode a standard time tag's content to an instant.
fn time_instant(tag: u64, inner: &Cbor) -> Option<Value> {
    match (tag, inner) {
        (0, Cbor::Text(s)) => {
            let (secs, nanos, offset_min) = quarb::temporal::parse_iso(s)?;
            Some(Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            })
        }
        // tag 1 is an epoch, a point of the timeline: `Z`
        (1, Cbor::Integer(i)) => Some(Value::Instant {
            secs: i128::from(*i) as i64,
            nanos: 0,
            offset_min: Some(0),
            calendar: Default::default(),
        }),
        (1, Cbor::Float(f)) => Some(Value::Instant {
            secs: f.floor() as i64,
            nanos: ((f - f.floor()) * 1e9) as u32,
            offset_min: Some(0),
            calendar: Default::default(),
        }),
        _ => None,
    }
}

/// The refusal for the first map of `value`, at any depth, that has
/// two keys of one NAME. A member is named by its key's text
/// ([`key_name`]), so there are two cases. The same data item twice,
/// the text `"80"` twice, the whole number 80 twice: not valid CBOR
/// (RFC 8949, 3.1; the user's ruling AS248 of 2026-12-10). Two
/// different items that are named alike, the text `"80"` beside the
/// whole number 80, the text `"1.5"` beside the float 1.5: two
/// keys in CBOR's data model and one name here, refused in a text of
/// its own (his ruling AS247 of that day: "names cast to strings
/// then refuse duplicate keys"; both were kept, two nodes of one
/// name). `path` is where the walk stands, the names from the root.
fn key_written_twice(value: &Cbor, path: &mut Vec<String>) -> Option<String> {
    match value {
        Cbor::Tag(_, inner) => key_written_twice(inner, path),
        Cbor::Array(items) => items.iter().enumerate().find_map(|(i, item)| {
            path.push(quarb::item_name(i));
            let twice = key_written_twice(item, path);
            path.pop();
            twice
        }),
        Cbor::Map(entries) => {
            let mut names: std::collections::HashMap<String, &Cbor> =
                std::collections::HashMap::with_capacity(entries.len());
            for (key, _) in entries {
                let name = key_name(key);
                let Some(first) = names.get(&name) else {
                    names.insert(name, key);
                    continue;
                };
                let at = match path.is_empty() {
                    true => "the map at the root".to_string(),
                    false => format!("the map at /{}", path.join("/")),
                };
                // (a text in its quotes, any other key as it is named)
                let shown = |k: &Cbor| match k {
                    Cbor::Text(text) => format!("\"{text}\""),
                    other => key_name(other),
                };
                return Some(match same_item(first, key) {
                    true => {
                        let key = match key {
                            Cbor::Text(text) => format!("the key '{text}'"),
                            Cbor::Bool(_) => format!("the key {name}"),
                            Cbor::Null => "the key null (undefined is read as null)".to_string(),
                            other => format!("the key {name}, {},", item_kind(other)),
                        };
                        format!("{key} is written twice in {at}: a CBOR map's keys are unique")
                    }
                    false => format!(
                        "the keys {} and {} of {at} are two keys in CBOR, {} and {}, and one \
                         name here: the file is refused; rename one of the two",
                        shown(first),
                        shown(key),
                        item_kind(first),
                        item_kind(key)
                    ),
                });
            }
            entries.iter().find_map(|(key, item)| {
                path.push(key_name(key));
                let twice = key_written_twice(item, path);
                path.pop();
                twice
            })
        }
        _ => None,
    }
}

/// What a key is, in a refusal's words: CBOR's own, so an array is
/// an array, and the decoder hands undefined over as null.
fn item_kind(key: &Cbor) -> &'static str {
    match key {
        Cbor::Text(_) => "a text",
        Cbor::Integer(_) => "a whole number",
        Cbor::Float(_) => "a float",
        Cbor::Bytes(_) => "a byte string",
        Cbor::Bool(_) => "a boolean",
        Cbor::Null => "null or undefined",
        Cbor::Tag(..) => "a tagged item",
        Cbor::Array(_) => "an array",
        Cbor::Map(_) => "a map",
        _ => "an item of another kind",
    }
}

/// Whether two keys are the same data item: a float by its bits
/// (two NaNs of one encoding are one key, and zero and minus zero
/// two), anything else as the decoder compares it.
fn same_item(a: &Cbor, b: &Cbor) -> bool {
    match (a, b) {
        (Cbor::Float(a), Cbor::Float(b)) => a.to_bits() == b.to_bits(),
        (a, b) => a == b,
    }
}

fn build(
    value: &Cbor,
    name: Option<String>,
    parent: Option<NodeId>,
    tag: Option<u64>,
    nodes: &mut Vec<Node>,
) -> NodeId {
    // A tag wraps its content: time tags become instant scalars,
    // any other tag passes through to its content node, which
    // remembers the number for `:::tag`.
    if let Cbor::Tag(t, inner) = value {
        if let Some(v) = time_instant(*t, inner) {
            let id = NodeId(nodes.len() as u64);
            nodes.push(Node {
                name,
                kind: Kind::Instant,
                scalar: v,
                bytes_len: None,
                tag: Some(*t),
                parent,
                children: Vec::new(),
                fields: Vec::new(),
                items: Vec::new(),
            });
            return id;
        }
        return build(inner, name, parent, Some(*t), nodes);
    }

    let (kind, scalar, bytes_len) = match value {
        Cbor::Map(_) => (Kind::Map, Value::Null, None),
        Cbor::Array(_) => (Kind::Array, Value::Null, None),
        Cbor::Text(s) => (Kind::String, Value::Str(s.clone()), None),
        Cbor::Integer(i) => {
            let i = i128::from(*i);
            let v = i64::try_from(i)
                .map(Value::Int)
                .unwrap_or_else(|_| Value::Str(i.to_string()));
            (Kind::Number, v, None)
        }
        Cbor::Float(f) => (Kind::Number, Value::Float(*f), None),
        Cbor::Bool(b) => (Kind::Boolean, Value::Bool(*b), None),
        Cbor::Bytes(b) => (Kind::Bytes, Value::Str(hex(b)), Some(b.len())),
        Cbor::Null => (Kind::Null, Value::Null, None),
        _ => (Kind::Null, Value::Null, None),
    };

    let id = NodeId(nodes.len() as u64);
    nodes.push(Node {
        name,
        kind,
        scalar,
        bytes_len,
        tag,
        parent,
        children: Vec::new(),
        fields: Vec::new(),
        items: Vec::new(),
    });

    match value {
        Cbor::Map(entries) => {
            for (k, v) in entries {
                let c = build(v, Some(key_name(k)), Some(id), None, nodes);
                nodes[id.0 as usize].children.push(c);
            }
        }
        Cbor::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                let c = build(v, Some(quarb::item_name(i)), Some(id), None, nodes);
                nodes[id.0 as usize].children.push(c);
            }
        }
        _ => {}
    }
    id
}

/// The content a tag wraps, tags peeled (a time tag's content is a
/// scalar instant either way).
fn untagged(value: &Cbor) -> &Cbor {
    match value {
        Cbor::Tag(_, inner) => untagged(inner),
        v => v,
    }
}

fn is_container(value: &Cbor) -> bool {
    matches!(untagged(value), Cbor::Map(_) | Cbor::Array(_))
}

/// Whether `value` is a scalar, or an array of scalars — what the
/// property reading answers as a property.
fn is_property_shaped(value: &Cbor) -> bool {
    match untagged(value) {
        Cbor::Map(_) => false,
        Cbor::Array(items) => items.iter().all(|v| !is_container(v)),
        _ => true,
    }
}

/// A scalar's value under its tag (a time tag gives an instant).
fn scalar_value(value: &Cbor) -> Value {
    let mut nodes = Vec::new();
    build(value, None, None, None, &mut nodes);
    nodes[0].scalar.clone()
}

/// A scalar, or an array of scalars as a list.
fn property_value(value: &Cbor) -> Value {
    match untagged(value) {
        Cbor::Array(items) => Value::list(items.iter().map(scalar_value).collect()),
        _ => scalar_value(value),
    }
}

/// The property reading: containers are nodes, scalars are values
/// on them — the JSON adapter's second reading, over CBOR
/// (`cbor2:FILE`).
fn build_property(
    value: &Cbor,
    name: Option<String>,
    parent: Option<NodeId>,
    nodes: &mut Vec<Node>,
) -> NodeId {
    let (tag, inner) = match value {
        Cbor::Tag(t, inner) => (Some(*t), untagged(inner)),
        v => (None, v),
    };
    let kind = match inner {
        Cbor::Map(_) => Kind::Map,
        _ => Kind::Array,
    };
    let root_list = parent.is_none() && is_property_shaped(value);
    let id = NodeId(nodes.len() as u64);
    nodes.push(Node {
        name,
        kind: if root_list && !matches!(inner, Cbor::Array(_)) {
            // A scalar document: the root wears its type.
            match inner {
                Cbor::Text(_) => Kind::String,
                Cbor::Integer(_) | Cbor::Float(_) => Kind::Number,
                Cbor::Bool(_) => Kind::Boolean,
                Cbor::Bytes(_) => Kind::Bytes,
                _ => Kind::Null,
            }
        } else {
            kind
        },
        scalar: if root_list {
            property_value(value)
        } else {
            Value::Null
        },
        bytes_len: None,
        tag,
        parent,
        children: Vec::new(),
        fields: Vec::new(),
        items: Vec::new(),
    });
    let mut children = Vec::new();
    let mut fields = Vec::new();
    let mut items = Vec::new();
    match inner {
        Cbor::Map(entries) => {
            for (k, v) in entries {
                if is_property_shaped(v) {
                    fields.push((key_name(k), property_value(v)));
                } else {
                    children.push(build_property(v, Some(key_name(k)), Some(id), nodes));
                }
            }
        }
        Cbor::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                if is_container(v) {
                    children.push(build_property(
                        v,
                        Some(quarb::item_name(i)),
                        Some(id),
                        nodes,
                    ));
                } else if !root_list {
                    items.push((i, scalar_value(v)));
                }
            }
        }
        _ => {}
    }
    let n = &mut nodes[id.0 as usize];
    n.children = children;
    n.fields = fields;
    n.items = items;
    id
}

impl CborAdapter {
    /// Decode `bytes` as a single CBOR item and build the
    /// adapter.
    pub fn parse(bytes: &[u8]) -> Result<Self, CborError> {
        Self::parse_as(bytes, Reading::Node)
    }

    /// Decode under the given reading (the property reading is
    /// `cbor2:FILE`).
    pub fn parse_as(bytes: &[u8], reading: Reading) -> Result<Self, CborError> {
        // A document is one data item. What is no such document is
        // refused in words of its own: the decoder's error printed
        // as its debug rendering (`Semantic(None, "invalid type:
        // simple, …")`, `Io(Error { kind: UnexpectedEof, … })`), and
        // a second item was passed over with no word (lang's finds of
        // 2026-12-10; the user's ruling of that day: a second item is
        // refused, naming it, until a sequence mounts as a list).
        if bytes.is_empty() {
            return Err(CborError::Decode(
                "the file is empty, and a CBOR document is one data item".into(),
            ));
        }
        let mut rest: &[u8] = bytes;
        let value: Cbor = ciborium::from_reader(&mut rest).map_err(|e| {
            use ciborium::de::Error as E;
            let at = |offset: usize| match bytes.get(offset) {
                Some(b) => format!("byte {} (0x{b:02x})", offset + 1),
                None => format!("byte {}", offset + 1),
            };
            CborError::Decode(match e {
                E::Io(_) => format!(
                    "the file ends inside a data item: its {} bytes open an item that wants more",
                    bytes.len()
                ),
                E::Syntax(offset) => format!("{} begins no CBOR data item", at(offset)),
                E::Semantic(offset, why) if why.contains("simple") => format!(
                    "an unassigned simple value{}: CBOR defines false, true, null and undefined \
                     among the simple values, and this reader has no value for another",
                    offset.map(|o| format!(" at {}", at(o))).unwrap_or_default()
                ),
                E::Semantic(offset, why) => format!(
                    "{why}{}",
                    offset
                        .map(|o| format!(" (at {})", at(o)))
                        .unwrap_or_default()
                ),
                E::RecursionLimitExceeded => {
                    "the document nests deeper than this reader follows".to_string()
                }
            })
        })?;
        if !rest.is_empty() {
            let read = bytes.len() - rest.len();
            return Err(CborError::Decode(format!(
                "a second data item begins at byte {} of {}: the file is a CBOR sequence, and a \
                 document is one data item (its first item ends at byte {read})",
                read + 1,
                bytes.len()
            )));
        }
        // Two keys of one map under one name refuse the file, in both
        // readings: the same key twice, which is not valid CBOR, and
        // two different keys that are named alike (the user's rulings
        // AS248 and AS247 of 2026-12-10; `key_written_twice`). Both
        // members were kept: two nodes of one name, and under the
        // property reading a record with the name twice and the
        // first value in both.
        if let Some(twice) = key_written_twice(&value, &mut Vec::new()) {
            return Err(CborError::Decode(twice));
        }
        let mut nodes = Vec::new();
        match reading {
            Reading::Node => build(&value, None, None, None, &mut nodes),
            Reading::Property => build_property(&value, None, None, &mut nodes),
        };
        Ok(CborAdapter {
            nodes,
            root: NodeId(0),
            reading,
        })
    }

    /// The path to `node` as Quarb names it (`/users/1/name`: a list
    /// item from one), for rendering.
    pub fn pointer(&self, node: NodeId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let n = &self.nodes[id.0 as usize];
            if let Some(name) = &n.name {
                parts.push(quarb::step_name(name));
            }
            cur = n.parent;
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }
}

impl CborAdapter {
    /// The JSON Pointer token of a node under its parent (RFC 6901):
    /// a map's member by its key, an array's item by its index
    /// from zero (the node's own name counts from one).
    fn pointer_token(&self, node: NodeId) -> Option<String> {
        let n = &self.nodes[node.0 as usize];
        let parent = &self.nodes[n.parent?.0 as usize];
        let name = n.name.as_deref()?;
        match parent.kind {
            Kind::Array => name
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .map(|i| i.to_string()),
            _ => Some(name.to_string()),
        }
    }

    /// Evaluate a JSON Pointer: the empty pointer is the whole
    /// document; otherwise each `/`-led token names a member or an
    /// index, with `~1` for `/` and `~0` for `~`.
    fn walk_pointer(&self, pointer: &str) -> Option<NodeId> {
        if pointer.is_empty() {
            return Some(self.root);
        }
        let path = pointer.strip_prefix('/')?;
        let mut cur = self.root;
        for part in path.split('/') {
            let token = part.replace("~1", "/").replace("~0", "~");
            cur = self.nodes[cur.0 as usize]
                .children
                .iter()
                .copied()
                .find(|&c| self.pointer_token(c).as_deref() == Some(token.as_str()))?;
        }
        Some(cur)
    }

    /// A reference value by the two standards the JSON mapping has
    /// for one: a JSON Pointer and its URI fragment form.
    fn resolve_pointer(&self, reference: &str) -> Option<NodeId> {
        match reference.strip_prefix('#') {
            Some(fragment) => self.walk_pointer(&percent_decode(fragment)),
            None if reference.starts_with('/') => self.walk_pointer(reference),
            None => None,
        }
    }

    /// The text a node holds under `property`, in either reading.
    fn string_property(&self, node: NodeId, property: &str) -> Option<String> {
        let n = &self.nodes[node.0 as usize];
        if self.reading == Reading::Property {
            return match n.fields.iter().find(|(k, _)| k == property) {
                Some((_, Value::Str(s))) => Some(s.clone()),
                _ => None,
            };
        }
        n.children
            .iter()
            .map(|&c| &self.nodes[c.0 as usize])
            .find(|c| c.name.as_deref() == Some(property))
            .and_then(|c| match &c.scalar {
                Value::Str(s) => Some(s.clone()),
                _ => None,
            })
    }
}

/// A URI fragment's percent escapes undone (RFC 6901, section 6).
fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(byte) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl AstAdapter for CborAdapter {
    /// A map's `$ref` is a reference, as the JSON adapter reads it:
    /// the JSON mapping's one reference syntax, over CBOR. (The
    /// reader resolved none, so a walk between two CBOR files was
    /// refused where its JSON, YAML and TOML twins answered.)
    fn resolves_references(&self) -> bool {
        true
    }

    /// A reference in this source may point anywhere in the
    /// document.
    fn can_refer_to(&self, _source: NodeId, _target: NodeId) -> Option<bool> {
        Some(true)
    }

    /// The bare arrows read a map's `$ref`.
    fn ref_property(&self, node: NodeId) -> Option<String> {
        self.string_property(node, "$ref")
            .map(|_| "$ref".to_string())
    }

    /// The node a property's text refers to: `$ref` by its URI
    /// fragment (`#/a/b`, `#`, the empty reference), any other
    /// property as a JSON Pointer in the plain or the fragment form.
    fn resolve(&self, node: NodeId, property: &str, _hint: Option<&str>) -> Option<NodeId> {
        let reference = self.string_property(node, property)?;
        if property == "$ref" {
            if reference.is_empty() {
                return Some(self.root);
            }
            let fragment = reference.strip_prefix('#')?;
            return self.walk_pointer(&percent_decode(fragment));
        }
        if reference.is_empty() {
            return None;
        }
        self.resolve_pointer(&reference)
    }

    /// A `$ref` to another resource, for the engine to look up
    /// among the mounts.
    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        _hint: Option<&str>,
    ) -> Option<quarb::ExternalRef> {
        if property != "$ref" {
            return None;
        }
        let reference = self.string_property(node, property)?;
        (!reference.is_empty() && !reference.starts_with('#'))
            .then(|| quarb::ExternalRef::uri(&reference))
    }

    /// Where a reference that landed in this document points: a JSON
    /// Pointer in its URI fragment form.
    fn resolve_fragment(&self, _node: NodeId, fragment: &str) -> Option<NodeId> {
        self.walk_pointer(&percent_decode(fragment))
    }

    fn root(&self) -> NodeId {
        self.root
    }

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes[node.0 as usize].children.clone()
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes[node.0 as usize].parent
    }

    /// The value type, and `scalar` over the primitive types
    /// (string, number, boolean, bytes, null, instant), as the
    /// JSON adapter has it.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let kind = self.nodes[node.0 as usize].kind;
        let mut out = vec![kind.name().to_string()];
        if !matches!(kind, Kind::Map | Kind::Array) {
            out.push("scalar".to_string());
        }
        out
    }

    /// A map's scalar entries answer as properties, like the
    /// JSON adapter's objects.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let n = &self.nodes[node.0 as usize];
        if self.reading == Reading::Property {
            // an array's scalar elements answer under their
            // one-based names, as `properties` lists them (they
            // answered null, as the JSON reader's did)
            if matches!(n.kind, Kind::Array) {
                let ordinal: usize = name.parse().ok()?;
                return n
                    .items
                    .iter()
                    .find(|(i, _)| i + 1 == ordinal && quarb::item_name(*i) == name)
                    .map(|(_, v)| v.clone());
            }
            return n
                .fields
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone());
        }
        for &c in &n.children {
            let child = &self.nodes[c.0 as usize];
            if child.name.as_deref() == Some(name) {
                return match child.kind {
                    Kind::Map => None,
                    // an array of scalars under a key is one
                    // list-valued property, as the JSON reader has
                    // it (it read null here, and a containment on
                    // it kept nothing)
                    Kind::Array => {
                        let items = child.children.iter().map(|&i| &self.nodes[i.0 as usize]);
                        match items
                            .clone()
                            .any(|e| matches!(e.kind, Kind::Map | Kind::Array))
                        {
                            true => None,
                            false => Some(Value::list(items.map(|e| e.scalar.clone()).collect())),
                        }
                    }
                    _ => match child.scalar {
                        Value::Null => None,
                        ref v => Some(v.clone()),
                    },
                };
            }
        }
        None
    }

    /// Property reading: a map's scalar entries, an array's scalar
    /// elements under their index.
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        if self.reading != Reading::Property {
            return Vec::new();
        }
        let n = &self.nodes[node.0 as usize];
        match n.kind {
            Kind::Map => n.fields.clone(),
            Kind::Array => n
                .items
                .iter()
                .map(|(i, v)| (quarb::item_name(*i), v.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        let n = &self.nodes[node.0 as usize];
        // Property reading: a mixed array projects its scalar
        // elements as a list.
        if self.reading == Reading::Property && !n.items.is_empty() {
            return Some(Value::list(
                n.items.iter().map(|(_, v)| v.clone()).collect(),
            ));
        }
        match &n.scalar {
            Value::Null => None,
            v => Some(v.clone()),
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones
    /// a node answers).
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["type", "size", "length", "tag"]
    }

    /// `:::type`; `:::length`, a count (entries for containers,
    /// characters for text); `:::size`, a byte string's raw byte
    /// count as the size quantity (spec: adapter metadata, draft
    /// 157: a size is a quantity in bytes, a length a count); and
    /// `:::tag` (the enclosing CBOR tag number, when any).
    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        // (the trait a list node carried until 0.79, for the
        // engine's note: KIND_RENAMED)
        if key == quarb::adapter::KINDS_RENAMED {
            return (node == self.root()).then(quarb::adapter::list_trait_renamed);
        }
        let n = &self.nodes[node.0 as usize];
        match key {
            "type" => Some(Value::Str(n.kind.cbor_type().to_string())),
            "size" => match n.kind {
                Kind::Bytes => Some(Value::bytes(n.bytes_len? as i64)),
                _ => None,
            },
            "length" => match n.kind {
                Kind::Map | Kind::Array => Some(Value::Int(
                    (n.children.len() + n.fields.len() + n.items.len()) as i64,
                )),
                Kind::String => match &n.scalar {
                    Value::Str(s) => Some(Value::Int(s.chars().count() as i64)),
                    _ => None,
                },
                _ => None,
            },
            "tag" => n.tag.map(|t| Value::Int(t as i64)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(v: &Cbor) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(v, &mut out).unwrap();
        out
    }

    fn music() -> Vec<u8> {
        // {"tracks": [{"title": "Mars", "price": 1.29,
        //              "added": 1(1700000000), "art": h'c0ffee',
        //              42: "int-keyed"}]}
        let track = Cbor::Map(vec![
            (Cbor::Text("title".into()), Cbor::Text("Mars".into())),
            (Cbor::Text("price".into()), Cbor::Float(1.29)),
            (
                Cbor::Text("added".into()),
                Cbor::Tag(1, Box::new(Cbor::Integer(1_700_000_000.into()))),
            ),
            (
                Cbor::Text("art".into()),
                Cbor::Bytes(vec![0xc0, 0xff, 0xee]),
            ),
            (Cbor::Integer(42.into()), Cbor::Text("int-keyed".into())),
        ]);
        encode(&Cbor::Map(vec![(
            Cbor::Text("tracks".into()),
            Cbor::Array(vec![track]),
        )]))
    }

    fn v(a: &CborAdapter, q: &str) -> Vec<String> {
        match quarb::run(q, a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.pointer(n)).collect(),
        }
    }

    fn text(s: &str) -> Cbor {
        Cbor::Text(s.into())
    }

    /// The answers of a query in the quarb form.
    fn q(a: &CborAdapter, query: &str) -> Vec<String> {
        match quarb::run(query, a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.pointer(n)).collect(),
        }
    }

    /// An array of scalars under a key is one list-valued property
    /// in the node reading, as the JSON reader has it (it read null,
    /// and a containment on it kept nothing: 55 of the 87 transcripts
    /// that differed from their JSON twins on 0.78, lang's twin gate
    /// of 2026-12-10). An array that holds a container is no
    /// property.
    #[test]
    fn a_list_valued_property_in_the_node_reading() {
        let member = |name: &str, langs: &[&str]| {
            Cbor::Map(vec![
                (text("name"), text(name)),
                (
                    text("langs"),
                    Cbor::Array(langs.iter().map(|l| text(l)).collect()),
                ),
            ])
        };
        let doc = encode(&Cbor::Map(vec![
            (
                text("members"),
                Cbor::Array(vec![member("Ann", &["Rust", "Go"]), member("Bo", &["C"])]),
            ),
            (
                text("nested"),
                Cbor::Array(vec![Cbor::Array(vec![Cbor::Integer(1.into())])]),
            ),
        ]));
        let a = CborAdapter::parse(&doc).unwrap();
        assert_eq!(
            q(&a, "/members/1 | ::langs"),
            [r#"@("Rust"; "Go")"#.to_string()]
        );
        assert_eq!(
            q(&a, r#"/members/*[::langs >>= "Go"] | ::name"#),
            [r#""Ann""#.to_string()]
        );
        assert_eq!(q(&a, "/members/2 | ::langs | count"), ["1".to_string()]);
        // the items are nodes still
        assert_eq!(
            v(&a, "/members/1/langs/*"),
            ["/members/1/langs/1", "/members/1/langs/2"]
        );
        // an array that holds an array is a node and no property
        assert_eq!(q(&a, "^ | ::nested"), ["null".to_string()]);
    }

    /// A map's `$ref` is a reference, by the JSON mapping's one
    /// reference syntax: a URI fragment that is a JSON Pointer, the
    /// index of an array's item counted from zero there. (The reader
    /// resolved none, and a walk was refused: "this source defines
    /// none".)
    #[test]
    fn a_ref_resolves_as_in_the_json_mapping() {
        let doc = encode(&Cbor::Map(vec![
            (
                text("library"),
                Cbor::Map(vec![(
                    text("twain1876"),
                    Cbor::Map(vec![(text("title"), text("Tom Sawyer"))]),
                )]),
            ),
            (
                text("shelf"),
                Cbor::Array(vec![Cbor::Map(vec![(text("title"), text("Emma"))])]),
            ),
            (
                text("reading"),
                Cbor::Map(vec![(text("$ref"), text("#/library/twain1876"))]),
            ),
            (
                text("next"),
                Cbor::Map(vec![(text("$ref"), text("#/shelf/0"))]),
            ),
        ]));
        for a in [
            CborAdapter::parse(&doc).unwrap(),
            CborAdapter::parse_as(&doc, Reading::Property).unwrap(),
        ] {
            assert_eq!(v(&a, "/reading-->"), ["/library/twain1876"]);
            assert_eq!(v(&a, "/next-->"), ["/shelf/1"]);
            assert_eq!(
                q(&a, "/reading--> | ::title"),
                [r#""Tom Sawyer""#.to_string()]
            );
        }
    }

    /// What is no document of one data item is refused in words: an
    /// empty file, a truncated one, an unassigned simple value, and
    /// a second item, which was passed over with no word (the user's
    /// ruling of 2026-12-10: refused, naming it, until a sequence
    /// mounts as a list). The decoder's error was printed as its
    /// debug rendering.
    #[test]
    fn what_is_no_document_is_refused_in_words() {
        let refused = |bytes: &[u8]| match CborAdapter::parse(bytes) {
            Ok(_) => panic!("{bytes:02x?} was read"),
            Err(e) => e.to_string(),
        };
        assert_eq!(
            refused(&[]),
            "cbor: the file is empty, and a CBOR document is one data item"
        );
        assert_eq!(
            refused(&[0xa1, 0x61, 0x61]),
            "cbor: the file ends inside a data item: its 3 bytes open an item that wants more"
        );
        assert_eq!(
            refused(&[0xf0]),
            "cbor: an unassigned simple value: CBOR defines false, true, null and undefined among \
             the simple values, and this reader has no value for another"
        );
        assert_eq!(
            refused(&[0x01, 0x02]),
            "cbor: a second data item begins at byte 2 of 2: the file is a CBOR sequence, and a \
             document is one data item (its first item ends at byte 1)"
        );
        assert_eq!(
            refused(&[0xa1, 0x61, 0x61, 0x01, 0xa1, 0x61, 0x62, 0x02]),
            "cbor: a second data item begins at byte 5 of 8: the file is a CBOR sequence, and a \
             document is one data item (its first item ends at byte 4)"
        );
        // one item, to its last byte, is a document
        assert!(CborAdapter::parse(&[0xa1, 0x61, 0x61, 0x01]).is_ok());
    }

    /// The property reading: the map is a node, its scalar entries
    /// (the tagged instant and the bytes included) are its
    /// properties, and no scalar is a node.
    #[test]
    fn property_reading() {
        let a = CborAdapter::parse_as(&music(), Reading::Property).unwrap();
        assert_eq!(v(&a, "*//*"), ["/", "/tracks", "/tracks/1"]);
        assert_eq!(v(&a, "//title @| count"), ["0"]);
        assert_eq!(v(&a, "/tracks/*::title"), ["Mars"]);
        assert_eq!(v(&a, "/tracks/*::price"), ["1.29"]);
        assert_eq!(v(&a, "/tracks/*::art"), ["c0ffee"]);
        assert_eq!(v(&a, "/tracks/*::42"), ["int-keyed"]);
        assert_eq!(v(&a, "/tracks/*::added | year"), ["2023"]);
        assert_eq!(v(&a, "/tracks/1:::length"), ["5"]);
    }

    /// The property reading of a mixed array: its scalar elements
    /// are the array node's properties under their one-based names,
    /// and each reads by its name (they were listed, and a read of
    /// one answered null).
    #[test]
    fn a_mixed_arrays_scalar_elements_read_by_ordinal() {
        let doc = encode(&Cbor::Map(vec![(
            Cbor::Text("mixed".into()),
            Cbor::Array(vec![
                Cbor::Integer(1.into()),
                Cbor::Map(vec![(Cbor::Text("x".into()), Cbor::Integer(2.into()))]),
                Cbor::Text("s".into()),
            ]),
        )]));
        let a = CborAdapter::parse_as(&doc, Reading::Property).unwrap();
        assert_eq!(v(&a, "/mixed::1"), ["1"]);
        assert_eq!(v(&a, "/mixed::3"), ["s"]);
        // the container element is a child, no property
        assert_eq!(v(&a, "/mixed::2"), [""]);
        assert_eq!(v(&a, "/mixed/*::x"), ["2"]);
    }

    #[test]
    fn navigates_like_json() {
        let a = CborAdapter::parse(&music()).unwrap();
        assert_eq!(v(&a, "/tracks/1/title::"), ["Mars"]);
        assert_eq!(v(&a, "/tracks/1::price"), ["1.29"]);
        assert_eq!(v(&a, "/tracks:::length"), ["1"]);
    }

    #[test]
    fn time_tags_become_instants() {
        let a = CborAdapter::parse(&music()).unwrap();
        assert_eq!(v(&a, "/tracks/1/added:::type"), ["instant"]);
        assert_eq!(v(&a, "/tracks/*[::added > 2023-01-01] @| count"), ["1"]);
        assert_eq!(v(&a, "/tracks/1/added:::tag"), ["1"]);
    }

    #[test]
    fn bytes_render_hex_with_raw_length() {
        let a = CborAdapter::parse(&music()).unwrap();
        assert_eq!(v(&a, "/tracks/1/art::"), ["c0ffee"]);
        // a byte string's raw byte count is its size, a quantity;
        // length is the count of entries or characters elsewhere
        assert_eq!(v(&a, "/tracks/1/art:::size"), ["3_B"]);
        assert_eq!(v(&a, "/tracks/1/art:::length"), [""]);
        assert_eq!(v(&a, "/tracks/1/*<bytes> @| count"), ["1"]);
    }

    #[test]
    fn nontext_keys_address_by_rendering() {
        let a = CborAdapter::parse(&music()).unwrap();
        assert_eq!(v(&a, "/tracks/1/42::"), ["int-keyed"]);
    }

    /// A float key is named as the engine writes that float (the
    /// user's ruling AS251 (b) of 2026-12-11): the text the same
    /// float has as a value, which is the name a path takes in both
    /// readings. A whole number and the float of its value are two
    /// nodes.
    #[test]
    fn a_float_key_is_named_as_the_float_is_written() {
        let named = [
            (2.0, "2.0"),
            (-2.0, "-2.0"),
            (0.1, "0.1"),
            (1.5, "1.5"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1e300, "1e+300"),
            (1e-7, "1e-07"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (f64::NAN, "nan"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        let names: Vec<String> = named.iter().map(|(_, name)| name.to_string()).collect();
        let doc = encode(&Cbor::Map(vec![
            (
                text("k"),
                Cbor::Map(
                    named
                        .iter()
                        .enumerate()
                        .map(|(i, (key, _))| (Cbor::Float(*key), text(&format!("v{i}"))))
                        .collect(),
                ),
            ),
            (
                text("values"),
                Cbor::Array(named.iter().map(|(key, _)| Cbor::Float(*key)).collect()),
            ),
            (
                text("sizes"),
                Cbor::Map(vec![
                    (Cbor::Integer(1.into()), text("whole")),
                    (Cbor::Float(1.0), text("float")),
                ]),
            ),
        ]));
        let keys = format!(
            "@({})",
            names
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join("; ")
        );
        let nodes = CborAdapter::parse(&doc).unwrap();
        assert_eq!(v(&nodes, "/k/* | :name"), names);
        assert_eq!(v(&nodes, "/values/*::"), names);
        assert_eq!(q(&nodes, "/k | % | keys"), [keys.clone()]);
        assert_eq!(v(&nodes, "/sizes/* | :name"), ["1", "1.0"]);
        assert_eq!(v(&nodes, "/sizes/1::"), ["whole"]);
        assert_eq!(v(&nodes, "/sizes/1.0::"), ["float"]);
        let properties = CborAdapter::parse_as(&doc, Reading::Property).unwrap();
        assert_eq!(q(&properties, "/k | % | keys"), [keys]);
        assert_eq!(v(&properties, "/sizes::1"), ["whole"]);
        assert_eq!(v(&properties, "/sizes::1.0"), ["float"]);
        for (i, name) in names.iter().enumerate() {
            let value = [format!("v{i}")];
            assert_eq!(v(&nodes, &format!("/k/{name}::")), value, "{name}");
            assert_eq!(v(&properties, &format!("/k::{name}")), value, "{name}");
        }
    }

    #[test]
    fn rfc3339_tag_zero() {
        let doc = encode(&Cbor::Map(vec![(
            Cbor::Text("when".into()),
            Cbor::Tag(0, Box::new(Cbor::Text("2026-07-20T12:00:00Z".into()))),
        )]));
        let a = CborAdapter::parse(&doc).unwrap();
        assert_eq!(v(&a, "/when:::type"), ["instant"]);
    }

    /// Two keys of one map under one name refuse the file in both
    /// readings, the keys and the map's path named. The same data
    /// item twice is not valid CBOR (RFC 8949, 3.1; the user's
    /// ruling AS248 of 2026-12-10): a text, a whole number, a float.
    /// Two different items that are named alike are two keys in CBOR
    /// and one name here (his ruling AS247): a text beside the whole
    /// number or the float it spells. Keys of different names are
    /// two keys, a whole number and the float of its value among
    /// them (his ruling AS251 (b) of 2026-12-11).
    #[test]
    fn two_keys_of_one_name_are_refused() {
        let refused = |doc: &Cbor| {
            let both =
                [Reading::Node, Reading::Property].map(|reading| {
                    match CborAdapter::parse_as(&encode(doc), reading) {
                        Err(e) => e.to_string(),
                        Ok(_) => "read".to_string(),
                    }
                });
            assert_eq!(both[0], both[1]);
            both[0].clone()
        };
        let ports = |a: Cbor, b: Cbor| {
            Cbor::Map(vec![(
                text("ports"),
                Cbor::Map(vec![
                    (a, text("http")),
                    (b, text("http-alt")),
                    (text("443"), text("https")),
                ]),
            )])
        };
        let whole = |n: i64| Cbor::Integer(n.into());
        // the same key twice
        assert_eq!(
            refused(&ports(text("80"), text("80"))),
            "cbor: the key '80' is written twice in the map at /ports: a CBOR map's keys are \
             unique"
        );
        assert_eq!(
            refused(&ports(whole(80), whole(80))),
            "cbor: the key 80, a whole number, is written twice in the map at /ports: a CBOR \
             map's keys are unique"
        );
        assert_eq!(
            refused(&ports(Cbor::Float(1.5), Cbor::Float(1.5))),
            "cbor: the key 1.5, a float, is written twice in the map at /ports: a CBOR map's \
             keys are unique"
        );
        assert_eq!(
            refused(&ports(Cbor::Float(80.0), Cbor::Float(80.0))),
            "cbor: the key 80.0, a float, is written twice in the map at /ports: a CBOR map's \
             keys are unique"
        );
        // at the root, and in a list's item
        assert_eq!(
            refused(&Cbor::Map(vec![
                (text("shelf"), text("epic")),
                (text("shelf"), text("lyric")),
            ])),
            "cbor: the key 'shelf' is written twice in the map at the root: a CBOR map's keys \
             are unique"
        );
        assert_eq!(
            refused(&Cbor::Map(vec![(
                text("shelves"),
                Cbor::Array(vec![
                    Cbor::Map(vec![(text("room"), text("east"))]),
                    Cbor::Map(vec![
                        (text("room"), text("west")),
                        (text("room"), text("north")),
                    ]),
                ]),
            )])),
            "cbor: the key 'room' is written twice in the map at /shelves/2: a CBOR map's keys \
             are unique"
        );
        // two different keys of one name
        assert_eq!(
            refused(&ports(text("80"), whole(80))),
            "cbor: the keys \"80\" and 80 of the map at /ports are two keys in CBOR, a text \
             and a whole number, and one name here: the file is refused; rename one of the two"
        );
        assert_eq!(
            refused(&ports(text("1.5"), Cbor::Float(1.5))),
            "cbor: the keys \"1.5\" and 1.5 of the map at /ports are two keys in CBOR, a text \
             and a float, and one name here: the file is refused; rename one of the two"
        );
        assert_eq!(
            refused(&ports(text("80.0"), Cbor::Float(80.0))),
            "cbor: the keys \"80.0\" and 80.0 of the map at /ports are two keys in CBOR, a \
             text and a float, and one name here: the file is refused; rename one of the two"
        );
        assert_eq!(
            refused(&ports(text("true"), Cbor::Bool(true))),
            "cbor: the keys \"true\" and true of the map at /ports are two keys in CBOR, a \
             text and a boolean, and one name here: the file is refused; rename one of the two"
        );
        // (CBOR's words: an array, and undefined beside null)
        assert_eq!(
            refused(&ports(
                Cbor::Array(vec![whole(80)]),
                Cbor::Array(vec![whole(81)])
            )),
            "cbor: the keys ? and ? of the map at /ports are two keys in CBOR, an array and an \
             array, and one name here: the file is refused; rename one of the two"
        );
        assert_eq!(
            refused(&ports(text("null"), Cbor::Null)),
            "cbor: the keys \"null\" and null of the map at /ports are two keys in CBOR, a \
             text and null or undefined, and one name here: the file is refused; rename one of \
             the two"
        );
        assert_eq!(
            refused(&ports(Cbor::Null, Cbor::Null)),
            "cbor: the key null (undefined is read as null) is written twice in the map at \
             /ports: a CBOR map's keys are unique"
        );
        // keys of different names are two keys
        assert_eq!(refused(&ports(whole(80), Cbor::Float(80.0))), "read");
        assert_eq!(refused(&ports(text("80"), Cbor::Float(80.0))), "read");
        assert_eq!(refused(&ports(Cbor::Float(0.0), Cbor::Float(-0.0))), "read");
        assert_eq!(refused(&ports(whole(80), Cbor::Float(80.5))), "read");
        assert_eq!(refused(&ports(whole(80), whole(-80))), "read");
        assert_eq!(refused(&ports(text("80"), text("8O"))), "read");
    }
}
