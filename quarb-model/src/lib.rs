//! Model files: derived arbor structure over any Quarb source.
//!
//! A [`Model`] (parsed from a `--model` file, see [`parse_model`])
//! declares *derived* containers, references, and edges over a
//! *base* arbor — the top rung of the reference-provenance ladder,
//! generalizing the SQLite views-and-`--refs` construction to any
//! substrate (a CSV, a JSON export, a log stream).
//!
//! [`ModelAdapter`] wraps a base adapter and presents the base's own
//! nodes unchanged, adding the derived containers as new root
//! children in a reserved node-id band (bit 63). Derived structure
//! materializes lazily: a `node` constructor runs its query over the
//! *base* (never over `self`, so no recursion) on first touch, and
//! the distinct string-keyed values are cached. Declared references
//! and edges build forward/reverse value indexes on first use.

mod parse;

pub use parse::{
    AliasDecl, AliasKind, AliasRule, EdgeDecl, Label, Model, Mount, NodeDecl, PropertyDecl,
    PropertyTyping, READINGS, RefDecl, RelDecl, STATEMENTS, UnitDecl, WeightSpec, model_statements,
    parse_model, parse_model_file, resolve_mount_target, resolve_option_files,
};

use quarb::diagnostic::{
    DECLARED_LATER, DECLARED_TWICE, LABEL_NOT_TEXT, MODEL_SYNTAX, NAME_TAKEN, NOT_A_POTENTIAL,
    UNKNOWN_PROPERTY, UNKNOWN_TARGET, UNKNOWN_UNIT, WEIGHT_DIMENSION,
};
use quarb::{ArborAdapter, NodeId, QueryResult, Value};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// A model's refusal: the sentence, the code its reason bears and
/// the statement it is raised for (the user's rulings of 2026-12-01:
/// "there should be many possible model parsing errors, a single
/// MODEL is too coarse"; one word a reason, in the inventory's
/// family of the model's codes).
///
/// - a coded refusal is told as the engine's diagnostic line,
///   `error CODE (statement): sentence. Lead: qua man CODE`;
/// - a refusal that carries another error inside (the step of a
///   trait, a property's expression, a used file's own refusal, the
///   model's definitions, a statement's query) bears THAT error's
///   code, with the statement as the site;
/// - a plain refusal has no code (a file that cannot be read, a
///   `use` with nothing to resolve against): a host prints it as it
///   prints a source that will not open.
///
/// It displays as its sentence alone, which is what every sentence
/// that quotes another (`use FILE: …`) puts inside itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    code: Option<String>,
    site: String,
    message: String,
}

impl Refusal {
    /// The sentence of a refusal, as it is kept: through the mask
    /// ([`quarb::target::masked`]). A refusal of a `mount` statement
    /// quotes the statement, and the statement holds a target: its
    /// password is in no refusal, whichever line wrote the sentence.
    fn said(message: impl Into<String>) -> String {
        let message = message.into();
        match quarb::target::masked(&message) {
            std::borrow::Cow::Owned(masked) => masked,
            std::borrow::Cow::Borrowed(_) => message,
        }
    }

    /// A refusal under `code`, raised for the statement `site`.
    pub fn coded(code: &str, site: &str, message: impl Into<String>) -> Refusal {
        Refusal {
            code: Some(code.to_string()),
            site: site.to_string(),
            message: Refusal::said(message),
        }
    }

    /// A refusal with no code: a plain line.
    pub fn plain(site: &str, message: impl Into<String>) -> Refusal {
        Refusal {
            code: None,
            site: site.to_string(),
            message: Refusal::said(message),
        }
    }

    /// A refusal that carries the engine's error `inner` in its
    /// sentence: that error's code, the statement as the site.
    pub fn carrying(inner: &quarb::QuarbError, site: &str, message: impl Into<String>) -> Refusal {
        Refusal::coded(inner.code(), site, message)
    }

    /// A refusal that carries another refusal of the model in its
    /// sentence (a used file's): its code, or none where it had
    /// none, the statement as the site.
    pub fn within(inner: &Refusal, site: &str, message: impl Into<String>) -> Refusal {
        Refusal {
            code: inner.code.clone(),
            site: site.to_string(),
            message: Refusal::said(message),
        }
    }

    /// The code, where the refusal bears one.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// The statement the refusal is raised for (`mount`, `trait`,
    /// `model` where no statement is).
    pub fn site(&self) -> &str {
        &self.site
    }

    /// The sentence.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Whether the sentence holds `text` (the tests' question).
    pub fn contains(&self, text: &str) -> bool {
        self.message.contains(text)
    }

    /// Whether the sentence opens with `text`.
    pub fn starts_with(&self, text: &str) -> bool {
        self.message.starts_with(text)
    }

    /// The same refusal with its sentence rewritten.
    pub fn map_message(mut self, f: impl FnOnce(String) -> String) -> Refusal {
        self.message = Refusal::said(f(self.message));
        self
    }

    /// The refusal as a diagnostic, `context` in front of the
    /// sentence where a host has one (`parsing model lib.model`);
    /// `None` for a plain line.
    pub fn diagnostic(&self, context: &str) -> Option<quarb::Diagnostic> {
        let code = self.code.as_deref()?;
        let message = if context.is_empty() {
            self.message.clone()
        } else {
            format!("{context}: {}", self.message)
        };
        Some(quarb::Diagnostic::error(code, self.site.as_str(), message))
    }

    /// The refusal as the engine's error, for a host that tells
    /// errors by that type: under its code and its site, the
    /// sentence as it is ([`quarb::QuarbError::told`]); a plain
    /// refusal as a refusal no rule has named.
    pub fn into_error(self) -> quarb::QuarbError {
        match self.code {
            Some(code) => quarb::QuarbError::told(code, self.site, self.message),
            None => quarb::QuarbError::refused(self.message),
        }
    }

    /// The line a host prints: the diagnostic's line where the
    /// refusal bears a code, else `context: sentence`. The second
    /// value says which (`true`: a told line, complete as it is).
    pub fn told(&self, context: &str) -> (String, bool) {
        match self.diagnostic(context) {
            Some(d) => (d.line(), true),
            None if context.is_empty() => (self.message.clone(), false),
            None => (format!("{context}: {}", self.message), false),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refusal {}

/// A refusal under its code, for the statement it is raised for:
/// `refuse!(MODEL_SYNTAX, "trait", "trait <{name}> is not closed: '{stmt}'")`.
macro_rules! refuse {
    ($code:expr, $site:expr, $($arg:tt)*) => {
        $crate::Refusal::coded($code, $site, format!($($arg)*))
    };
}
pub(crate) use refuse;

/// Derived nodes carry this tag bit; the base's own ids never set it
/// (the mount layer's index rides bits 56–63 but never reaches 128,
/// so bit 63 stays clear for realistic inputs). Below it: the
/// container index (bits 44–62) and the value index (bits 0–43).
const MODEL_TAG: u64 = 1 << 63;
const CIDX_SHIFT: u64 = 44;
const VAL_MASK: u64 = (1 << CIDX_SHIFT) - 1;

/// One member of a container: the two jobs a `node` constructor
/// does, kept apart because they answer differently to "what does
/// this node contain?".
#[derive(Clone)]
enum Member {
    /// A constructor yielding *values* elevates them: each distinct
    /// scalar becomes a node whose default projection is that value.
    Value(Value),
    /// A constructor yielding *nodes* aliases them: an existing node
    /// given a container and a role, creating nothing. Such a node
    /// holds everything its source holds, because it *is* the
    /// source under a role.
    Node(NodeId),
}

/// A derived container's materialized member set. A container
/// declared by several `node` statements holds several roles: each
/// statement appends its members under its own role, so
/// `/tables/class` and `/tables/schema` share one container.
struct Container {
    name: String,
    /// The members, in first-appearance order across the statements
    /// that fill the container (member index `i` is member `i`, and
    /// its node carries slot `i+1`; slot `0` names the container
    /// node itself).
    members: Vec<Member>,
    /// Per member: the role it plays — `ip` in `/ips/ip` — which
    /// names the child *and* labels every step that lands on it, and
    /// the trait it carries, the role unless declared.
    roles: Vec<(String, String)>,
    /// member key string → member index, over the whole container;
    /// on a collision across roles the earlier statement wins.
    by_str: HashMap<String, usize>,
    /// role → (member key string → member index).
    by_role: HashMap<String, HashMap<String, usize>>,
}

impl Container {
    /// The container as it stood when it held its first `n` members:
    /// what a later statement's query saw of it. The members are
    /// appended in the statements' order and none is moved, so the
    /// first `n` are those it held then.
    fn upto(&self, n: usize) -> Container {
        let n = n.min(self.members.len());
        let held = |keys: &HashMap<String, usize>| -> HashMap<String, usize> {
            keys.iter()
                .filter(|(_, i)| **i < n)
                .map(|(key, i)| (key.clone(), *i))
                .collect()
        };
        Container {
            name: self.name.clone(),
            members: self.members[..n].to_vec(),
            roles: self.roles[..n].to_vec(),
            by_str: held(&self.by_str),
            by_role: self
                .by_role
                .iter()
                .map(|(role, keys)| (role.clone(), held(keys)))
                .collect(),
        }
    }

    /// The member in node slot `v` (slot 0 is the container itself).
    fn member(&self, v: usize) -> Option<Member> {
        if v == 0 {
            return None;
        }
        self.members.get(v - 1).cloned()
    }

    /// The role of the member in slot `v` (`v >= 1`).
    fn role_of(&self, v: usize) -> &str {
        &self.roles[v - 1].0
    }

    /// The trait of the member in slot `v` (`v >= 1`).
    fn trait_of(&self, v: usize) -> &str {
        &self.roles[v - 1].1
    }

    /// The 1-based position of slot `v` among the members of its
    /// own role, for locators.
    fn ordinal_in_role(&self, v: usize) -> usize {
        let role = &self.roles[v - 1].0;
        self.roles[..v - 1]
            .iter()
            .filter(|(r, _)| r == role)
            .count()
            + 1
    }

    /// The member indexes of one role, in order.
    fn of_role<'a>(&'a self, role: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.roles
            .iter()
            .enumerate()
            .filter(move |(_, (r, _))| r == role)
            .map(|(i, _)| i)
    }
}

/// The reference and edge fabric, built together on first use: it
/// needs the containers materialized and one pass over each scope.
struct Fabric {
    /// base node → the derived node aliasing it, and that
    /// container's role. A step that would land on the raw node lands
    /// on the alias instead, so the role a model declared is the one
    /// the label uses.
    alias: HashMap<NodeId, (NodeId, String)>,
    /// (base node, field) → derived value node it resolves to.
    resolve: HashMap<(NodeId, String), NodeId>,
    /// The reverse of `resolve` and of every further element of a
    /// list-valued field: per (target, field), the source nodes —
    /// each once, the alias when a `node` gave the source a role.
    sources: HashMap<(NodeId, String), Vec<NodeId>>,
    /// derived value node → base nodes pointing at it, with the
    /// field label (the backlink of a declared ref).
    ref_back: HashMap<NodeId, Vec<(String, NodeId)>>,
    /// base node → its outgoing declared refs (label, target node).
    ref_fwd: HashMap<NodeId, Vec<(String, NodeId)>>,
    /// source node → the nodes a declared `rel` relates it to, and
    /// the reverse. One declaration serves both directions: an edge
    /// is one thing, and both ends can walk it.
    rel_fwd: HashMap<NodeId, Vec<(String, NodeId)>>,
    rel_back: HashMap<NodeId, Vec<(String, NodeId)>>,
    /// The source's containers that a link of the model touches: the
    /// parent of every node a `ref`, an `edge` or a `rel` selects as
    /// its scope or may resolve into. The list of a container's
    /// labels is open there and the source's own everywhere else
    /// ([`surface`](ArborAdapter::surface)).
    touched: HashSet<NodeId>,
    /// node → the pair edges declared from it, in the declaration's
    /// stored direction (the first reference's end to the second's):
    /// the forward reading, `->label`, each with the scope row that
    /// IS the edge (spec: Edge rows) — two rows on one leg are two
    /// edges.
    edges: HashMap<NodeId, Vec<(String, NodeId, NodeId)>>,
    /// The same edges from the far end: the backward reading,
    /// `<-label`; `--label` reads both.
    edge_back: HashMap<NodeId, Vec<(String, NodeId, NodeId)>>,
    /// Every label the fabric walks back under (a declared ref's, a
    /// relation's, an edge's backward reading): over a base that
    /// cannot walk its own links back, a step naming one of these is
    /// still the model's to answer (`backlinks_unsupported`).
    back_labels: HashSet<String>,
    /// (source, label, target) → the scope node the edge was made
    /// from (a stage row): its other cells are the edge's properties
    /// (`$-::parasangs`), both directions.
    edge_rows: HashMap<(NodeId, String, NodeId), NodeId>,
    /// link label → the `acyclic` declaration that promises no walk
    /// over it returns to a node (spec: Model Files, Acyclic links);
    /// both ends' labels of a promised ref or edge.
    acyclic: HashMap<String, String>,
    /// (source, label, target) of the base's own links a `ref … as
    /// NAME` on a property the base declares renames: hidden, the
    /// ref's edge under NAME standing for them.
    renamed: HashSet<(NodeId, String, NodeId)>,
    /// (scope row, label) of every link a wildcard step skips: the
    /// references an `edge` statement over the same container
    /// consumed through its two fields — under the ref's own label,
    /// the field's name and the base's foreign-key label, whichever
    /// the link carries (spec: Edge rows). The label named still
    /// walks them.
    consumed: HashSet<(NodeId, String)>,
    /// An edge row's declared weight properties (`edge … weights(…)`).
    row_weights: HashMap<NodeId, Vec<WeightSpec>>,
    /// A reference edge's (source, label, target) → the row holding
    /// its declared weight properties and their names
    /// (`ref … weights(…)`), both directions keyed.
    ref_weights: HashMap<(NodeId, String, NodeId), (NodeId, Vec<WeightSpec>)>,
    /// The weight potentials: the scope's base nodes, the property,
    /// the statement (spec: Weight Potentials).
    potentials: Vec<(HashSet<NodeId>, String, Option<String>, String)>,
}

impl Fabric {
    fn empty() -> Fabric {
        Fabric {
            alias: HashMap::new(),
            resolve: HashMap::new(),
            sources: HashMap::new(),
            ref_back: HashMap::new(),
            ref_fwd: HashMap::new(),
            rel_fwd: HashMap::new(),
            rel_back: HashMap::new(),
            touched: HashSet::new(),
            edges: HashMap::new(),
            edge_back: HashMap::new(),
            back_labels: HashSet::new(),
            edge_rows: HashMap::new(),
            acyclic: HashMap::new(),
            renamed: HashSet::new(),
            consumed: HashSet::new(),
            row_weights: HashMap::new(),
            ref_weights: HashMap::new(),
            potentials: Vec::new(),
        }
    }
}

/// A base arbor enriched with a model's derived structure.
pub struct ModelAdapter<A: ArborAdapter> {
    base: A,
    model: Model,
    containers: OnceCell<Vec<Container>>,
    /// For each `node` statement, in the model's order, the number
    /// of members that each container held when the statement's
    /// query ran: what the query saw of the containers declared
    /// before it, and, with the next statement's numbers, which
    /// members it made. Set with the containers.
    stood: OnceCell<Vec<Vec<usize>>>,
    /// The origins of the values a container elevated, member by
    /// member (none for a member that is an aliased node), by the
    /// container's index: found when the provenance of one of its
    /// elevated nodes is first read, and kept
    /// ([`member_origins`](Self::member_origins)).
    origins: RefCell<HashMap<usize, Arc<Vec<quarb::Origins>>>>,
    fabric: OnceCell<Fabric>,
    /// The reference whose property is being read while the fabric
    /// is built, as a message names it; `None` outside the build. A
    /// declared property that a reference reads is evaluated then,
    /// and one whose expression walks a link asks for the fabric it
    /// is a part of ([`fabric`](Self::fabric)).
    weaving: RefCell<Option<String>>,
    /// The fabric with nothing in it, answered to such a read.
    unwoven: OnceCell<Fabric>,
    /// The declared traits' step bodies, parsed once; one per
    /// declaration, in order.
    bodies: OnceCell<Vec<quarb::StepBody>>,
    /// What each declared trait decided at each node asked so far —
    /// the step is tested at the node, never by a walk; the memo
    /// spares re-testing a predicate the query asks about again.
    decided: RefCell<HashMap<(usize, NodeId), bool>>,
    /// How many declarations are visible while one is tested: a
    /// declaration sees only the traits declared before it, so the
    /// order of the file settles every reference and no cycle can
    /// arise.
    visible: Cell<usize>,
    /// The declared indexes, built on first use: per declaration,
    /// the canonical scope text, the scoped nodes, and the value
    /// index over them. The referrer index (per relation label) is
    /// built the first time a reverse arrow asks for it.
    indexes: OnceCell<Vec<ValueIndex>>,
    /// The declared trees, resolved to their nodes on first use.
    trees: OnceCell<Vec<(String, NodeId)>>,
    /// Per `ref` declaration, the nodes its scope selects — what
    /// "a reference is declared on this node" means for a model.
    ref_scopes: OnceCell<Vec<std::collections::HashSet<NodeId>>>,
    referrers: RefCell<HashMap<(usize, Option<String>), HashMap<NodeId, Vec<usize>>>>,
    /// The declared units (`unit NAME = FACTOR EXPRESSION;`, and the
    /// `units PATH;` files), resolved at construction: every spelling
    /// → its factor to the base and its base expansion. An error here
    /// is what `check` reports.
    units: Result<BTreeMap<String, (f64, String)>, Refusal>,
    /// The measures of the declared graphs the engine computed over
    /// their scope and offered back (spec: Graph Declarations): per
    /// (scope, step, measure), each node's value. The model has no
    /// store of its own, so this is how it maintains a measure:
    /// once computed, answered from here for the mount's life.
    graph_measures: RefCell<HashMap<(String, String, String), HashMap<NodeId, Value>>>,
    /// The declared properties (`property SCOPE::name<TRAIT> = EXPR;`,
    /// ruling 2026-11-08), prepared once: the scope's steps and the
    /// expression parsed, in the file's order.
    props: Vec<Prepared>,
    /// Per (declaration, node), whether the node stands in the scope —
    /// kept for a scope with predicates, where the test costs an
    /// evaluation; a plain scope is a name test per ancestor.
    in_scope: RefCell<HashMap<(usize, NodeId), bool>>,
    /// The declarations under evaluation, innermost last: the one
    /// evaluating reads its own name off the source (typing in
    /// place); a declaration met again deeper is a cycle.
    computing: RefCell<Vec<(usize, NodeId)>>,
}

/// A `property` statement prepared for reading.
struct Prepared {
    scope: quarb::ScopeSteps,
    name: String,
    typing: Option<PropertyTyping>,
    expr: quarb::ValueExpr,
    /// `property /legs::speed<_mph>` — the statement's head, for
    /// messages.
    head: String,
}

/// One `index SCOPE::prop;` declaration, materialized.
struct ValueIndex {
    scope: String,
    property: String,
    nodes: Vec<NodeId>,
    by_value: HashMap<String, Vec<NodeId>>,
}

/// The key a value is indexed under: the engine's equality key.
fn index_key(v: &Value) -> Option<String> {
    v.equality_key()
}

impl<A: ArborAdapter> ModelAdapter<A> {
    /// The links into `node` with each edge's identity, as
    /// `rows_through` reads the links from it: `base_rows` reads the
    /// base's own, whole or under one label.
    fn back_rows_through(
        &self,
        node: NodeId,
        base_rows: &dyn Fn(NodeId) -> Vec<(String, NodeId, Option<NodeId>)>,
    ) -> Vec<(String, NodeId, Option<NodeId>)> {
        let f = self.fabric();
        let plain = |v: &[(String, NodeId)]| {
            v.iter()
                .map(|(l, t)| (l.clone(), *t, None))
                .collect::<Vec<_>>()
        };
        let rows = |v: &[(String, NodeId, NodeId)]| {
            v.iter()
                .map(|(l, t, r)| (l.clone(), *t, Some(*r)))
                .collect::<Vec<_>>()
        };
        match self.decode(node) {
            // A value node: the base nodes whose declared ref points
            // here, its pair edges (undirected), and the far end of
            // any relation declared toward it.
            Some((_, v)) if v > 0 => {
                // a ref's backlink: the far end is the source row
                let mut out: Vec<(String, NodeId, Option<NodeId>)> = f
                    .ref_back
                    .get(&node)
                    .map(|r| r.iter().map(|(l, s)| (l.clone(), *s, Some(*s))).collect())
                    .unwrap_or_default();
                if let Some(e) = f.edge_back.get(&node) {
                    out.extend(rows(e));
                }
                if let Some(rels) = f.rel_back.get(&node) {
                    out.extend(plain(rels));
                }
                out
            }
            Some(_) => Vec::new(),
            // A base node: its own backlinks, the declared refs that
            // resolve to it (a ref may target any path, so another
            // mount's row is a target too), and the relations toward it.
            None => {
                let mut out: Vec<(String, NodeId, Option<NodeId>)> = base_rows(node)
                    .into_iter()
                    .filter(|(l, s, _)| !f.renamed.contains(&(*s, l.clone(), node)))
                    .collect();
                if let Some(refs) = f.ref_back.get(&node) {
                    // the far end is the source row
                    out.extend(refs.iter().map(|(l, s)| (l.clone(), *s, Some(*s))));
                }
                if let Some(rels) = f.rel_back.get(&node) {
                    out.extend(plain(rels));
                }
                if let Some(e) = f.edge_back.get(&node) {
                    out.extend(rows(e));
                }
                out
            }
        }
    }

    /// The crosslinks with each edge's identity (spec: Edge rows): a
    /// declared pair edge is its scope row, a declared ref's edge is
    /// the source row whose field it resolves (`$-::no` on the step
    /// reads that row); a relation and the base's own links carry
    /// none of their own. `base_rows` reads the base's own: its
    /// link rows for the step, its edge rows for the graph as a table
    /// (the web level's page-to-page edges).
    fn rows_through(
        &self,
        node: NodeId,
        base_rows: &dyn Fn(NodeId) -> Vec<(String, NodeId, Option<NodeId>)>,
    ) -> Vec<(String, NodeId, Option<NodeId>)> {
        let f = self.fabric();
        let plain = |v: &[(String, NodeId)]| {
            v.iter()
                .map(|(l, t)| (l.clone(), *t, None))
                .collect::<Vec<_>>()
        };
        let from_row = |v: &[(String, NodeId)], row: NodeId| {
            v.iter()
                .map(|(l, t)| (l.clone(), *t, Some(row)))
                .collect::<Vec<_>>()
        };
        let rows = |v: &[(String, NodeId, NodeId)]| {
            v.iter()
                .map(|(l, t, r)| (l.clone(), *t, Some(*r)))
                .collect::<Vec<_>>()
        };
        match self.decode(node) {
            // A value node's crosslinks are its pair edges and any
            // relation declared from it.
            Some((_, v)) if v > 0 => {
                let mut out = f.edges.get(&node).map(|e| rows(e)).unwrap_or_default();
                if let Some(rels) = f.rel_fwd.get(&node) {
                    out.extend(plain(rels));
                }
                if let Some(base) = self.aliased(node) {
                    out.extend(
                        base_rows(base)
                            .into_iter()
                            .filter(|(l, t, _)| !f.renamed.contains(&(base, l.clone(), *t))),
                    );
                    if let Some(refs) = f.ref_fwd.get(&base) {
                        out.extend(from_row(refs, base));
                    }
                }
                out
            }
            Some(_) => Vec::new(),
            // A base node: its own links plus any declared refs,
            // relations and pair edges from it.
            None => {
                let mut out: Vec<(String, NodeId, Option<NodeId>)> = base_rows(node)
                    .into_iter()
                    .filter(|(l, t, _)| !f.renamed.contains(&(node, l.clone(), *t)))
                    .collect();
                if let Some(refs) = f.ref_fwd.get(&node) {
                    out.extend(from_row(refs, node));
                }
                if let Some(rels) = f.rel_fwd.get(&node) {
                    out.extend(plain(rels));
                }
                if let Some(e) = f.edges.get(&node) {
                    out.extend(rows(e));
                }
                out
            }
        }
    }

    fn value_indexes(&self) -> &Vec<ValueIndex> {
        self.indexes.get_or_init(|| {
            let defs = self.seeded_defs();
            self.model
                .indexes
                .iter()
                .map(|d| {
                    let scope = quarb::parse_scope_path(&d.scope)
                        .map(|sp| sp.text())
                        .unwrap_or_else(|_| d.scope.clone());
                    let nodes = self.view_nodes(&d.scope, &defs);
                    let mut by_value: HashMap<String, Vec<NodeId>> = HashMap::new();
                    for &n in &nodes {
                        if let Some(v) = self.property(n, &d.property) {
                            // A list-valued property is a set of values:
                            // the node is found under each.
                            let vals: Vec<&Value> = match &v {
                                Value::List(items) => items.iter().collect(),
                                other => vec![other],
                            };
                            for item in vals {
                                if let Some(k) = index_key(item) {
                                    by_value.entry(k).or_default().push(n);
                                }
                            }
                        }
                    }
                    ValueIndex {
                        scope,
                        property: d.property.clone(),
                        nodes,
                        by_value,
                    }
                })
                .collect()
        })
    }

    fn ref_scopes(&self) -> &Vec<std::collections::HashSet<NodeId>> {
        self.ref_scopes.get_or_init(|| {
            let defs = self.seeded_defs();
            self.model
                .refs
                .iter()
                .map(|decl| {
                    let mut scoped = self.scope_nodes(&decl.scope, &defs);
                    if scoped.is_empty() {
                        scoped = self
                            .view_nodes(&decl.scope, &defs)
                            .into_iter()
                            .filter_map(|n| self.aliased(n))
                            .collect();
                    }
                    scoped.into_iter().collect()
                })
                .collect()
        })
    }

    /// The fields of the `ref` declarations whose scope holds the
    /// source and whose target is the container the target node
    /// stands in (a derived container, or a container of the
    /// source it sits under).
    fn declared_fields(&self, source: NodeId, target: NodeId) -> Vec<String> {
        let src = self.aliased(source).unwrap_or(source);
        let mut homes: Vec<String> = Vec::new();
        match self.decode(target) {
            Some((c, _)) => homes.push(self.containers()[c].name.clone()),
            None => {
                let mut at = self.base.parent(target);
                while let Some(p) = at {
                    if let Some(name) = self.base.name(p) {
                        homes.push(name);
                    }
                    at = self.base.parent(p);
                }
            }
        }
        let mut out: Vec<String> = Vec::new();
        for (decl, scope) in self.model.refs.iter().zip(self.ref_scopes()) {
            if scope.contains(&src) && homes.contains(&decl.container) && !out.contains(&decl.field)
            {
                out.push(decl.field.clone());
            }
        }
        out
    }

    fn value_index(&self, scope: &str, property: &str) -> Option<(usize, &ValueIndex)> {
        self.value_indexes()
            .iter()
            .enumerate()
            .find(|(_, ix)| ix.scope == scope && ix.property == property)
    }

    pub fn new(base: A, model: Model) -> Self {
        let n = model.traits.len();
        let model_units = model.units.clone();
        let props = model
            .properties
            .iter()
            .map(|d| {
                let trait_text = match &d.typing {
                    Some(PropertyTyping::Unit(u)) => format!("<_{u}>"),
                    Some(PropertyTyping::Type(t)) => format!("<{}>", t.word()),
                    None => String::new(),
                };
                Prepared {
                    scope: quarb::ScopeSteps::parse(&d.scope)
                        .expect("validated when the model was parsed"),
                    name: d.name.clone(),
                    typing: d.typing.clone(),
                    expr: quarb::ValueExpr::parse(&d.expr)
                        .expect("validated when the model was parsed"),
                    head: format!(
                        "property {}::{}{trait_text}",
                        d.scope,
                        quarb::step_name(&d.name)
                    ),
                }
            })
            .collect();
        ModelAdapter {
            base,
            model,
            containers: OnceCell::new(),
            stood: OnceCell::new(),
            origins: RefCell::new(HashMap::new()),
            fabric: OnceCell::new(),
            weaving: RefCell::new(None),
            unwoven: OnceCell::new(),
            bodies: OnceCell::new(),
            decided: RefCell::new(HashMap::new()),
            visible: Cell::new(n),
            indexes: OnceCell::new(),
            ref_scopes: OnceCell::new(),
            trees: OnceCell::new(),
            referrers: RefCell::new(HashMap::new()),
            units: Self::load_units(&model_units),
            graph_measures: RefCell::new(HashMap::new()),
            props,
            in_scope: RefCell::new(HashMap::new()),
            computing: RefCell::new(Vec::new()),
        }
    }

    // ── declared properties (spec: Model Files, the property
    // statement; ruling 2026-11-08) ──────────────────────────────

    /// The declarations whose scope holds the base node `node`.
    fn declared_on(&self, node: NodeId) -> Vec<usize> {
        if self.props.is_empty() || node.0 & MODEL_TAG != 0 {
            return Vec::new();
        }
        (0..self.props.len())
            .filter(|&i| self.node_declared(i, node))
            .collect()
    }

    fn node_declared(&self, i: usize, node: NodeId) -> bool {
        let scope = &self.props[i].scope;
        if scope.plain() {
            return quarb::node_in_scope(&self.base, node, scope);
        }
        if let Some(&b) = self.in_scope.borrow().get(&(i, node)) {
            return b;
        }
        let b = quarb::node_in_scope(&self.base, node, scope);
        self.in_scope.borrow_mut().insert((i, node), b);
        b
    }

    /// The node named for a message: the names from the root, an
    /// ordinal where siblings share the name (`/row[2]`, `/legs/1`).
    fn where_is(&self, node: NodeId) -> String {
        let root = self.base.root();
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            if n == root {
                break;
            }
            let name = self.base.name(n).unwrap_or_else(|| "*".to_string());
            let parent = self.base.parent(n);
            let ordinal = parent
                .map(|p| self.base.children_named(p, &name))
                .filter(|sib| sib.len() > 1)
                .and_then(|sib| sib.iter().position(|&s| s == n))
                .map(|k| format!("[{}]", k + 1))
                .unwrap_or_default();
            parts.push(format!("{name}{ordinal}"));
            cur = parent;
            if parts.len() > 64 {
                break;
            }
        }
        parts.reverse();
        format!("/{}", parts.join("/"))
    }

    /// The value of declaration `i` at `node`, typed by its trait;
    /// `None` for a null, for a value that does not read under the
    /// trait (told when the run ends, NOT_OF_TYPE), and for a cycle
    /// or several values (the refusal recorded, as a failed fetch
    /// is).
    fn declared_value(&self, i: usize, node: NodeId) -> Option<Value> {
        let d = &self.props[i];
        {
            let stack = self.computing.borrow();
            if let Some(pos) = stack.iter().position(|&(j, n)| j == i && n == node) {
                let via: Vec<String> = stack[pos..]
                    .iter()
                    .chain(std::iter::once(&(i, node)))
                    .map(|(j, _)| format!("::{}", self.props[*j].name))
                    .collect();
                quarb::record_refusal(format!(
                    "{}: the declared properties read each other in a cycle at {} ({})",
                    d.head,
                    self.where_is(node),
                    via.join(" → ")
                ));
                return None;
            }
        }
        self.computing.borrow_mut().push((i, node));
        let values = quarb::node_value(self, node, &d.expr);
        self.computing.borrow_mut().pop();
        let v = match values.len() {
            0 => return None,
            1 => values.into_iter().next().expect("one"),
            n => {
                quarb::record_refusal(format!(
                    "{}: the expression yields {n} values at {}; a property holds one",
                    d.head,
                    self.where_is(node)
                ));
                return None;
            }
        };
        if matches!(v, Value::Null) {
            return None;
        }
        match &d.typing {
            None => Some(v),
            Some(PropertyTyping::Unit(u)) => match self.weight_quantity(v.clone(), Some(u)) {
                Some(q) => Some(q),
                // a quantity of another dimension, a value that is no
                // number: null, told when the run ends (NOT_OF_TYPE),
                // and the model loads whatever its data holds (the
                // user's ruling of 2026-11-29: "answer null for
                // casting errors, with a runtime warning on data not
                // fitting the cast"). Both were refusals, at load on
                // the first node and at the read on a later one.
                None => {
                    quarb::record_uncast(&d.head, &format!("_{u}"), || {
                        format!("{} at {}", held(&v), self.where_is(node))
                    });
                    None
                }
            },
            Some(PropertyTyping::Type(t)) => match quarb::cast_value(&v, t) {
                Some(c) => Some(c),
                None => {
                    quarb::record_uncast(&d.head, &t.word(), || {
                        format!("{} at {}", held(&v), self.where_is(node))
                    });
                    None
                }
            },
        }
    }

    /// A base node's property under the declarations: a declared
    /// name answers its value (the declaration evaluating at this
    /// very node reads the source instead — typing in place), any
    /// other name the source's.
    fn base_property(&self, node: NodeId, name: &str) -> Option<Value> {
        for i in self.declared_on(node) {
            if self.props[i].name == name {
                if self.computing.borrow().last() == Some(&(i, node)) {
                    return self.base.property(node, name);
                }
                return self.declared_value(i, node);
            }
        }
        self.base.property(node, name)
    }

    /// A base node's properties with the declared ones: a name the
    /// node carries retyped in its place, a new name appended.
    fn base_properties(&self, node: NodeId) -> Vec<(String, Value)> {
        let mut props = self.base.properties(node);
        for i in self.declared_on(node) {
            if self.computing.borrow().last() == Some(&(i, node)) {
                continue;
            }
            let name = &self.props[i].name;
            let v = self.declared_value(i, node).unwrap_or(Value::Null);
            match props.iter_mut().find(|(k, _)| k == name) {
                Some(slot) => slot.1 = v,
                None => props.push((name.clone(), v)),
            }
        }
        props
    }

    /// A base node's value under the declarations: a record's member
    /// node whose name a declaration on the record types in place
    /// answers the typed value, so the child view (a serialization
    /// by members, `@| #` over records) agrees with the property view.
    fn base_default_value(&self, node: NodeId) -> Option<Value> {
        if self.props.is_empty() {
            return self.base.default_value(node);
        }
        if let (Some(name), Some(parent)) = (self.base.name(node), self.base.parent(node)) {
            for i in self.declared_on(parent) {
                if self.props[i].name == name
                    && self.computing.borrow().last() != Some(&(i, parent))
                {
                    return self.declared_value(i, parent);
                }
            }
        }
        self.base.default_value(node)
    }

    fn base_property_names(&self, node: NodeId) -> Vec<String> {
        let mut names = self.base.property_names(node);
        for i in self.declared_on(node) {
            if !names.contains(&self.props[i].name) {
                names.push(self.props[i].name.clone());
            }
        }
        names
    }

    /// Whether a step plan names a declared property: then the
    /// engine computes, the source knowing nothing of it.
    fn plan_names_declared(&self, plan: &quarb::StepPlan<'_>) -> bool {
        if self.props.is_empty() {
            return false;
        }
        let mut names: Vec<&str> = plan
            .conjuncts
            .iter()
            .map(|c| match c {
                quarb::Conjunct::Equals(n, _) | quarb::Conjunct::Compare(n, _, _) => *n,
            })
            .collect();
        if let Some((n, _)) = plan.order {
            names.push(n);
        }
        names
            .iter()
            .any(|n| self.props.iter().any(|d| d.name == *n))
    }

    /// A declared typed value spelled as a cell's text, for the
    /// one-pass typed build: what reads back as the value.
    fn cell_text(v: Option<Value>) -> String {
        match v {
            None | Some(Value::Null) => String::new(),
            Some(Value::Str(s)) => s,
            Some(other) => other.to_string(),
        }
    }

    /// The declared properties checked at load (spec: Model Files,
    /// the property statement): each unit known; on the first node
    /// of the scope whose expression is not null, the expression
    /// read — several values and a cycle refuse by name. A value
    /// that does not read under the trait is the data's, null and
    /// told at the run; the model loads whatever its data holds.
    pub fn check_properties(&self) -> Result<(), Refusal> {
        if self.props.is_empty() {
            return Ok(());
        }
        let defs = self.seeded_defs();
        for (i, d) in self.props.iter().enumerate() {
            if let Some(PropertyTyping::Unit(u)) = &d.typing
                && quarb::quantity::parse_unit_text_with(&format!("1 {u}"), &|e| self.unit_scale(e))
                    .is_none()
            {
                return Err(refuse!(
                    UNKNOWN_UNIT,
                    "property",
                    "{}: '{u}' is no unit; a unit statement declares one ('unit {u} = …;')",
                    d.head
                ));
            }
            let _ = quarb::take_refusal_diagnostic();
            let query = format!(
                "{}[({}) != null][1]",
                d.scope.text(),
                self.model.properties[i].expr
            );
            let first = match quarb::run_with_defs(&query, &defs, self) {
                Ok(QueryResult::Nodes(ns)) => ns.into_iter().next(),
                Ok(_) => None,
                Err(e) => return Err(Refusal::carrying(&e, "property", e.to_string())),
            };
            let Some(node) = first else { continue };
            let _ = self.base_property(node, &d.name);
            if let Some(diag) = quarb::take_refusal_diagnostic() {
                return Err(Refusal::coded(&diag.code, "property", diag.message));
            }
        }
        Ok(())
    }

    /// Resolve every unit declaration into one table, in order:
    /// each expression names built-in units, units declared earlier,
    /// or opaque units. Refused: a name the table already holds
    /// (built in, or declared earlier) and an expression that is
    /// not unit text.
    fn load_units(decls: &[UnitDecl]) -> Result<BTreeMap<String, (f64, String)>, Refusal> {
        let mut table: BTreeMap<String, (f64, String)> = BTreeMap::new();
        // The names an earlier expression took for opaque units, each
        // with the unit that named it. A declaration of such a name
        // comes too late: the earlier unit already stands on the
        // opaque one, and the table would hold one name with two
        // meanings. (`unit parasang = 30 stade; unit stade = 185 m;`
        // loaded with no word, and `1_parasang | convert(stade)` was
        // refused for "unlike dimensions (stade and m)"; two units
        // declared by each other converted against the model. The
        // review of 2026-12-17, bridges-sql B-MD3.)
        let mut opaque: Vec<(String, String)> = Vec::new();
        for decl in decls {
            let asked = std::cell::RefCell::new(Vec::<String>::new());
            let custom = |name: &str| {
                let held = table.get(name).cloned();
                if held.is_none() {
                    asked.borrow_mut().push(name.to_string());
                }
                held
            };
            let Some((f, base)) = quarb::quantity::scale_expr_with(&decl.expr, &custom) else {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "unit",
                    "unit {}: '{}' is not unit text",
                    decl.names[0],
                    decl.expr
                ));
            };
            let def = (decl.factor * f, base);
            for name in &decl.names {
                if quarb::quantity::unit_scale(name).is_some() {
                    return Err(refuse!(
                        NAME_TAKEN,
                        "unit",
                        "unit {name}: a built-in unit already"
                    ));
                }
                if table.contains_key(name) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "unit",
                        "unit {name}: declared already"
                    ));
                }
                if let Some((_, by)) = opaque.iter().find(|(taken, _)| taken == name) {
                    return Err(refuse!(
                        DECLARED_LATER,
                        "unit",
                        "unit {name}: the unit {by} is declared before it and names it, so \
                         {name} was an opaque unit there: declare {name} first"
                    ));
                }
                table.insert(name.clone(), def.clone());
            }
            // what this expression named that is neither built in nor
            // declared, and stands in the unit it came to
            let terms: Vec<&str> = def
                .1
                .split(['*', '/', '^', ' '])
                .filter(|t| !t.is_empty())
                .collect();
            for name in asked.into_inner() {
                if terms.contains(&name.as_str())
                    && quarb::quantity::unit_scale(&name).is_none()
                    && !opaque.iter().any(|(taken, _)| *taken == name)
                {
                    opaque.push((name, decl.names[0].clone()));
                }
            }
        }
        Ok(table)
    }

    /// A member of a container whose role wears the trait `document`
    /// (spec: The Corpus Reading): the record's `text` is the body,
    /// every other key a declaration of the document under that
    /// name. None for any other node.
    pub fn document_member(&self, node: NodeId) -> Option<(String, Vec<(String, String)>)> {
        if node.0 & MODEL_TAG == 0 {
            return None;
        }
        let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
        let v = (node.0 & VAL_MASK) as usize;
        let cont = self.containers().get(c)?;
        if v == 0 || cont.trait_of(v) != "document" {
            return None;
        }
        let Member::Value(Value::Record(fields)) = cont.member(v)? else {
            return None;
        };
        let text = fields.iter().find_map(|(k, val)| match (k.as_str(), val) {
            ("text", Value::Str(s)) => Some(s.clone()),
            ("text", other) if !matches!(other, Value::Null) => Some(other.to_string()),
            _ => None,
        })?;
        let declared = fields
            .iter()
            .filter(|(k, val)| k != "text" && !matches!(val, Value::Null))
            .map(|(k, val)| {
                (
                    k.clone(),
                    match val {
                        Value::Str(s) => s.clone(),
                        other => other.to_string(),
                    },
                )
            })
            .collect();
        Some((text, declared))
    }

    /// Everything a model can get wrong that only the source can
    /// tell: call after construction, before the first query.
    pub fn check(&self) -> Result<(), Refusal> {
        if let Err(e) = &self.units {
            return Err(e.clone());
        }
        self.check_queries()?;
        self.check_containers()?;
        self.check_declared_traits()?;
        self.check_declaration_order()?;
        self.check_weights()?;
        self.check_properties()?;
        self.check_ref_targets()?;
        self.check_label_properties()?;
        self.check_trees()
    }

    /// Every declaration's query parses (the user, 2026-11-10: "wrong
    /// query should raise an error"). A statement whose path did not
    /// parse answered an empty container, an empty scope or no edges,
    /// and the model loaded in silence: each place that ran such a
    /// query took its failure for an empty answer. Refused at load,
    /// naming the statement; a query that parses and is refused when
    /// it runs refuses the query that reached it (`refused_query`).
    pub fn check_queries(&self) -> Result<(), Refusal> {
        let defs = quarb::parse_defs(&self.model.defs_text).map_err(|e| {
            Refusal::carrying(
                &e,
                "model",
                format!("the model's definitions do not parse: {e}"),
            )
        })?;
        let run = quarb::inherited();
        let parses = |statement: String, query: &str| -> Result<(), Refusal> {
            quarb::Query::parse_with(query, &defs, &self.base, &run)
                .map(|_| ())
                .map_err(|e| {
                    Refusal::carrying(
                        &e,
                        "model",
                        format!("{statement}: the query '{query}' is refused: {e}"),
                    )
                })
        };
        for d in &self.model.nodes {
            parses(format!("node /{}/{}", d.name, d.role), &d.query)?;
        }
        for d in &self.model.refs {
            parses(d.head(), &d.scope)?;
        }
        for d in &self.model.rels {
            let statement = || format!("rel {} -> {}", d.source, d.target);
            parses(statement(), &d.source)?;
            parses(statement(), &d.target)?;
        }
        for d in &self.model.edges {
            parses(format!("edge {}", d.scope), &d.scope)?;
        }
        for d in &self.model.trees {
            parses(format!("tree {}", d.identity), &d.path)?;
        }
        for d in &self.model.indexes {
            parses(format!("index {}::{}", d.scope, d.property), &d.scope)?;
        }
        for d in &self.model.graphs {
            parses(d.stmt.clone(), &d.scope)?;
        }
        for d in &self.model.potentials {
            parses(d.stmt.clone(), &d.scope)?;
        }
        Ok(())
    }

    /// A declaration's query that was refused when it ran: the
    /// refusal is the enclosing query's, so the query that reached
    /// the declaration is refused in its words. It was taken for an
    /// empty answer.
    fn refused_query(query: &str, e: &dyn std::fmt::Display) {
        let why = e.to_string();
        let why = why.strip_prefix("refused: ").unwrap_or(&why);
        quarb::record_refusal(format!("the model's query '{query}' is refused: {why}"));
    }

    /// A node constructor's path into a container declared later,
    /// and a trait filter in a constructor naming a trait declared
    /// later, are refused at load (spec: Node Constructors, ruling
    /// 2026-11-06): declarations read in order.
    pub fn check_declaration_order(&self) -> Result<(), Refusal> {
        for (i, decl) in self.model.nodes.iter().enumerate() {
            let earlier = |name: &str| self.model.nodes[..=i].iter().any(|n| n.name == name);
            for head in root_heads(&decl.query) {
                if !earlier(&head)
                    && let Some(later) = self.model.nodes[i + 1..].iter().find(|n| n.name == head)
                {
                    return Err(refuse!(
                        DECLARED_LATER,
                        "node",
                        "node /{}/{}: its path /{} names a container declared later (node /{}/{}): \
                         declare that container first",
                        decl.name,
                        decl.role,
                        head,
                        later.name,
                        later.role
                    ));
                }
            }
            for t in trait_filters(&decl.query) {
                let before = self.model.traits[..decl.traits_before.min(self.model.traits.len())]
                    .iter()
                    .any(|d| d.name == t);
                if !before
                    && let Some(later) = self.model.traits
                        [decl.traits_before.min(self.model.traits.len())..]
                        .iter()
                        .find(|d| d.name == t)
                {
                    return Err(refuse!(
                        DECLARED_LATER,
                        "node",
                        "node /{}/{}: its filter <{}> names a trait declared later (trait <{}>): \
                         declare the trait first",
                        decl.name,
                        decl.role,
                        t,
                        later.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// Refuse a label by property (`as ::prop`) where a row's value
    /// is no text: a label is a name, and a number or a list there
    /// is a model error, named by its statement and its row. Null or
    /// missing is no error — that row declares no edge.
    pub fn check_label_properties(&self) -> Result<(), Refusal> {
        let defs = self.seeded_defs();
        let check = |prop: &str, nodes: Vec<NodeId>, statement: String| -> Result<(), Refusal> {
            for node in nodes {
                match self.base.property(node, prop) {
                    None | Some(Value::Null) | Some(Value::Str(_)) => {}
                    Some(other) => {
                        return Err(refuse!(
                            LABEL_NOT_TEXT,
                            "model",
                            "the label '::{prop}' is no text on row '{}': a label by property \
                             takes a text, and this row's value is {} ({statement})",
                            self.base.name(node).unwrap_or_default(),
                            other
                        ));
                    }
                }
            }
            Ok(())
        };
        for decl in &self.model.refs {
            if let Some(Label::Property(p)) = &decl.label {
                let mut scoped = self.scope_nodes(&decl.scope, &defs);
                if scoped.is_empty() {
                    scoped = self
                        .view_nodes(&decl.scope, &defs)
                        .into_iter()
                        .filter_map(|n| self.aliased(n))
                        .collect();
                }
                check(
                    p,
                    scoped,
                    format!("{} --> {} as ::{p}", decl.head(), decl.path),
                )?;
            }
        }
        for decl in &self.model.edges {
            if let Some(Label::Property(p)) = &decl.label {
                check(
                    p,
                    self.scope_nodes(&decl.scope, &defs),
                    format!(
                        "edge {}: ::{} -- ::{} as ::{p}",
                        decl.scope, decl.field_a, decl.field_b
                    ),
                )?;
            }
        }
        Ok(())
    }

    /// Refuse a `tree` whose path names no node.
    pub fn check_trees(&self) -> Result<(), Refusal> {
        let defs = self.seeded_defs();
        for decl in &self.model.trees {
            if self.view_nodes(&decl.path, &defs).is_empty() {
                return Err(refuse!(
                    UNKNOWN_TARGET,
                    "tree",
                    "tree '{}': the path {} names no node",
                    decl.identity,
                    decl.path
                ));
            }
        }
        Ok(())
    }

    /// Refuse a `ref` whose target names nothing: neither a
    /// container a `node` statement declares nor a root-level node
    /// of the source (a table, a mount, a top-level key). A typo in
    /// the target would otherwise resolve nothing, silently. The
    /// derived containers are not materialized for the check: their
    /// names are in the declarations.
    pub fn check_ref_targets(&self) -> Result<(), Refusal> {
        let defs = self.seeded_defs();
        for decl in &self.model.refs {
            if self.model.nodes.iter().any(|n| n.name == decl.container) {
                continue;
            }
            let found = [
                format!("/{}", decl.container),
                format!("/\"{}\"", decl.container),
            ]
            .iter()
            .any(|q| !self.scope_nodes(q, &defs).is_empty());
            if !found {
                return Err(refuse!(
                    UNKNOWN_TARGET,
                    "ref",
                    "ref target '{}' names nothing: no 'node /{}/…' statement \
                     declares that container and the source has no \
                     root-level '{}' ({} --> {})",
                    decl.container,
                    decl.container,
                    decl.container,
                    decl.head(),
                    decl.path
                ));
            }
            // The target is then its path over the base, a query the
            // resolution runs: one that does not parse is refused
            // here, as a statement's own path is (`check_queries`).
            // (It was refused when a query first walked the
            // reference, as that query's refusal, and a model whose
            // references no query walked loaded in silence.)
            if decl.path.starts_with('/') {
                quarb::Query::parse_with(&decl.path, &defs, &self.base, &quarb::inherited())
                    .map_err(|e| {
                        Refusal::carrying(
                            &e,
                            "ref",
                            format!(
                                "{} --> {}: the target '{}' is refused: {e}",
                                decl.head(),
                                decl.path,
                                decl.path
                            ),
                        )
                    })?;
            }
        }
        Ok(())
    }

    /// A derived container stands at the root beside what the source
    /// has there: one named as a child the root has already (a
    /// source's own top key, a mounted source) is refused (the user's
    /// ruling of 2026-12-01). It loaded, and a step by the name
    /// answered the source's nodes and the container's together.
    pub fn check_containers(&self) -> Result<(), Refusal> {
        let root = self.base.child_host(self.base.root());
        let mut seen: Vec<&str> = Vec::new();
        for n in &self.model.nodes {
            if seen.contains(&n.name.as_str()) {
                continue;
            }
            seen.push(&n.name);
            if !self.base.children_named(root, &n.name).is_empty() {
                let whose = match self.base.mount_names() {
                    Some(mounts) if mounts.contains(&n.name) => "a mounted source",
                    _ => "the source's own child",
                };
                return Err(refuse!(
                    NAME_TAKEN,
                    "node",
                    "node /{0}/{1}: the root holds '{0}' already, {whose}; a derived container \
                     takes a name the root does not hold",
                    n.name,
                    n.role
                ));
            }
        }
        Ok(())
    }

    /// Refuse a declared trait that redefines one the arbor already
    /// has: a trait the adapter puts on any node, or the trait a
    /// `node` constructor gives a derived container's members. The
    /// check walks the base arbor once per declaration; call it
    /// after construction, before the first query.
    pub fn check_declared_traits(&self) -> Result<(), Refusal> {
        for decl in &self.model.traits {
            if let Some(n) = self.model.nodes.iter().find(|n| n.trait_name == decl.name) {
                return Err(refuse!(
                    NAME_TAKEN,
                    "trait",
                    "trait <{}> is already the trait of the derived container /{} — \
                     a declared trait cannot redefine one the arbor has",
                    decl.name,
                    n.name
                ));
            }
            let q = format!("*//*<{}> @| count", decl.name);
            if let Ok(QueryResult::Values(vs)) = quarb::run(&q, &self.base)
                && matches!(vs.first(), Some(Value::Int(n)) if *n > 0)
            {
                return Err(refuse!(
                    NAME_TAKEN,
                    "trait",
                    "trait <{}> is the adapter's own — a declared trait cannot \
                     redefine one the arbor has",
                    decl.name
                ));
            }
        }
        Ok(())
    }

    /// The declared traits `node` carries: those whose step it would
    /// match, among the declarations visible now.
    fn declared_traits_of(&self, node: NodeId) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0..self.visible.get().min(self.model.traits.len()) {
            if self.declared_at(i, node) {
                out.push(self.model.traits[i].name.clone());
            }
        }
        out
    }

    /// Whether declaration `i` holds at `node`: its step body tested
    /// at the node, over this adapter with only the earlier
    /// declarations visible, memoized.
    fn declared_at(&self, i: usize, node: NodeId) -> bool {
        if let Some(&d) = self.decided.borrow().get(&(i, node)) {
            return d;
        }
        let bodies = self.trait_bodies();
        let was = self.visible.get();
        self.visible.set(i);
        let d = quarb::node_matches_step_body(self, node, &bodies[i]);
        self.visible.set(was);
        self.decided.borrow_mut().insert((i, node), d);
        d
    }

    /// The declared traits' step bodies, parsed once.
    fn trait_bodies(&self) -> &[quarb::StepBody] {
        self.bodies.get_or_init(|| {
            self.model
                .traits
                .iter()
                .map(|t| {
                    quarb::parse_step_body(&t.step).expect("validated when the model was parsed")
                })
                .collect()
        })
    }

    pub fn base(&self) -> &A {
        &self.base
    }

    /// A human-readable locator, composing the base's own renderer
    /// for base nodes: `/container/value` for derived nodes.
    pub fn locator(&self, node: NodeId, base_locator: impl Fn(NodeId) -> String) -> String {
        match self.decode(node) {
            None => base_locator(node),
            Some((c, 0)) => format!("/{}", self.containers()[c].name),
            Some((c, v)) => {
                // Children share a role name, so the locator carries
                // a position within the role, as a CSV row's does.
                let cont = &self.containers()[c];
                format!(
                    "/{}/{}[{}]",
                    cont.name,
                    cont.role_of(v),
                    cont.ordinal_in_role(v)
                )
            }
        }
    }

    fn seeded_defs(&self) -> quarb::Defs {
        quarb::parse_defs(&self.model.defs_text).unwrap_or_default()
    }

    /// The derived containers, materialized on first touch by running
    /// each constructor over the base. A later constructor sees the
    /// containers declared before it (chaining), so this fills the
    /// vector incrementally.
    fn containers(&self) -> &[Container] {
        self.containers.get_or_init(|| {
            let defs = self.seeded_defs();
            let mut built: Vec<Container> = Vec::new();
            let mut stood: Vec<Vec<usize>> = Vec::with_capacity(self.model.nodes.len());
            for decl in &self.model.nodes {
                stood.push(built.iter().map(|c| c.members.len()).collect());
                let members = self.members(decl, &defs, &built, decl.traits_before);
                // A second statement naming an existing container
                // fills it further under its own role.
                let idx = match built.iter().position(|c| c.name == decl.name) {
                    Some(i) => i,
                    None => {
                        built.push(Container {
                            name: decl.name.clone(),
                            members: Vec::new(),
                            roles: Vec::new(),
                            by_str: HashMap::new(),
                            by_role: HashMap::new(),
                        });
                        built.len() - 1
                    }
                };
                // Keys: an elevated value by its rendering; an aliased
                // node by what it projects, so a `ref` into the
                // container resolves against the same thing `::`
                // would show.
                let keyed: Vec<(Member, Option<String>)> = members
                    .into_iter()
                    .map(|m| {
                        let key = match &m {
                            Member::Value(v) => Some(v.to_string()),
                            Member::Node(n) => self.base_key(*n),
                        };
                        (m, key)
                    })
                    .collect();
                let cont = &mut built[idx];
                // a role declared twice adds only members it does not
                // hold: an elevated value by its rendering, an aliased
                // node by its identity (rows of a table share a name,
                // so their key is no identity)
                let held_nodes: std::collections::HashSet<NodeId> = cont
                    .members
                    .iter()
                    .zip(&cont.roles)
                    .filter(|(_, (r, _))| *r == decl.role)
                    .filter_map(|(m, _)| match m {
                        Member::Node(n) => Some(*n),
                        Member::Value(_) => None,
                    })
                    .collect();
                let by_role = cont.by_role.entry(decl.role.clone()).or_default();
                for (m, key) in keyed {
                    let held = match &m {
                        Member::Node(n) => held_nodes.contains(n),
                        Member::Value(_) => key.as_deref().is_some_and(|k| by_role.contains_key(k)),
                    };
                    if held {
                        continue;
                    }
                    let i = cont.members.len();
                    cont.members.push(m);
                    cont.roles
                        .push((decl.role.clone(), decl.trait_name.clone()));
                    if let Some(k) = key {
                        by_role.entry(k.clone()).or_insert(i);
                        cont.by_str.entry(k).or_insert(i);
                    }
                }
            }
            let _ = self.stood.set(stood);
            built
        })
    }

    /// The origins of the values that container `c` elevated, in the
    /// order of its members: of each elevated member the origins of
    /// the value it was made from, in the sources that the model
    /// mounts, and none for a member that is an aliased node (it is
    /// its base node, which answers for itself).
    ///
    /// They are found here, when the provenance of one of the
    /// container's elevated nodes is first read, and kept: the
    /// containers are built by a run that keeps no origin, since a
    /// run that asks for no provenance pays nothing for it (the
    /// owner's rule), and the statements that elevated into the
    /// container are run again through the engine's traced door,
    /// each over what it saw the first time, the base and the
    /// containers declared before it as they stood then.
    ///
    /// A value that several rows of one statement's answer hold is
    /// one node, made from them all, and its origins are theirs
    /// together (`node /genres/genre: /books/*::genre;` over two
    /// books of one genre). A member that an earlier statement of
    /// the same role made keeps the origins of that statement's
    /// value: a later one that meets the value again adds nothing
    /// (spec: Node Constructors, "A role declared twice adds only
    /// members it does not yet hold").
    fn member_origins(&self, c: usize) -> Arc<Vec<quarb::Origins>> {
        if let Some(found) = self.origins.borrow().get(&c) {
            return Arc::clone(found);
        }
        let containers = self.containers();
        let cont = &containers[c];
        let stood = self.stood.get().map(Vec::as_slice).unwrap_or_default();
        let defs = self.seeded_defs();
        let mut read: Vec<Vec<quarb::Origins>> = vec![Vec::new(); cont.members.len()];
        for (j, decl) in self.model.nodes.iter().enumerate() {
            let Some(before) = stood.get(j) else {
                continue;
            };
            if decl.name != cont.name {
                continue;
            }
            // the members this statement made: those the container
            // took between its query and the next statement's
            let from = before.get(c).copied().unwrap_or(0);
            let to = stood
                .get(j + 1)
                .and_then(|next| next.get(c))
                .copied()
                .unwrap_or(cont.members.len());
            let elevated = cont.members[from..to]
                .iter()
                .any(|m| matches!(m, Member::Value(_)));
            if !elevated {
                continue;
            }
            let prior: Vec<Container> = before
                .iter()
                .zip(containers)
                .map(|(held, k)| k.upto(*held))
                .collect();
            let keys = cont.by_role.get(&decl.role);
            for row in self.traced(decl, &defs, &prior, decl.traits_before) {
                // (a value is the member that its rendering keys, as
                // when the container was built)
                let member = row
                    .topic
                    .as_ref()
                    .and_then(|value| keys?.get(&value.to_string()).copied());
                if let Some(i) = member
                    && (from..to).contains(&i)
                {
                    read[i].push(row.prov.origins);
                }
            }
        }
        let found: Vec<quarb::Origins> = read
            .into_iter()
            .map(|mut sets| match sets.len() {
                0 => quarb::Origins::default(),
                1 => sets.remove(0),
                _ => quarb::origins_combined(self, &sets),
            })
            .collect();
        let found = Arc::new(found);
        self.origins.borrow_mut().insert(c, Arc::clone(&found));
        found
    }

    /// One constructor's query run again for the origins of its
    /// values ([`member_origins`](Self::member_origins)): over the
    /// base alone, or over the containers `prior` as
    /// [`members`](Self::members) ran it. What the run tells was told
    /// when the container was built, and a query that is refused
    /// answers no row: its statement made no member.
    fn traced(
        &self,
        decl: &parse::NodeDecl,
        defs: &quarb::Defs,
        prior: &[Container],
        visible: usize,
    ) -> Vec<quarb::Traced> {
        let query = decl.query.as_str();
        let visible = visible.min(self.model.traits.len());
        let rows = if prior.is_empty() && visible == 0 {
            quarb::run_traced_prov_beside(query, defs, &self.base)
        } else {
            let bodies = self.trait_bodies();
            let scratch = PriorView {
                base: &self.base,
                prior,
                traits: &self.model.traits[..visible],
                bodies: &bodies[..visible],
            };
            quarb::run_traced_prov_beside(query, defs, &scratch)
        };
        rows.unwrap_or_default()
    }

    /// The container and the member's index of a node that the model
    /// elevated: one made from a value, no aliased node and no
    /// container. Read from what the containers hold.
    fn elevated_member(&self, node: NodeId) -> Option<(usize, usize)> {
        match self.decode(node) {
            Some((c, v)) if v > 0 => match self.containers()[c].members.get(v - 1) {
                Some(Member::Value(_)) => Some((c, v - 1)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Run one constructor query and collect its members, in
    /// first-appearance order: distinct values if it projects,
    /// aliased nodes if it navigates. `prior` is the containers
    /// already built (so a constructor may navigate an earlier
    /// derived container) — exposed by wrapping the base in a partial
    /// [`ModelAdapter`] over those.
    fn members(
        &self,
        decl: &parse::NodeDecl,
        defs: &quarb::Defs,
        prior: &[Container],
        visible: usize,
    ) -> Vec<Member> {
        let query = decl.query.as_str();
        // A constructor over the base alone is the common case; one
        // that reaches an earlier derived container runs against a
        // scratch enrichment holding just those.
        let visible = visible.min(self.model.traits.len());
        let result = if prior.is_empty() && visible == 0 {
            quarb::run_told_with_defs(query, defs, &self.base)
        } else {
            let bodies = self.trait_bodies();
            let scratch = PriorView {
                base: &self.base,
                prior,
                traits: &self.model.traits[..visible],
                bodies: &bodies[..visible],
            };
            quarb::run_told_with_defs(query, defs, &scratch)
        };
        // What the statement's query would be told as a query, the
        // model is told as well (spec: Node Constructors; the user's
        // ruling of 2026-11-29, relayed by lang: "yes, the model
        // should warn too"): `| unique` over lone values raised
        // NOT_A_LIST as a query and the model loaded in silence,
        // since the run's diagnostics were dropped with its outcome.
        // They go through the mount's channel, the statement's head
        // before the site, and print in front of the run's own: a
        // container is built once, at its first use, which may be
        // before any run or in the middle of one.
        let result = result.map(|(answer, told)| {
            for d in told {
                let head = format!("node /{}/{}", decl.name, decl.role);
                // (a site that names no spelling of the query's, the
                // run's own words for itself, gives way to the head)
                let site = match d.site.as_str() {
                    "pipeline" | "query" | "run" | "source" | "" => head,
                    spelling => format!("{head}: {spelling}"),
                };
                quarb::raise_at_mount(quarb::Diagnostic::new(d.severity, d.code, site, d.message));
            }
            answer
        });
        match result {
            Ok(QueryResult::Values(vs)) => {
                let mut seen = std::collections::HashSet::new();
                vs.into_iter()
                    .filter(|v| seen.insert(v.to_string()))
                    .map(Member::Value)
                    .collect()
            }
            Ok(QueryResult::Nodes(ns)) => {
                let mut seen = std::collections::HashSet::new();
                let mut values = std::collections::HashSet::new();
                ns.into_iter()
                    // A member of an earlier derived container is the
                    // member it is there: the base node it aliases,
                    // or the value it holds (spec: Node Constructors,
                    // "Constructors may reference earlier derived
                    // containers as well as the base"). The scratch
                    // view's node went on as a node of the base: a
                    // mount, asked for it, read past its mounts and
                    // panicked (`node /culprits/culprit: /deploys/*;`
                    // over two sources; lang's finding of
                    // 2026-11-29), and a single source answered
                    // nothing for it. The earlier container's own
                    // node is no member.
                    .filter_map(|n| {
                        if n.0 & MODEL_TAG == 0 {
                            return Some(Member::Node(n));
                        }
                        let c = ((n.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
                        prior.get(c)?.member((n.0 & VAL_MASK) as usize)
                    })
                    .filter(|m| match m {
                        Member::Node(n) => seen.insert(*n),
                        Member::Value(v) => values.insert(v.to_string()),
                    })
                    .collect()
            }
            Err(e) => {
                Self::refused_query(query, &e);
                Vec::new()
            }
        }
    }

    /// What a node projects, as a string — the key an aliased member
    /// is found by.
    fn base_key(&self, node: NodeId) -> Option<String> {
        self.base
            .default_value(node)
            .map(|v| v.to_string())
            .or_else(|| self.base.name(node))
    }

    /// The base node an aliased member stands for, if it is one.
    fn aliased(&self, node: NodeId) -> Option<NodeId> {
        match self.decode(node) {
            Some((c, v)) if v > 0 => match self.containers()[c].member(v)? {
                Member::Node(n) => Some(n),
                Member::Value(_) => None,
            },
            _ => None,
        }
    }

    /// The base's node `node` reads through to: itself where it is
    /// the base's own, the one it stands for where it is a role's
    /// member, none for a container or an elevated value.
    fn base_node(&self, node: NodeId) -> Option<NodeId> {
        match self.decode(node) {
            None => Some(node),
            Some(_) => self.aliased(node),
        }
    }

    /// The role of a derived member node, the label a step landing
    /// on it carries.
    fn role_at(&self, node: NodeId) -> Option<String> {
        match self.decode(node) {
            Some((c, v)) if v > 0 => Some(self.containers()[c].role_of(v).to_string()),
            _ => None,
        }
    }

    /// An elevated member's value, if the node is one.
    fn elevated_value(&self, node: NodeId) -> Option<Value> {
        match self.decode(node) {
            Some((c, v)) if v > 0 => match self.containers()[c].member(v)? {
                Member::Value(val) => Some(val),
                Member::Node(_) => None,
            },
            _ => None,
        }
    }

    fn container_node(c: usize) -> NodeId {
        NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT)
    }

    fn value_node(c: usize, v: usize) -> NodeId {
        NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT | (v as u64 + 1))
    }

    /// Decode a derived node into `(container, value-slot)` where
    /// slot 0 is the container node and slot `v` is value `v-1`.
    /// `None` for a base node.
    fn decode(&self, node: NodeId) -> Option<(usize, usize)> {
        if node.0 & MODEL_TAG == 0 {
            return None;
        }
        let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
        let v = (node.0 & VAL_MASK) as usize;
        (c < self.containers().len()).then_some((c, v))
    }

    /// Whether the model's own `graph` blocks declare `scope`; a
    /// scope they do not is the source's, read and stored below.
    fn declares_graph(&self, scope: &str) -> bool {
        self.model.graphs.iter().any(|g| g.scope == scope)
    }

    fn container_by_name(&self, name: &str) -> Option<usize> {
        self.containers().iter().position(|c| c.name == name)
    }

    /// The reference and edge fabric, built on first use.
    fn fabric(&self) -> &Fabric {
        if let Some(f) = self.fabric.get() {
            return f;
        }
        // A declared property that a reference reads, whose
        // expression walks a link of the model: the links are drawn
        // from the references, so the read asks for the fabric it is
        // a part of. It is refused in words and reads no link. (The
        // cell would have panicked, "reentrant init".)
        if let Some(statement) = self.weaving.borrow().as_ref() {
            quarb::record_refusal(format!(
                "{statement}: a property that a reference reads is declared by an expression \
                 that walks a link of the model; the links are drawn from the references, so \
                 such a property is declared from the source's data alone"
            ));
            return self.unwoven.get_or_init(Fabric::empty);
        }
        *self.weaving.borrow_mut() = Some(String::new());
        let f = self.fabric.get_or_init(|| self.weave());
        *self.weaving.borrow_mut() = None;
        f
    }

    /// The fabric built: every reference resolved, every edge drawn.
    fn weave(&self) -> Fabric {
        {
            // The ref targets and edge scopes below list their
            // containers; a listing the planner narrowed to the
            // query's rows would lose every edge whose far end the
            // predicate excluded.
            self.base.whole_listings();
            let defs = self.seeded_defs();
            let mut f = Fabric::empty();
            for decl in &self.model.potentials {
                let scope: HashSet<NodeId> =
                    self.scope_nodes(&decl.scope, &defs).into_iter().collect();
                f.potentials.push((
                    scope,
                    decl.prop.clone(),
                    decl.unit.clone(),
                    decl.stmt.clone(),
                ));
            }
            for (c, cont) in self.containers().iter().enumerate() {
                for (i, m) in cont.members.iter().enumerate() {
                    if let Member::Node(n) = m {
                        f.alias
                            .entry(*n)
                            .or_insert((Self::value_node(c, i), cont.roles[i].0.clone()));
                    }
                }
            }
            // References: for each scoped base node, resolve its
            // field value into the target container. What each
            // (node, field) reaches is kept for the edges below.
            let mut reached: HashMap<(NodeId, String), Vec<(String, NodeId)>> = HashMap::new();
            for decl in &self.model.refs {
                if !self.props.is_empty() {
                    *self.weaving.borrow_mut() = Some(format!("{} --> {}", decl.head(), decl.path));
                }
                // the labels a ref walks back under are the model's to
                // answer whether or not a row carries one yet: its name,
                // or the role of the scope it leaves
                match &decl.label {
                    Some(Label::Name(l)) => {
                        f.back_labels.insert(l.clone());
                    }
                    Some(Label::Property(_)) => {}
                    None => {
                        f.back_labels.insert(scope_role(&decl.scope));
                    }
                }
                // The target's key index: a derived container's
                // members (within the role the path names, when it
                // names one), keyed by the explicit target property
                // or the member key; or, when no container answers to
                // the name, the nodes any path selects over the base
                // and derived view (another mount's rows), keyed by
                // the target property or their default projection.
                // The first node with a key wins a collision.
                let mut index: HashMap<String, NodeId> = HashMap::new();
                let derived = self.container_by_name(&decl.container);
                match derived {
                    Some(container) => {
                        let cont = &self.containers()[container];
                        let slots: Vec<usize> = match decl.role.as_deref() {
                            Some(role) => cont.of_role(role).map(|i| i + 1).collect(),
                            None => (1..=cont.members.len()).collect(),
                        };
                        for v in slots {
                            let n = Self::value_node(container, v - 1);
                            let key = match decl.key_field.as_deref() {
                                Some(f) => self.property(n, f).map(|k| k.to_string()),
                                None => match cont.member(v) {
                                    Some(Member::Value(val)) => Some(val.to_string()),
                                    Some(Member::Node(b)) => self.base_key(b),
                                    None => None,
                                },
                            };
                            if let Some(k) = key {
                                index.entry(k).or_insert(n);
                            }
                        }
                    }
                    None => {
                        let view = PriorView {
                            base: &self.base,
                            prior: self.containers(),
                            traits: &[],
                            bodies: &[],
                        };
                        // The bare form (`--> authors`) with no derived
                        // container of that name is the root-level
                        // container the source has: its children,
                        // keyed by name (a table's rows by their key).
                        let path = if decl.path.starts_with('/') {
                            decl.path.clone()
                        } else {
                            format!("/{}/*", decl.path)
                        };
                        for n in self.view_nodes(&path, &defs) {
                            let key = match decl.key_field.as_deref() {
                                // (a declared property of a source's
                                // node is a key as its own are)
                                Some(f) if n.0 & MODEL_TAG == 0 => {
                                    self.woven_property(n, f).map(|k| k.to_string())
                                }
                                Some(f) => view.property(n, f).map(|k| k.to_string()),
                                None => view
                                    .default_value(n)
                                    .map(|v| v.to_string())
                                    .or_else(|| view.name(n)),
                            };
                            if let Some(k) = key {
                                index.entry(k).or_insert(n);
                            }
                        }
                    }
                }
                for &n in index.values() {
                    self.touch(&mut f, n);
                }
                // A step to a base target is labelled by the last
                // named segment of the target path (`--кузнецова`);
                // a derived target by the role of the node it lands on.
                let path_label = scope_role(&decl.path);
                // The source may be written through a role
                // (`ref /library/book::author --> …`): the role nodes
                // stand for the base rows beneath them.
                let mut scoped = self.scope_nodes(&decl.scope, &defs);
                if scoped.is_empty() {
                    scoped = self
                        .view_nodes(&decl.scope, &defs)
                        .into_iter()
                        .filter_map(|n| self.aliased(n))
                        .collect();
                }
                // An edge statement over the same container consumes
                // this reference through its field: every scope row's
                // link under it, the base's own foreign-key link
                // included, is one a wildcard step skips.
                let consumed = self.model.edges.iter().any(|e| {
                    scope_container(&e.scope) == scope_container(&decl.scope)
                        && (e.field_a == decl.field || e.field_b == decl.field)
                });
                for &node in &scoped {
                    self.touch(&mut f, node);
                }
                for node in scoped {
                    if consumed {
                        f.consumed.insert((node, decl.field.clone()));
                        f.consumed.insert((
                            node,
                            quarb::adapter::reference_label(&decl.field).to_string(),
                        ));
                        if let Some(Label::Name(l)) = &decl.label {
                            f.consumed.insert((node, l.clone()));
                        }
                    }
                    // `as NAME` one label; `as ::prop` the row's own —
                    // a row with no text there declares no edge
                    let label: Option<String> = match &decl.label {
                        None => None,
                        Some(Label::Name(l)) => Some(l.clone()),
                        Some(Label::Property(p)) => match self.woven_property(node, p) {
                            Some(Value::Str(s)) => Some(s),
                            _ => continue,
                        },
                    };
                    if consumed && let Some(l) = &label {
                        f.consumed.insert((node, l.clone()));
                    }
                    // The reference's own property: the source's, or
                    // one the model declares on the node (`property
                    // /users/row::groups = @(::MemberOf | split(";"));`
                    // with a reference on `::groups`). The source
                    // alone was asked, so a reference on a declared
                    // property was taken and resolved nowhere, in
                    // silence (lang's use case of 2026-12-22).
                    let Some(value) = self.woven_property(node, &decl.field) else {
                        continue;
                    };
                    if matches!(value, Value::Null) {
                        continue;
                    }
                    // A list-valued property (a page's tags) refers
                    // to one node per element: the first element is
                    // what `-->` resolves to, every element gets its
                    // step and its backlink.
                    let elements: Vec<Value> = match value {
                        l @ Value::List(_) => l.into_items().unwrap_or_default(),
                        other => vec![other],
                    };
                    let mut first = true;
                    for value in elements {
                        let Some(target) = index.get(&value.to_string()).copied() else {
                            continue;
                        };
                        // `as NAME` labels both ways; else the role the
                        // step arrives at
                        let fwd = label.clone().unwrap_or_else(|| {
                            self.role_at(target).unwrap_or_else(|| path_label.clone())
                        });
                        // Backward the step lands on the source node — on
                        // the alias if a `node` gave it a role, else on
                        // the raw node, named by the path that found it.
                        let (back_node, back) = match (f.alias.get(&node), &label) {
                            (Some((alias, _)), Some(l)) => (*alias, l.clone()),
                            (None, Some(l)) => (node, l.clone()),
                            (Some((alias, role)), None) => (*alias, role.clone()),
                            (None, None) => (node, scope_role(&decl.scope)),
                        };
                        if first {
                            f.resolve.insert((node, decl.field.clone()), target);
                            first = false;
                        }
                        reached
                            .entry((node, decl.field.clone()))
                            .or_default()
                            .push((fwd.clone(), target));
                        let from = f.sources.entry((target, decl.field.clone())).or_default();
                        if !from.contains(&back_node) {
                            from.push(back_node);
                        }
                        if decl.acyclic {
                            let text = format!("{} --> {} acyclic", decl.head(), decl.path);
                            f.acyclic.entry(fwd.clone()).or_insert_with(|| text.clone());
                            f.acyclic
                                .entry(back.clone())
                                .or_insert_with(|| text.clone());
                            // the base adapter's own link by the field
                            // (a foreign key's `->right`, the column
                            // `right_id` without its suffix) is the
                            // same edge, unless `as NAME` renamed it
                            if label.is_none() {
                                f.acyclic
                                    .entry(quarb::adapter::reference_label(&decl.field).to_string())
                                    .or_insert(text);
                            }
                        }
                        // A ref on a property the base already
                        // declares (a catalog's foreign key) refines
                        // that one reference: its words (acyclic)
                        // land on the base's edge under the base's
                        // label, and no second edge is declared;
                        // `as NAME` renames that edge, the base's
                        // own link hidden behind the ref's.
                        let declared = self.decode(target).is_none()
                            && self
                                .base
                                .reference_properties(node, target)
                                .iter()
                                .any(|p| *p == decl.field);
                        if declared {
                            match &label {
                                None => continue,
                                Some(_) => {
                                    for (l, t) in self.base.links(node) {
                                        if t == target
                                            && (l == decl.field
                                                || l == quarb::adapter::reference_label(
                                                    &decl.field,
                                                ))
                                        {
                                            f.renamed.insert((node, l, t));
                                        }
                                    }
                                }
                            }
                        }
                        if !decl.weights.is_empty() {
                            f.ref_weights
                                .insert((node, fwd.clone(), target), (node, decl.weights.clone()));
                            f.ref_weights.insert(
                                (back_node, back.clone(), target),
                                (node, decl.weights.clone()),
                            );
                        }
                        f.ref_fwd.entry(node).or_default().push((fwd, target));
                        f.back_labels.insert(back.clone());
                        f.ref_back
                            .entry(target)
                            .or_default()
                            .push((back, back_node));
                    }
                }
            }
            // Relations: a condition evaluated per pair, with `$$`
            // standing for the source node. Resolution is the special
            // case where the condition is fixed (`the target whose
            // identity is this value`) and so can go unwritten; a
            // `rel` says its own, which is why it may hold for many
            // targets and fork threads like any other step.
            for decl in &self.model.rels {
                let fwd = scope_role(&decl.target);
                let back = scope_role(&decl.source);
                f.back_labels.insert(back.clone());
                for target in self.view_nodes(&decl.target, &defs) {
                    self.touch(&mut f, target);
                }
                for source in self.view_nodes(&decl.source, &defs) {
                    self.touch(&mut f, source);
                    let cond = self.bind_driver(&decl.cond, source);
                    let query = format!("{}{}", decl.target, cond);
                    for target in self.view_nodes(&query, &defs) {
                        if target == source {
                            continue;
                        }
                        f.rel_fwd
                            .entry(source)
                            .or_default()
                            .push((fwd.clone(), target));
                        f.rel_back
                            .entry(target)
                            .or_default()
                            .push((back.clone(), source));
                    }
                }
            }
            // Edges: per scoped node, connect what its two fields
            // reach — the very nodes the refs resolved to, so an edge
            // follows a ref by key property, into another mount, or
            // with both ends in one role (a network of pairs) as it
            // follows one into a value container. Each end is
            // labelled by the role it lands in. Every scope row is an
            // edge of its own (spec: Edge rows): two rows on one leg
            // are two edges, told apart by the row.
            for decl in &self.model.edges {
                // a named edge walks back under its name, rows or none
                if let Some(Label::Name(l)) = &decl.label {
                    f.back_labels.insert(l.clone());
                }
                for node in self.scope_nodes(&decl.scope, &defs) {
                    self.touch(&mut f, node);
                    let (Some(ends_a), Some(ends_b)) = (
                        reached.get(&(node, decl.field_a.clone())),
                        reached.get(&(node, decl.field_b.clone())),
                    ) else {
                        continue;
                    };
                    // `as NAME` one label; `as ::prop` the row's own —
                    // a row with no text there declares no edge
                    let label: Option<String> = match &decl.label {
                        None => None,
                        Some(Label::Name(l)) => Some(l.clone()),
                        Some(Label::Property(p)) => match self.base.property(node, p) {
                            Some(Value::Str(s)) => Some(s),
                            _ => continue,
                        },
                    };
                    for (ra, na) in ends_a {
                        for (rb, nb) in ends_b {
                            if na != nb {
                                // the label on both ends; else each end
                                // by the role it lands in
                                let (fwd, back) = match &label {
                                    Some(l) => (l.clone(), l.clone()),
                                    None => (rb.clone(), ra.clone()),
                                };
                                if decl.acyclic {
                                    let text = format!(
                                        "edge {}: ::{} -- ::{}{} acyclic",
                                        decl.scope,
                                        decl.field_a,
                                        decl.field_b,
                                        decl.label
                                            .as_ref()
                                            .map(|l| format!(" as {}", l.written()))
                                            .unwrap_or_default()
                                    );
                                    f.acyclic.entry(fwd.clone()).or_insert_with(|| text.clone());
                                    f.acyclic.entry(back.clone()).or_insert(text);
                                }
                                f.edges
                                    .entry(*na)
                                    .or_default()
                                    .push((fwd.clone(), *nb, node));
                                f.back_labels.insert(back.clone());
                                f.edge_back
                                    .entry(*nb)
                                    .or_default()
                                    .push((back.clone(), *na, node));
                                // The edge context keeps the edge's
                                // true direction whichever way it was
                                // walked (`arrived_edge`): the row is
                                // found under (source, label, target)
                                // for both readings. Keying the
                                // backward reading by the ends swapped
                                // would hand a row of the opposite
                                // direction the forward key of this
                                // one under `as NAME`.
                                f.edge_rows.insert((*na, fwd, *nb), node);
                                f.edge_rows.insert((*na, back, *nb), node);
                                if !decl.weights.is_empty() {
                                    f.row_weights.insert(node, decl.weights.clone());
                                }
                            }
                        }
                    }
                }
            }
            f
        }
    }

    /// Record the source's container of `node` as one a link of the
    /// model touches ([`Fabric::touched`]): the parent of the base
    /// node it is or stands for.
    fn touch(&self, f: &mut Fabric, node: NodeId) {
        if let Some(base) = self.base_node(node) {
            f.touched.insert(self.base.parent(base).unwrap_or(base));
        }
    }

    /// A base node's property as the fabric reads it while it is
    /// built: the source's own where the model declares none, and
    /// the declared value where it declares one on the node.
    fn woven_property(&self, node: NodeId, name: &str) -> Option<Value> {
        if self.props.is_empty() {
            return self.base.property(node, name);
        }
        self.base_property(node, name)
    }

    /// The base nodes selected by a scope path.
    fn scope_nodes(&self, scope: &str, defs: &quarb::Defs) -> Vec<NodeId> {
        match quarb::run_with_defs(scope, defs, &self.base) {
            Ok(QueryResult::Nodes(ns)) => ns,
            Ok(_) => Vec::new(),
            Err(e) => {
                Self::refused_query(scope, &e);
                Vec::new()
            }
        }
    }

    /// The nodes a path selects over the base *and* the derived
    /// containers — the view a relation's two ends navigate, since
    /// either may be derived. It never consults the fabric, so
    /// building the fabric cannot recurse into itself.
    fn view_nodes(&self, path: &str, defs: &quarb::Defs) -> Vec<NodeId> {
        let view = PriorView {
            base: &self.base,
            prior: self.containers(),
            traits: &[],
            bodies: &[],
        };
        match quarb::run_with_defs(path, defs, &view) {
            Ok(QueryResult::Nodes(ns)) => ns,
            Ok(_) => Vec::new(),
            Err(e) => {
                Self::refused_query(path, &e);
                Vec::new()
            }
        }
    }

    /// Substitute the driver operand in a relation's condition:
    /// `$$0::field` (rounded `((0))::field`) becomes that property of
    /// the source node, bare `$$0` its default projection. Text
    /// inside string literals is left alone; `_`, the retired
    /// spelling, passes through to the lexer's refusal, and `$$_`
    /// is the engine's position (the candidate), untouched.
    fn bind_driver(&self, cond: &str, source: NodeId) -> String {
        let view = PriorView {
            base: &self.base,
            prior: self.containers(),
            traits: &[],
            bodies: &[],
        };
        let b: Vec<char> = cond.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                q @ ('\'' | '"') => {
                    out.push(q);
                    i += 1;
                    while i < b.len() && b[i] != q {
                        if b[i] == '\\' && i + 1 < b.len() {
                            out.push(b[i]);
                            i += 1;
                        }
                        out.push(b[i]);
                        i += 1;
                    }
                    if i < b.len() {
                        out.push(b[i]);
                        i += 1;
                    }
                }
                // `$$0` / `((0))` — the driver: the served node (the
                // relation's source).
                c @ ('$' | '(')
                    if (c == '$'
                        && b.get(i + 1) == Some(&'$')
                        && b.get(i + 2) == Some(&'0')
                        && !b.get(i + 3).is_some_and(|c| c.is_ascii_digit()))
                        || (c == '('
                            && b.get(i + 1) == Some(&'(')
                            && b.get(i + 2) == Some(&'0')
                            && b.get(i + 3) == Some(&')')
                            && b.get(i + 4) == Some(&')')) =>
                {
                    i += if c == '$' { 3 } else { 5 };
                    let value = if b.get(i) == Some(&':') && b.get(i + 1) == Some(&':') {
                        i += 2;
                        let start = i;
                        while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '-')
                        {
                            i += 1;
                        }
                        let field: String = b[start..i].iter().collect();
                        view.property(source, &field)
                    } else {
                        view.default_value(source)
                    };
                    out.push_str(&literal(value.unwrap_or(Value::Null)));
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        out
    }
}

/// Render a value as query-source text, so a bound driver operand
/// reads back as the literal it stands for.
fn literal(v: Value) -> String {
    match v {
        Value::Int(n) => n.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "''".to_string(),
        other => format!(
            "'{}'",
            other.to_string().replace('\\', "\\\\").replace('\'', "\\'")
        ),
    }
}

/// A read-only enrichment exposing just the already-built prior
/// containers over the base — the view a chaining `node` constructor
/// navigates. It never triggers further construction.
struct PriorView<'a, A: ArborAdapter> {
    base: &'a A,
    prior: &'a [Container],
    /// The traits declared before the constructor this view serves,
    /// with their parsed bodies: a constructor sees the traits
    /// declared before it (spec: Node Constructors).
    traits: &'a [parse::TraitDecl],
    bodies: &'a [quarb::StepBody],
}

impl<A: ArborAdapter> ArborAdapter for PriorView<'_, A> {
    fn root(&self) -> NodeId {
        self.base.root()
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            if v == 0 && c < self.prior.len() {
                return (0..self.prior[c].members.len())
                    .map(|i| NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT | (i as u64 + 1)))
                    .collect();
            }
            return Vec::new();
        }
        let mut kids = self.base.children(node);
        if node == self.base.root() {
            for c in 0..self.prior.len() {
                kids.push(NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT));
            }
        }
        kids
    }
    fn name(&self, node: NodeId) -> Option<String> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            let cont = self.prior.get(c)?;
            // A derived child is named for its role, as in the full
            // adapter — the value stays on `::`.
            return Some(if v == 0 {
                cont.name.clone()
            } else {
                cont.role_of(v).to_string()
            });
        }
        self.base.name(node)
    }
    fn child_host(&self, node: NodeId) -> NodeId {
        if node.0 & MODEL_TAG != 0 {
            node
        } else {
            self.base.child_host(node)
        }
    }
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        self.base.non_tree_nodes()
    }
    fn walks_for_references(&self) -> bool {
        self.base.walks_for_references()
    }
    fn siblings_held(&self, parent: NodeId) -> bool {
        parent.0 & MODEL_TAG == 0 && self.base.siblings_held(parent)
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        if node.0 & MODEL_TAG != 0 {
            // an aliased node holds everything its source holds, as
            // it reads each by name ([`PriorView::property`])
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            match self.prior.get(c).and_then(|k| k.member(v)) {
                Some(Member::Node(n)) => self.base.properties(n),
                _ => Vec::new(),
            }
        } else {
            self.base.properties(node)
        }
    }
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        if node == self.base.root() {
            let mut out = self.base.children_named(node, name);
            if let Some(c) = self.prior.iter().position(|k| k.name == name) {
                out.push(NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT));
            }
            return out;
        }
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            let Some(cont) = self.prior.get(c) else {
                return Vec::new();
            };
            if v == 0 {
                return cont
                    .of_role(name)
                    .map(|i| NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT | (i as u64 + 1)))
                    .collect();
            }
            return Vec::new();
        }
        self.base.children_named(node, name)
    }
    fn traits(&self, node: NodeId) -> Vec<String> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            return match self.prior.get(c) {
                Some(cont) if v > 0 => vec![cont.trait_of(v).to_string()],
                _ => Vec::new(),
            };
        }
        let mut out = self.base.traits(node);
        for (t, body) in self.traits.iter().zip(self.bodies) {
            if !out.contains(&t.name) && quarb::node_matches_step_body(self, node, body) {
                out.push(t.name.clone());
            }
        }
        out
    }
    /// (the base answers a trait it does not list, a notation at a
    /// step, of its own nodes)
    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        self.traits(node).iter().any(|t| t == name)
            || (node.0 & MODEL_TAG == 0 && self.base.has_trait(node, name))
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            return Some(if v == 0 {
                self.base.root()
            } else {
                NodeId(MODEL_TAG | (c as u64) << CIDX_SHIFT)
            });
        }
        self.base.parent(node)
    }
    /// The base's graft, as the enriched adapter answers it.
    fn graft_text(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        self.base.graft_text(text, notation)
    }
    /// The notation's other questions are the base's too, of the
    /// base's own nodes.
    fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.not_in_notation(node, name)
    }
    fn graft_node(
        &self,
        node: NodeId,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.graft_node(node, notation)
    }
    fn graft_property(
        &self,
        node: NodeId,
        name: &str,
        notation: &str,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.graft_property(node, name, notation)
    }
    fn grafts_on_demand(&self) -> bool {
        self.base.grafts_on_demand()
    }
    // a model-born node is no construct; a source node's form is
    // the source's (a reflected query under a model)
    fn form_of(&self, node: NodeId) -> Option<quarb::Form> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.form_of(node)
    }
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            return match self.prior.get(c)?.member(v)? {
                // elevated members have no named properties — the
                // value lives on the bare projection only
                Member::Value(_) => None,
                Member::Node(n) => self.base.property(n, name),
            };
        }
        self.base.property(node, name)
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        if node.0 & MODEL_TAG != 0 {
            let c = ((node.0 & !MODEL_TAG) >> CIDX_SHIFT) as usize;
            let v = (node.0 & VAL_MASK) as usize;
            return match self.prior.get(c)?.member(v)? {
                Member::Value(val) => Some(val),
                Member::Node(n) => self.base.default_value(n),
            };
        }
        self.base.default_value(node)
    }
    // Minimal on purpose: base nodes forward; prior-container nodes
    // answer default (constructor queries never project
    // `:provenance` mid-derivation).
    fn document_by_ref(&self, id: &str) -> Option<NodeId> {
        self.base.document_by_ref(id)
    }
    fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
        if node.0 & MODEL_TAG != 0 || node == self.base.root() {
            return None;
        }
        self.base.descendants_named(node, name)
    }
    fn whole_listings(&self) {
        self.base.whole_listings()
    }
    fn refresh(&self) {
        self.base.refresh()
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        let base: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| n.0 & MODEL_TAG == 0)
            .collect();
        if !base.is_empty() {
            self.base.prefetch_links(&base, dir);
        }
    }
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        if node.0 & MODEL_TAG != 0 {
            return quarb::Provenance::default();
        }
        self.base.provenance(node)
    }
    fn provenance_list(&self, node: NodeId) -> quarb::ProvenanceList {
        if node.0 & MODEL_TAG != 0 {
            return quarb::ProvenanceList::default();
        }
        self.base.provenance_list(node)
    }
}

impl<A: ArborAdapter> ArborAdapter for ModelAdapter<A> {
    fn root(&self) -> NodeId {
        self.base.root()
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match self.decode(node) {
            // A container node's children are its value nodes.
            Some((c, 0)) => (0..self.containers()[c].members.len())
                .map(|v| Self::value_node(c, v))
                .collect(),
            // An elevated node is a leaf; an aliased one has the
            // children of the node it stands for.
            Some(_) => match self.aliased(node) {
                Some(base) => self.base.children(base),
                None => Vec::new(),
            },
            // A base node: its own children, plus (at the root) the
            // derived containers as new siblings.
            None => {
                let mut kids = self.base.children(node);
                if node == self.base.root() {
                    for c in 0..self.containers().len() {
                        kids.push(Self::container_node(c));
                    }
                }
                kids
            }
        }
    }

    /// A base node's transparent links stay transparent; the
    /// model's own nodes host their own children.
    fn child_host(&self, node: NodeId) -> NodeId {
        match self.decode(node) {
            Some(_) => node,
            None => self.base.child_host(node),
        }
    }
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        self.base.non_tree_nodes()
    }
    fn walks_for_references(&self) -> bool {
        self.base.walks_for_references()
    }
    fn siblings_held(&self, parent: NodeId) -> bool {
        self.decode(parent).is_none() && self.base.siblings_held(parent)
    }
    /// A `ref` declared over the source whose target is the
    /// container the target node stands in (a derived container, or
    /// a container of the source it sits under); else the base's
    /// own declarations.
    fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
        if !self.declared_fields(source, target).is_empty() {
            return Some(true);
        }
        if self.decode(source).is_none() && self.decode(target).is_none() {
            return self.base.can_refer_to(source, target);
        }
        None
    }
    /// The fields of the `ref`s declared over the source into the
    /// target's container; else the base's own declarations.
    fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
        let fields = self.declared_fields(source, target);
        if !fields.is_empty() {
            return fields;
        }
        if self.decode(source).is_none() && self.decode(target).is_none() {
            return self.base.reference_properties(source, target);
        }
        Vec::new()
    }
    fn resolves_references(&self) -> bool {
        !self.model.refs.is_empty() || self.base.resolves_references()
    }
    /// A base node's label is the base's to give; a derived node
    /// needs none (the model's refs resolve without labels).
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        if self.decode(target).is_some() {
            return None;
        }
        self.base.reverse_label(target)
    }
    /// The declared trees first (a declaration names the same node
    /// as the mount's own target would, and wins), then the base's
    /// own identities.
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        let declared = self.trees.get_or_init(|| {
            let defs = self.seeded_defs();
            self.model
                .trees
                .iter()
                .filter_map(|d| {
                    self.view_nodes(&d.path, &defs)
                        .first()
                        .map(|&n| (d.identity.clone(), n))
                })
                .collect()
        });
        let mut out = declared.clone();
        out.extend(self.base.tree_identities());
        out
    }
    /// A property the model declares a `ref` for resolves by that
    /// declaration; any other asks the base.
    fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
        self.decode(node).is_none()
            && !self.model.refs.iter().any(|r| r.field == property)
            && self.base.resolve_needs_label(node, property)
    }
    fn property_names(&self, node: NodeId) -> Vec<String> {
        if self.decode(node).is_none() {
            return self.base_property_names(node);
        }
        let mut ps: Vec<String> = self.properties(node).into_iter().map(|(k, _)| k).collect();
        for c in self.children(node) {
            if let Some(name) = self.name(c)
                && !ps.contains(&name)
            {
                ps.push(name);
            }
        }
        ps
    }
    /// The model's own `graph` blocks, then whatever the source
    /// below declares (a mounted site's stored measures): a model is
    /// transparent to a declared graph it does not redeclare.
    fn graph_declarations(&self) -> Vec<quarb::GraphDeclaration> {
        let mut out: Vec<quarb::GraphDeclaration> = self
            .model
            .graphs
            .iter()
            .map(|g| quarb::GraphDeclaration {
                scope: g.scope.clone(),
                step: g.step.clone(),
                measures: g.measures.clone(),
            })
            .collect();
        for d in self.base.graph_declarations() {
            if !out.iter().any(|o| o.scope == d.scope && o.step == d.step) {
                out.push(d);
            }
        }
        out
    }
    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        if !self.declares_graph(scope) && nodes.iter().all(|n| self.decode(*n).is_none()) {
            return self.base.graph_measure(scope, step, measure, nodes);
        }
        let store = self.graph_measures.borrow();
        let kept = store.get(&(scope.to_string(), step.to_string(), measure.to_string()))?;
        if kept.len() == 1 && nodes.len() != 1 {
            // a table answered once for the scope, keyed by its first node
            return kept.get(nodes.first()?).cloned().map(|t| vec![t]);
        }
        nodes.iter().map(|n| kept.get(n).cloned()).collect()
    }
    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
        values: &[Value],
    ) {
        if !self.declares_graph(scope) && nodes.iter().all(|n| self.decode(*n).is_none()) {
            self.base
                .store_graph_measure(scope, step, measure, nodes, values);
            return;
        }
        let kept: HashMap<NodeId, Value> = if values.len() == nodes.len() {
            nodes.iter().copied().zip(values.iter().cloned()).collect()
        } else if let (Some(&first), [table]) = (nodes.first(), values) {
            HashMap::from([(first, table.clone())])
        } else {
            return;
        };
        self.graph_measures.borrow_mut().insert(
            (scope.to_string(), step.to_string(), measure.to_string()),
            kept,
        );
    }
    fn index_lookup(&self, scope: &str, property: &str, value: &Value) -> Option<Vec<NodeId>> {
        if self.props.iter().any(|d| d.name == property) {
            return None;
        }
        let (_, ix) = self.value_index(scope, property)?;
        let key = index_key(value)?;
        Some(ix.by_value.get(&key).cloned().unwrap_or_default())
    }
    fn index_referrers(
        &self,
        scope: &str,
        property: &str,
        label: Option<&str>,
        target: NodeId,
    ) -> Option<Vec<NodeId>> {
        let Some((i, ix)) = self.value_index(scope, property) else {
            // No declared index: the base may read the scope by key
            // (a database), provided the model does not resolve
            // this property its own way.
            if self.decode(target).is_none() && !self.model.refs.iter().any(|r| r.field == property)
            {
                return self.base.index_referrers(scope, property, label, target);
            }
            return None;
        };
        // The walk tests a candidate under the given label and, with
        // none given, also under the target's own container (a
        // resolver that needs the relation named); the index answers
        // on the same terms, in the scope's order.
        let mut labels = vec![label.map(str::to_string)];
        if label.is_none()
            && let Some(implied) = self.reverse_label(target)
        {
            labels.push(Some(implied));
        }
        let mut at: Vec<usize> = Vec::new();
        for l in labels {
            let key = (i, l);
            if !self.referrers.borrow().contains_key(&key) {
                // Resolve each scoped node's property once; the map
                // answers every later target.
                let mut map: HashMap<NodeId, Vec<usize>> = HashMap::new();
                for (pos, &n) in ix.nodes.iter().enumerate() {
                    if let Some(t) = self.resolve(n, property, key.1.as_deref()) {
                        map.entry(t).or_default().push(pos);
                    }
                }
                self.referrers.borrow_mut().insert(key.clone(), map);
            }
            if let Some(hits) = self
                .referrers
                .borrow()
                .get(&key)
                .and_then(|m| m.get(&target))
            {
                at.extend(hits);
            }
        }
        at.sort_unstable();
        at.dedup();
        Some(at.into_iter().map(|pos| ix.nodes[pos]).collect())
    }
    /// An aliased node holds everything its source holds (spec:
    /// Elevation and aliasing, "because it is the source under a
    /// role, never a copy"): its properties are the source's, as
    /// each read by name is. It listed none, so `| %` on an aliased
    /// row answered the empty record where `::ip` read the cell
    /// (lang's reading of the spec, 2026-11-29). An elevated value
    /// and a container have no named properties.
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        if node.0 & MODEL_TAG != 0 {
            match self.aliased(node) {
                Some(base) => self.base_properties(base),
                None => Vec::new(),
            }
        } else {
            self.base_properties(node)
        }
    }

    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        // The root's fast path must see the derived containers too.
        if node == self.base.root() {
            let mut out = self.base.children_named(node, name);
            if let Some(c) = self.container_by_name(name) {
                out.push(Self::container_node(c));
            }
            return out;
        }
        match self.decode(node) {
            // Every child answers to the role; none answers to its
            // value (that is a predicate's job, not a name's).
            Some((c, 0)) => self.containers()[c]
                .of_role(name)
                .map(|i| Self::value_node(c, i))
                .collect(),
            Some(_) => match self.aliased(node) {
                Some(base) => self.base.children_named(base, name),
                None => Vec::new(),
            },
            None => self.base.children_named(node, name),
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        match self.decode(node) {
            Some((c, 0)) => Some(self.containers()[c].name.clone()),
            // A derived node is named for its role, not its value:
            // a name says what a node *is* where you found it. The
            // value stays in the value space, on `::`.
            Some((c, v)) => Some(self.containers()[c].role_of(v).to_string()),
            None => self.base.name(node),
        }
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match self.decode(node) {
            Some((_, 0)) => Some(self.base.root()),
            Some((c, _)) => Some(Self::container_node(c)),
            None => self.base.parent(node),
        }
    }

    /// A graft is the base's: its composing layer answers, and the
    /// grafted root is a base node (spec: Grafting).
    fn graft_text(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        self.base.graft_text(text, notation)
    }
    /// The notation's other questions are the base's too, of the
    /// base's own nodes.
    fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.not_in_notation(node, name)
    }
    fn graft_node(
        &self,
        node: NodeId,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.graft_node(node, notation)
    }
    fn graft_property(
        &self,
        node: NodeId,
        name: &str,
        notation: &str,
    ) -> Option<Result<NodeId, quarb::GraftRefusal>> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.graft_property(node, name, notation)
    }
    fn grafts_on_demand(&self) -> bool {
        self.base.grafts_on_demand()
    }
    fn form_of(&self, node: NodeId) -> Option<quarb::Form> {
        match self.decode(node) {
            Some(_) => None,
            None => self.base.form_of(node),
        }
    }

    /// The kind first, the adapter's word (spec: Traits): an aliased
    /// node is the source wearing a role, so the source's traits
    /// lead and the role's trait follows; an elevated value node has
    /// its container's trait as its kind, so mixed-type walk results
    /// self-describe (`[<ip>]`). The model's declared traits come
    /// after the adapter's, in declaration order, and never change
    /// what `:kind` answers.
    fn traits(&self, node: NodeId) -> Vec<String> {
        let mut out = match self.decode(node) {
            Some((c, v)) if v > 0 => {
                let role = self.containers()[c].trait_of(v).to_string();
                match self.aliased(node) {
                    Some(base) => {
                        let mut out = self.base.traits(base);
                        if !out.contains(&role) {
                            out.push(role);
                        }
                        out
                    }
                    None => vec![role],
                }
            }
            Some(_) => Vec::new(),
            None => self.base.traits(node),
        };
        if !self.model.traits.is_empty() {
            for t in self.declared_traits_of(node) {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
        out
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match self.decode(node) {
            // An aliased node answers with the source's own
            // properties. An elevated node has exactly one datum —
            // its value, on the *bare* projection (`::`) — and no
            // named properties: answering any name with the value
            // would let `::cookie` on an ip node return the ip.
            Some((_, v)) if v > 0 => match self.aliased(node) {
                Some(base) => self.base_property(base, name),
                None => None,
            },
            Some(_) => None,
            None => self.base_property(node, name),
        }
    }

    /// A role's member node stands for the source node it aliases
    /// (identity is intrinsic, ruling 2026-11-06); a container and
    /// an elevated value stand for themselves.
    fn intrinsic(&self, node: NodeId) -> NodeId {
        match self.aliased(node) {
            Some(base) => self.base.intrinsic(base),
            None => match self.decode(node) {
                Some(_) => node,
                None => self.base.intrinsic(node),
            },
        }
    }

    /// The base's surface under the model: the properties the model
    /// declares are properties too, and the labels are open, a
    /// model's edge being labeled as it declares, by a name or by a
    /// property's value. Every declared name counts, whatever its
    /// scope: a property declared under a predicate
    /// (`/flights/*[::carrier = "swissair"]::swiss`) is absent from
    /// the rows outside it and a property of the table all the same,
    /// so a name is told only where neither the base nor the model
    /// knows it.
    fn surface(&self, node: NodeId) -> Option<quarb::Surface> {
        let base = match self.decode(node) {
            Some((_, v)) if v > 0 => self.aliased(node)?,
            Some(_) => return None,
            None => node,
        };
        let mut surface = self.base.surface(base)?;
        if let Some(properties) = &mut surface.properties {
            // those declared on this node first, as its own
            let here = self.declared_on(base);
            for i in here.iter().copied().chain(0..self.props.len()) {
                if !properties.contains(&self.props[i].name) {
                    properties.push(self.props[i].name.clone());
                }
            }
        }
        // A model's link labels edges the base does not know, by a
        // name or by a row's value, so the list of labels is open
        // for the containers the link touches, its scope's and its
        // target's. Every other container keeps the list its source
        // declares, and a model with no link keeps every one. (The
        // list was opened for every container under any model: a
        // model of mounts, units and definitions lost UNKNOWN_LABEL
        // for every source it stood over, and so did a database
        // beside a reference over another source. Lang's use case of
        // 2026-12-22; the diagnostic is by container.) Where no step
        // has walked a link yet the fabric is unbuilt and the list
        // stays open: a label step builds it before it asks.
        let links = !(self.model.refs.is_empty()
            && self.model.edges.is_empty()
            && self.model.rels.is_empty());
        if links {
            let container = self.base.parent(base).unwrap_or(base);
            if self
                .fabric
                .get()
                .is_none_or(|f| f.touched.contains(&container))
            {
                surface.labels = None;
            }
        }
        Some(surface)
    }

    /// A name the model declares is no evidence wherever it is
    /// absent, a property declared under a predicate being absent
    /// outside it; any other name is the base's to say, for the
    /// base's own nodes.
    fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
        if self.props.iter().any(|p| p.name == name) {
            return false;
        }
        match self.decode(node) {
            Some((_, v)) if v > 0 => self
                .aliased(node)
                .is_none_or(|base| self.base.judged_by_the_run(base, name)),
            Some(_) => true,
            None => self.base.judged_by_the_run(node, name),
        }
    }

    /// The base's mounts: the model's own containers stand at the
    /// root beside them, and a step that names one finds it.
    fn mount_names(&self) -> Option<Vec<String>> {
        self.base.mount_names()
    }

    /// How a node's children stand is the base's to say, for its own
    /// nodes and for a role's node that stands for one of them; a
    /// node of the model's own says nothing.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        let base = match self.decode(node) {
            Some((_, v)) if v > 0 => self.aliased(node)?,
            Some(_) => return None,
            None => node,
        };
        self.base.children_stand(base)
    }

    /// The children the base declares for its own node (a database's
    /// tables, a workbook's sheets; UNKNOWN_TABLE): the model's
    /// containers stand at the root beside them, and a step that
    /// names one finds it. A node of the model's own declares none.
    fn declared_children(&self, node: NodeId) -> Option<quarb::adapter::DeclaredChildren> {
        match self.decode(node) {
            Some(_) => None,
            None => self.base.declared_children(node),
        }
    }

    /// The rows' shape and a row's text come from the base for its
    /// own nodes (a model's `mount` of a CSV builds in the file's
    /// order as the command line's does; lang's finding 2026-11-06);
    /// a model's node has neither.
    fn row_columns(&self, node: NodeId) -> Option<Vec<String>> {
        let base = match self.decode(node) {
            Some((_, v)) if v > 0 => self.aliased(node)?,
            Some(_) => return None,
            None => node,
        };
        let mut cols = self.base.row_columns(base)?;
        // a declared property is a column of the rows' table: a new
        // name appended, a name the rows carry kept in its place
        for i in self.declared_on(base) {
            if !cols.contains(&self.props[i].name) {
                cols.push(self.props[i].name.clone());
            }
        }
        Some(cols)
    }

    fn row_text(&self, node: NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
        let base = match self.decode(node) {
            Some((_, v)) if v > 0 => match self.aliased(node) {
                Some(b) => b,
                None => return false,
            },
            Some(_) => return false,
            None => node,
        };
        let declared = self.declared_on(base);
        if declared.is_empty() {
            return self.base.row_text(base, f);
        }
        // the one-pass typed build keeps running when every declared
        // property here is typed (its cell spelled in its type reads
        // back exactly); an untyped one steps the row down to the
        // record path
        if declared.iter().any(|&i| self.props[i].typing.is_none()) {
            return false;
        }
        let Some(cols) = self.base.row_columns(base) else {
            return false;
        };
        let cells: Vec<(Option<usize>, String)> = declared
            .iter()
            .map(|&i| {
                let name = &self.props[i].name;
                (
                    cols.iter().position(|c| c == name),
                    Self::cell_text(self.declared_value(i, base)),
                )
            })
            .collect();
        self.base.row_text(base, &mut |row| {
            let mut out: Vec<&str> = row.to_vec();
            for (at, text) in &cells {
                match at {
                    Some(j) if *j < out.len() => out[*j] = text.as_str(),
                    _ => out.push(text.as_str()),
                }
            }
            f(&out)
        })
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match self.decode(node) {
            Some((_, v)) if v > 0 => match self.aliased(node) {
                Some(base) => self.base_default_value(base),
                None => self.elevated_value(node),
            },
            Some(_) => None,
            None => self.base_default_value(node),
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        match self.decode(node) {
            Some((c, 0)) if key == "n-rows" => {
                Some(Value::Int(self.containers()[c].members.len() as i64))
            }
            Some(_) => None,
            None => self.base.metadata(node, key),
        }
    }

    fn metadata_keys(&self, node: NodeId) -> Vec<String> {
        match self.decode(node) {
            Some((_, 0)) => vec!["n-rows".to_string()],
            Some(_) => Vec::new(),
            None => self.base.metadata_keys(node),
        }
    }

    /// Model nodes add their own annotations (`n-rows`); base nodes
    /// keep the mounted adapter's, aliases included. A model node's
    /// id means nothing to the base, so it is never passed down
    /// (a mount would read a mount index out of it).
    fn aliased_metadata(&self, node: NodeId) -> &'static [&'static str] {
        match self.decode(node) {
            Some(_) => &[],
            None => self.base.aliased_metadata(node),
        }
    }

    /// Data provenance. An aliased node *is* its base node under a
    /// role, so it answers that node's provenance. An elevated node
    /// is a new value the model made and was read from no mount: it
    /// answers the provenance of the value it was made from, an entry
    /// for each origin of that value in the sources the model mounts,
    /// as a value of several origins answers, so that a provenance
    /// leads through the model to the data it was read from (spec:
    /// Elevation and aliasing; the user's ruling of 2026-12-23,
    /// "Agreed on elevated nodes: resolve to actual sources"). The
    /// one entry is the first of them. A node made from a literal has
    /// no origin and answers nothing, and so does a container, which
    /// is the model's own and was made from no value.
    ///
    /// Until 0.80 an elevated node and its container answered a
    /// derivation alone, the word `model` and the container's name as
    /// their source, and no component of any row the value was
    /// computed from.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        match self.decode(node) {
            Some(_) => match self.aliased(node) {
                Some(base) => self.base.provenance(base),
                None => self.provenance_list(node).first(),
            },
            None => self.base.provenance(node),
        }
    }
    fn provenance_list(&self, node: NodeId) -> quarb::ProvenanceList {
        match self.decode(node) {
            Some(_) => match self.aliased(node) {
                Some(base) => self.base.provenance_list(base),
                // (each origin as its own node answers it under the
                // model, with the property read there)
                None if self.elevated(node) => {
                    quarb::origin_provenance(self, &self.elevated_from(node))
                }
                None => quarb::ProvenanceList::default(),
            },
            None => self.base.provenance_list(node),
        }
    }

    /// A node the model elevated was made from a value, and a
    /// container was made by the model outright: neither was read
    /// from a source (spec: Elevation and aliasing, "So does the
    /// container: the model made it, and it was read from no
    /// source"). Every other node was read from one, an aliased node
    /// as the base node it is.
    fn elevated(&self, node: NodeId) -> bool {
        matches!(self.decode(node), Some((_, 0))) || self.elevated_member(node).is_some()
    }

    /// The origins of the value an elevated node was made from, found
    /// when the first of its container is asked
    /// ([`member_origins`](ModelAdapter::member_origins)). A
    /// container was made from no value and has none.
    fn elevated_from(&self, node: NodeId) -> quarb::Origins {
        match self.elevated_member(node) {
            Some((c, member)) => self
                .member_origins(c)
                .get(member)
                .cloned()
                .unwrap_or_default(),
            None => quarb::Origins::default(),
        }
    }

    /// A written name reaches a node under its canonical name or
    /// any `alias` the model declares for names.
    fn answers_to(&self, node: NodeId, name: &str) -> bool {
        if self.decode(node).is_none() && self.base.answers_to(node, name) {
            return true;
        }
        let Some(canonical) = self.name(node) else {
            return canonical_none(name);
        };
        if canonical == name {
            return true;
        }
        let aliases = self
            .model
            .aliases
            .iter()
            .filter(|a| a.kind == AliasKind::Name);
        for a in aliases {
            if a.admits(name, &canonical) {
                return true;
            }
            // An exact alias rewrites the written name; a base node
            // then answers under its own rules (a kind name, a stem,
            // a title), not only under its canonical spelling.
            if self.decode(node).is_none()
                && let AliasRule::Exact { alias, original } = &a.rule
                && alias == name
                && self.base.answers_to(node, original)
            {
                return true;
            }
        }
        false
    }

    /// A written trait reaches a node under a canonical trait or any
    /// `alias <...>` the model declares.
    fn may_hold_below(&self, node: NodeId, name: Option<&str>, traits: &[&str]) -> bool {
        // a model's own nodes keep the whole walk; a source's node
        // answers as the source does
        if self.decode(node).is_some() {
            return true;
        }
        // A spelling the model declares as an alias is not the
        // source's to prune by: the source knows the names and the
        // traits it gave its own nodes, and the alias reaches them
        // under another, which may be a word the source keeps for a
        // kind that stands nowhere below (the text level's
        // `milestone` over its paragraphs reached nothing beneath a
        // section).
        let declared = |kind: AliasKind, written: &str| {
            self.model.aliases.iter().any(|a| {
                a.kind == kind
                    && matches!(&a.rule, AliasRule::Exact { alias, .. } if alias == written)
            })
        };
        if name.is_some_and(|n| declared(AliasKind::Name, n))
            || traits.iter().any(|t| declared(AliasKind::Trait, t))
        {
            return true;
        }
        self.base.may_hold_below(node, name, traits)
    }

    /// The positions of a text are its source's (`text:span`): a node
    /// that stands for a source's node reads through to it, and a
    /// model's own node marks none.
    fn prose_between(
        &self,
        start: NodeId,
        start_at: Option<i64>,
        end: Option<NodeId>,
        end_at: Option<i64>,
    ) -> Option<String> {
        let base_of = |n: NodeId| match self.decode(n) {
            None => Some(n),
            Some(_) => self.aliased(n),
        };
        let to = match end {
            Some(end) => Some(base_of(end)?),
            None => None,
        };
        self.base
            .prose_between(base_of(start)?, start_at, to, end_at)
    }

    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        let traits = self.traits(node);
        if traits.iter().any(|t| t == name) {
            return true;
        }
        if self
            .model
            .aliases
            .iter()
            .filter(|a| a.kind == AliasKind::Trait)
            .any(|a| traits.iter().any(|t| a.admits(name, t)))
        {
            return true;
        }
        // The base's own test, of the base's own node: a trait the
        // base answers without listing it. A notation at a step is
        // one (spec: Notation traits): the composing layer reads the
        // leaf when it is asked, and the list above was taken before
        // that. (Under a model the step matched nothing in silence,
        // where it opens the leaf with no model.)
        let base = match self.decode(node) {
            Some(_) => self.aliased(node),
            None => Some(node),
        };
        base.is_some_and(|b| self.base.has_trait(b, name))
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        // An aliased node resolves as the node it stands for.
        let under = self.aliased(node).unwrap_or(node);
        if let Some(&target) = self.fabric().resolve.get(&(under, property.to_string())) {
            return Some(target);
        }
        if self.decode(under).is_none() {
            return self.base.resolve(under, property, hint);
        }
        // A purely derived node (a class container, an elevated
        // value) has no base identity to resolve through — and base
        // adapters index by their own ids, so a tagged id must never
        // reach them.
        None
    }

    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        hint: Option<&str>,
    ) -> Option<quarb::ExternalRef> {
        // An aliased node references as the node it stands for; a
        // base id passes straight through, and a purely derived
        // node (tagged id) references nothing external.
        let under = self.aliased(node).unwrap_or(node);
        if self.decode(under).is_none() {
            return self.base.external_ref(under, property, hint);
        }
        None
    }

    fn resolve_fragment(&self, node: NodeId, fragment: &str) -> Option<NodeId> {
        let under = self.aliased(node).unwrap_or(node);
        if self.decode(under).is_none() {
            return self.base.resolve_fragment(under, fragment);
        }
        None
    }

    fn ref_property(&self, node: NodeId) -> Option<String> {
        let under = self.aliased(node).unwrap_or(node);
        if self.decode(under).is_none() {
            return self.base.ref_property(under);
        }
        None
    }

    fn ref_label(&self, node: NodeId, property: &str) -> Option<String> {
        let under = self.aliased(node).unwrap_or(node);
        if self.decode(under).is_none() {
            return self.base.ref_label(under, property);
        }
        None
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.link_rows(node)
            .into_iter()
            .map(|(l, t, _)| (l, t))
            .collect()
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.backlink_rows(node)
            .into_iter()
            .map(|(l, s, _)| (l, s))
            .collect()
    }

    /// A wildcard step skips the references an edge statement
    /// consumed (spec: Edge rows): the fabric marked every scope
    /// row's link under them. The row may be asked for through the
    /// alias a `node` statement gave it.
    fn link_consumed(&self, source: NodeId, label: &str) -> bool {
        let f = self.fabric();
        let key = (source, label.to_string());
        f.consumed.contains(&key)
            || self
                .aliased(source)
                .is_some_and(|base| f.consumed.contains(&(base, key.1.clone())))
    }

    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.rows_through(node, &|n| self.base.link_rows(n))
    }

    /// A step that names one label hands the label down for the
    /// base's own links, so a base that reads its links when asked
    /// reads the one reference the label names; the model's own are
    /// added as ever, and the engine selects by the label. (The model
    /// had no keyed read: under any `--model`, `<-manager` read every
    /// key of the table again.)
    fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.rows_through(node, &|n| self.base.link_rows_by(n, label))
    }

    /// The edges `edges` collects and the graph library reads (spec:
    /// The graph as a table): the declared edges as `link_rows`, the
    /// base's own through its `edge_rows` — the web level's page to
    /// page where a fragment link lands navigation on a section.
    fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.rows_through(node, &|n| self.base.edge_rows(n))
    }

    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.back_rows_through(node, &|n| self.base.backlink_rows(n))
    }

    /// `backlink_rows` for one label, as `link_rows_by`.
    fn backlink_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.back_rows_through(node, &|n| self.base.backlink_rows_by(n, label))
    }

    /// Over a base that cannot walk its links back (spec: The adapter
    /// contract) the model still walks back what it declares: a
    /// value node's backlinks are the fabric's alone, and at a base
    /// node a step naming a label the fabric walks back under — a
    /// ref's, a relation's, an edge's — is answered from the fabric.
    /// Any other step there (a wildcard, a pattern, a label of the
    /// base's own) needs the base's backlinks, and the base's answer
    /// stands. The base is asked first: the fabric is built only
    /// over a base that says it cannot.
    fn backlinks_unsupported(&self, node: NodeId, label: Option<&str>) -> bool {
        if self.decode(node).is_some() || !self.base.backlinks_unsupported(node, label) {
            return false;
        }
        !label.is_some_and(|l| self.fabric().back_labels.contains(l))
    }

    /// The document the base holds under a URL — base ids pass
    /// straight through this layer.
    fn document_by_ref(&self, id: &str) -> Option<NodeId> {
        self.base.document_by_ref(id)
    }

    /// The base's reverse index answers only when the model adds
    /// no reference fabric of its own; otherwise the walk sees
    /// both.
    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        // A field the model declares a ref for: the fabric knows its
        // sources, each once — the walk would meet a source twice,
        // as the base row and as the role node over it.
        if let Some(field) = property
            && self.model.refs.iter().any(|r| r.field == field)
        {
            let f = self.fabric();
            let target = f.alias.get(&node).map_or(node, |(alias, _)| *alias);
            let mut out = f
                .sources
                .get(&(target, field.to_string()))
                .cloned()
                .unwrap_or_default();
            if target != node
                && let Some(more) = f.sources.get(&(node, field.to_string()))
            {
                for n in more {
                    if !out.contains(n) {
                        out.push(*n);
                    }
                }
            }
            return Some(out);
        }
        if self.decode(node).is_some()
            || !self.model.refs.is_empty()
            || !self.model.rels.is_empty()
            || !self.model.edges.is_empty()
        {
            return None;
        }
        self.base.reverse_resolve(node, property, hint)
    }

    /// The base's name index answers below any base node but the
    /// root (the model's containers hang there) and only when no
    /// name alias could widen the match.
    fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
        if self.decode(node).is_some()
            || node == self.base.root()
            || self.model.aliases.iter().any(|a| a.kind == AliasKind::Name)
        {
            return None;
        }
        self.base.descendants_named(node, name)
    }

    fn descendants_where(
        &self,
        node: NodeId,
        name: &str,
        property: &str,
        value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        if self.decode(node).is_some() || node == self.base.root() || !self.model.aliases.is_empty()
        {
            return None;
        }
        self.base.descendants_where(node, name, property, value)
    }

    /// A count under a source's own node is the source's to answer
    /// (its `count(*)`, its listing's length); a model's node counts
    /// by the walk.
    fn count(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<usize> {
        if self.decode(from).is_some()
            || from == self.base.root()
            || !self.model.aliases.is_empty()
            || self.plan_names_declared(plan)
        {
            return None;
        }
        self.base.count(from, plan)
    }

    fn select_plan(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<Vec<bool>> {
        // A derived container or an alias is the model's to walk; so
        // is a predicate on a declared property.
        if !self.model.aliases.is_empty()
            || self.plan_names_declared(plan)
            || scope
                .first()
                .is_some_and(|c| self.container_by_name(c).is_some())
        {
            return None;
        }
        self.base.select_plan(scope, plan)
    }

    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        if !self.model.aliases.is_empty()
            || self.plan_names_declared(plan)
            || scope
                .first()
                .is_some_and(|c| self.container_by_name(c).is_some())
        {
            return None;
        }
        self.base.estimate(scope, plan)
    }

    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        if self.plan_names_declared(plan) {
            return None;
        }
        // A child step sees the derived containers (`children_named`
        // does); a descendant search is the base's, except from the
        // root, from a derived node, or under aliases, where the
        // walk answers.
        match plan.axis {
            // A prefix a child step keeps under a source's own node
            // (`/t/* @| [..k]`, the pushdown scanning round,
            // 2026-11-06) is the source's to cut, as under a
            // descendant search; the model's own hooks answer the rest.
            quarb::PlanAxis::Child => plan
                .limit
                .filter(|_| {
                    plan.conjuncts.is_empty()
                        && self.decode(from).is_none()
                        && from != self.base.root()
                        && self.model.aliases.is_empty()
                })
                .and_then(|_| self.base.select(from, plan))
                .or_else(|| quarb::adapter::select_by_hooks(self, from, plan)),
            quarb::PlanAxis::Descendant => {
                if self.decode(from).is_some()
                    || from == self.base.root()
                    || !self.model.aliases.is_empty()
                {
                    return None;
                }
                self.base.select(from, plan)
            }
        }
    }

    fn has_node(&self, node: NodeId) -> bool {
        self.decode(node).is_some() || self.base.has_node(node)
    }

    /// A declared edge's properties are its row's other cells (a
    /// stage row's parasangs and days); any other edge's are the
    /// base's: a model's refs and relations carry none, and a node
    /// standing for a base one reads through to it.
    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        if let Some(row) = self
            .fabric()
            .edge_rows
            .get(&(source, label.to_string(), target))
        {
            return self.base.property(*row, name);
        }
        let base_of = |n: NodeId| match self.decode(n) {
            None => Some(n),
            Some(_) => self.aliased(n),
        };
        self.base
            .link_property(base_of(source)?, label, base_of(target)?, name)
    }

    /// A declared ref or edge's promise, else the base's, asked of
    /// the base's own node or of the one a role's node stands for.
    fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
        self.fabric()
            .acyclic
            .get(label)
            .cloned()
            .or_else(|| self.base.acyclic_link(self.base_node(node)?, label))
    }

    /// A read the base withheld is withheld under the model, for the
    /// base's own node and for a role's node that stands for it.
    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        self.base_node(node)
            .is_some_and(|base| self.base.property_withheld(base, name))
    }

    fn withheld_properties(&self) -> Vec<String> {
        self.base.withheld_properties()
    }

    fn nodes_withheld(&self) -> bool {
        self.base.nodes_withheld()
    }

    fn graph_bound(&self) -> usize {
        self.base.graph_bound()
    }

    /// A leaf's declared notation is the base's to say, as its graft
    /// is (`graft_node`): a node of the model's own is no leaf of the
    /// source.
    fn declared_notation(&self, node: NodeId) -> Option<String> {
        if node.0 & MODEL_TAG != 0 {
            return None;
        }
        self.base.declared_notation(node)
    }

    /// The hint handed down for what the base reads: its own nodes
    /// and those a role's nodes stand for, and the names the model
    /// does not declare (a declared property is computed here).
    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        let base: Vec<NodeId> = nodes.iter().filter_map(|n| self.base_node(*n)).collect();
        let names: Vec<&str> = names
            .iter()
            .copied()
            .filter(|name| !self.props.iter().any(|p| p.name == *name))
            .collect();
        if !base.is_empty() && !names.is_empty() {
            self.base.prefetch_properties(&base, &names);
        }
    }

    /// The edge's declared weights (spec: the edge model, Weights;
    /// Weight Potentials): the `weights(…)` clause of the edge's or
    /// reference's declaration read on its row, then every potential
    /// whose scope holds both ends — prop(target) − prop(source) in
    /// the direction walked — in the canonical dimension order.
    fn edge_weights(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        row: Option<NodeId>,
        forward: bool,
    ) -> Vec<Value> {
        let f = self.fabric();
        let mut out: Vec<Value> = Vec::new();
        let declared: Option<(NodeId, &Vec<WeightSpec>)> = match row {
            Some(r) => f.row_weights.get(&r).map(|w| (r, w)),
            None => f
                .ref_weights
                .get(&(source, label.to_string(), target))
                .map(|(holder, w)| (*holder, w)),
        };
        if let Some((holder, specs)) = declared {
            for spec in specs {
                if let Some(q) = self
                    .base
                    .property(holder, &spec.prop)
                    .and_then(|v| self.weight_quantity(v, spec.unit.as_deref()))
                {
                    out.push(q);
                }
            }
        }
        if !f.potentials.is_empty() {
            let base_of = |n: NodeId| match self.decode(n) {
                None => Some(n),
                Some(_) => self.aliased(n),
            };
            if let (Some(s), Some(t)) = (base_of(source), base_of(target)) {
                for (scope, prop, unit, _) in &f.potentials {
                    if !(scope.contains(&s) && scope.contains(&t)) {
                        continue;
                    }
                    let (Some(vs), Some(vt)) =
                        (self.base.property(s, prop), self.base.property(t, prop))
                    else {
                        continue;
                    };
                    if let Some(mut d) = potential_difference(&vs, &vt, &|v| {
                        self.weight_quantity(v, unit.as_deref())
                    }) {
                        if !forward && let Value::Quantity { value, written, .. } = &mut d {
                            *value = -*value;
                            if let Some((m, _)) = written {
                                *m = -*m;
                            }
                        }
                        out.push(d);
                    }
                }
            }
        }
        if out.is_empty() {
            return self.base.edge_weights(source, label, target, row, forward);
        }
        out.sort_by(|a, b| quarb::quantity::dimension_order(quantity_base(a), quantity_base(b)));
        out
    }

    fn link_property_names(&self, source: NodeId, label: &str, target: NodeId) -> Vec<String> {
        if let Some(row) = self
            .fabric()
            .edge_rows
            .get(&(source, label.to_string(), target))
        {
            return self.base.property_names(*row);
        }
        let base_of = |n: NodeId| match self.decode(n) {
            None => Some(n),
            Some(_) => self.aliased(n),
        };
        match (base_of(source), base_of(target)) {
            (Some(s), Some(t)) => self.base.link_property_names(s, label, t),
            _ => Vec::new(),
        }
    }

    fn whole_listings(&self) {
        self.base.whole_listings()
    }
    fn refresh(&self) {
        self.base.refresh()
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        let base: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| self.decode(*n).is_none())
            .collect();
        if !base.is_empty() {
            self.base.prefetch_links(&base, dir);
        }
    }

    /// The hint of a step that names what it follows, handed down as
    /// it came: the base fetches that reference alone.
    fn prefetch_links_by(&self, nodes: &[NodeId], dir: quarb::LinkDir, by: quarb::LinkBy<'_>) {
        let base: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| self.decode(*n).is_none())
            .collect();
        if !base.is_empty() {
            self.base.prefetch_links_by(&base, dir, by);
        }
    }

    fn quantifier_bound(&self) -> usize {
        self.base.quantifier_bound()
    }

    fn frontier_bound(&self) -> usize {
        self.base.frontier_bound()
    }
    /// The imported libraries first (`units LIBRARY;`), then the
    /// source's own.
    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        if let Ok(customs) = &self.units
            && !customs.is_empty()
        {
            return quarb::quantity::scale_expr_with(expr, &|name| customs.get(name).cloned());
        }
        self.base.unit_scale(expr)
    }

    /// Every spelling the libraries declare, then the source's own.
    fn unit_names(&self) -> Vec<String> {
        let mut names: Vec<String> = match &self.units {
            Ok(customs) => customs.keys().cloned().collect(),
            Err(_) => Vec::new(),
        };
        names.extend(self.base.unit_names());
        names
    }
}

impl<A: ArborAdapter> ModelAdapter<A> {
    /// A property's value as a quantity: a quantity as it is, a text
    /// read as quantity text under the model's units (`18 parasang`);
    /// `None` for anything else — a bare number is no quantity.
    fn as_quantity(&self, v: Value) -> Option<Value> {
        match v {
            q @ Value::Quantity { .. } => Some(q),
            Value::Str(s) => {
                let (bv, base, mag, unit) =
                    quarb::quantity::parse_unit_text_with(&s, &|e| self.unit_scale(e))?;
                Some(Value::Quantity {
                    value: bv,
                    base,
                    written: Some((mag, unit.into())),
                    glued: false,
                })
            }
            _ => None,
        }
    }

    /// A declared weight's value as a quantity: under the typed
    /// clause (`weights(::km<_km>)`) a bare number — or numeric text —
    /// is read in the named unit, and a quantity cell (`110 min`
    /// under `<_h>`) is checked against the unit's dimension and
    /// shown in the unit, its magnitude converted on the fly and its
    /// base value untouched (ruling 2026-11-08); a quantity of another
    /// dimension is no weight, `None`, which the load check names
    /// ([`Self::dimension_clash`]). Untyped, `as_quantity` alone (a
    /// bare number is no weight).
    fn weight_quantity(&self, v: Value, unit: Option<&str>) -> Option<Value> {
        let Some(unit) = unit else {
            return self.as_quantity(v);
        };
        let number = match &v {
            Value::Int(n) => Some(*n as f64),
            Value::Float(x) => Some(*x),
            Value::Str(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        };
        let (f, base) = self.unit_scale(unit)?;
        match number {
            Some(n) => Some(Value::Quantity {
                value: n * f,
                base,
                written: Some((n, unit.to_string().into())),
                glued: false,
            }),
            None => match self.as_quantity(v)? {
                Value::Quantity {
                    value, base: held, ..
                } if held == base => Some(Value::Quantity {
                    value,
                    base,
                    written: Some((
                        quarb::quantity::unscale_by(value, f),
                        unit.to_string().into(),
                    )),
                    glued: false,
                }),
                _ => None,
            },
        }
    }

    /// Whether a typed clause's cell is a quantity of another
    /// dimension than the type's unit — the model/cells contradiction
    /// the load check refuses by name (ruling 2026-11-08).
    fn dimension_clash(&self, v: &Value, unit: &str) -> bool {
        let Some((_, base)) = self.unit_scale(unit) else {
            return false;
        };
        matches!(
            self.as_quantity(v.clone()),
            Some(Value::Quantity { base: held, .. }) if held != base
        )
    }

    /// The weights declarations checked at load (spec: Weights): every
    /// named property quantity-valued on the scoped nodes, none
    /// dimensionless, pairwise distinct dimensions; a potential's
    /// property an instant or a quantity, its dimension shared with
    /// no declared weight.
    pub fn check_weights(&self) -> Result<(), Refusal> {
        if self.model.potentials.is_empty()
            && self.model.edges.iter().all(|d| d.weights.is_empty())
            && self.model.refs.iter().all(|d| d.weights.is_empty())
        {
            return Ok(());
        }
        // the scopes list their containers whole, as the fabric does
        self.base.whole_listings();
        let defs = self.seeded_defs();
        let dimensionless = |base: &str| base.is_empty() || base == "1";
        let mut declared: Vec<(String, String)> = Vec::new();
        let mut check = |scope: &str, specs: &[WeightSpec], what: &str| -> Result<(), Refusal> {
            let nodes = self.scope_nodes(scope, &defs);
            let mut seen: Vec<(String, String)> = Vec::new();
            for spec in specs {
                let name = &spec.prop;
                // spaced unit text reads no opaque unit: the unit is
                // built in or declared, as a budget's bound demands
                if let Some(u) = &spec.unit
                    && quarb::quantity::parse_unit_text_with(&format!("1 {u}"), &|e| {
                        self.unit_scale(e)
                    })
                    .is_none()
                {
                    return Err(refuse!(
                        UNKNOWN_UNIT,
                        "weights",
                        "{what}: weights(::{name}<_{u}>) — '{u}' is no unit; a unit statement \
                         declares one ('unit {u};')"
                    ));
                }
                if !nodes.is_empty() && nodes.iter().all(|n| self.base.property(*n, name).is_none())
                {
                    return Err(refuse!(
                        UNKNOWN_PROPERTY,
                        "weights",
                        "{what}: weights(::{name}) names no property of the rows"
                    ));
                }
                let Some(q) = nodes
                    .iter()
                    .filter_map(|n| self.base.property(*n, name))
                    .find(|v| !matches!(v, Value::Null))
                else {
                    continue;
                };
                let Some(Value::Quantity { base, .. }) =
                    self.weight_quantity(q.clone(), spec.unit.as_deref())
                else {
                    return Err(match &spec.unit {
                        Some(u) if self.dimension_clash(&q, u) => refuse!(
                            WEIGHT_DIMENSION,
                            "weights",
                            "{what}: weights(::{name}<_{u}>) types the rows' cells in {u}, and \
                             the rows hold {q} — a quantity of another dimension"
                        ),
                        Some(u) => refuse!(
                            WEIGHT_DIMENSION,
                            "weights",
                            "{what}: weights(::{name}<_{u}>) names no number — the rows hold {q}"
                        ),
                        None => refuse!(
                            WEIGHT_DIMENSION,
                            "weights",
                            "{what}: weights(::{name}) names no quantity — the rows hold {q} (a \
                             bare number is no weight; a unit makes it one: 'weights(::{name}<_UNIT>)')"
                        ),
                    });
                };
                if dimensionless(&base) {
                    return Err(refuse!(
                        WEIGHT_DIMENSION,
                        "weights",
                        "{what}: weights(::{name}) is dimensionless — the step count is the unit \
                         weight, outside the set"
                    ));
                }
                if let Some((_, other)) = seen.iter().find(|(b, _)| *b == base) {
                    return Err(refuse!(
                        WEIGHT_DIMENSION,
                        "weights",
                        "{what}: weights(::{name}) and weights(::{other}) share the dimension \
                         {base} — one weight per dimension"
                    ));
                }
                seen.push((base.clone(), name.clone()));
                declared.push((base, format!("{what} ::{name}")));
            }
            Ok(())
        };
        for decl in &self.model.edges {
            if !decl.weights.is_empty() {
                check(
                    &decl.scope,
                    &decl.weights,
                    &format!(
                        "edge {}: ::{} -- ::{}",
                        decl.scope, decl.field_a, decl.field_b
                    ),
                )?;
            }
        }
        for decl in &self.model.refs {
            if !decl.weights.is_empty() {
                check(
                    &decl.scope,
                    &decl.weights,
                    &format!("{} --> {}", decl.head(), decl.path),
                )?;
            }
        }
        for decl in &self.model.potentials {
            if let Some(u) = &decl.unit
                && quarb::quantity::parse_unit_text_with(&format!("1 {u}"), &|e| self.unit_scale(e))
                    .is_none()
            {
                return Err(refuse!(
                    UNKNOWN_UNIT,
                    "weight-potential",
                    "{}: '::{}<_{u}>' — '{u}' is no unit; a unit statement declares one ('unit \
                     {u};')",
                    decl.stmt,
                    decl.prop
                ));
            }
            let nodes = self.scope_nodes(&decl.scope, &defs);
            if !nodes.is_empty()
                && nodes
                    .iter()
                    .all(|n| self.base.property(*n, &decl.prop).is_none())
            {
                return Err(refuse!(
                    UNKNOWN_PROPERTY,
                    "weight-potential",
                    "{}: '::{}' names no property of the nodes",
                    decl.stmt,
                    decl.prop
                ));
            }
            let Some(v) = nodes
                .iter()
                .filter_map(|n| self.base.property(*n, &decl.prop))
                .find(|v| !matches!(v, Value::Null))
            else {
                continue;
            };
            // a quantity (typed, text or as it stands) first; an instant
            // or ISO text the elapsed time; a bare number has no dimension
            let base = match self.weight_quantity(v.clone(), decl.unit.as_deref()) {
                Some(Value::Quantity { base, .. }) => base,
                _ => {
                    if let Some(u) = &decl.unit
                        && self.dimension_clash(&v, u)
                    {
                        return Err(refuse!(
                            WEIGHT_DIMENSION,
                            "weight-potential",
                            "{}: '::{}<_{u}>' types the nodes' cells in {u}, and the nodes hold \
                             {v} — a quantity of another dimension",
                            decl.stmt,
                            decl.prop
                        ));
                    }
                    match &v {
                        Value::Instant { .. } | Value::Period { .. } => "s".to_string(),
                        Value::Str(_) if v.temporal_reading().is_some() => "s".to_string(),
                        other => {
                            return Err(refuse!(
                                NOT_A_POTENTIAL,
                                "weight-potential",
                                "{}: '::{}' is no potential — the nodes hold {other} (a potential \
                                 is an instant or a quantity; a bare number has no dimension, a \
                                 unit types it: '::{}<_UNIT>')",
                                decl.stmt,
                                decl.prop,
                                decl.prop
                            ));
                        }
                    }
                }
            };
            if dimensionless(&base) {
                return Err(refuse!(
                    WEIGHT_DIMENSION,
                    "weight-potential",
                    "{}: '::{}' is dimensionless, and a weight has a dimension",
                    decl.stmt,
                    decl.prop
                ));
            }
            if let Some((_, other)) = declared.iter().find(|(b, _)| *b == base) {
                return Err(refuse!(
                    WEIGHT_DIMENSION,
                    "weight-potential",
                    "{}: the potential's dimension {base} is already a declared weight's \
                     ({other}) — one weight per dimension on an edge",
                    decl.stmt
                ));
            }
        }
        Ok(())
    }
}

/// prop(target) − prop(source) under the property's dimension: two
/// instants a duration, two quantities of one base their difference,
/// else nothing.
fn potential_difference(
    source: &Value,
    target: &Value,
    as_quantity: &dyn Fn(Value) -> Option<Value>,
) -> Option<Value> {
    match (source, target) {
        (
            Value::Instant {
                secs: s0,
                nanos: n0,
                ..
            },
            Value::Instant {
                secs: s1,
                nanos: n1,
                ..
            },
        ) => Some(Value::Quantity {
            value: (s1 - s0) as f64 + (*n1 as f64 - *n0 as f64) / 1e9,
            base: "s".to_string(),
            written: None,
            glued: false,
        }),
        _ => {
            let (
                Some(Value::Quantity {
                    value: a,
                    base: ba,
                    written: wa,
                    ..
                }),
                Some(Value::Quantity {
                    value: b,
                    base: bb,
                    written: wb,
                    ..
                }),
            ) = (as_quantity(source.clone()), as_quantity(target.clone()))
            else {
                // instants as text (an ISO column), or periods: their
                // elapsed time — never a bare number, which has no
                // dimension
                let textual = |v: &Value| matches!(v, Value::Str(_) | Value::Period { .. });
                if !(textual(source) && textual(target)) {
                    return None;
                }
                let (Some((s0, n0)), Some((s1, n1))) =
                    (source.temporal_reading(), target.temporal_reading())
                else {
                    return None;
                };
                return Some(Value::Quantity {
                    value: (s1 - s0) as f64 + (n1 as f64 - n0 as f64) / 1e9,
                    base: "s".to_string(),
                    written: None,
                    glued: false,
                });
            };
            if ba != bb {
                return None;
            }
            // the ends' shared written unit carries to the difference:
            // a typed potential shows its unit (ruling 2026-11-08);
            // ends written apart print in the base
            let written = match (wa, wb) {
                (Some((ma, ua)), Some((mb, ub))) if ua == ub => Some((mb - ma, ua)),
                _ => None,
            };
            Some(Value::Quantity {
                value: b - a,
                base: ba,
                written,
                glued: false,
            })
        }
    }
}

fn quantity_base(v: &Value) -> &str {
    match v {
        Value::Quantity { base, .. } => base.as_str(),
        _ => "",
    }
}

/// The names a query's root-anchored heads open: `/name` at the
/// query's start or after an operator, outside string literals and
/// regex literals.
fn root_heads(query: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == '/' {
            let before = if i == 0 { ' ' } else { chars[i - 1] };
            let anchored = matches!(
                before,
                ' ' | '\t' | '\n' | '(' | '|' | '^' | '=' | ';' | ','
            ) && !(i + 1 < chars.len() && chars[i + 1] == '/');
            if anchored {
                let mut j = i + 1;
                while j < chars.len()
                    && (chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '-')
                {
                    j += 1;
                }
                if j > i + 1 {
                    out.push(chars[i + 1..j].iter().collect());
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The trait names a query's step filters `<name>` carry, outside
/// string literals; a `<` after whitespace is the comparison.
fn trait_filters(query: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '<' && i > 0 && !chars[i - 1].is_whitespace() {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_alphanumeric()
                    || matches!(chars[j], '_' | '-' | ':' | '!' | '.' | '*' | '|'))
            {
                j += 1;
            }
            if j < chars.len() && chars[j] == '>' && j > i + 1 {
                for alt in chars[i + 1..j].iter().collect::<String>().split('|') {
                    let name = alt.trim().trim_start_matches('!');
                    if !name.is_empty() && !name.contains(['.', '*', ':']) {
                        out.push(name.to_string());
                    }
                }
                i = j;
            }
        }
        i += 1;
    }
    out
}

/// An unnamed node answers to no written name.
fn canonical_none(_name: &str) -> bool {
    false
}

/// A scope path without its trailing predicate: the container an
/// `edge /flights/*[::carrier = "panam"]: …` statement and a `ref
/// /flights/*::origin --> …` both speak of.
fn scope_container(scope: &str) -> &str {
    let s = scope.trim();
    match s.find('[') {
        Some(i) if s.ends_with(']') => s[..i].trim_end(),
        _ => s,
    }
}

/// A value as a refusal shows it: text quoted, the rest displayed.
fn held(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("\"{s}\""),
        other => other.display_form(),
    }
}

/// The role of the nodes a scope path selects: the last *named*
/// segment of the path (`/posts/*` -> `posts`, `/row` -> `row`).
/// A base node's own name cannot serve — a relational row is named
/// by its primary key, which is an identity, not a role — so the
/// path that selected it supplies the word instead.
fn scope_role(scope: &str) -> String {
    scope
        .split('/')
        .filter(|seg| {
            !seg.is_empty()
                && !seg.starts_with('*')
                && !seg.starts_with('[')
                && !seg.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
        .next_back()
        .unwrap_or("")
        .split(['[', ':'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// A borrowing adapter: lets a [`ModelAdapter`] enrich an adapter a
/// caller holds by reference (behind `dyn`) without taking
/// ownership — the shape both `qua`'s `run` funnel and `quai`'s
/// per-query dispatch need, since the concrete adapter is already
/// wrapped (now-binding, shell-gating) and only borrowed there.
pub struct Borrowed<'a>(pub &'a dyn ArborAdapter);

impl ArborAdapter for Borrowed<'_> {
    quarb::forward_arbor_adapter!(0);
}
