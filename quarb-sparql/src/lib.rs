//! SPARQL endpoint adapter for the Quarb query engine.
//!
//! RDF has no tree spine, so this adapter supplies one by the
//! triples-as-arbors ruling: the **`rdf:type` layer plays the
//! tables** — the root holds one child per class present in the
//! data, a typed resource lists under every class it carries —
//! and predicates split **per triple** by object kind: a literal
//! object is a property (`::pred`), an IRI object a typed
//! crosslink (`->pred`, with `<-pred` its reverse — RDF is
//! symmetric under SPARQL, so backlinks are first-class).
//!
//! Resources and predicates go by their IRI's **local name**
//! (fragment, else last path segment), full IRIs at `:::iri`;
//! `?key=PRED` (e.g. `rdfs:label`) nominates a naming predicate
//! instead. Typed literals keep their types — `xsd:integer` is
//! an integer, `xsd:dateTime` mints an instant, `xsd:duration`
//! a duration. Multi-valued predicates answer as lists;
//! language-tagged text prefers `?lang=` (default `en`).
//!
//! Public endpoints are unbounded, so listings carry an explicit
//! cap (`?limit=`, default 1000) and announce truncation at
//! `:::complete` on the class node — a capped listing must never
//! read as a full one.
//!
//! **Target**: `sparql:URL[#limit=N&key=PRED&lang=L]` — adapter
//! parameters ride the fragment, never reaching the server:
//! `sparql:https://query.wikidata.org/sparql#limit=200`.

use quarb::{ArborAdapter, NodeId, Value};
use serde_json::Value as Json;
use std::cell::RefCell;
use std::collections::HashMap;

/// An error connecting to or reading a SPARQL endpoint.
#[derive(Debug, thiserror::Error)]
pub enum SparqlError {
    #[error("sparql: {0}")]
    Api(String),
    #[error("sparql target: {0} (expected sparql:URL[#limit=N&key=PRED&lang=L])")]
    Target(quarb::target::Quoted),
}

fn api<E: std::fmt::Display>(e: E) -> SparqlError {
    SparqlError::Api(e.to_string())
}

/// A failed request, told without its URL: ureq's own text leads
/// with the URL, and an endpoint may carry a password
/// (`sparql:https://ada:pw@host/sparql` printed it).
fn request_failed(e: ureq::Error) -> SparqlError {
    match e {
        ureq::Error::Status(code, _) => SparqlError::Api(format!("status code {code}")),
        ureq::Error::Transport(t) => {
            let mut msg = t.kind().to_string();
            if let Some(detail) = t.message() {
                msg.push_str(": ");
                msg.push_str(detail);
            }
            SparqlError::Api(msg)
        }
    }
}

/// The local name of an IRI: the fragment, else the last path
/// segment.
fn local_name(iri: &str) -> String {
    let tail = iri
        .rsplit_once('#')
        .map(|(_, t)| t)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| iri.trim_end_matches('/').rsplit('/').next().unwrap_or(iri));
    if tail.is_empty() {
        iri.to_string()
    } else {
        tail.to_string()
    }
}

/// Expand a `prefix:name` CURIE from the well-known table, or
/// pass a full IRI through.
fn expand(curie_or_iri: &str) -> String {
    const PREFIXES: &[(&str, &str)] = &[
        ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
        ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
        ("xsd", "http://www.w3.org/2001/XMLSchema#"),
        ("skos", "http://www.w3.org/2004/02/skos/core#"),
        ("foaf", "http://xmlns.com/foaf/0.1/"),
        ("dc", "http://purl.org/dc/terms/"),
        ("schema", "http://schema.org/"),
        ("owl", "http://www.w3.org/2002/07/owl#"),
    ];
    if curie_or_iri.starts_with("http://") || curie_or_iri.starts_with("https://") {
        return curie_or_iri.to_string();
    }
    if let Some((p, n)) = curie_or_iri.split_once(':')
        && let Some((_, base)) = PREFIXES.iter().find(|(k, _)| *k == p)
    {
        return format!("{base}{n}");
    }
    curie_or_iri.to_string()
}

/// A results-JSON binding term as a typed Quarb value (literals
/// only; IRI terms become edges, not values).
fn literal_value(term: &Json) -> Value {
    let value = term
        .pointer("/value")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let dt = term
        .pointer("/datatype")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    match local_name(dt).as_str() {
        "integer" | "int" | "long" | "short" | "byte" | "nonNegativeInteger"
        | "positiveInteger" | "unsignedInt" | "unsignedLong" => value
            .parse::<i64>()
            .map(Value::Int)
            .unwrap_or_else(|_| Value::Str(value.to_string())),
        "decimal" | "double" | "float" => value
            .parse::<f64>()
            .map(Value::Float)
            .unwrap_or_else(|_| Value::Str(value.to_string())),
        "boolean" => Value::Bool(value == "true"),
        "dateTime" | "date" => match quarb::temporal::parse_iso(value) {
            Some((secs, nanos, offset_min)) => Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            },
            None => Value::Str(value.to_string()),
        },
        "duration" | "dayTimeDuration" | "yearMonthDuration" => {
            match quarb::temporal::parse_span(value) {
                Some((secs, nanos)) => Value::seconds(secs, nanos),
                None => Value::Str(value.to_string()),
            }
        }
        _ => Value::Str(value.to_string()),
    }
}

/// Percent-encode a form value.
fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A resource's loaded facts.
#[derive(Default, Clone)]
struct Facts {
    /// literal predicates → values (multi-valued kept in order).
    props: Vec<(String, Vec<Value>)>,
    /// IRI predicates → target IRIs.
    out: Vec<(String, String)>,
}

enum Kind {
    Root,
    Class {
        iri: String,
        /// Whether the row listing hit the cap.
        complete: RefCell<Option<bool>>,
    },
    Resource {
        iri: String,
        facts: RefCell<Option<Facts>>,
    },
}

struct Node {
    kind: Kind,
    name: Option<String>,
    parent: Option<NodeId>,
    children: RefCell<Option<Vec<NodeId>>>,
}

/// A SPARQL endpoint, exposed as an arbor.
pub struct SparqlAdapter {
    endpoint: String,
    limit: usize,
    key: Option<String>,
    lang: String,
    classes: Vec<String>,
    /// Whether the sweep of the classes filled the bound
    /// ([`SparqlAdapter::told_if_bounded`]): told where the root's
    /// children are listed.
    classes_bounded: bool,
    nodes: RefCell<Vec<Node>>,
    by_iri: RefCell<HashMap<String, NodeId>>,
}

impl SparqlAdapter {
    /// Connect to `sparql:URL`; the class sweep doubles as the
    /// probe.
    pub fn connect(target: &str) -> Result<Self, SparqlError> {
        let rest = target
            .strip_prefix("sparql:")
            .ok_or_else(|| SparqlError::Target(quarb::target::Quoted::of(target)))?;
        let (url, frag) = match rest.split_once('#') {
            Some((u, f)) => (u, Some(f)),
            None => (rest, None),
        };
        if url.is_empty() {
            return Err(SparqlError::Target(quarb::target::Quoted::of(target)));
        }
        // an option the scheme does not take is refused, naming the
        // ones it takes (ruling 2026-11-29, decision 10): it was read
        // as absent, a misspelt option with it
        if let Some(why) = quarb::target::unknown_option(frag, &["key", "lang", "limit"]) {
            return Err(SparqlError::Target(quarb::target::Quoted::of(&why)));
        }
        let param = |k: &str| {
            frag.and_then(|f| {
                f.split('&')
                    .find_map(|kv| kv.strip_prefix(&format!("{k}=")).map(str::to_string))
            })
        };
        let adapter = SparqlAdapter {
            endpoint: url.to_string(),
            limit: param("limit").and_then(|l| l.parse().ok()).unwrap_or(1000),
            key: param("key").map(|k| expand(&k)),
            lang: param("lang").unwrap_or_else(|| "en".to_string()),
            classes: Vec::new(),
            classes_bounded: false,
            nodes: RefCell::new(vec![Node {
                kind: Kind::Root,
                name: None,
                parent: None,
                children: RefCell::new(None),
            }]),
            by_iri: RefCell::new(HashMap::new()),
        };
        let rows = adapter.select(&format!(
            "SELECT DISTINCT ?t WHERE {{ ?s a ?t }} ORDER BY ?t LIMIT {}",
            adapter.limit
        ))?;
        let classes: Vec<String> = rows
            .iter()
            .filter_map(|b| {
                b.pointer("/t/value")
                    .and_then(|v| v.as_str().map(str::to_string))
            })
            .collect();
        let mut adapter = adapter;
        adapter.classes_bounded = rows.len() >= adapter.limit;
        for c in &classes {
            adapter.nodes.get_mut().push(Node {
                kind: Kind::Class {
                    iri: c.clone(),
                    complete: RefCell::new(None),
                },
                name: Some(local_name(c)),
                parent: Some(NodeId(0)),
                children: RefCell::new(None),
            });
        }
        adapter.classes = classes;
        Ok(adapter)
    }

    /// A human-readable locator: `/Class/name`.
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path, a name that a bare step does not spell in
        // quotes (spec: Provenance of a Value, "a node prints as this
        // locator on every mount"). Until 0.78 the print was made of
        // the names as the source has them, `/shelf name/a b`, where
        // the node's path, its provenance string and a reference to it
        // say `/"shelf name"/"a b"`.
        quarb::locator_path(self, node)
    }

    /// A listing's SELECT after the connect: its bindings, or `None`
    /// where the request failed, the failure told as a refusal that
    /// names what was asked, so the run is an error. (It was read as
    /// an empty answer: a class with no member and an endpoint that
    /// timed out looked the same, and the class then called itself
    /// complete; lang's finding of 2026-11-29.) The endpoint's URL
    /// is not printed, as the connect's failure does not print it:
    /// it may carry a password.
    /// Tell of a listing that filled the adapter's bound and may be
    /// cut there (LISTING_BOUNDED; the user's ruling of 2026-11-29,
    /// decision 10). Every listing the adapter asks carries the
    /// bound, and the members of a class were the one that told:
    /// the facts of a resource, what points at it and the classes
    /// of the graph were cut with no word, so a fact that was there
    /// read as absent and a count answered the bound (the review of
    /// 2026-12-17, bridges-sql B-D2). `listed` is what was listed,
    /// `then` what follows of a cut.
    fn told_if_bounded(&self, rows: usize, site: &str, listed: &str, then: &str) {
        if rows < self.limit {
            return;
        }
        quarb::record_warning(
            quarb::diagnostic::LISTING_BOUNDED,
            site,
            format!(
                "the listing of {listed} filled its bound of {} and may be cut there: {then}; \
                 raise it with '#limit=N' on the target",
                self.limit
            ),
        );
    }

    fn listing(&self, what: &str, query: &str) -> Option<Vec<Json>> {
        match self.select(query) {
            Ok(rows) => Some(rows),
            Err(e) => {
                let reason = match &e {
                    SparqlError::Api(reason) => reason.clone(),
                    other => other.to_string(),
                };
                quarb::record_refusal(format!("sparql: {what}: {reason}"));
                None
            }
        }
    }

    /// One SELECT, bindings back.
    fn select(&self, query: &str) -> Result<Vec<Json>, SparqlError> {
        let body = format!("query={}", urlencode(query));
        let resp = quarb_http::agent()
            .post(&self.endpoint)
            .set("content-type", "application/x-www-form-urlencoded")
            .set("accept", "application/sparql-results+json")
            .set("user-agent", "quarb-sparql (https://quarb.org)")
            .send_string(&body)
            .map_err(request_failed)?;
        let json: Json = resp.into_json().map_err(|e| api(e))?;
        Ok(json
            .pointer("/results/bindings")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Intern a resource by IRI (name resolved from `?key=` when
    /// nominated, else the local name).
    fn intern(&self, iri: &str, parent: Option<NodeId>) -> NodeId {
        if let Some(&id) = self.by_iri.borrow().get(iri) {
            return id;
        }
        let name = match &self.key {
            Some(pred) => {
                let q = format!(
                    "SELECT ?n WHERE {{ <{iri}> <{pred}> ?n . \
                     FILTER (lang(?n) = '' || langMatches(lang(?n), '{}')) }} LIMIT 1",
                    self.lang
                );
                self.select(&q)
                    .ok()
                    .and_then(|rows| {
                        rows.first()
                            .and_then(|b| b.pointer("/n/value"))
                            .and_then(|v| v.as_str().map(str::to_string))
                    })
                    .unwrap_or_else(|| local_name(iri))
            }
            None => local_name(iri),
        };
        let mut nodes = self.nodes.borrow_mut();
        let id = NodeId(nodes.len() as u64);
        nodes.push(Node {
            kind: Kind::Resource {
                iri: iri.to_string(),
                facts: RefCell::new(None),
            },
            name: Some(name),
            parent,
            children: RefCell::new(None),
        });
        drop(nodes);
        self.by_iri.borrow_mut().insert(iri.to_string(), id);
        id
    }

    /// A resource's facts, loaded once: literals become
    /// properties (language filter applied), IRI objects edges.
    fn facts_of(&self, node: NodeId) -> Facts {
        let iri = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Resource { iri, facts } => {
                if let Some(f) = &*facts.borrow() {
                    return f.clone();
                }
                iri.clone()
            }
            _ => return Facts::default(),
        };
        // (a failed read is told and not kept: the next read asks again)
        let Some(rows) = self.listing(
            &format!("reading the facts of <{iri}>"),
            &format!(
                "SELECT ?p ?o WHERE {{ <{iri}> ?p ?o }} ORDER BY ?p LIMIT {}",
                self.limit
            ),
        ) else {
            return Facts::default();
        };
        self.told_if_bounded(
            rows.len(),
            &format!("<{iri}>"),
            &format!("the facts of <{iri}>"),
            "a fact past the bound reads as absent",
        );
        let mut facts = Facts::default();
        for b in &rows {
            let Some(p) = b.pointer("/p/value").and_then(|v| v.as_str()) else {
                continue;
            };
            let pname = local_name(p);
            let Some(o) = b.pointer("/o") else { continue };
            match o.pointer("/type").and_then(|v| v.as_str()) {
                Some("uri") => {
                    if let Some(t) = o.pointer("/value").and_then(|v| v.as_str()) {
                        facts.out.push((pname, t.to_string()));
                    }
                }
                Some("literal") | Some("typed-literal") => {
                    // Language selection: untagged always wins a
                    // slot; tagged text only when it matches.
                    if let Some(tag) = o.pointer("/xml:lang").and_then(|v| v.as_str())
                        && !tag.eq_ignore_ascii_case(&self.lang)
                        && !tag
                            .split('-')
                            .next()
                            .unwrap_or("")
                            .eq_ignore_ascii_case(&self.lang)
                    {
                        continue;
                    }
                    let v = literal_value(o);
                    match facts.props.iter_mut().find(|(k, _)| k == &pname) {
                        Some((_, vs)) => vs.push(v),
                        None => facts.props.push((pname, vec![v])),
                    }
                }
                _ => {}
            }
        }
        if let Kind::Resource { facts: cell, .. } = &self.nodes.borrow()[node.0 as usize].kind {
            *cell.borrow_mut() = Some(facts.clone());
        }
        facts
    }
}

impl ArborAdapter for SparqlAdapter {
    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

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
        let class_iri = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => {
                if self.classes_bounded {
                    self.told_if_bounded(
                        self.limit,
                        "the graph",
                        "the graph's classes",
                        "a class past the bound is not listed",
                    );
                }
                return (1..=self.classes.len()).map(|i| NodeId(i as u64)).collect();
            }
            Kind::Resource { .. } => return Vec::new(),
            Kind::Class { iri, .. } => iri.clone(),
        };
        // (a failed listing is told; the class keeps no members and
        // no word on whether it is complete)
        let Some(rows) = self.listing(
            &format!("listing the members of <{class_iri}>"),
            &format!(
                "SELECT ?s WHERE {{ ?s a <{class_iri}> }} ORDER BY ?s LIMIT {}",
                self.limit
            ),
        ) else {
            return Vec::new();
        };
        let complete = rows.len() < self.limit;
        // A listing that filled its bound may be cut there, and is
        // told (LISTING_BOUNDED; the user's ruling of 2026-11-29,
        // decision 10): `:::complete` said so to whoever asked, and
        // a count over the class answered the bound with no word.
        if !complete {
            quarb::record_warning(
                quarb::diagnostic::LISTING_BOUNDED,
                &format!("<{class_iri}>"),
                format!(
                    "the listing of the members of <{class_iri}> filled its bound of {} and \
                     may be cut there: a count over it answers the bound; raise it with \
                     '#limit=N' on the target",
                    self.limit
                ),
            );
        }
        let ids: Vec<NodeId> = rows
            .iter()
            .filter_map(|b| b.pointer("/s/value").and_then(|v| v.as_str()))
            .map(|iri| self.intern(iri, Some(node)))
            .collect();
        {
            let nodes = self.nodes.borrow();
            if let Kind::Class { complete: c, .. } = &nodes[node.0 as usize].kind {
                *c.borrow_mut() = Some(complete);
            }
            *nodes[node.0 as usize].children.borrow_mut() = Some(ids.clone());
        }
        ids
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.borrow()[node.0 as usize].name.clone()
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes.borrow()[node.0 as usize].parent
    }

    /// The graph holds its classes as a set under their names, and a
    /// class its resources as a set under theirs (spec: Digests, "The
    /// chain and the nesting"): each name is taken from the IRI, or is
    /// a `?key=` property's value, and belongs to the datum. The order
    /// a query listed them in is no part of the graph.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root | Kind::Class { .. } => Some(quarb::adapter::ChildrenStand::Members),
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

    /// A resource's IRI, and a class's: one step, written as a step
    /// writes a name, so in quotes, `"http://example.org/ada"` (the
    /// user's ruling of 2026-12-23, L123: "one that a source keeps as
    /// a single text is one step"). Until 0.80 the IRI stood as it
    /// is, and its colon and its slashes read as marks and steps.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        let dpid = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Class { iri, .. } | Kind::Resource { iri, .. } => Some(quarb::step_name(iri)),
            Kind::Root => None,
        };
        quarb::Provenance {
            dpid,
            ..quarb::Provenance::default()
        }
    }

    fn traits(&self, node: NodeId) -> Vec<String> {
        match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Root => vec!["graph".to_string()],
            Kind::Class { .. } => vec!["class".to_string()],
            Kind::Resource { .. } => vec!["resource".to_string()],
        }
    }

    /// The names of a resource's properties: its literal facts. A
    /// resource answered each by name and named none, so `| %` on
    /// one was the empty record (B-D2). A class or the graph names
    /// its children, as the default does.
    fn property_names(&self, node: NodeId) -> Vec<String> {
        let resource = matches!(
            self.nodes.borrow()[node.0 as usize].kind,
            Kind::Resource { .. }
        );
        if resource {
            return self
                .facts_of(node)
                .props
                .into_iter()
                .map(|(name, _)| name)
                .collect();
        }
        self.children(node)
            .into_iter()
            .filter_map(|c| self.name(c))
            .collect()
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let facts = self.facts_of(node);
        let (_, vs) = facts.props.iter().find(|(k, _)| k == name)?;
        match vs.len() {
            0 => None,
            1 => Some(vs[0].clone()),
            _ => Some(Value::list(vs.clone())),
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let nodes = self.nodes.borrow();
        match (&nodes[node.0 as usize].kind, key) {
            (Kind::Class { iri, .. }, "iri") | (Kind::Resource { iri, .. }, "iri") => {
                Some(Value::Str(iri.clone()))
            }
            (Kind::Class { complete, .. }, "complete") => {
                if complete.borrow().is_none() {
                    drop(nodes);
                    // The flag is a fact about the listing; make
                    // the listing happen.
                    self.children(node);
                    let nodes = self.nodes.borrow();
                    if let Kind::Class { complete, .. } = &nodes[node.0 as usize].kind {
                        return complete.borrow().map(Value::Bool);
                    }
                    return None;
                }
                complete.borrow().map(Value::Bool)
            }
            (Kind::Class { iri, .. }, "n-rows") => {
                let iri = iri.clone();
                drop(nodes);
                let rows = self
                    .select(&format!(
                        "SELECT (COUNT(?s) AS ?c) WHERE {{ ?s a <{iri}> }}"
                    ))
                    .ok()?;
                rows.first()
                    .and_then(|b| b.pointer("/c"))
                    .map(literal_value)
            }
            _ => None,
        }
    }

    /// Outgoing triples with IRI objects, as typed crosslinks.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let facts = self.facts_of(node);
        facts
            .out
            .iter()
            .map(|(p, t)| (p.clone(), self.intern(t, None)))
            .collect()
    }

    /// Reverse triples: whoever points here, by predicate.
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let iri = match &self.nodes.borrow()[node.0 as usize].kind {
            Kind::Resource { iri, .. } => iri.clone(),
            _ => return Vec::new(),
        };
        let Some(rows) = self.listing(
            &format!("listing what points at <{iri}>"),
            &format!(
                "SELECT ?p ?s WHERE {{ ?s ?p <{iri}> }} ORDER BY ?p ?s LIMIT {}",
                self.limit
            ),
        ) else {
            return Vec::new();
        };
        self.told_if_bounded(
            rows.len(),
            &format!("<{iri}>"),
            &format!("what points at <{iri}>"),
            "a count over it answers the bound",
        );
        rows.iter()
            .filter_map(|b| {
                let p = b.pointer("/p/value").and_then(|v| v.as_str())?;
                let s = b.pointer("/s/value").and_then(|v| v.as_str())?;
                Some((local_name(p), self.intern(s, None)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_names() {
        assert_eq!(local_name("http://schema.org/Person"), "Person");
        assert_eq!(
            local_name("http://www.w3.org/2000/01/rdf-schema#label"),
            "label"
        );
        assert_eq!(local_name("http://example.org/a/b/"), "b");
    }

    #[test]
    fn curies_expand() {
        assert_eq!(
            expand("rdfs:label"),
            "http://www.w3.org/2000/01/rdf-schema#label"
        );
        assert_eq!(expand("http://x/y"), "http://x/y");
    }

    #[test]
    fn literals_type() {
        let term = serde_json::json!({
            "type": "literal", "value": "42",
            "datatype": "http://www.w3.org/2001/XMLSchema#integer"
        });
        assert_eq!(literal_value(&term), Value::Int(42));
        let term = serde_json::json!({
            "type": "literal", "value": "2019-03-01T00:00:00Z",
            "datatype": "http://www.w3.org/2001/XMLSchema#dateTime"
        });
        assert!(matches!(literal_value(&term), Value::Instant { .. }));
    }
}
