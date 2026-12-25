//! kaiv adapter for Quarb: a typed arbor over `.daiv` / `.kaiv`
//! documents.
//!
//! kaiv namepaths ARE Quarb paths (the `/@name` admission made the
//! adapter an identity map): the canonical line
//! `!int'/@servers/0::port=8080` mounts as node `/@servers/0` with
//! the typed property `::port` — the namepath pastes into a query
//! verbatim, no name mapping anywhere.
//!
//! - Containers (namespace segments, array elements) are nodes;
//!   fields are typed *properties* on their container AND leaf
//!   child nodes, so per-field provenance is addressable:
//!   `/@results/0::age` reads the value, `/@results/0/age:dpid`
//!   reads where it came from.
//! - Core types mint typed values (`!int` → integer, `!bool` →
//!   boolean, `!null` → null); the std/time types with a date part
//!   mint *instants* (a `datetime`'s written offset is kept for
//!   display); `!b64` and any other named type ride as text with
//!   the type name in `:::type`.
//! - Unit-annotated types (`!float:km`) mint QUANTITIES: the value
//!   scales to its dimension's base through kaiv's frozen unit
//!   table, so `42 km` filters against `5000 m` or `30mi` and a
//!   criterion may be written in any compatible unit (spec: The
//!   Quantital Fragment). Pure-time units mint Durations; the
//!   written unit stays on display and in `:::unit`.
//! - Provenance surfaces twice. Raw, as leaf adapter metadata:
//!   `:::source-id` (the declared id), `:::source-uri` (its declared
//!   URI), `:::timestamp` (the instant as written), `:dpid` —
//!   the first entry's, where a leaf lists several sources
//!   (`?a;b;+N`) — and `:::sources` (every listed id). And
//!   resolved, as the core data-provenance keys: `:source` (the
//!   URI), `:instant` (a typed Instant; the newest of a list),
//!   `:dpid`, their composite `:provenance` (the whole list,
//!   `;`-separated, the elision marker kept), `:@provenance` (one
//!   record per entry) and `:elided`.
//! - Authored sugar (variables, blocks, `+:=`, maps, units,
//!   named-type imports) is resolved by kaiv's own compiler before
//!   mounting, and `$field` references are denormalized to their
//!   values — what mounts is always the canonical document.
//!
//! This closes the emit→mount loop: `qua --kaiv` output re-mounts
//! (`/@results/*::field`), so typed results graft beside any other
//! substrate and join against their own source.

use quarb::{ArborAdapter, NodeId, Value};

/// A Quarb adapter over a compiled kaiv document.
pub struct KaivAdapter {
    nodes: Vec<Node>,
    /// Declared sources, in declaration order: (id, uri).
    sources: Vec<(String, String)>,
    /// The document's imported custom-unit definitions (`.!units`
    /// via `.faiv`), kept so criterion text in queries can use the
    /// document's own units (the `unit_scale` override).
    customs: std::collections::BTreeMap<String, kaiv::faiv::UnitDef>,
    /// The ordinals of the siblings whose names repeat, as the
    /// node's path writes them, listed once a parent however many
    /// of its children are printed ([`quarb::SiblingOrdinals`]).
    ordinals: quarb::SiblingOrdinals,
}

#[derive(Default)]
struct Node {
    /// The namepath segment (`@servers`, `0`, `server`); empty for
    /// the root. Field leaves carry the (unquoted) field name.
    name: String,
    parent: Option<usize>,
    children: Vec<usize>,
    /// Set on field leaves only.
    leaf: Option<Leaf>,
}

struct Leaf {
    value: Value,
    /// A non-core type name (`acme/net/port`, `b64`,
    /// `std/time/datetime`), when the line carried one.
    ty: Option<String>,
    unit: Option<String>,
    /// The provenance entries as written, in order.
    prov: Vec<ProvEntry>,
    /// The elision marker's count (`;+N`), 0 when absent.
    elided: u32,
}

/// One provenance entry as written: `src[@ts][#dpid]`. The source
/// is empty only on a legacy source-less line (`!int#dpid'…`), a
/// shape the spec never admitted but earlier builders emitted.
#[derive(Clone, Debug, Default, PartialEq)]
struct ProvEntry {
    source: String,
    timestamp: Option<String>,
    dpid: Option<String>,
}

impl ProvEntry {
    /// `src[@ts][#dpid]`, peeled right to left (an instant admits
    /// neither `#` nor `@`).
    fn parse(mut s: &str) -> ProvEntry {
        let mut e = ProvEntry::default();
        if let Some((head, dpid)) = s.rsplit_once('#') {
            e.dpid = Some(dpid.to_string());
            s = head;
        }
        if let Some((src, ts)) = s.split_once('@') {
            e.timestamp = Some(ts.to_string());
            s = src;
        }
        e.source = s.to_string();
        e
    }
}

/// The parsed pieces of a canonical left side:
/// `!TYPE[:UNIT][?PROV-LIST]'NAMEPATH`, the provenance list
/// `src[@ts][#dpid](;src[@ts][#dpid])*(;+N)?`.
struct LeftSide<'a> {
    ty: &'a str,
    unit: Option<&'a str>,
    prov: Vec<ProvEntry>,
    elided: u32,
    namepath: &'a str,
}

fn parse_left(left: &str) -> Option<LeftSide<'_>> {
    let rest = left.strip_prefix('!')?;
    // The first `'` closes the meta; type names, units, and
    // provenance idents exclude it (quoted namepath segments use
    // doubled `"`, never `'`).
    let q = rest.find('\'')?;
    let (meta, namepath) = (&rest[..q], &rest[q + 1..]);
    let mut unit = None;
    let mut prov = Vec::new();
    let mut elided = 0;
    // Split the meta at its markers, left to right.
    let mut cut = meta.len();
    for (i, c) in meta.char_indices() {
        if matches!(c, ':' | '?' | '#') {
            cut = i;
            break;
        }
    }
    let ty = &meta[..cut];
    let mut tail = &meta[cut..];
    if let Some(rest) = tail.strip_prefix(':') {
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        unit = Some(&rest[..end]);
        tail = &rest[end..];
    }
    if let Some(rest) = tail.strip_prefix('?') {
        // The list: entries in order, the elision marker last.
        for item in rest.split(';') {
            match item.strip_prefix('+') {
                Some(n) => elided = n.parse().unwrap_or(0),
                None if !item.is_empty() => prov.push(ProvEntry::parse(item)),
                None => {}
            }
        }
    } else if let Some(dpid) = tail.strip_prefix('#') {
        // Legacy: a dpid with no source.
        prov.push(ProvEntry {
            dpid: Some(dpid.to_string()),
            ..Default::default()
        });
    }
    Some(LeftSide {
        ty,
        unit,
        prov,
        elided,
        namepath,
    })
}

/// Split a namepath into container segments and the field name,
/// respecting quoted names (doubled-`"` escapes). The field
/// separator is the last `::` outside quotes.
fn split_namepath(np: &str) -> Option<(Vec<String>, String)> {
    let b = np.as_bytes();
    let mut in_quotes = false;
    let mut field_at = None;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => in_quotes = !in_quotes,
            b':' if !in_quotes && i + 1 < b.len() && b[i + 1] == b':' => {
                field_at = Some(i);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let at = field_at?;
    let (path, field) = (&np[..at], &np[at + 2..]);
    let mut segs = Vec::new();
    let (mut in_quotes, mut start) = (false, 0);
    for (i, c) in path.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            '/' if !in_quotes => {
                if i > start {
                    segs.push(unquote(&path[start..i]));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if path.len() > start {
        segs.push(unquote(&path[start..]));
    }
    Some((segs, unquote(field)))
}

/// Strip a quoted name's quotes and undouble its `""` escapes;
/// bare names pass through.
fn unquote(name: &str) -> String {
    match name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
        Some(inner) => inner.replace("\"\"", "\""),
        None => name.to_string(),
    }
}

/// The typed value for a canonical type name, plus the `:::type`
/// metadata where the name is worth keeping (non-core, named
/// types). Named types from kaiv's embedded standard libraries
/// resolve through their declared ordering class: `..num` mints
/// numerically, `..time` mints an instant (the written offset kept
/// for display; a local time has no timeline point and stays
/// text). Other libraries' types ride as text — resolving them
/// needs a configured registry, a recorded seam.
fn typed_value(ty: &str, raw: &str) -> (Value, Option<String>) {
    match ty {
        "int" => (
            raw.trim()
                .parse::<i64>()
                .map(Value::Int)
                .unwrap_or_else(|_| Value::Str(raw.to_string())),
            None,
        ),
        "float" => (
            raw.trim()
                .parse::<f64>()
                .map(Value::Float)
                .unwrap_or_else(|_| Value::Str(raw.to_string())),
            None,
        ),
        "bool" => (Value::Bool(raw.trim() == "true"), None),
        "null" => (Value::Null, None),
        "str" => (Value::Str(raw.to_string()), None),
        other => {
            let span = other
                .rsplit_once('/')
                .and_then(|(lib, name)| kaiv::taiv::embedded(lib).map(|l| (l, name)))
                .and_then(|(l, name)| l.types.get(name))
                .and_then(|def| {
                    def.items.iter().find_map(|i| match i {
                        kaiv::anno::Item::Constraint(kaiv::anno::Constraint::Span(s)) => {
                            Some(s.clone())
                        }
                        _ => None,
                    })
                });
            let value = match span.as_deref() {
                Some("..num") => raw
                    .trim()
                    .parse::<i64>()
                    .map(Value::Int)
                    .or_else(|_| raw.trim().parse::<f64>().map(Value::Float))
                    .unwrap_or_else(|_| Value::Str(raw.to_string())),
                Some("..time") => quarb::temporal::parse_iso(raw.trim())
                    .map(|(secs, nanos, offset_min)| Value::Instant {
                        secs,
                        nanos,
                        offset_min,
                        calendar: Default::default(),
                    })
                    .unwrap_or_else(|| Value::Str(raw.to_string())),
                _ => Value::Str(raw.to_string()),
            };
            (value, Some(other.to_string()))
        }
    }
}

/// The resolver a mount at `dir` uses: the directory's own
/// `kaiv.kaiv` (Layer 2) when present, relative registry bases
/// anchored there — so a document resolves its `.!units` /
/// `.!types` imports exactly as `kaiv build` in that directory
/// would. No directory: the offline core-only resolver.
pub fn resolver_for(dir: Option<&std::path::Path>) -> kaiv::Resolver {
    let mut config = kaiv::Config::default();
    if let Some(d) = dir {
        if let Ok(bytes) = std::fs::read(d.join("kaiv.kaiv"))
            && let Ok(parsed) = kaiv::Config::parse(&bytes, Some(d.to_path_buf()))
        {
            config = parsed;
        }
        config.base_dir = Some(d.to_path_buf());
    }
    kaiv::Resolver::new(config)
}

/// The first line of a kaiv text that says something: a byte-order
/// mark, empty lines and comment lines before it are passed over.
/// Empty where the text has no such line.
pub fn first_line(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("")
}

/// The form a kaiv text declares on its first line: `"kaiv"`, a
/// document as it is written (`.!kaiv`), `"daiv"`, the canonical
/// form (`.!daiv`), or `"raiv"`, the relational one (`.!raiv`).
/// `None` where that line declares none of the three.
pub fn declared_form(text: &str) -> Option<&'static str> {
    let rest = first_line(text).strip_prefix(".!")?;
    ["kaiv", "daiv", "raiv"].into_iter().find(|form| {
        rest.strip_prefix(form)
            .is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
    })
}

/// The refusal of a text whose first line declares no form: it names
/// the line, and the form the text was read under (a file's
/// extension, a notation's word).
fn undeclared(text: &str, named: &str) -> String {
    let line = first_line(text);
    let found = if line.is_empty() {
        "the text has no line".to_string()
    } else {
        let shown: String = line.chars().take(60).collect();
        format!("the first line, '{shown}', declares no form of kaiv")
    };
    let forms = [
        ("kaiv", "a document as it is written"),
        ("daiv", "a canonical document"),
        ("raiv", "a relational document"),
    ];
    if forms.iter().any(|(f, _)| *f == named) {
        let others: Vec<String> = forms
            .iter()
            .filter(|(f, _)| *f != named)
            .map(|(f, what)| format!("{what} with '.!{f}'"))
            .collect();
        format!(
            "{found}. A .{named} file opens with '.!{named}', {}",
            others.join(" and ")
        )
    } else {
        format!("{found}. A kaiv document opens with '.!kaiv', '.!daiv' or '.!raiv'")
    }
}

impl KaivAdapter {
    /// Mount a kaiv text in the form its first line declares, whatever
    /// the name it was read under says (the user's ruling of
    /// 2026-12-05, AS93): a document saved under another form's
    /// extension reads as what it is. Read by the name, an authored
    /// document under `.daiv` mounted as an empty arbor with no word:
    /// `qua --kaiv … > out.daiv` and then a query over `out.daiv`
    /// answered nothing. A text whose first line declares no form is
    /// refused, and the refusal names the line and `named`, the form
    /// the name says. The offline resolver, as [`Self::parse_kaiv`].
    pub fn parse_declared(text: &str, named: &str) -> Result<Self, String> {
        Self::declared(text, named, |form| match form {
            "kaiv" => Self::parse_kaiv(text),
            "raiv" => Self::parse_raiv(text),
            _ => Self::parse_daiv(text),
        })
    }

    /// [`Self::parse_declared`] with the document's directory.
    pub fn parse_declared_at(
        text: &str,
        dir: Option<&std::path::Path>,
        named: &str,
    ) -> Result<Self, String> {
        Self::declared(text, named, |form| match form {
            "kaiv" => Self::parse_kaiv_at(text, dir),
            "raiv" => Self::parse_raiv_at(text, dir),
            _ => Self::parse_daiv_at(text, dir),
        })
    }

    fn declared(
        text: &str,
        named: &str,
        parse: impl FnOnce(&str) -> Result<Self, kaiv::PipelineError>,
    ) -> Result<Self, String> {
        let Some(form) = declared_form(text) else {
            return Err(undeclared(text, named));
        };
        parse(form).map_err(|e| format!("parsing {form}: {e}"))
    }

    /// Mount a canonical `.daiv` document (the end of kaiv's own
    /// pipeline — `qua --daiv` output, `kaiv build` output). No
    /// compilation: canonical lines lex directly.
    pub fn parse_daiv(text: &str) -> Result<Self, kaiv::PipelineError> {
        Self::parse_daiv_with(text, &kaiv::Resolver::offline())
    }

    /// [`Self::parse_daiv`] with the document's directory, so its
    /// `.!units` imports resolve (custom units scale to base).
    pub fn parse_daiv_at(
        text: &str,
        dir: Option<&std::path::Path>,
    ) -> Result<Self, kaiv::PipelineError> {
        Self::parse_daiv_with(text, &resolver_for(dir))
    }

    /// [`Self::parse_daiv`] with an explicit resolver (embedding
    /// hosts preload artifacts; qua passes the file's directory).
    pub fn parse_daiv_with(
        text: &str,
        resolver: &kaiv::Resolver,
    ) -> Result<Self, kaiv::PipelineError> {
        Self::from_flat(text, resolver)
    }

    /// Mount an authored `.kaiv` document: kaiv's own compiler
    /// resolves the sugar (variables, blocks, `+:=`, maps, units,
    /// named-type imports), the denormalizer resolves `$field`
    /// references, and the canonical result mounts.
    pub fn parse_kaiv(text: &str) -> Result<Self, kaiv::PipelineError> {
        Self::parse_kaiv_with(text, &kaiv::Resolver::offline())
    }

    /// [`Self::parse_kaiv`] with the document's directory.
    pub fn parse_kaiv_at(
        text: &str,
        dir: Option<&std::path::Path>,
    ) -> Result<Self, kaiv::PipelineError> {
        Self::parse_kaiv_with(text, &resolver_for(dir))
    }

    /// [`Self::parse_kaiv`] with an explicit resolver.
    pub fn parse_kaiv_with(
        text: &str,
        resolver: &kaiv::Resolver,
    ) -> Result<Self, kaiv::PipelineError> {
        let canonical = kaiv::compile_with(text.as_bytes(), resolver)?;
        Self::from_flat(&kaiv::denormalize(&canonical)?, resolver)
    }

    /// Mount a relational canonical `.raiv` document: denormalize
    /// its `$field` references, then mount.
    pub fn parse_raiv(text: &str) -> Result<Self, kaiv::PipelineError> {
        Self::from_flat(&kaiv::denormalize(text)?, &kaiv::Resolver::offline())
    }

    /// [`Self::parse_raiv`] with the document's directory.
    pub fn parse_raiv_at(
        text: &str,
        dir: Option<&std::path::Path>,
    ) -> Result<Self, kaiv::PipelineError> {
        Self::from_flat(&kaiv::denormalize(text)?, &resolver_for(dir))
    }

    fn from_flat(flat: &str, resolver: &kaiv::Resolver) -> Result<Self, kaiv::PipelineError> {
        let lines =
            kaiv::lex(flat.as_bytes(), kaiv::FileKind::Data).map_err(kaiv::PipelineError::Lex)?;
        let mut a = KaivAdapter {
            ordinals: Default::default(),
            nodes: vec![Node::default()],
            sources: Vec::new(),
            customs: Default::default(),
        };
        // Pre-pass: the document's unit imports (`.!units LIB`) and
        // registry overrides (`.!registry prefix=base`). Each
        // import's `.faiv` definitions join the customs table, so
        // custom units scale to base exactly like built-ins; an
        // unresolvable library is skipped, and its units keep the
        // text-plus-`:::unit` fallback.
        let mut layer1: Vec<(String, String)> = Vec::new();
        let mut unit_libs: Vec<String> = Vec::new();
        for line in &lines {
            if let kaiv::lexer::LineKind::Decl(d) = &line.kind {
                if let Some(rest) = d.strip_prefix(".!registry") {
                    if let Some((p, b)) = rest.trim().split_once('=') {
                        layer1.push((p.trim().to_string(), b.trim().to_string()));
                    }
                } else if let Some(rest) = d.strip_prefix(".!units") {
                    unit_libs.push(rest.trim().to_string());
                }
            }
        }
        for lib in &unit_libs {
            if let Ok(defs) = resolver.unit_defs(lib, &layer1) {
                a.customs.extend(defs);
            }
        }
        for line in &lines {
            match &line.kind {
                kaiv::lexer::LineKind::Decl(d) => {
                    // `.?id URI` — a source declaration.
                    if let Some(rest) = d.strip_prefix(".?")
                        && let Some((id, uri)) = rest.split_once(char::is_whitespace)
                    {
                        a.sources.push((id.to_string(), uri.trim().to_string()));
                    }
                }
                kaiv::lexer::LineKind::Content { left, value } => {
                    let Some(l) = parse_left(left) else { continue };
                    let Some((segs, field)) = split_namepath(l.namepath) else {
                        continue;
                    };
                    let container = a.container(&segs);
                    // Unit-annotated leaves mint QUANTITIES, scaled
                    // to their dimension's base via kaiv's own
                    // frozen table — 42 km compares against 5000 m.
                    // A pure-time unit mints a Duration instead
                    // (one ontology per dimension of time), a
                    // dimensionless one stays a plain number, and
                    // an unresolvable custom unit keeps the old
                    // text-plus-:::unit behavior (the .faiv
                    // registry route is a recorded seam).
                    let minted = l.unit.and_then(|unit| {
                        let n: f64 = value.trim().parse().ok()?;
                        let (_factor, base) = kaiv::unit::scale_with(unit, &a.customs)?;
                        if base == "1" {
                            return None;
                        }
                        // the engine's base (the bit for information)
                        let (factor, base) = engine_scale(unit, &a.customs)?;
                        Some(Value::Quantity {
                            value: n * factor,
                            base,
                            written: Some((n, unit.to_string().into())),
                            glued: false,
                        })
                    });
                    let (v, ty_meta) = match minted {
                        Some(v) => (v, None),
                        None => typed_value(l.ty, value),
                    };
                    let leaf = Leaf {
                        value: v,
                        ty: ty_meta,
                        unit: l.unit.map(str::to_string),
                        prov: l.prov,
                        elided: l.elided,
                    };
                    let id = a.nodes.len();
                    a.nodes.push(Node {
                        name: field,
                        parent: Some(container),
                        children: Vec::new(),
                        leaf: Some(leaf),
                    });
                    a.nodes[container].children.push(id);
                }
                _ => {}
            }
        }
        Ok(a)
    }

    /// Walk/create the container chain for `segs`, returning its
    /// node index.
    fn container(&mut self, segs: &[String]) -> usize {
        let mut cur = 0usize;
        for seg in segs {
            let found = self.nodes[cur]
                .children
                .iter()
                .copied()
                .find(|&c| self.nodes[c].leaf.is_none() && self.nodes[c].name == *seg);
            cur = match found {
                Some(c) => c,
                None => {
                    let id = self.nodes.len();
                    self.nodes.push(Node {
                        name: seg.clone(),
                        parent: Some(cur),
                        children: Vec::new(),
                        leaf: None,
                    });
                    self.nodes[cur].children.push(id);
                    id
                }
            };
        }
        cur
    }

    /// A human-readable locator: the node's path as every mount
    /// prints one, `/` for the root, `/a/@b/0` for a container and
    /// `/a/@b/0/field` for a field's leaf (the user's ruling of
    /// 2026-12-07, AS114). It is the path the node's provenance
    /// answers, and it reads as a query. Until 0.78 a field's leaf
    /// printed as its kaiv namepath, `/a/@b/0::field`, which is the
    /// file format's own spelling of a line and is written there
    /// still.
    pub fn locator(&self, node: NodeId) -> String {
        quarb::locator_path_held(self, node, &self.ordinals)
    }

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.0 as usize)
    }
}

impl ArborAdapter for KaivAdapter {
    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.node(node)
            .map(|n| n.children.iter().map(|&c| NodeId(c as u64)).collect())
            .unwrap_or_default()
    }

    fn name(&self, node: NodeId) -> Option<String> {
        let n = self.node(node)?;
        if node.0 == 0 {
            return None;
        }
        Some(n.name.clone())
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.node(node)?.parent.map(|p| NodeId(p as u64))
    }

    /// A field projects on its container: `/@servers/0::port`.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let n = self.node(node)?;
        n.children.iter().find_map(|&c| {
            let child = &self.nodes[c];
            (child.name == name)
                .then(|| child.leaf.as_ref().map(|l| l.value.clone()))
                .flatten()
        })
    }

    /// A field leaf's own value: `/@servers/0/port | ...`.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.node(node)?.leaf.as_ref().map(|l| l.value.clone())
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones

    /// a node answers).

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &[
            "type",
            "unit",
            "source-id",
            "source-uri",
            "sources",
            "timestamp",
        ]
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        let n = self.node(node)?;
        let l = n.leaf.as_ref()?;
        // The raw tier reads the first (anchoring) entry; the list
        // as a whole is `:::sources` and the core tier.
        let first = l.prov.first();
        let source = first.map(|e| e.source.as_str()).filter(|s| !s.is_empty());
        match key {
            "type" => l.ty.clone().map(Value::Str),
            "unit" => l.unit.clone().map(Value::Str),
            // the declared id, raw (`source` is the core rung's: the
            // resolved provenance, so the raw id is `source-id`)
            "source-id" => source.map(|s| Value::Str(s.to_string())),
            "source-uri" => {
                let id = source?;
                self.sources
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, uri)| Value::Str(uri.clone()))
            }
            "sources" => Some(Value::list(
                l.prov
                    .iter()
                    .filter(|e| !e.source.is_empty())
                    .map(|e| Value::Str(e.source.clone()))
                    .collect(),
            )),
            "timestamp" => first.and_then(|e| e.timestamp.clone()).map(Value::Str),
            _ => None,
        }
    }

    /// What the leaf's line declares of the datum (`?src@ts#dpid`):
    /// the leaf's anchoring (first) entry. The source it names is
    /// the data's own CLAIM, resolved through the document's `.?`
    /// declarations to its URI (the id alone names nothing in
    /// another mount; the raw id is `:::source-id`, its URI
    /// `:::source-uri` and the list `:::sources`), and it is kept
    /// apart from the provenance's source, which is the mount's
    /// name (the user's ruling of 2026-12-05, D21; until 0.78 the
    /// declared source answered `:source`). The time the line
    /// declares is the datum's instant, dashed or in the deprecated
    /// compact form, and its identifier the dpid. Containers answer
    /// nothing: a mount layer above fills what it knows.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        self.provenance_list(node).first()
    }

    /// Every entry the leaf lists, resolved the same way, and its
    /// elision count — a leaf written `?a;b;+3` has two entries and
    /// three more it does not name.
    fn provenance_list(&self, node: NodeId) -> quarb::ProvenanceList {
        let Some(l) = self.node(node).and_then(|n| n.leaf.as_ref()) else {
            return quarb::ProvenanceList::default();
        };
        let resolve = |e: &ProvEntry| quarb::Provenance {
            claim: Some(&e.source).filter(|s| !s.is_empty()).map(|id| {
                self.sources
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, uri)| uri.clone())
                    .unwrap_or_else(|| id.clone())
            }),
            instant: e.timestamp.as_deref().and_then(|t| {
                quarb::temporal::parse_iso(t).or_else(|| quarb::temporal::parse_iso_compact(t))
            }),
            instant_from: e.timestamp.as_ref().map(|_| quarb::InstantFrom::Node),
            dpid: e.dpid.clone(),
            ..quarb::Provenance::default()
        };
        quarb::ProvenanceList {
            entries: l
                .prov
                .iter()
                .map(resolve)
                .filter(|p| !p.is_empty())
                .collect(),
            elided: l.elided,
        }
    }

    /// Criterion text resolves through the document's own unit
    /// imports as well as the built-in table, so
    /// `[::range < '50kellicam']` means what the mounted document
    /// says a kellicam is.
    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        engine_scale(expr, &self.customs)
    }

    /// The document's own units, every name its `.!units` imports
    /// define.
    fn unit_names(&self) -> Vec<String> {
        self.customs.keys().cloned().collect()
    }
}

/// A unit expression on the engine's table, kaiv's customs (`.faiv`
/// definitions) resolving the names the table lacks. kaiv's base of
/// information is the byte and the engine's the bit, so a custom's
/// expansion crosses over: each `B` factor becomes eight bits.
fn engine_scale(
    expr: &str,
    customs: &std::collections::BTreeMap<String, kaiv::faiv::UnitDef>,
) -> Option<(f64, String)> {
    quarb::quantity::scale_expr_with(expr, &|name| {
        if !customs.contains_key(name) {
            return None;
        }
        let (mut factor, base) = kaiv::unit::scale_with(name, customs)?;
        let mut rebuilt = String::new();
        for (i, (n, e)) in quarb::quantity::base_factors(&base).into_iter().enumerate() {
            let n = if n == "B" {
                factor *= 8f64.powi(e as i32);
                "b"
            } else {
                n
            };
            if i > 0 {
                rebuilt.push('*');
            }
            rebuilt.push_str(n);
            if e != 1 {
                rebuilt.push('^');
                rebuilt.push_str(&e.to_string());
            }
        }
        if rebuilt.is_empty() {
            rebuilt.push('1');
        }
        let (f, canonical) = quarb::quantity::scale_expr(&rebuilt)?;
        Some((factor * f, canonical))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(a: &KaivAdapter, query: &str) -> Vec<String> {
        match quarb::run(query, a).expect(query) {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
        }
    }

    #[test]
    fn typed_scalars_and_identity_paths() {
        let a = KaivAdapter::parse_daiv(concat!(
            ".!kaiv 1\n",
            "!int'/cfg::port=8080\n!bool'/cfg::active=true\n!float'/cfg::ratio=0.5\n",
        ))
        .unwrap();
        assert_eq!(values(&a, "/cfg::port"), ["8080"]);
        assert_eq!(values(&a, "/cfg[::active]::ratio"), ["0.5"]);
        // Typed: arithmetic works without coercion ceremony.
        assert_eq!(values(&a, "/cfg | ::port idiv 1000"), ["8"]);
    }

    #[test]
    fn namespace_arrays_paste_verbatim() {
        let a = KaivAdapter::parse_daiv(concat!(
            ".!kaiv 1\n",
            "!str'/@servers/0::host=a\n!int'/@servers/0::port=1\n",
            "!str'/@servers/1::host=b\n!int'/@servers/1::port=2\n",
        ))
        .unwrap();
        // The kaiv namepath IS the quarb path.
        assert_eq!(values(&a, "/@servers/0::port"), ["1"]);
        assert_eq!(values(&a, "/@servers/*[::port > 1]::host"), ["b"]);
        // Field leaves make fields addressable as nodes too.
        assert_eq!(values(&a, "/@servers/1/port::"), ["2"]);
    }

    #[test]
    fn provenance_units_and_named_types() {
        let a = KaivAdapter::parse_daiv(concat!(
            ".!kaiv 1\n",
            ".?sensor1 https://sensors.example.com/1\n",
            "!int?sensor1@20250115T093000Z#req-42'/readings::temp=100\n",
            ".?backup https://sensors.example.com/2\n",
            "!float?sensor1@2025-01-15T09:30:00Z#req-42;backup@2025-01-16T09:30:00Z#req-43;+3'/readings::mean=21.7\n",
            "!float:km'/trip::length=42\n",
            "!float:W'/rig::power=290\n",
            "!acme/net/label'/net::host=web-01\n",
        ))
        .unwrap();
        assert_eq!(values(&a, "/readings::temp"), ["100"]);
        assert_eq!(values(&a, "/readings/temp::"), ["100"]);
        assert_eq!(values(&a, "/readings/temp:::source-id"), ["sensor1"]);
        assert_eq!(
            values(&a, "/readings/temp:::source-uri"),
            ["https://sensors.example.com/1"]
        );
        assert_eq!(values(&a, "/readings/temp:dpid"), ["req-42"]);
        // The resolved core tier: the compact timestamp bridged to a
        // typed Instant (displays dashed), dpid passed through, and
        // the composite. The raw string stays on the adapter tier
        // (`:::timestamp` above). The source a line declares is the
        // data's own claim and no `:source` (the user's ruling of
        // 2026-12-05): that is the mount's name, none here.
        assert_eq!(values(&a, "/readings/temp:source"), [""]);
        assert_eq!(
            values(&a, "/readings/temp:claim"),
            ["https://sensors.example.com/1"]
        );
        assert_eq!(
            values(&a, "/readings/temp:%provenance:claim"),
            ["https://sensors.example.com/1"]
        );
        assert_eq!(
            values(&a, "/readings/temp:instant"),
            ["2025-01-15T09:30:00Z"]
        );
        assert_eq!(values(&a, "/readings/temp:dpid"), ["req-42"]);
        assert_eq!(
            values(&a, "/readings/temp:provenance"),
            ["?/readings/temp@2025-01-15T09:30:00Z#req-42"]
        );
        assert_eq!(
            values(&a, "/readings/temp:::timestamp"),
            ["20250115T093000Z"]
        );
        // A typed temporal criterion over the bridged instant (the
        // list-carrying leaf's newest entry qualifies it too).
        assert_eq!(values(&a, "//*[:instant > 2025-01-01]::"), ["100", "21.7"]);
        // A leaf listing several sources: the raw tier reads the
        // first entry and names every id. The sources are declared of
        // one datum, so the node has one entry, its own (spec: Data
        // Provenance): the newest instant the line declares, the
        // first identifier, and as `:elided` how many further sources
        // the line left unlisted. Until 0.78 the line listed the
        // sources, `?URI@ts#x;URI@ts#y;+3`, and `:@provenance` both.
        assert_eq!(values(&a, "/readings/mean:::source-id"), ["sensor1"]);
        assert_eq!(values(&a, "/readings/mean:dpid"), ["req-42"]);
        assert_eq!(values(&a, "/readings/mean:::sources"), ["sensor1, backup"]);
        assert_eq!(values(&a, "/readings/mean:::sources | count"), ["2"]);
        assert_eq!(
            values(&a, "/readings/mean:provenance"),
            ["?/readings/mean@2025-01-16T09:30:00Z#req-42"]
        );
        assert_eq!(values(&a, "/readings/mean:source"), [""]);
        assert_eq!(
            values(&a, "/readings/mean:instant"),
            ["2025-01-16T09:30:00Z"]
        );
        assert_eq!(values(&a, "/readings/mean:@provenance | count"), ["1"]);
        assert_eq!(values(&a, "/readings/mean:elided"), ["3"]);
        // the claim lists the sources in the line's order
        assert_eq!(
            values(&a, "/readings/mean:claim"),
            ["https://sensors.example.com/1;https://sensors.example.com/2"]
        );
        // a leaf whose line declares nothing makes no claim
        assert_eq!(values(&a, "/trip/length:claim"), [""]);
        {
            // (the adapter keeps every source the line declares, each
            // the data's claim, for the export)
            let mean = match quarb::run("/readings/mean", &a).unwrap() {
                quarb::QueryResult::Nodes(ns) => ns[0],
                other => panic!("{other:?}"),
            };
            let claims: Vec<_> = a
                .provenance_list(mean)
                .entries
                .into_iter()
                .filter_map(|e| e.claim)
                .collect();
            assert_eq!(
                claims,
                [
                    "https://sensors.example.com/1",
                    "https://sensors.example.com/2"
                ]
            );
        }
        assert_eq!(values(&a, "/readings/temp:elided"), ["0"]);
        // A container and a leaf whose line declares nothing answer
        // null for each component (which displays as the empty
        // string), and their line is the locator alone: a node
        // always has its place (until 0.78 the line was null).
        assert_eq!(values(&a, "/readings:provenance"), ["?/readings"]);
        assert_eq!(values(&a, "/readings:instant"), [""]);
        assert_eq!(values(&a, "/trip/length:source"), [""]);
        assert_eq!(values(&a, "/trip/length:::unit"), ["km"]);
        // Unit-annotated: a quantity, filterable in ANY compatible
        // unit — the criterion converts through the same table.
        assert_eq!(values(&a, "/trip[::length > 26mi]/length::"), ["42_km"]);
        assert_eq!(values(&a, "/trip[::length = 42_km]::length"), ["42_km"]);
        assert_eq!(values(&a, "/trip | ::length + 500m"), ["42.5_km"]);
        // The kW criterion against a W-minted value, and the
        // explicit conversion command.
        assert_eq!(values(&a, "/rig[::power > 0.2kW]::power"), ["290_W"]);
        assert_eq!(values(&a, "/rig | ::power | convert(kW)"), ["0.29_kW"]);
        // Dimension mismatch: the comparison fails, never lies.
        assert_eq!(
            values(&a, "/rig[::power > 5km]::power"),
            Vec::<String>::new()
        );
        assert_eq!(values(&a, "/net/host:::type"), ["acme/net/label"]);
        assert_eq!(values(&a, "/net::host"), ["web-01"]);
    }

    #[test]
    fn time_types_mint_instants() {
        let a = KaivAdapter::parse_daiv(concat!(
            ".!kaiv 1\n",
            "!std/time/datetime'/msg::at=2026-07-06T17:20:00Z\n",
            "!std/time/date'/msg::day=2026-07-06\n",
        ))
        .unwrap();
        // Minted: temporal comparison and arithmetic apply directly.
        assert_eq!(values(&a, "/msg[::at > 2026-07-01]::day"), ["2026-07-06"]);
        assert_eq!(values(&a, "/msg | ::at - 2026-07-06"), ["17h 20min"]);
    }

    #[test]
    fn authored_sugar_compiles_before_mounting() {
        // The +:= array sugar from the conformance corpus.
        let a = KaivAdapter::parse_kaiv(concat!(
            ".!kaiv 1\n",
            "/@servers+:=host=a|port=1\n",
            "/@servers+:=host=b|port=2\n",
        ))
        .unwrap();
        assert_eq!(values(&a, "/@servers/* @| count"), ["2"]);
        assert_eq!(values(&a, "/@servers/*::host"), ["a", "b"]);
    }

    #[test]
    fn custom_units_scale_via_faiv() {
        // A weird/units .faiv preloaded on the resolver — the same
        // road qua takes via the document's directory.
        let faiv = concat!(
            ".!faiv 1 weird/units\n",
            "m 1.7018\n&smoot=\n",
            "m 2000\n&kellicam=\n",
        );
        let resolver = kaiv::Resolver::offline();
        resolver.preload("weird/units", "faiv", faiv.as_bytes().to_vec());
        let a = KaivAdapter::parse_daiv_with(
            concat!(
                ".!kaiv 1\n",
                ".!units weird/units\n",
                "!float:smoot'/bridge::length=364.4\n",
                "!float:kellicam'/@contacts/0::range=45\n",
                "!float:kellicam/h'/@contacts/0::speed=2\n",
            ),
            &resolver,
        )
        .unwrap();
        // Custom units scale to base: criteria in built-in units.
        assert_eq!(
            values(&a, "/bridge[::length > 0.5km]/length::"),
            ["364.4_smoot"]
        );
        assert_eq!(
            values(&a, "/@contacts/*[::range < 100km] | ::range | convert(km)"),
            ["90_km"]
        );
        // Criterion text in the document's OWN units — unit_scale
        // answers from the customs — and compound criteria, quoted
        // (`/` is a navigation operator in query text).
        assert_eq!(
            values(&a, "/@contacts/*[::range > '40kellicam']::range"),
            ["45_kellicam"]
        );
        assert_eq!(
            values(&a, "/@contacts/*[::speed > '1km/h']::speed"),
            ["2_kellicam/h"]
        );
        assert_eq!(
            values(&a, "/@contacts/0 | ::speed | convert('km/h')"),
            ["4_km/h"]
        );
        // Without the import resolving, the value stays text.
        let b = KaivAdapter::parse_daiv(
            ".!kaiv 1\n.!units weird/units\n!float:smoot'/bridge::length=364.4\n",
        )
        .unwrap();
        assert_eq!(values(&b, "/bridge::length"), ["364.4"]);
        assert_eq!(values(&b, "/bridge/length:::unit"), ["smoot"]);
    }

    #[test]
    fn scalar_arrays_and_quoted_names() {
        let a = KaivAdapter::parse_daiv(concat!(
            ".!kaiv 1\n",
            "!str'/@numbers::0=one\n!str'/@numbers::1=two\n",
            "!str'/cfg::\"server name\"=prod-1\n",
        ))
        .unwrap();
        assert_eq!(values(&a, "/@numbers::1"), ["two"]);
        assert_eq!(values(&a, "/@numbers/* @| count"), ["2"]);
        assert_eq!(values(&a, "/cfg::'server name'"), ["prod-1"]);
    }

    /// The first line that says something declares the form: a
    /// byte-order mark, empty lines and comments stand before it.
    #[test]
    fn the_first_line_declares_the_form() {
        for (text, form) in [
            (".!kaiv 1\n\na=1\n", Some("kaiv")),
            (".!kaiv\n.?q stdin\n", Some("kaiv")),
            (".!daiv\n!int'::a=1\n", Some("daiv")),
            (".!raiv\n!int'::a=1\n", Some("raiv")),
            ("# a payload\n\n.!kaiv\n", Some("kaiv")),
            ("\u{feff}.!daiv\r\n", Some("daiv")),
            ("a=1\n", None),
            (".!daivx\n", None),
            (".!types std/time\n.!kaiv 1\n", None),
            ("", None),
            ("# nothing but a comment\n", None),
        ] {
            assert_eq!(declared_form(text), form, "{text:?}");
        }
    }

    /// The user's ruling of 2026-12-05 (AS93): the line decides,
    /// whatever the name says. A written document read under the
    /// canonical form's name mounted as an empty arbor with no word.
    #[test]
    fn a_text_mounts_in_the_form_it_declares() {
        let written = ".!kaiv 1\n\n[/@cfg]\n!int\nport=8080\n[]\n";
        let canonical = ".!daiv\n!int'/@cfg/0::port=8080\n";
        for named in ["kaiv", "daiv", "raiv"] {
            for text in [written, canonical] {
                let a = KaivAdapter::parse_declared(text, named).unwrap();
                assert_eq!(values(&a, "/@cfg/0::port"), ["8080"], "{named}: {text:?}");
            }
        }
        // read by the name alone, the written document is empty
        let a = KaivAdapter::parse_daiv(written).unwrap();
        assert_eq!(values(&a, "//* @| count"), ["0"]);
    }

    /// A text whose first line declares no form is refused, and the
    /// refusal names the line and the form the name says.
    #[test]
    fn a_text_that_declares_no_form_is_refused() {
        let why = |text: &str, named: &str| {
            KaivAdapter::parse_declared(text, named)
                .err()
                .unwrap_or_else(|| panic!("{text:?} mounted"))
        };
        assert_eq!(
            why("!int'/cfg::port=8080\n", "daiv"),
            "the first line, '!int'/cfg::port=8080', declares no form of kaiv. A .daiv file \
             opens with '.!daiv', a document as it is written with '.!kaiv' and a relational \
             document with '.!raiv'"
        );
        assert_eq!(
            why("a=1\n", "kaiv"),
            "the first line, 'a=1', declares no form of kaiv. A .kaiv file opens with \
             '.!kaiv', a canonical document with '.!daiv' and a relational document with \
             '.!raiv'"
        );
        assert!(
            why("", "raiv").starts_with("the text has no line. A .raiv file opens with '.!raiv'")
        );
        // a declared form keeps its parser's own refusal
        assert!(why(".!kaiv 1\n!int'/cfg::port=8080\n", "daiv").starts_with("parsing kaiv: "));
    }
}
