//! A node's subtree written out: as a JSON-shaped value and as
//! XML, each built bottom-up on an explicit stack.

use super::*;

/// A node's subtree as a JSON-shaped value — the encode half of
/// the node-mode json pair. Built bottom-up on an explicit stack,
/// so a document nested as deep as its source allows serializes
/// within the thread's stack.
pub(crate) fn node_to_json(adapter: &impl ArborAdapter, node: NodeId) -> Value {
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
pub(crate) fn node_to_json_text(adapter: &impl ArborAdapter, node: NodeId) -> String {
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
        let text = match form_of(adapter, done.node, &mut entries) {
            Form::Array => {
                let inner: Vec<&str> = entries.iter().map(|(_, t)| t.as_str()).collect();
                format!("[{}]", inner.join(", "))
            }
            Form::Record => {
                let inner: Vec<String> = entries
                    .iter()
                    .map(|(k, t)| format!("{}: {t}", Value::Str(k.clone()).to_json()))
                    .collect();
                format!("{{{}}}", inner.join(", "))
            }
            Form::Own(value) => value.to_json(),
        };
        match stack.last_mut() {
            Some(parent) => parent
                .built
                .push((adapter.name(done.node).unwrap_or_default(), text)),
            None => return text,
        }
    }
}

/// The form a node's value takes: the one decision of the two
/// serializers, and of every writer that prints a node's subtree
/// (`| json`, `| kaiv`, the row `@| #` reads of a node, a push into
/// the session memory).
enum Form {
    /// An array of the entries' values, their names left out.
    Array,
    /// An object under the entries' names, in the order they come.
    Record,
    /// A node that holds nothing and is neither: its own value.
    Own(Value),
}

/// Which form a node takes (ruling 2026-12-22): "A node is written
/// as an array where it carries `list` and nowhere else. A table is
/// then an object keyed by its rows' names whatever the keys are.
/// The array of the rows is asked for." Nothing is inferred from the
/// names of the entries. Until then a node whose entries were named
/// one to their count was written as an array unless it said it was a
/// record (the traits `object` and `map`): a table keyed 1, 2, 3 was
/// an array of its rows and one keyed 1, 2, 4 an object, so a deleted
/// row changed the form of the whole answer.
///
/// A list's entries are put in the order of their places where their
/// names are the places (an array of the property reading comes back
/// in the source's order: its containers are children and its scalars
/// properties, and the entries arrive as the children, then the
/// properties). Every other node with entries is a record that keeps
/// their names and the order they came in.
///
/// A node with no entries: a list is the empty array; a node with no
/// trait at all is the empty record, unless it has a value of its
/// own (a scalar leaf of a reader that names no kinds), which it
/// then is, as before; a node of another kind stays its own value
/// (an element with no content is its empty text).
fn form_of<V>(adapter: &impl ArborAdapter, node: NodeId, entries: &mut [(String, V)]) -> Form {
    let traits = adapter.traits(node);
    if traits.iter().any(|t| t == "list") {
        in_place_order(entries);
        return Form::Array;
    }
    if !entries.is_empty() {
        return Form::Record;
    }
    match adapter.default_value(node) {
        Some(value) => Form::Own(value),
        None if traits.is_empty() => Form::Record,
        None => Form::Own(Value::Null),
    }
}

/// A list's entries in the order of their places, where their names
/// are the places one to the count, each as it is written (`01` is a
/// name). Entries with any other name among them keep the order they
/// came in.
fn in_place_order<V>(entries: &mut [(String, V)]) {
    let place = |name: &str| match name.parse::<usize>() {
        Ok(n) if name == n.to_string() => Some(n),
        _ => None,
    };
    let mut places: Vec<usize> = Vec::with_capacity(entries.len());
    for (name, _) in entries.iter() {
        match place(name) {
            Some(n) => places.push(n),
            None => return,
        }
    }
    places.sort_unstable();
    if places.iter().enumerate().all(|(i, n)| *n == i + 1) {
        entries.sort_by_key(|(name, _)| place(name));
    }
}

/// The value of a node whose children are already built: the
/// entries (children, then the enumerated properties a child does
/// not shadow — a reading that keeps scalars off the tree) as a
/// list where the node carries the trait `list`, else as a record
/// under their names; a node with no entries is the empty list, the
/// empty record or its own value ([`form_of`]).
pub(crate) fn node_value_from(
    adapter: &impl ArborAdapter,
    node: NodeId,
    mut entries: Vec<(String, Value)>,
) -> Value {
    for (k, v) in adapter.properties(node) {
        if !entries.iter().any(|(n, _)| *n == k) {
            entries.push((k, v));
        }
    }
    match form_of(adapter, node, &mut entries) {
        Form::Array => Value::list(entries.into_iter().map(|(_, v)| v).collect()),
        Form::Record => Value::Record(entries.into()),
        Form::Own(value) => value,
    }
}

/// Serialize a node's subtree as XML: the node's name is the tag
/// (an unnamed root emits its children bare); children nest, a
/// leaf carries its scalar as text.
pub(crate) fn node_to_xml(adapter: &impl ArborAdapter, node: NodeId) -> String {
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

pub(crate) fn node_to_xml_named(adapter: &impl ArborAdapter, node: NodeId, tag: &str) -> String {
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

/// The name an element's own text stood under until 0.80, in the
/// record that `decode(xml)` answered and in the one that `| xml`
/// read. The text stands under the empty name in both (the user's
/// ruling of 2026-12-23 on IM44), and the writer refuses a record
/// that still holds this name.
const RETIRED_TEXT_NAME: &str = "#text";

/// Serialize a value as XML, wrapping it in `<tag>` when it needs
/// a name (a scalar, or a list's items). A record's `@name`
/// fields become attributes, the field under the empty name its
/// text, the rest nested elements — the inverse of the decode
/// convention (spec: Value Commands, Encodings and digests, "`| xml`
/// writes such a record back as it was read"; the user's ruling of
/// 2026-12-23 on IM44).
///
/// Until 0.80 the text's field was `#text`, and a field under the
/// empty name was written as a child named `item`. A record that
/// still holds `#text` is refused in a sentence that names the
/// empty name, as a command refuses a retired spelling (`'| [1]' is
/// retired: …`): the name is no XML name, so its field would be
/// written as a child named `item`, the text silently in an element
/// of its own. (Keeping the name for a release under a warning
/// would take a code of its own in the inventory of diagnostics.)
pub(crate) fn value_to_xml(v: &Value, tag: &str) -> String {
    match v {
        Value::Record(fields) => {
            let mut attrs = String::new();
            let mut body = String::new();
            for (k, val) in fields {
                if let Some(a) = k.strip_prefix('@') {
                    attrs.push_str(&format!(" {a}=\"{}\"", xml_escape(&val.to_string())));
                } else if k.is_empty() {
                    body.push_str(&xml_escape(&val.to_string()));
                } else if k == RETIRED_TEXT_NAME {
                    crate::value::ambient::record_refusal(
                        "the field \"#text\" of a record handed to '| xml' is retired: an \
                         element's own text is the field under the empty name, as decode(xml) \
                         answers it, %(\"@currency\" = \"EUR\"; \"\" = \"12.50\")"
                            .to_string(),
                    );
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
