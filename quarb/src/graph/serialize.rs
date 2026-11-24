//! A node's subtree written out: as a JSON-shaped value and as
//! XML, each built bottom-up on an explicit stack.

use super::*;

/// A node's subtree as a JSON-shaped value — the encode half of
/// the node-mode json pair. Built bottom-up on an explicit stack,
/// so a document nested as deep as its source allows serializes
/// within the thread's stack.
#[cfg_attr(not(feature = "kaiv"), allow(dead_code))]
pub(crate) fn node_to_json(adapter: &impl AstAdapter, node: NodeId) -> Value {
    struct Frame {
        node: NodeId,
        children: Vec<NodeId>,
        next: usize,
        built: Vec<(String, Value)>,
    }
    let frame = |n: NodeId| Frame {
        node: n,
        children: adapter.children(n),
        next: 0,
        built: Vec::new(),
    };
    let mut stack = vec![frame(node)];
    loop {
        let top = stack.last_mut().expect("a frame");
        if top.next < top.children.len() {
            let c = top.children[top.next];
            top.next += 1;
            stack.push(frame(c));
            continue;
        }
        let done = stack.pop().expect("a frame");
        let value = node_value_from(adapter, done.node, done.built);
        match stack.last_mut() {
            Some(parent) => parent
                .built
                .push((adapter.name(done.node).unwrap_or_default(), value)),
            None => return value,
        }
    }
}

/// A node's subtree as JSON text — what `| json` in a node context
/// writes. Bottom-up on an explicit stack, each node's text
/// assembled from its children's, so the depth of the document
/// never becomes the depth of the stack (and no nested value is
/// built to be dropped).
pub(crate) fn node_to_json_text(adapter: &impl AstAdapter, node: NodeId) -> String {
    struct Frame {
        node: NodeId,
        children: Vec<NodeId>,
        next: usize,
        built: Vec<(String, String)>,
    }
    let frame = |n: NodeId| Frame {
        node: n,
        children: adapter.children(n),
        next: 0,
        built: Vec::new(),
    };
    let mut stack = vec![frame(node)];
    loop {
        let top = stack.last_mut().expect("a frame");
        if top.next < top.children.len() {
            let c = top.children[top.next];
            top.next += 1;
            stack.push(frame(c));
            continue;
        }
        let done = stack.pop().expect("a frame");
        let mut entries = done.built;
        for (k, v) in adapter.properties(done.node) {
            if !entries.iter().any(|(n, _)| *n == k) {
                entries.push((k, v.to_json()));
            }
        }
        let text = if entries.is_empty() {
            // a container with nothing in it is written as what it
            // is; a node that is no container is its own scalar
            match empty_container(adapter, done.node) {
                Some(true) => "{}".to_string(),
                Some(false) => "[]".to_string(),
                None => adapter
                    .default_value(done.node)
                    .unwrap_or(Value::Null)
                    .to_json(),
            }
        } else {
            // a list: every name is its item's ordinal, from one,
            // on a node that does not say it is a record
            let is_array = listed(&mut entries, || says_record(adapter, done.node));
            if is_array {
                let inner: Vec<&str> = entries.iter().map(|(_, t)| t.as_str()).collect();
                format!("[{}]", inner.join(", "))
            } else {
                let inner: Vec<String> = entries
                    .iter()
                    .map(|(k, t)| format!("{}: {t}", Value::Str(k.clone()).to_json()))
                    .collect();
                format!("{{{}}}", inner.join(", "))
            }
        };
        match stack.last_mut() {
            Some(parent) => parent
                .built
                .push((adapter.name(done.node).unwrap_or_default(), text)),
            None => return text,
        }
    }
}

/// Whether a node's entries are a list: every name the place of its
/// item, the places one to the count, on a node that does not say it
/// is a record. A list's entries are then put in the order of their
/// places (a mixed array comes back in the source's order). Entries
/// that are no list keep the order they came in: a record keyed by
/// numbers was sorted on the way out by the list's rule, asked before
/// the node was (`{"10": 1, "2": 2, "1": 3}` left `| json` as 1, 2,
/// 10 where `| %` kept 10, 2, 1). One decision for the two
/// serializers.
fn listed<V>(entries: &mut [(String, V)], says_record: impl FnOnce() -> bool) -> bool {
    let mut places: Vec<usize> = Vec::with_capacity(entries.len());
    for (name, _) in entries.iter() {
        match name.parse::<usize>() {
            // the place as it is written: `01` is a name
            Ok(n) if *name == n.to_string() => places.push(n),
            _ => return false,
        }
    }
    let mut sorted = places.clone();
    sorted.sort_unstable();
    if !sorted.iter().enumerate().all(|(i, n)| *n == i + 1) || says_record() {
        return false;
    }
    entries.sort_by_key(|(name, _)| name.parse::<usize>().unwrap_or(usize::MAX));
    true
}

/// Whether a node says of itself that it is a record: the kind a
/// mapping has in the adapters of the JSON data model (`<object>`
/// in JSON, YAML and TOML; `<map>` in CBOR, the document stores and
/// Kubernetes). A mapping keyed `"1"`, `"2"` (a map by id, a common
/// shape, and CBOR's integer keys) has the names a two-item list
/// has; its kind tells them apart, and it keeps its keys on the
/// way out. A node that says nothing is told by its names.
pub(crate) fn says_record(adapter: &impl AstAdapter, node: NodeId) -> bool {
    adapter
        .traits(node)
        .iter()
        .any(|t| t == "object" || t == "map")
}

/// What a node with no entries is, where its kind says it is a
/// container: `Some(true)` a record (`{}`), `Some(false)` a list
/// (`[]`), `None` a node that is no container and is its own
/// scalar. An empty object and an empty array were both written
/// null, so a document did not come back from `| json` as it was
/// read.
fn empty_container(adapter: &impl AstAdapter, node: NodeId) -> Option<bool> {
    let traits = adapter.traits(node);
    if traits.iter().any(|t| t == "object" || t == "map") {
        Some(true)
    } else if traits.iter().any(|t| t == "array") {
        Some(false)
    } else {
        None
    }
}

/// The value of a node whose children are already built: the
/// entries (children, then the enumerated properties a child does
/// not shadow — a reading that keeps scalars off the tree) as a
/// list when every name is its item's ordinal (from one, as a
/// list item is named: ruling 2026-11-14) and the node does not say
/// it is a record ([`says_record`]), else a record; a node with no
/// entries is the empty record or the empty list where its kind
/// says it is a container, else its own scalar.
#[cfg_attr(not(feature = "kaiv"), allow(dead_code))]
pub(crate) fn node_value_from(
    adapter: &impl AstAdapter,
    node: NodeId,
    mut entries: Vec<(String, Value)>,
) -> Value {
    for (k, v) in adapter.properties(node) {
        if !entries.iter().any(|(n, _)| *n == k) {
            entries.push((k, v));
        }
    }
    if entries.is_empty() {
        return match empty_container(adapter, node) {
            Some(true) => Value::Record(Vec::new().into()),
            Some(false) => Value::list(Vec::new()),
            None => adapter.default_value(node).unwrap_or(Value::Null),
        };
    }
    let is_array = listed(&mut entries, || says_record(adapter, node));
    if is_array {
        Value::list(entries.into_iter().map(|(_, v)| v).collect())
    } else {
        Value::Record(entries.into())
    }
}

/// Serialize a node's subtree as XML: the node's name is the tag
/// (an unnamed root emits its children bare); children nest, a
/// leaf carries its scalar as text.
pub(crate) fn node_to_xml(adapter: &impl AstAdapter, node: NodeId) -> String {
    match adapter.name(node) {
        Some(tag) => node_to_xml_named(adapter, node, &xml_tag(&tag)),
        None => adapter
            .children(node)
            .iter()
            .map(|&c| {
                let t = adapter
                    .name(c)
                    .map(|n| xml_tag(&n))
                    .unwrap_or_else(|| "item".into());
                node_to_xml_named(adapter, c, &t)
            })
            .collect(),
    }
}

pub(crate) fn node_to_xml_named(adapter: &impl AstAdapter, node: NodeId, tag: &str) -> String {
    // Bottom-up on an explicit stack, as the JSON form: a node's
    // element is assembled once its children's are.
    struct Frame {
        node: NodeId,
        tag: String,
        children: Vec<NodeId>,
        names: Vec<Option<String>>,
        next: usize,
        inner: String,
    }
    let frame = |n: NodeId, tag: String| {
        let children = adapter.children(n);
        let names: Vec<Option<String>> = children.iter().map(|&c| adapter.name(c)).collect();
        Frame {
            node: n,
            tag,
            children,
            names,
            next: 0,
            inner: String::new(),
        }
    };
    let mut stack = vec![frame(node, tag.to_string())];
    loop {
        let top = stack.last_mut().expect("a frame");
        if top.next < top.children.len() {
            let c = top.children[top.next];
            let t = top.names[top.next]
                .as_deref()
                .map(xml_tag)
                .unwrap_or_else(|| "item".into());
            top.next += 1;
            stack.push(frame(c, t));
            continue;
        }
        let done = stack.pop().expect("a frame");
        // A reading that keeps scalars off the tree (the JSON
        // property reading) enumerates them; they nest as elements
        // after the children, a child winning a shared name.
        let props: Vec<(String, Value)> = adapter
            .properties(done.node)
            .into_iter()
            .filter(|(k, _)| !done.names.iter().any(|n| n.as_deref() == Some(k.as_str())))
            .collect();
        let element = if done.children.is_empty() && props.is_empty() {
            let body = adapter
                .default_value(done.node)
                .map(|v| xml_escape(&v.to_string()))
                .unwrap_or_default();
            format!("<{0}>{body}</{0}>", done.tag)
        } else {
            let mut inner = done.inner;
            for (k, v) in &props {
                inner.push_str(&value_to_xml(v, &xml_tag(k)));
            }
            format!("<{0}>{inner}</{0}>", done.tag)
        };
        match stack.last_mut() {
            Some(parent) => parent.inner.push_str(&element),
            None => return element,
        }
    }
}

/// A valid XML element name, or `item` when the source name is
/// not one (e.g. a JSON array item "1" — tags cannot start with
/// a digit).
pub(crate) fn xml_tag(name: &str) -> String {
    let mut chars = name.chars();
    let ok = matches!(chars.next(), Some(c) if c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'));
    if ok {
        name.to_string()
    } else {
        "item".to_string()
    }
}

/// Escape the five XML predefined characters in text/attributes.
pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Serialize a value as XML, wrapping it in `<tag>` when it needs
/// a name (a scalar, or a list's items). A record's `@name`
/// fields become attributes, `#text` its text, the rest nested
/// elements — the inverse of the decode convention.
pub(crate) fn value_to_xml(v: &Value, tag: &str) -> String {
    match v {
        Value::Record(fields) => {
            let mut attrs = String::new();
            let mut body = String::new();
            for (k, val) in fields {
                if let Some(a) = k.strip_prefix('@') {
                    attrs.push_str(&format!(" {a}=\"{}\"", xml_escape(&val.to_string())));
                } else if k == "#text" {
                    body.push_str(&xml_escape(&val.to_string()));
                } else if let Value::List(items) = val {
                    for it in items.iter() {
                        body.push_str(&value_to_xml(it, &xml_tag(k)));
                    }
                } else {
                    body.push_str(&value_to_xml(val, &xml_tag(k)));
                }
            }
            format!("<{tag}{attrs}>{body}</{tag}>")
        }
        Value::List(items) => items.iter().map(|it| value_to_xml(it, tag)).collect(),
        other => format!("<{tag}>{}</{tag}>", xml_escape(&other.to_string())),
    }
}
