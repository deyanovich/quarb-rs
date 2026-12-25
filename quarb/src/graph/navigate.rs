//! The nodes a thread stands on and walks between: the graph's
//! per-thread state (its position, marks, correlation witness and
//! arrived edges), the anchors, and the navigation helpers over an
//! adapter.
use super::*;
use crate::syntax::ast::End;

/// The graph layer's per-thread state: the position, the marks
/// pocketed on the walk, the correlation witness and the edges the
/// last step arrived by. Copied on a fork, never shared.
#[derive(Clone)]
pub(crate) struct GraphExt {
    /// The position: the node the thread stands on.
    pub(crate) node: NodeId,
    /// The steps the thread has taken since the query began
    /// (`$STEPS`, ruling 2026-11-21); `None` after an aggregation,
    /// where it stands for many paths.
    pub(crate) steps: Option<usize>,
    /// The correlation witness that admitted this thread (one node
    /// per trace context; null for an outer context no tuple
    /// admitted), for `$*k` in pipeline commands.
    pub(crate) bindings: Vec<Option<NodeId>>,
    /// The edges that reached this node on the walk's final step —
    /// the `@-` operand, aggregated across merged crossings.
    pub(crate) arrived: Vec<EdgeCtx>,
    /// No position (spec: Aggregating Pipe): the one thread a
    /// reduction leaves stands nowhere — `$$_` and `$-` are null,
    /// and navigation continues only where the query says from
    /// where (`$$__/…`, a mark). `node` then holds the root as a
    /// placeholder the host never answers for.
    pub(crate) unplaced: bool,
    /// No neighbour (spec: the windowed push): the thread a windowed
    /// push's body is run on where the context has no thread at the
    /// offset. It is unplaced, and a read of it from where it
    /// stands, with or without steps, finds nothing: where a
    /// reduction's thread goes on from the root (`@| count |
    /// /clerk::name`), an absent neighbour has no root to go on
    /// from.
    pub(crate) absent: bool,
    /// The expression head's thread before the query has navigated
    /// (spec: Expression Head; the user's ruling of 2026-12-08,
    /// IM13: "= means no data is looked at, therefore there is no
    /// root to speak of"). It is unplaced as a reduction's thread
    /// is, and differs in two things: a path written with no anchor
    /// goes on from the root without a word, that being the head's
    /// own rule and no restart, and a read of the thread's node is
    /// told in the head's words when the run ends (NOT_A_NODE),
    /// where a reduction's is told in its own (it answered null in
    /// silence until 0.80). A navigation, a reduction and a
    /// re-seating each make the attachment anew, so the mark ends
    /// with the first of them.
    pub(crate) head: bool,
    /// The walk that ended here (spec: Edge facts): set at a
    /// quantified group's exit, read by the one command after it
    /// (`$iter`, `$steps`, `$total`, `@total`), cleared when that
    /// command has run.
    ///
    /// Behind a pointer: the facts are four lists and a budget, set
    /// on the threads of a group's exit alone, and every thread
    /// carried their room through every command.
    pub(crate) walk: Option<Box<WalkFacts>>,
    /// The thread's lineage for `@| threads` (spec: The Pipeline,
    /// the thread tree): None unless the run records it.
    pub(crate) trail: Option<std::sync::Arc<crate::graph::threads::Trail>>,
    /// The groups the path's last pattern match bound, carried from
    /// the step whose predicate matched to the thread made at the
    /// path's end (spec: the pattern comparison, the captures are
    /// "bound per thread and carried like the capsa"). A walk's
    /// alone: a thread keeps its captures in its own field. They
    /// were kept by node in the run, so a match on a step that is
    /// not the path's last bound nothing, and a step of another
    /// branch read a match it did not make (the review of
    /// 2026-12-17, graph B9).
    pub(crate) captured: Option<std::sync::Arc<crate::pipeline::Captured>>,
}

/// What a walk knows of the edge it crossed (spec: Edge facts): the
/// round in which it was crossed, the steps the walk had taken
/// through it, and under a budget the weight summed so far — the
/// base value, and the magnitude and unit as the budget wrote them.
#[derive(Clone, Debug)]
pub(crate) struct WalkFacts {
    /// The rounds of the nest of groups, outermost first: the last
    /// is this walk's own (`$iter`), the one before it the group
    /// around it (`$iter2`).
    pub(crate) rounds: Vec<usize>,
    /// The steps the path had taken where each walk of the nest
    /// began, beside its round.
    pub(crate) starts: Vec<usize>,
    pub(crate) steps_taken: usize,
    /// (base value, base unit, written magnitude, written unit)
    pub(crate) total: Option<(f64, String, f64, String)>,
    /// The costs under every brace in brace order (spec: Def. Walk,
    /// the braces stack): a count brace's step count, a budget brace's
    /// cost as a quantity; one entry under a single brace.
    pub(crate) costs: Vec<Value>,
    /// The total and the costs of the walks around this one, the
    /// outermost group's first, each by its own braces: what
    /// `$total2` and `@total2` read.
    #[allow(clippy::type_complexity)]
    pub(crate) outer: Vec<(Option<(f64, String, f64, String)>, Vec<Value>)>,
    /// A digest of the walk's history (the nodes it crossed), so
    /// two walks ending alike stay two threads (spec: Expansion
    /// paths).
    pub(crate) trail: u64,
}

/// The rounds are no part of a walk's identity: one sequence of
/// edges is one walk however a nested group divides it into
/// repetitions.
impl PartialEq for WalkFacts {
    fn eq(&self, other: &Self) -> bool {
        self.steps_taken == other.steps_taken
            && self.total == other.total
            && self.costs == other.costs
            && self.outer == other.outer
            && self.trail == other.trail
    }
}

impl crate::thread::WalkLevels for WalkFacts {
    fn rounds(&self) -> &[usize] {
        &self.rounds
    }
    fn steps_at(&self, level: usize) -> usize {
        self.steps_taken
            .saturating_sub(self.starts.get(level).copied().unwrap_or(0))
    }
    /// `$iter`, `$steps`, `$total` (null outside a budget, and at
    /// the start under a rule that has no zero), `@total`. Until
    /// 0.73 they were read off the edge: `$-:round`, `$-:steps`,
    /// `$-:total`, `$-:costs`.
    fn fact(&self, fact: crate::syntax::ast::WalkFact) -> Value {
        use crate::syntax::ast::WalkFact;
        match fact {
            WalkFact::Iter => Value::Int(self.rounds.last().copied().unwrap_or(0) as i64),
            WalkFact::Steps => {
                Value::Int(self.steps_at(self.rounds.len().saturating_sub(1)) as i64)
            }
            WalkFact::Total => match &self.total {
                Some((value, base, mag, unit)) => Value::Quantity {
                    value: *value,
                    base: base.clone(),
                    written: Some((*mag, unit.clone().into())),
                    glued: false,
                },
                None => Value::Null,
            },
            WalkFact::Totals => Value::list(self.costs.clone()),
        }
    }
    /// A fact of the walk at `level` of the nest: this walk's own at
    /// the last level, and for a group around it the round, the steps
    /// since that walk began, and the total and the costs under that
    /// group's own braces.
    fn fact_at(&self, level: usize, fact: crate::syntax::ast::WalkFact) -> Option<Value> {
        use crate::syntax::ast::WalkFact;
        if level + 1 == self.rounds.len() {
            return Some(self.fact(fact));
        }
        let (total, costs) = self.outer.get(level)?;
        Some(match fact {
            WalkFact::Iter => Value::Int(self.rounds.get(level).copied().unwrap_or(0) as i64),
            WalkFact::Steps => Value::Int(self.steps_at(level) as i64),
            WalkFact::Total => match total {
                Some((value, base, mag, unit)) => Value::Quantity {
                    value: *value,
                    base: base.clone(),
                    written: Some((*mag, unit.clone().into())),
                    glued: false,
                },
                None => Value::Null,
            },
            WalkFact::Totals => Value::list(costs.clone()),
        })
    }
    fn same(&self, other: &Self) -> bool {
        self.rounds == other.rounds
            && self.starts == other.starts
            && self.steps_taken == other.steps_taken
            && self.trail == other.trail
    }
}

/// What a scope says of the graph's state beyond the attachment it
/// borrows: whether it belongs to a thread standing on its node —
/// what a `$$`-wrapped node operand (`_::prop`, `_/child::x`) reads
/// one scope out. `None` for navigation scopes.
#[derive(Clone, Copy, Default)]
pub(crate) struct GraphView {
    pub(crate) node: Option<NodeId>,
}

impl crate::thread::Attachment for GraphExt {
    type View = GraphView;
    type Crossing = EdgeCtx;
    type Walk = WalkFacts;
    fn walk_exit(&self) -> Option<(&EdgeCtx, &WalkFacts)> {
        let facts = self.walk.as_deref()?;
        self.arrived.first().map(|e| (e, facts))
    }
    fn walk_facts(&self) -> Option<&WalkFacts> {
        self.walk.as_deref()
    }
    fn end_walk(&mut self) {
        self.walk = None;
    }
    fn steps_taken(&self) -> Option<usize> {
        self.steps
    }
    fn lose_path(&mut self) {
        self.steps = None;
    }
    fn crossing(&self) -> Option<&EdgeCtx> {
        self.arrived.first()
    }
    fn gather(&mut self, other: GraphExt) {
        for e in other.arrived {
            if !self.arrived.contains(&e) {
                self.arrived.push(e);
            }
        }
    }
    fn crossing_key(&self) -> Option<String> {
        self.arrived.first().map(|e| {
            format!(
                "{}:{}:{}:{}",
                e.source.0,
                e.label,
                e.target.0,
                e.row.map_or(0, |r| r.0)
            )
        })
    }
    type Witness = [Option<NodeId>];
    type Key = NodeId;
    fn view(&self) -> GraphView {
        GraphView {
            node: (!self.unplaced).then_some(self.node),
        }
    }
    fn key(&self) -> NodeId {
        self.node
    }
    fn bare(&self) -> GraphExt {
        GraphExt {
            unplaced: self.unplaced,
            absent: self.absent,
            head: self.head,
            steps: self.steps,
            ..GraphExt::continuing(self.node)
        }
    }
    fn standing(view: &GraphView) -> bool {
        view.node.is_some()
    }
}

impl GraphExt {
    /// Standing at `node` after `steps` steps (`None` for a thread
    /// that stands for many paths), with nothing pocketed, witnessed
    /// or arrived by. Every input is an argument.
    pub(crate) fn standing(node: NodeId, steps: Option<usize>) -> GraphExt {
        GraphExt {
            node,
            steps,
            bindings: Vec::new(),
            arrived: Vec::new(),
            unplaced: false,
            absent: false,
            head: false,
            walk: None,
            trail: None,
            captured: None,
        }
    }

    /// Standing at `node`, continuing the count of steps of the
    /// thread in whose evaluation this one is made (a subcontext, a
    /// state of a navigation): the count is the run's, read here.
    /// (This was `at(node)`, which looked pure; a caller with a
    /// count of its own in hand took the run's without seeing it.)
    pub(crate) fn continuing(node: NodeId) -> GraphExt {
        GraphExt::standing(node, crate::pipeline::steps_base())
    }

    /// Standing nowhere: the thread a reduction leaves.
    pub(crate) fn unplaced(root: NodeId) -> GraphExt {
        GraphExt {
            unplaced: true,
            walk: None,
            // a reduction's thread stands for many paths
            steps: None,
            ..GraphExt::continuing(root)
        }
    }

    /// The neighbour that is not there: unplaced, and read as
    /// nothing.
    pub(crate) fn absent(root: NodeId) -> GraphExt {
        GraphExt {
            absent: true,
            ..GraphExt::unplaced(root)
        }
    }
}

/// The node a value names, when the value is a reference.
pub(crate) fn ref_node(v: &Value) -> Option<NodeId> {
    match v {
        Value::Node(n) => Some(NodeId(n.id)),
        _ => None,
    }
}

/// Every node a regula's value refers to: the one of a reference,
/// each of a list of references (the marks `@| collapse` gathered
/// from the threads it folded), none of any other value.
pub(crate) fn ref_nodes(v: &Value) -> Vec<NodeId> {
    match v {
        Value::Node(n) => vec![NodeId(n.id)],
        Value::List(items) => items.iter().filter_map(ref_node).collect(),
        _ => Vec::new(),
    }
}

/// The nodes of the regula `name` points at, read as a mark. A
/// regula that holds a value has no node side: the read refuses the
/// run (ruling 2026-11-11), where it answered nothing. A thread on
/// which the name is not pushed at all is still a miss.
fn mark_nodes(name: &str, value: &Value) -> Vec<NodeId> {
    let nodes = ref_nodes(value);
    let reference = matches!(value, Value::Node(_))
        || matches!(value, Value::List(items) if !items.is_empty() && nodes.len() == items.len());
    if !reference {
        crate::value::ambient::record_refusal(crate::syntax::ast::value_read_as_mark(name));
    }
    nodes
}

/// The references a register holds, in the order of the pushes: the node side
/// of the capsa (`$$.N`, `((.N))`, `(@)`).
pub(crate) fn references(register: &[Reg]) -> impl Iterator<Item = NodeId> + '_ {
    register.iter().flat_map(|r| ref_nodes(&r.value))
}

/// A reference to `node` (spec: The Capsa, "Node references"): its
/// coordinate and its locator, the source and the path as data
/// provenance gives them, `/lib/books/2` under the mount `lib`,
/// else the name path. A provenance path of `/` alone says the node
/// is its source's root (a web page within its URL) and locates
/// nothing in the arbor: the name path then. A node a model
/// elevates is read from no mount: its provenance names the data its
/// value was read from, which is no place of the node, and the
/// reference is its own path in the arbor. No provenance is asked for
/// it, so a run that refers to such a node finds no origin of it.
///
/// Until 0.78 the locator was the path without the source, so under
/// a named mount a reference printed `/books/2` where the same node
/// as a result printed `/lib/books/2` (the node columns of
/// `@| edges` and `@| nodes` among them).
pub(crate) fn node_ref(adapter: &impl ArborAdapter, node: NodeId) -> Value {
    if adapter.elevated(node) {
        return Value::Node(crate::value::NodeRef::new(
            node.0,
            locator_path(adapter, node),
        ));
    }
    let own = resolved_provenance(adapter, node).first();
    let locator = match own.path.as_deref() {
        None | Some("/") => ancestor_path(adapter, node, |a, n| a.name(n)),
        Some(path) => own.locator().unwrap_or_else(|| path.to_string()),
    };
    Value::Node(crate::value::NodeRef::new(node.0, locator))
}

/// The regula a mark files: a reference to `node` under `name`
/// (`.name` is `.name($$_)`), its provenance the node itself.
pub(crate) fn mark_reg(adapter: &impl ArborAdapter, node: NodeId, name: Option<String>) -> Reg {
    Reg {
        name,
        value: node_ref(adapter, node),
        prov: Prov::at(node.into(), command_now()),
        site: Origin::at(node.into(), command_now()),
        placed: true,
    }
}

impl From<NodeId> for Position {
    fn from(n: NodeId) -> Position {
        Position(n.0)
    }
}

impl From<Position> for NodeId {
    fn from(p: Position) -> NodeId {
        NodeId(p.0)
    }
}

/// A thread of the graph: the engine's thread with the
/// graph's state attached.
pub(crate) type GraphThread = Thread<GraphExt>;

/// Whether a path is refused for want of a source, the run being of
/// a query that opens with an expression head: such a query has no
/// source, so no root and no node to step from, and it navigates
/// nowhere (the user's rulings of 2026-12-22, "When a query starts
/// with \"=\", it sees no source - no root, no navigation, nothing.
/// All that query can do is work in value mode. No navigation. Not in
/// an argument `sum(/books/...)`, not after a pipe, none", and of the
/// way to hold it: "set the root and the position to null [...] that
/// would immediately trigger an error"). The run is refused with the
/// path as written, and the caller walks nothing.
///
/// A path is one that takes a step, from wherever it starts, or that
/// starts at the root or at a node named by its identifier. A read
/// of the thread's own node takes no step and is the reads' to
/// answer (null, and told: NOT_A_NODE), and a mark read bare is a
/// reference the thread holds.
///
/// Until 0.80 a path in a head or after it went on from the root of
/// whatever source the run was given: `= sum(/books/*::stock)` read
/// the source, and with no source answered null in silence.
pub(crate) fn refused_without_source(anchor: &Anchor, steps: &[PathElem]) -> bool {
    if !crate::pipeline::no_source() {
        return false;
    }
    let path = crate::syntax::unparse::elems(steps);
    let written = match anchor {
        // (the root with no step is the placeholder a head opens
        // with, or the root named: [`rootless`], [`refused_root`])
        Anchor::Root if steps.is_empty() => return false,
        Anchor::Root => format!("^{path}"),
        // (an identifier with no step after it is refused where it
        // names a node: [`anchor_nodes`], which first tells a value
        // that is never an identifier, NOT_AN_ID)
        Anchor::Id(_) if steps.is_empty() => return false,
        Anchor::Id(_) => format!("(( ... )){path}"),
        _ if !steps.is_empty() => path,
        _ => return false,
    };
    refuse_without_source(&written);
    true
}

/// The refusal of [`refused_without_source`], with the path as
/// written.
fn refuse_without_source(written: &str) {
    crate::value::ambient::record_refusal(format!(
        "'{written}': a query that opens with an expression head, '= ...', reads no \
         source and navigates nowhere: it has no root and no node to step from. A query \
         that navigates opens at the root, '^ | ...', or with its path"
    ));
}

/// Whether the anchor is the root with no step in a run that has no
/// source ([`refused_without_source`]). There is no root there. It
/// is either the placeholder a head opens with, met again where a
/// fragment that is a head stands as an operand (`def &three: = 3;
/// = &three + 1`), and then the thread stands on no node as the
/// head's own does; or it is the root named, `^::title`, `| ^`,
/// which the caller that knows refuses ([`refused_root`]).
pub(crate) fn rootless(anchor: &Anchor, steps: &[PathElem]) -> bool {
    crate::pipeline::no_source() && matches!(anchor, Anchor::Root) && steps.is_empty()
}

/// Refuse the root named in a run that has no source, `^` with what
/// is read of it (`::title`, or nothing where a command stands on
/// it): `true` where it was the root and the run is refused.
///
/// What is read is written out only for the refusal. (It was handed
/// over as a text, which every read of a property and every thread
/// of a command that steps wrote first: an allocation and the
/// printer for each row of a scan, about 1,200 instructions a row,
/// and two of the nine counts 12% over 0.79.0.)
pub(crate) fn refused_root(
    anchor: &Anchor,
    steps: &[PathElem],
    read: impl FnOnce() -> String,
) -> bool {
    if !rootless(anchor, steps) {
        return false;
    }
    refuse_without_source(&format!("^{}", read()));
    true
}

/// The nodes a relative operand starts from: a
/// group's members when the thread is a group and the anchor is
/// the current node, else the anchor's own resolution.
pub(crate) fn operand_from(
    adapter: &impl ArborAdapter,
    anchor: &Anchor,
    current: NodeId,
    trace: &Trace,
    bound: &[Option<NodeId>],
    scope: Scope<'_, GraphExt>,
) -> Vec<NodeId> {
    if matches!(anchor, Anchor::Current) && !scope.members.is_empty() {
        return scope.members.iter().map(|m| m.ext.node).collect();
    }
    anchor_nodes(adapter, anchor, current, trace, bound, scope)
}

/// The nodes an anchor starts navigation from, resolved against a
/// thread's mark array. Singular anchors yield at most one node;
/// the plural forms yield every match in push order (the caller
/// forks one thread per node); a miss yields nothing, never an
/// error.
pub(crate) fn anchor_nodes(
    adapter: &impl ArborAdapter,
    anchor: &Anchor,
    current: NodeId,
    trace: &Trace,
    bound: &[Option<NodeId>],
    scope: Scope<'_, GraphExt>,
) -> Vec<NodeId> {
    let register = scope.register;
    match anchor {
        Anchor::Current => vec![current],
        Anchor::Root => vec![adapter.root()],
        // `((!expr))` — coordinates stood on again: every id the
        // expression yields (an integer, a coordinate record's
        // `id`, a list of either), deduplicated; an id the adapter
        // never minted is no node. The reads the anchor makes are
        // not origins.
        Anchor::Id(op) => {
            let vs = discard(|| eval_operand_at(adapter, current, op, trace, bound, scope));
            let mut ids: Vec<NodeId> = Vec::new();
            // The values of a kind that is never an id (NOT_AN_ID;
            // the user's ruling of 2026-11-28): how many, and the
            // first. `((!x))`, a doubled group around a negation,
            // reads as the anchor and stood on no node in silence.
            let mut never: (usize, Option<&Value>) = (0, None);
            fn collect<'v>(
                v: &'v Value,
                out: &mut Vec<NodeId>,
                never: &mut (usize, Option<&'v Value>),
            ) {
                match v {
                    Value::Int(n) if *n >= 0 => out.push(NodeId(*n as u64)),
                    Value::Node(n) => out.push(NodeId(n.id)),
                    // a null asks for no node, and a negative
                    // integer is a coordinate no node carries, as a
                    // stale one is: both silent
                    Value::Null | Value::Int(_) => {}
                    // A text that writes a whole number is the id it
                    // writes, as it is that number in a comparison
                    // and in arithmetic (the user's ruling of
                    // 2026-11-28, relayed by lang: "agreed"): a
                    // coordinate that came back through a CSV or a
                    // program's lines is such a text. (The anchor was
                    // the one place that read it as no number, and
                    // stood on no node.)
                    Value::Str(_) if matches!(v.numeric_reading(), Some(Value::Int(_))) => {
                        if let Some(Value::Int(n)) = v.numeric_reading()
                            && n >= 0
                        {
                            out.push(NodeId(n as u64));
                        }
                    }
                    Value::Record(fields) => {
                        match fields.iter().find(|(k, _)| k == "id") {
                            Some((_, id)) => collect(id, out, never),
                            // a record that holds no `id`
                            None => {
                                never.0 += 1;
                                never.1.get_or_insert(v);
                            }
                        }
                    }
                    Value::List(items) => items.iter().for_each(|i| collect(i, out, never)),
                    // a boolean, a text, a float, an instant, a
                    // period, a quantity, anything else
                    _ => {
                        never.0 += 1;
                        never.1.get_or_insert(v);
                    }
                }
            }
            for v in &vs {
                collect(v, &mut ids, &mut never);
            }
            if let (count, Some(first)) = never {
                crate::value::ambient::not_an_id(
                    &crate::syntax::unparse::operand(op),
                    count,
                    first,
                );
            }
            let nodes: Vec<NodeId> = dedup(ids)
                .into_iter()
                .filter(|&n| adapter.has_node(n))
                .collect();
            // In a run that has no source an identifier names no node
            // to stand on ([`refused_without_source`]): the run is
            // refused where one would have.
            if !nodes.is_empty() && crate::pipeline::no_source() {
                refuse_without_source("(( ... ))");
                return Vec::new();
            }
            nodes
        }
        // The node side of the capsa (spec: The Capsa): `$$.name`
        // is the latest regula under the name, dereferenced —
        // nothing when a value was pushed under it last (one name
        // pool); `$$.N` the N-th reference in the order of the pushes, `$$.`
        // the latest reference.
        Anchor::Mark(m) => register
            .iter()
            .rev()
            .find(|r| r.name.as_deref() == Some(m))
            .map(|r| mark_nodes(m, &r.value))
            .unwrap_or_default(),
        Anchor::MarkIndex(n) => references(register).nth(n - 1).into_iter().collect(),
        Anchor::MarkTop => references(register).last().into_iter().collect(),
        Anchor::MarkBack(n) => references(register)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .nth(n - 1)
            .into_iter()
            .collect(),
        Anchor::MarksAll => references(register).collect(),
        Anchor::MarksNamed(m) => {
            // the name's latest regula decides whether it is a mark
            // at all; the shadowed ones under it are read as they are
            if let Some(latest) = register.iter().rev().find(|r| r.name.as_deref() == Some(m)) {
                mark_nodes(m, &latest.value);
            }
            register
                .iter()
                .filter(|r| r.name.as_deref() == Some(m))
                .flat_map(|r| ref_nodes(&r.value))
                .collect()
        }
        // `$-:source` / `$-:target` — an end of the arrived-by edge
        // (spec: Edge facts), in the declaration's orientation;
        // nothing where no edge has been walked.
        Anchor::EdgeEnd(end) => scope
            .crossing
            .map(|e| match end {
                End::Source => e.source,
                End::Target => e.target,
            })
            .into_iter()
            .collect(),
    }
}

/// The edge the current thread most recently walked — the `$-`
/// operand's referent, defined after every step (a step walks a
/// labeled edge; the tree is the distinguished subset). Crosslink
/// and resolution steps carry their stored label and direction;
/// structural relations carry the engine-reserved bracketed labels
/// (`[child]`, `[parent]`, `[next]`, `[prev]`) in walked direction —
/// brackets cannot appear in a bare name, so the namespace cannot
/// collide with adapter labels.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct EdgeCtx {
    pub(crate) source: NodeId,
    pub(crate) label: String,
    pub(crate) target: NodeId,
    /// The edge's identity where the edge is a node of its own: the
    /// row of an edge-declared table (spec: Edge rows). Two rows on
    /// one leg are two edges, told apart here; its cells are the
    /// edge's properties. `None` for an edge that is nothing but a
    /// link, whose properties the adapter answers by the triple.
    pub(crate) row: Option<NodeId>,
}

/// An edge as a key: its two ends, its label, and the row that is the
/// edge where it is one. Two rows on one leg are two edges, so the
/// row belongs to the key (a key built by hand once left it out).
pub(crate) type EdgeKey = (NodeId, String, NodeId, Option<NodeId>);

impl EdgeCtx {
    /// The edge's key, built in this one place.
    pub(crate) fn key(&self) -> EdgeKey {
        (self.source, self.label.clone(), self.target, self.row)
    }

    /// The edge's property `name`: the row's cell where the edge is
    /// a row, else what the adapter keeps on the link.
    pub(crate) fn property(&self, adapter: &impl ArborAdapter, name: &str) -> Option<Value> {
        match self.row {
            Some(row) => adapter.property(row, name),
            None => adapter.link_property(self.source, &self.label, self.target, name),
        }
    }

    /// The names of the edge's properties, as `property`.
    pub(crate) fn property_names(&self, adapter: &impl ArborAdapter) -> Vec<String> {
        match self.row {
            Some(row) => adapter.property_names(row),
            None => adapter.link_property_names(self.source, &self.label, self.target),
        }
    }

    /// The edge's declared weights (spec: the edge model), crossed
    /// `forward` from its source to its target or against it.
    pub(crate) fn weights(&self, adapter: &impl ArborAdapter, forward: bool) -> Vec<Value> {
        adapter.edge_weights(self.source, &self.label, self.target, self.row, forward)
    }
}

/// The engine-reserved structural edge labels.
pub(crate) const CHILD: &str = "[child]";

pub(crate) const PARENT: &str = "[parent]";

pub(crate) const NEXT: &str = "[next]";

pub(crate) const PREV: &str = "[prev]";

/// The default projection of `node` as a property: the property with
/// the empty name (the user's ruling of 2026-12-22, AT3; spec:
/// Digests). A node that lists a property under the empty name (a
/// member of a JSON object whose key is the empty text) has that one,
/// the two being one property.
pub(crate) fn default_property(adapter: &impl ArborAdapter, node: NodeId) -> Option<Value> {
    if let Some(own) = adapter
        .default_value(node)
        .filter(|v| !matches!(v, Value::Null))
    {
        return Some(own);
    }
    // A member under the empty name is that property (the bare `::`
    // of `{"": "anon"}`). The node is asked for the one name and
    // nothing else of it: what a node is, its traits or its children,
    // a composing layer answers by opening a file under its notation,
    // and a value that is null opens nothing.
    adapter
        .property(node, "")
        .filter(|v| !matches!(v, Value::Null))
}

/// The names of a node's record, which `| %` reads and `:props`
/// lists: the default projection under the empty name, first, where
/// the node has one, then the properties its adapter lists. The
/// record held the adapter's list alone, so a paragraph's was `%()`
/// and an element's had its attributes and no text.
pub(crate) fn record_names(adapter: &impl ArborAdapter, node: NodeId) -> Vec<String> {
    let mut names = adapter.property_names(node);
    if !names.iter().any(String::is_empty) && default_property(adapter, node).is_some() {
        names.insert(0, String::new());
    }
    names
}

/// The core fields every node answers (`:fields`, as projection
/// values), in the order
/// `core_meta` reads them; an unknown `:key` is refused naming them.
pub(crate) const CORE_FIELDS: &[&str] = &[
    "name",
    "id",
    "index",
    "depth",
    "parent-name",
    "parent-id",
    "parent-index",
    "n-children",
    "n-descendants",
    "n-siblings",
    "traits",
    "kind",
    "props",
    "meta",
    "fields",
    "is-leaf",
    "is-root",
    "is-first-child",
    "is-last-child",
    "is-top-level",
    "is-non-tree",
    "name-path",
    "index-path",
    "id-path",
    "source",
    "path",
    "instant",
    "dpid",
    "claim",
    "provenance",
    "%provenance",
    "@provenance",
    "origin",
    "%origin",
    "@origin",
    "elided",
    "node-digest",
    "ancestry-digest",
    "subtree-digest",
];

/// The core fields (`:key`), the fields the engine gives every
/// node, derived from the navigation surface and independent of the
/// adapter's domain.
pub(crate) fn core_meta(adapter: &impl ArborAdapter, node: NodeId, key: &str) -> Option<Value> {
    let index = || index_of(adapter, node);
    // A node outside the tree, or beneath one: the components that
    // locate a node from the root answer null for it, and it is no
    // root (spec: Non-tree nodes; a parentless node answered the
    // root's own path, depth 0 and `:is-root` true).
    let outside = || outside_the_tree(adapter, node);
    let n_siblings = || {
        adapter
            .parent(node)
            .map(|p| adapter.children(p).len().saturating_sub(1))
    };
    match key {
        // identity is intrinsic (ruling 2026-11-06): a role's node
        // answers the source's name, id and path
        "name" => Some(
            adapter
                .name(adapter.intrinsic(node))
                .map_or(Value::Null, Value::Str),
        ),
        "id" => Some(Value::Int(adapter.intrinsic(node).0 as i64)),
        "index" => Some(index().map_or(Value::Null, |i| Value::Int(i as i64))),
        "depth" if outside() => Some(Value::Null),
        "depth" => Some(Value::Int(depth_of(adapter, node) as i64)),
        "parent-name" => Some(
            adapter
                .parent(node)
                .and_then(|p| adapter.name(p))
                .map_or(Value::Null, Value::Str),
        ),
        "parent-id" => Some(
            adapter
                .parent(node)
                .map_or(Value::Null, |p| Value::Int(p.0 as i64)),
        ),
        "parent-index" => Some(
            adapter
                .parent(node)
                .and_then(|p| index_of(adapter, p))
                .map_or(Value::Null, |i| Value::Int(i as i64)),
        ),
        "n-children" => Some(Value::Int(adapter.children(node).len() as i64)),
        "n-descendants" => Some(Value::Int(n_descendants(adapter, node) as i64)),
        "n-siblings" => Some(n_siblings().map_or(Value::Null, |n| Value::Int(n as i64))),
        // The inspection fields (draft 164): the names of the three
        // ladders, each listable from the node.
        "props" | "properties" => Some(Value::list(
            record_names(adapter, node)
                .into_iter()
                .map(|k| Value::projection(2, k))
                .collect(),
        )),
        "meta" | "metadata" => Some(Value::list(
            adapter
                .metadata_keys(node)
                .into_iter()
                .map(|k| Value::projection(3, k))
                .collect(),
        )),
        "fields" => Some(Value::list(
            CORE_FIELDS
                .iter()
                .map(|k| Value::projection(1, *k))
                .collect(),
        )),
        "traits" => Some(Value::list(
            adapter.traits(node).into_iter().map(Value::Str).collect(),
        )),
        // The kind (spec: Traits): the first trait, the one word
        // that says what the node is in its adapter's model. A node
        // may carry no trait (the user's ruling of 2026-12-22: the
        // container that holds its members under names, a JSON
        // object, is the plain node): its kind is the word `node`,
        // which is no trait, so `<node>` selects no such node and
        // `<!*>` selects exactly such nodes.
        "kind" => Some(Value::Str(
            adapter
                .traits(node)
                .into_iter()
                .next()
                .unwrap_or_else(|| "node".to_string()),
        )),
        "is-leaf" => Some(Value::Bool(adapter.children(node).is_empty())),
        "is-root" => Some(Value::Bool(adapter.parent(node).is_none() && !outside())),
        "is-first-child" => Some(Value::Bool(index() == Some(1))),
        "is-last-child" => Some(Value::Bool(
            matches!((index(), n_siblings()), (Some(i), Some(n)) if i == n + 1),
        )),
        "is-top-level" => Some(Value::Bool(depth_of(adapter, node) == 1 && !outside())),
        // A node outside the tree: one the adapter declares so
        // (joined to the tree by crosslinks alone), or one that
        // stands beneath such a node.
        "is-non-tree" => Some(Value::Bool(outside())),
        // Root-relative location paths, one token per level.
        "name-path" | "index-path" | "id-path" if outside() => Some(Value::Null),
        "name-path" => Some(Value::Str(ancestor_path(adapter, node, |a, n| a.name(n)))),
        "index-path" => Some(Value::Str(ancestor_path(adapter, node, |a, n| {
            index_of(a, n).map(|i| i.to_string())
        }))),
        "id-path" => Some(Value::Str(ancestor_path(adapter, node, |_, n| {
            Some(n.0.to_string())
        }))),
        // Data provenance: the layered, adapter-supplied triple and
        // its composite. Absent components answer null — a stated
        // absence, never the invocation clock.
        // (the run's one source mounted alone has a name too, which
        // no layer answers: `reader_source`. A node that its adapter
        // made, from a value or outright, was read from no source:
        // its entries are its value's and name their sources
        // already, and where it has none, a node made from a literal
        // and a model's container, its source is null. It answered
        // the lone source's name there.)
        "source" => {
            let source = resolved_provenance(adapter, node).first().source;
            Some(
                match adapter.elevated(node) {
                    true => source,
                    false => super::host::reader_source(source),
                }
                .map_or(Value::Null, Value::Str),
            )
        }
        "path" => Some(
            resolved_provenance(adapter, adapter.intrinsic(node))
                .first()
                .path
                .map_or(Value::Null, Value::Str),
        ),
        // The instant of a datum with several sources is its newest.
        "instant" => Some(resolved_provenance(adapter, node).instant_max().map_or(
            Value::Null,
            |(secs, nanos, offset_min)| Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            },
        )),
        "dpid" => Some(
            resolved_provenance(adapter, node)
                .first()
                .dpid
                .map_or(Value::Null, Value::Str),
        ),
        // What the datum's own record declares of its source, kept
        // apart from `:source` (spec: Data Provenance): a record of
        // several sources lists them in its order, separated by `;`.
        "claim" => Some(
            resolved_provenance(adapter, node)
                .own()
                .claim
                .map_or(Value::Null, Value::Str),
        ),
        // The composite: `?` and the node's locator, the instant
        // after `@`, the identifier after `#` and the node's ancestry
        // digest after `##`. A node has one entry, its own (spec:
        // Data Provenance): where a record declares several sources
        // of the datum, they are the data's claim and the entry is
        // one still. Until 0.78 the line listed them,
        // `?a@ts#x;b#y;+N`, and until 0.80 it bore no digest.
        //
        // A node made from a value, as a model elevates one, was read
        // from no mount and answers as that value does, the three
        // keys alike: an entry for each origin of the value, the
        // record of the first with the whole string as its `text`,
        // and nothing for a value that has no origin (spec: Elevation
        // and aliasing; the user's ruling of 2026-12-23). Until 0.80
        // it answered one entry, a derivation.
        "provenance" | "%provenance" | "@provenance" if adapter.elevated(node) => {
            origins_meta(adapter, &adapter.elevated_from(node), key)
        }
        "provenance" => Some(
            own_entry(adapter, node)
                .0
                .canonical()
                .map_or(Value::Null, Value::Str),
        ),
        // The shaped keys: `%` the record, `@` the
        // list — of the provenance entries, and of the origin
        // coordinates. A node's origin is itself, at command 0.
        // (the record has one shape on a node and on a value: the
        // anchoring entry's five components, then the count the
        // bound dropped and the canonical text; spec: Data
        // Provenance. Until 0.77 a node's had the five alone.)
        "%provenance" => {
            let (own, elided) = own_entry(adapter, node);
            let Value::Record(mut fields) = prov_record(&own) else {
                unreachable!("prov_record builds a record")
            };
            fields.push(("elided".to_string(), Value::Int(elided as i64)));
            fields.push((
                "text".to_string(),
                own.canonical().map_or(Value::Null, Value::Str),
            ));
            Some(Value::Record(fields))
        }
        "@provenance" => Some(Value::list(vec![prov_record(&own_entry(adapter, node).0)])),
        // (the node the thread stands for: a role's node answers the
        // source node it aliases, as `:id` does)
        "origin" => Some(Value::Int(adapter.intrinsic(node).0 as i64)),
        "%origin" => Some(origin_record(Origin::at(adapter.intrinsic(node).into(), 0))),
        "@origin" => Some(Value::list(vec![origin_record(Origin::at(
            adapter.intrinsic(node).into(),
            0,
        ))])),
        "elided" => Some(Value::Int(resolved_provenance(adapter, node).elided as i64)),
        // The three digests (spec: Digests; the user's rulings of
        // 2026-12-22, AT3), each computed here, where it is read,
        // and nowhere else: a query that reads none computes none.
        // Null where the digest is taken over a node whose record
        // holds a value with no text.
        "node-digest" => {
            Some(super::digest::node_digest(adapter, node).map_or(Value::Null, Value::Str))
        }
        "ancestry-digest" => {
            Some(super::digest::ancestry_digest(adapter, node).map_or(Value::Null, Value::Str))
        }
        "subtree-digest" => {
            Some(super::digest::subtree_digest(adapter, node).map_or(Value::Null, Value::Str))
        }
        _ => None,
    }
}

/// A root-relative path to `node`: one token per level from `token`
/// (a name, a 1-based index, or an id), `/`-joined with a leading
/// slash. The unnamed root contributes no segment, so the path starts
/// at its first named descendant, matching the adapter locators.
pub(crate) fn ancestor_path<A: ArborAdapter>(
    adapter: &A,
    node: NodeId,
    token: impl Fn(&A, NodeId) -> Option<String>,
) -> String {
    let mut parts = Vec::new();
    let mut cur = Some(node);
    while let Some(n) = cur {
        if adapter.parent(n).is_none() {
            break; // the root itself has no segment
        }
        if let Some(t) = token(adapter, n) {
            parts.push(t);
        }
        cur = adapter.parent(n);
    }
    parts.reverse();
    format!("/{}", parts.join("/"))
}

/// Whether `node` stands outside the tree: the top of its chain of
/// parents is not the root. (A non-tree node has no parent; what it
/// holds has one, and is outside the tree with it.)
pub(crate) fn outside_the_tree(adapter: &impl ArborAdapter, node: NodeId) -> bool {
    let mut top = node;
    while let Some(p) = adapter.parent(top) {
        top = p;
    }
    top != adapter.root()
}

/// 1-based position of `node` among its parent's children.
pub(crate) fn index_of(adapter: &impl ArborAdapter, node: NodeId) -> Option<usize> {
    let parent = adapter.parent(node)?;
    siblings_of(adapter, parent)
        .iter()
        .position(|&c| c == node)
        .map(|i| i + 1)
}

/// Distance of `node` from the root (root is depth 0).
pub(crate) fn depth_of(adapter: &impl ArborAdapter, node: NodeId) -> usize {
    let mut depth = 0;
    let mut cur = adapter.parent(node);
    while let Some(p) = cur {
        depth += 1;
        cur = adapter.parent(p);
    }
    depth
}

/// Total number of proper descendants of `node`.
pub(crate) fn n_descendants(adapter: &impl ArborAdapter, node: NodeId) -> usize {
    let mut n = 0;
    let mut stack = adapter.children(node);
    while let Some(c) = stack.pop() {
        n += 1;
        stack.extend(adapter.children(c));
    }
    n
}

/// Whether `node`'s name satisfies `matcher`. `Any` and the pattern
/// dot match any node, even an unnamed one (e.g. the root); the other
/// matchers require a name.
pub(crate) fn matches_name(adapter: &impl ArborAdapter, node: NodeId, matcher: &Matcher) -> bool {
    match matcher {
        Matcher::Any | Matcher::Dot => true,
        // A literal name asks the adapter (per-node
        // aliases answer on every axis); patterns test the
        // canonical name only.
        Matcher::Name(n) => adapter.answers_to(node, n),
        _ => adapter
            .name(node)
            .is_some_and(|name| matcher.matches(&name)),
    }
}

/// The sibling of `node` at the given offset (`+1` next, `-1` prev).
pub(crate) fn sibling(adapter: &impl ArborAdapter, node: NodeId, offset: isize) -> Option<NodeId> {
    let parent = adapter.parent(node)?;
    let sibs = siblings_of(adapter, parent);
    let i = sibs.iter().position(|&s| s == node)? as isize + offset;
    if i < 0 {
        return None;
    }
    sibs.get(i as usize).copied()
}

/// The children of `parent`, memoized for the query.
pub(crate) fn siblings_of(adapter: &impl ArborAdapter, parent: NodeId) -> std::rc::Rc<Vec<NodeId>> {
    if let Some(v) = with_graph_run(|s| s.children.get(&parent).cloned()) {
        return v;
    }
    let v = std::rc::Rc::new(adapter.children(parent));
    with_graph_run(|s| {
        // A bound on the memo, as on the regex memo: a query that
        // touches every parent of a huge tree must not keep every
        // child list alive.
        if s.children.len() >= 65_536 {
            s.children.clear();
        }
        s.children.insert(parent, v.clone());
    });
    v
}

/// Reduce depth-tagged matches to the requested reach.
pub(crate) fn by_reach(matches: Vec<(NodeId, usize)>, reach: Reach) -> Vec<NodeId> {
    let extreme = match reach {
        Reach::All => None,
        Reach::Proximal => matches.iter().map(|&(_, d)| d).min(),
        Reach::Distal => matches.iter().map(|&(_, d)| d).max(),
    };
    matches
        .into_iter()
        .filter(|&(_, d)| extreme.is_none_or(|e| d == e))
        .map(|(n, _)| n)
        .collect()
}

/// Deduplicate while preserving first-seen order.
pub(crate) fn dedup(nodes: Vec<NodeId>) -> Vec<NodeId> {
    let mut seen = HashSet::new();
    nodes.into_iter().filter(|n| seen.insert(*n)).collect()
}

/// The witness a scope evaluates under: the one a correlation search
/// tries, else the thread's own.
pub(crate) fn witness_of<'a>(scope: &Scope<'a, GraphExt>) -> &'a [Option<NodeId>] {
    match scope.witness {
        Some(w) => w,
        None => &scope.ext.bindings,
    }
}

#[cfg(test)]
mod scope_size {
    /// A scope is handed by value to every evaluation of every
    /// operand of every row. Up to 256 bytes the compiler copies it
    /// in line; past that each copy is a call. (The counts of
    /// `$NTHREADS` and `$nthreads` took it past: a step's condition
    /// over a million rows cost 4% more instructions, the release
    /// candidate's counts of 2026-12-02.)
    #[test]
    fn a_scope_is_copied_in_line() {
        let size = std::mem::size_of::<crate::pipeline::Scope<'static, super::GraphExt>>();
        assert!(size <= 256, "a scope is {size} bytes");
    }
}
