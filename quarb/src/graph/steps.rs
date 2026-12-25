//! The steps of a path: navigation from a frontier of nodes, axis
//! by axis, the path-pattern groups and their walks, and the
//! predicates applied to what a step reached.

use super::*;
use crate::diagnostic::{FRONTIER_BOUND, QUANTIFIER_BOUND, WALK};
use crate::graph::adapter::{Conjunct, PlanAxis, StepPlan, reference_label};
use crate::syntax::ast::{CostFunction, Quant};
use crate::value::ambient::{record_debug, record_refusal_coded};

/// How a walk numbers the threads that take its elements, for `$THREAD`
/// in a step's predicate (rulings 2026-11-23: "the ordinal of the
/// thread taking the step"; a node under test is no thread until the
/// predicates have passed it).
pub(crate) enum StepOrdinals<'a> {
    /// No thread is numbered: `$THREAD` reads null at its steps.
    None,
    /// One walk by itself: the threads in flight at each element,
    /// from one. The main path, where the number is `$THREAD` (from
    /// the root one thread steps), and a subcontext's own path, where
    /// it is `$thread` (one on its first step, which the thread that
    /// entered takes) and `$THREAD` is that thread's.
    Own,
    /// One of the walks of a navigation resumed after a pipe, which
    /// walks thread by thread: the threads that stood before each
    /// element in the walks before this one. The threads in flight
    /// are numbered across the walks, as the same path written
    /// without the pipe numbers them. Beside them, the count of the
    /// threads that take the path's first step, the context's own
    /// (`$NTHREADS` there); past that step the walks still to come
    /// are not counted.
    Across(&'a mut Vec<usize>, Option<crate::pipeline::Count>),
}

/// Run the navigation path starting from `start`, per-path: each
/// result carries the register its expansion path's pushes built.
/// Paths without pattern pushes carry empty registers and dedup by
/// node — the plain semantics, unchanged. `witness` is the invoking
/// thread's correlation tuple (empty where there is none): step
/// predicates and pattern guards along the way read `$*k` under it.
pub(crate) fn navigate_paths(
    elems: &[PathElem],
    adapter: &impl ArborAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    seed_register: &[Reg],
    node_level: bool,
    trail: Option<std::sync::Arc<crate::graph::threads::Trail>>,
    mut ordinals: StepOrdinals<'_>,
) -> Vec<(GraphExt, Vec<Reg>)> {
    // The frontier: one attachment per path (its node, its marks, the
    // edges it arrived by) with the path's register beside it. The
    // witness rides in the scope's slot, shared by every path.
    let mut ctx: Vec<(GraphExt, Vec<Reg>)> = vec![(
        GraphExt {
            trail,
            // the thread navigating, or 0 at the query's start
            ..GraphExt::continuing(start)
        },
        seed_register.to_vec(),
    )];
    // the lineage's step in progress: the elements since the last
    // mark, one level of the thread tree
    let recording = crate::graph::threads::recording();
    let mut step_text = String::new();
    let mut step_lead = String::new();
    let mut step_lead_open = true;
    let mut step_first = true;
    // whether a step was taken on this path already: until one is,
    // every walk of a resumed navigation stands on its one thread
    let mut stepped = false;
    for (at_elem, elem) in elems.iter().enumerate() {
        let elem_text = if recording {
            crate::syntax::unparse::elem(elem)
        } else {
            String::new()
        };
        if recording && matches!(elem, PathElem::Step(_) | PathElem::Group(_)) {
            crate::syntax::unparse::glue(&mut step_text, &elem_text);
            // the literal part: the elements up to the first wildcard
            if step_lead_open && crate::graph::threads::literal_elem(&elem_text) {
                step_lead.push_str(&elem_text);
            } else {
                step_lead_open = false;
            }
        }
        // A mark pushes a reference to each in-flight path's node.
        if let PathElem::Mark(name) = elem {
            step_text.clear();
            step_lead.clear();
            step_lead_open = true;
            step_first = true;
            for (ext, register) in &mut ctx {
                register.push(mark_reg(adapter, ext.node, name.clone()));
                ext.trail = crate::graph::threads::step(
                    &ext.trail,
                    &elem_text,
                    false,
                    Some(ext.node),
                    None,
                );
            }
            continue;
        }
        // Every thread forks on its own (spec: Expansion paths): two
        // threads merge only when no later read could tell them
        // apart — the same node, the same arriving edge (its
        // identity: parallel edges and different labels stay apart),
        // the same capsa and marks. A step from two threads to one
        // node is two threads, as a join's rows are; a walk's exit
        // is one thread per acyclic walk.
        let mut next: Vec<(Option<usize>, GraphExt, Vec<Reg>)> = Vec::new();
        if let PathElem::Step(step) = elem {
            prefetch_hint(adapter, step, ctx.iter().map(|c| c.0.node));
        }
        // how many threads stood before this element in the walks
        // before this one (this walk's are counted in for the next)
        let before = match &mut ordinals {
            StepOrdinals::None => None,
            StepOrdinals::Own => Some(0),
            StepOrdinals::Across(o, _) => {
                if o.len() <= at_elem {
                    o.resize(at_elem + 1, 0);
                }
                let before = o[at_elem];
                o[at_elem] += ctx.len();
                Some(before)
            }
        };
        // how many threads take the element (`$NTHREADS` in a step's
        // condition, the user's ruling of 2026-12-02): on a path
        // walked by itself the threads in flight; on one resumed
        // after a pipe the context's at the first step, and not at
        // hand after it, the walks being taken one at a time
        let among = match &ordinals {
            StepOrdinals::None => None,
            StepOrdinals::Own => Some(crate::pipeline::Count::Of(ctx.len())),
            StepOrdinals::Across(_, first) if !stepped => *first,
            StepOrdinals::Across(..) => Some(crate::pipeline::Count::AcrossWalks),
        };
        if matches!(elem, PathElem::Step(_) | PathElem::Group(_)) {
            stepped = true;
        }
        for (i, (ext, register)) in ctx.iter().enumerate() {
            let node = ext.node;
            // the number of this thread as it takes the element
            let taking = before.map(|b| b + i + 1);
            match elem {
                // a template hole never reaches a walk: the fill
                // replaces it before anything runs
                PathElem::Hole(_) | PathElem::Param(_) => {}
                PathElem::Step(step) => {
                    // a link step hands its edges over: one thread
                    // per edge (two rows on one leg, a node linked
                    // both ways)
                    // the step's own predicates read the count with
                    // the step being taken (`$STEPS`)
                    // and its ordinal (`$THREAD`), the stepping
                    // thread's: a node under test is no thread yet
                    let _stepping = crate::pipeline::SteppingBase::taking(
                        ext.steps.map(|n| n + 1),
                        taking,
                        among,
                    );
                    let succs: Vec<(NodeId, Option<EdgeCtx>)> = if let Some(edges) =
                        link_edges(adapter, node, step, trace, outer, witness, ext, register)
                    {
                        edges.into_iter().map(|(s, e)| (s, Some(e))).collect()
                    } else {
                        let mut succs = Vec::new();
                        // the branch's last step takes the pipeline's
                        // prefix into its plan (ruling 2026-11-05),
                        // at the top level alone
                        let armed = outer.is_none()
                            && elems.last().is_some_and(|l| std::ptr::eq(l, elem))
                            && crate::pipeline::with_run(|s| s.prefix_limit.is_some());
                        if armed {
                            crate::pipeline::with_run(|s| s.limit_armed = true);
                        }
                        apply_step(
                            adapter, node, step, trace, outer, witness, ext, register, &mut succs,
                        );
                        if armed {
                            crate::pipeline::with_run(|s| s.limit_armed = false);
                        }
                        succs
                            .into_iter()
                            .map(|s| (s, arrived_edge(adapter, node, step, s)))
                            .collect()
                    };
                    if succs.is_empty() {
                        crate::graph::threads::ended(&ext.trail, step_first);
                    }
                    // What the step's predicates bound at each node
                    // it kept goes with the path from here, and a
                    // step that bound nothing hands on what the path
                    // had: taken out of the run's record, which holds
                    // a step's captures by node only while the step
                    // is taken.
                    let bound: Vec<Option<std::sync::Arc<crate::pipeline::Captured>>> = succs
                        .iter()
                        .map(|(s, _)| {
                            crate::pipeline::with_run(|r| r.walk_captures.get(s).cloned())
                                .map(std::sync::Arc::new)
                                .or_else(|| ext.captured.clone())
                        })
                        .collect();
                    crate::pipeline::with_run(|r| {
                        for (s, _) in &succs {
                            r.walk_captures.remove(s);
                        }
                    });
                    next.extend(succs.into_iter().zip(bound).map(|((s, edge), captured)| {
                        let arrived = edge.into_iter().collect();
                        (
                            Some(i),
                            GraphExt {
                                captured,
                                node: s,
                                // every step counts one, a deep
                                // step too (`$STEPS`)
                                steps: ext.steps.map(|n| n + 1),
                                bindings: Vec::new(),
                                arrived,
                                unplaced: false,
                                absent: false,
                                head: false,
                                walk: None,
                                trail: crate::graph::threads::landing(
                                    &ext.trail, step_first, &step_text, &step_lead, s,
                                ),
                            },
                            register.clone(),
                        )
                    }));
                }
                PathElem::Group(group) => {
                    let anchor = |unfolded: bool| GPath {
                        ext: GraphExt {
                            captured: ext.captured.clone(),
                            ..GraphExt::standing(node, ext.steps)
                        },
                        visited: std::sync::Arc::new(vec![node]),
                        register: register.clone(),
                        last_edge: None,
                        set_walk: true,
                        node_level,
                        steps_taken: 0,
                        rounds: Vec::new(),
                        starts: Vec::new(),
                        total: 0.0,
                        costs: Vec::new(),
                        outer: Vec::new(),
                        unpromised: Unpromised::None,
                        way: None,
                        lapses: 0,
                        united: false,
                        unfolded,
                    };
                    // the steps inside read the ordinal of the thread
                    // that entered the group, the same through every
                    // repetition, and so does the group's own guard
                    // (ruling 2026-11-23)
                    let _entering = crate::pipeline::stepping_as(taking, among);
                    let walks = take_group(adapter, group, anchor, trace, outer, witness);
                    if walks.is_empty() {
                        crate::graph::threads::ended(&ext.trail, step_first);
                    }
                    next.extend(walks.into_iter().map(|p| {
                        let arrived = p.last_edge.clone().into_iter().collect();
                        // the walk's facts ride the exit; one
                        // thread per walk, none merged; the
                        // whole walk one step of the lineage
                        let trail = crate::graph::threads::landing(
                            &ext.trail, step_first, &step_text, &step_lead, p.ext.node,
                        );
                        // (what the walk's last step bound at its
                        // exit, or what the walk carried in)
                        let captured =
                            crate::pipeline::with_run(|r| r.walk_captures.remove(&p.ext.node))
                                .map(std::sync::Arc::new)
                                .or_else(|| p.ext.captured.clone());
                        (
                            None,
                            GraphExt {
                                arrived,
                                trail,
                                captured,
                                ..p.ext
                            },
                            p.register,
                        )
                    }));
                }
                PathElem::Mark(_) => unreachable!("handled above"),
                PathElem::Push { .. } => {}
            }
        }
        let mut merged: Vec<(GraphExt, Vec<Reg>)> = Vec::new();
        // Two results of one thread are one where they stand on one
        // node by one edge. The thread is in the key by its place in
        // the context, and a step hands its results the thread's own
        // capsa unchanged (a group's results, which may have pushed
        // into theirs, come with no thread and are never merged
        // here), so the capsa says nothing the thread's place has not
        // said. (It stood in the key as text: every capsa value of
        // every result was rendered and hashed at every step, a
        // tenth of the instructions of a run over a million rows
        // that had pushed one value.)
        type Key = (usize, NodeId, Option<crate::graph::navigate::EdgeKey>);
        let mut index: HashMap<Key, usize> = HashMap::new();
        for (from, ext, r) in next {
            let Some(from) = from else {
                merged.push((ext, r));
                continue;
            };
            let edge = ext.arrived.first().map(|e| e.key());
            match index.entry((from, ext.node, edge)) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let kept = &mut merged[*e.get()];
                    for (a, b) in kept.1.iter_mut().zip(&r) {
                        a.prov.origins.union(&b.prov.origins);
                    }
                    crate::graph::threads::merge_into(&mut kept.0.trail, ext.trail.clone());
                    let slot = &mut kept.0.arrived;
                    for edge in ext.arrived {
                        if !slot.contains(&edge) {
                            slot.push(edge);
                        }
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(merged.len());
                    merged.push((ext, r));
                }
            }
        }
        ctx = merged;
        if matches!(elem, PathElem::Step(_) | PathElem::Group(_)) {
            step_first = false;
        }
        if ctx.is_empty() {
            break;
        }
    }
    ctx
}

/// The scope a nested path's predicates see one scope out. Inside a
/// thread (a pipeline command's operand, `%(n = (^//p[:: < $.v]))`)
/// the path forks from that thread — its register is seeded from it
/// and `_::x` / `$$…` read the thread itself; in a navigation
/// predicate (no thread of its own) the invoking scope stays what it
/// was.
pub(crate) fn nested_outer<'a>(scope: &'a Scope<'a, GraphExt>) -> Option<&'a Scope<'a, GraphExt>> {
    if scope.view.node.is_some() {
        Some(scope)
    } else {
        scope.outer
    }
}

/// A scope path with its predicates dropped: every node the path
/// could select, whatever the data holds — what a question about
/// declarations is asked of.
pub(crate) fn without_predicates(elems: &[PathElem]) -> Vec<PathElem> {
    elems
        .iter()
        .map(|e| match e {
            PathElem::Step(s) => {
                let mut s = s.clone();
                s.predicates.clear();
                PathElem::Step(s)
            }
            other => other.clone(),
        })
        .collect()
}

/// The node-only view of [`navigate_paths`], for operand-position
/// paths: their pattern registers have no result thread to land on
/// and are discarded.
pub(crate) fn navigate_from(
    elems: &[PathElem],
    adapter: &impl ArborAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    seed_register: &[Reg],
) -> Vec<NodeId> {
    navigate_from_level(
        elems,
        adapter,
        start,
        trace,
        outer,
        witness,
        seed_register,
        false,
    )
}

/// `navigate_from` with the consumer's word on what it reads:
/// `node_level` when nodes alone (an existence test), so a walk may
/// expand by node where that is exact (spec: Expansion paths).
#[allow(clippy::too_many_arguments)]
pub(crate) fn navigate_from_level(
    elems: &[PathElem],
    adapter: &impl ArborAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    seed_register: &[Reg],
    node_level: bool,
) -> Vec<NodeId> {
    navigate_from_taking(
        elems,
        adapter,
        start,
        trace,
        outer,
        witness,
        seed_register,
        node_level,
        |e| e.node,
    )
}

/// What a path reaches from `start`, each node handed to `take` as
/// the path arrived at it: the node alone for a read
/// ([`navigate_from_level`]), the arrival whole, the edges its last
/// step crossed (`$-`, `@-`) with the node, for the thread an
/// operand's pipe is run on. One collection either way. (A read
/// was the arrivals collected and then turned into their nodes, two
/// lists where it needs one: a predicate and a push over a CSV of
/// half a million rows read a tenth slower, lang's timings of
/// 2026-11-26 between dev-8874ba74 and dev-a8336a9b.)
#[allow(clippy::too_many_arguments)]
pub(crate) fn navigate_from_taking<T>(
    elems: &[PathElem],
    adapter: &impl ArborAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    seed_register: &[Reg],
    node_level: bool,
    take: impl Fn(GraphExt) -> T,
) -> Vec<T> {
    // the top-level fold (correlate::dedup_merge): one thread per
    // (node, arrival, capsa) — a tree axis reaching one node from
    // several contexts is that node once, as the top-level path
    // answers; a walk's facts keep every walk apart, so a walk inside
    // an operand answers one value per walk (spec: Expansion paths)
    let paths = navigate_paths(
        elems,
        adapter,
        start,
        trace,
        outer,
        witness,
        seed_register,
        node_level,
        None,
        // an operand's path numbers its own threads (`$thread`)
        StepOrdinals::Own,
    );
    // one path is one thread, with nothing to be folded with: the
    // read of the node itself (`::status`) is the common case, and a
    // set was made, a key built and hashed and the set dropped for
    // it at every row (the release candidate's timings, 2026-11-30)
    // the steps taken to the node, for `$STEPS` in the operand's pipe
    let taken = |e: GraphExt| {
        crate::pipeline::note_operand_steps(e.node.0, e.steps);
        take(e)
    };
    if paths.len() < 2 {
        return paths.into_iter().map(|(e, _)| taken(e)).collect();
    }
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|(e, r)| seen.insert((adapter.intrinsic(e.node), arrival_key(e), reg_key(r))))
        .map(|(e, _)| taken(e))
        .collect()
}

/// The refusal of a walk past the frontier bound, the exact walk's
/// and the search by total's.
///
/// The remedy fits the quantifier: one with no ceiling is offered
/// one; one that has a ceiling is told the ceiling is not under the
/// round the paths multiplied at (the review of 2026-11-26, A29: it
/// was offered "a ceiling, {;M}" under `{;6}`); one whose floor
/// takes the walk past that round is offered no ceiling at all.
fn frontier_exceeded(
    f_max: usize,
    round: usize,
    paths: usize,
    nodes: usize,
    (floor, ceiling): (usize, Option<usize>),
) -> String {
    let remedy = match ceiling {
        // the walk has to pass this round: no ceiling stops before it
        _ if floor >= round => format!(
            "the quantifier's floor ({floor}) takes the walk past that round: narrow the \
             steps with a predicate, or raise --frontier-bound"
        ),
        None => "give the quantifier a ceiling, {;M}, or raise --frontier-bound".to_string(),
        Some(c) => format!(
            "the quantifier's ceiling ({c}) is not under that round: stop before it \
             ('{{;{}}}'), narrow the steps with a predicate, or raise --frontier-bound",
            round - 1
        ),
    };
    format!(
        "the frontier bound ({f_max}) is exceeded at round {round}: {paths} expansion paths in \
         flight over {nodes} node{}; {remedy}",
        if nodes == 1 { "" } else { "s" }
    )
}

/// Whether the paths in flight are past the frontier bound: more
/// than `f_max` of them BEYOND one for each node they stand at
/// (ruling 2026-11-15). The bound is there for routes that
/// multiply, many paths to one node; a round that holds one path
/// per node holds the document, however large (the 1.4 million if
/// statements of a kernel tree are 1.4 million paths, and were
/// refused). `Some(nodes)` with the count of the nodes stood at
/// when the bound is passed. Called once the paths outnumber the
/// bound: below it nothing is counted.
fn past_the_frontier<'a>(
    adapter: &impl ArborAdapter,
    paths: impl Iterator<Item = &'a GPath>,
    f_max: usize,
) -> Option<usize> {
    let mut nodes = std::collections::HashSet::new();
    let mut held = 0usize;
    for p in paths {
        held += 1;
        nodes.insert(adapter.intrinsic(p.ext.node));
    }
    (held - nodes.len() > f_max).then_some(nodes.len())
}

/// One in-flight expansion path through a path-pattern group: the
/// current node, every node the path has traversed (the group's
/// anchor included), the breadcrumbs its pushes have made, and the
/// edge it most recently walked (the `$-` a pattern command sees).
/// Simple-path semantics: a step whose target is already in `visited`
/// is not taken — which is what makes open quantifiers terminate on
/// cyclic crosslink data. `visited` is kept sorted (traversal order
/// carries no meaning for the cycle check), so two paths that cover
/// the same ground — and pushed the same breadcrumbs — compare equal
/// and dedup.
#[derive(Clone)]
pub(crate) struct GPath {
    /// The path's node and marks, as the attachment a scope borrows.
    pub(crate) ext: GraphExt,
    /// (Shared: a path is copied where it is kept, handed on and
    /// keyed, several times a step, and its ground went with every
    /// copy, a vector of every node walked. A step that enters a new
    /// node makes the one new ground.)
    pub(crate) visited: std::sync::Arc<Vec<NodeId>>,
    pub(crate) register: Vec<Reg>,
    pub(crate) last_edge: Option<EdgeCtx>,
    /// Whether the path belongs to a set walk (spec: Expansion
    /// paths): one that reaches each node once, at the fewest
    /// rounds, and so keeps no history (`expand_group`) — where an
    /// exact walk's path is one acyclic walk per history.
    pub(crate) set_walk: bool,
    /// Whether what consumes the walk reads nodes alone (`@|
    /// collapse`, `nodes`, `edges`, `pagerank`, a reach selector): the
    /// expansion may then go by node and round where that is exact
    /// — under the acyclic promise, or for a plain open walk (spec:
    /// Expansion paths, Acyclic links).
    pub(crate) node_level: bool,
    /// The steps the walk has taken to reach this path's node.
    pub(crate) steps_taken: usize,
    /// The rounds of the quantified walks this path is in, the
    /// outermost group's first: for each, the repetition of the
    /// group that is being walked, or was last walked through; one
    /// for the first, zero at a start that admits none (spec: Walk
    /// facts, `$iter`, `$iter2`). A group alone has one entry, a
    /// group inside a group two. A group of one step has as many
    /// rounds as steps; a group of several has not, and the round
    /// read the step count there until 0.73.
    pub(crate) rounds: Vec<usize>,
    /// The steps the path had taken where each of those walks began,
    /// beside its round: a level's own steps are the path's less
    /// these (`$steps`, `$steps2`).
    pub(crate) starts: Vec<usize>,
    /// The cost so far under every budget brace, in budget order
    /// (spec: Def. Walk, the braces stack); `None` before the first
    /// leg (a `max`/`min` function has no zero).
    pub(crate) costs: Vec<Option<f64>>,
    /// Under a budget, the weight summed so far, in the budget's base
    /// unit (spec: The budget quantifier).
    pub(crate) total: f64,
    /// The costs and the total of the walks around this one, the
    /// outermost group's first: a group nested in a budgeted group is
    /// walked under that budget too, every leg weighed at each level
    /// (`$total2` reads the level around). Empty in a group alone.
    pub(crate) outer: Vec<(Vec<Option<f64>>, f64)>,
    /// The acyclic promise is of a link walked one way (spec: Model
    /// Files, Acyclic links): the nodes of the ground a return to
    /// which closes over a step with no promise, the nodes of the
    /// walks around this one among them. A return to any other node
    /// of the ground closes over promised steps alone, all taken one
    /// way.
    pub(crate) unpromised: Unpromised,
    /// The way of the promised steps taken since: forward (`true`),
    /// backward, or none taken yet.
    pub(crate) way: Option<bool>,
    /// How many times the path has left the promise, by a step with
    /// none or by a turn of the way: a walk folded under the promise
    /// reads here whether a path left it inside that walk.
    pub(crate) lapses: u32,
    /// The ground is the union of several histories' (a walk folded
    /// under the promise, [`merge_by_position`]): a node of it may be
    /// one this history never stood on.
    pub(crate) united: bool,
    /// The walk is taken history by history: a fold was given up on
    /// the way ([`take_group`]), and none is tried again.
    pub(crate) unfolded: bool,
}

/// The nodes of a path's ground a return to which closes over a step
/// with no promise ([`GPath::unpromised`]): a step over a link that
/// carries none, a tree step, or a turn of the way. Kept so that a
/// walk that meets no promise holds nothing for it, and one that
/// never leaves the promise nothing either.
#[derive(Clone)]
pub(crate) enum Unpromised {
    /// No node: every step so far was over a promised link, all one
    /// way (and at a walk's start, no step yet).
    None,
    /// Every node but the one the path stands on: its last step had
    /// no promise.
    Before,
    /// These, sorted as the ground is: the ground as it stood before
    /// the node the path's promised steps since began at.
    Nodes(std::sync::Arc<Vec<NodeId>>),
}

impl Unpromised {
    /// What two histories over one ground, standing at one node,
    /// know between them: a node either could return to under the
    /// promise is one their one path can.
    fn meet(&self, other: &Unpromised) -> Unpromised {
        match (self, other) {
            (Unpromised::None, _) | (_, Unpromised::None) => Unpromised::None,
            // (`Nodes` never holds the node the path stands on)
            (Unpromised::Before, kept) | (kept, Unpromised::Before) => kept.clone(),
            (Unpromised::Nodes(a), Unpromised::Nodes(b)) => {
                if std::sync::Arc::ptr_eq(a, b) || a == b {
                    return self.clone();
                }
                Unpromised::Nodes(std::sync::Arc::new(
                    a.iter()
                        .filter(|n| b.binary_search(n).is_ok())
                        .copied()
                        .collect(),
                ))
            }
        }
    }
}

/// A budget quantifier resolved under the run's units: the floor
/// and the ceiling in the base unit (an absent one is no bound,
/// ruling 2026-11-07), the base unit's name, and the brace's written
/// unit with its scale (base per written), for the total a reader
/// sees.
#[derive(Clone, Debug)]
pub(crate) struct BudgetBounds {
    pub(crate) floor: Option<f64>,
    pub(crate) ceiling: Option<f64>,
    pub(crate) base: String,
    pub(crate) unit: String,
    pub(crate) scale: f64,
    pub(crate) written: String,
    /// The cost function the brace named (spec: Def. Cost Function); the
    /// signed sum by default.
    pub(crate) function: CostFunction,
    /// The brace as it was written (`{;10_kg}`), where the budget is
    /// a walk's: the site of what the run is told of it.
    pub(crate) brace: String,
    /// What the legs its walk tried showed of the budget's
    /// dimension (`NO_WEIGHT`).
    pub(crate) met: BudgetMet,
}

/// What the legs a budget weighed showed, for the run's verdict on
/// the budget as written (`NO_WEIGHT`; the user's ruling of
/// 2026-11-28, of the sixth silent answer of his sitting: "Agreed,
/// warning, NO_WEIGHT"): a budget in a dimension none of the edges
/// its walks tried carries crosses none, and answered its start
/// alone in silence, `{;10_kg}` for `{;10_km}`.
#[derive(Clone, Debug, Default)]
pub(crate) struct BudgetMet {
    /// The legs that reached this budget's weighing.
    tried: std::cell::Cell<usize>,
    /// Whether one of them carried a weight of its dimension.
    paid: std::cell::Cell<bool>,
    /// The units of the weights the legs that lacked it do carry,
    /// as the model writes them, in the order met.
    carried: std::cell::RefCell<Vec<String>>,
}

impl BudgetMet {
    /// The legs whose weights a warning draws on, and the units it
    /// holds at most.
    const SAMPLED: usize = 32;
    const HELD: usize = 8;

    fn paid(&self) {
        self.tried.set(self.tried.get() + 1);
        self.paid.set(true);
    }

    /// A leg that carries no weight of the dimension; `weights`
    /// reads what it does carry, asked while the sample lasts.
    fn missed(&self, weights: impl FnOnce() -> Vec<Value>) {
        let tried = self.tried.get() + 1;
        self.tried.set(tried);
        if self.paid.get() || tried > Self::SAMPLED {
            return;
        }
        let mut carried = self.carried.borrow_mut();
        for w in weights() {
            if carried.len() >= Self::HELD {
                break;
            }
            let unit = match w {
                Value::Quantity {
                    written: Some((_, unit)),
                    ..
                } => unit.into_string(),
                Value::Quantity { base, .. } => base,
                _ => continue,
            };
            if !carried.contains(&unit) {
                carried.push(unit);
            }
        }
    }
}

/// The budgets of one group's walk tell the run what their legs
/// showed when the walk ends, however it ends.
struct BudgetsWalked<'a>(&'a [BudgetBounds]);

impl Drop for BudgetsWalked<'_> {
    fn drop(&mut self) {
        for b in self.0 {
            let tried = b.met.tried.get();
            if tried > 0 {
                crate::value::ambient::budget_walked(
                    &b.brace,
                    &b.unit,
                    tried,
                    b.met.paid.get(),
                    &b.met.carried.borrow(),
                );
            }
        }
    }
}

impl BudgetBounds {
    /// Resolve a budget's bounds (the floor, the ceiling, as
    /// written) or its star unit under the run's units; a bound that
    /// is no quantity, a unit the run does not know, or two bounds of
    /// two dimensions, refuse by name.
    pub(crate) fn resolve(
        b: &crate::syntax::ast::Budget,
        function: Option<CostFunction>,
    ) -> Result<BudgetBounds, String> {
        let read = |text: &str| -> Result<(f64, String, f64, String), String> {
            crate::value::quantity::parse_unit_text(&text.replace('_', " ")).ok_or_else(|| {
                if text.trim().parse::<f64>().is_ok() {
                    format!(
                        "one dimension per quantifier: '{text}' counts steps where the other \
                         bound measures a quantity; a budget's bounds are quantities of one \
                         dimension ('{{;100_km}}'), a count of steps is '{{1;5}}'"
                    )
                } else {
                    format!(
                        "the budget's bound '{text}' is no quantity: a budget bounds a sum of an \
                         edge weight, '{{;100_km}}', '{{2_h;}}' — a count of steps is '{{;5}}'"
                    )
                }
            })
        };
        let floor = b.floor.as_deref().map(read).transpose()?;
        let ceiling = b.ceiling.as_deref().map(read).transpose()?;
        let (anchor, written) = match (&ceiling, &floor, &b.unit) {
            (Some(c), _, _) => (c.clone(), b.ceiling.clone().unwrap_or_default()),
            (None, Some(f), _) => (f.clone(), b.floor.clone().unwrap_or_default()),
            // the star unit: the dimension and the printing unit, no
            // bound; spaced text, so the unit is built in or declared
            (None, None, Some(u)) => (
                crate::value::quantity::parse_unit_text(&format!("1 {u}")).ok_or_else(|| {
                    format!(
                        "'{{*_{u}}}' names no unit the run knows: a unit statement declares one \
                         ('unit {u};')"
                    )
                })?,
                format!("*_{u}"),
            ),
            (None, None, None) => return Err("a budget needs a floor or a ceiling".into()),
        };
        if let (Some(c), Some(f)) = (&ceiling, &floor)
            && c.1 != f.1
        {
            return Err(format!(
                "one dimension per quantifier: the floor '{}' measures {} and the ceiling '{}' {}",
                b.floor.as_deref().unwrap_or(""),
                f.1,
                b.ceiling.as_deref().unwrap_or(""),
                c.1
            ));
        }
        // a floor above the ceiling admits nothing: refused, the two
        // compared in one dimension and the ceiling shown in the
        // floor's unit (ruling 2026-11-08); equal bounds stand
        if let (Some(c), Some(f)) = (&ceiling, &floor)
            && f.0 > c.0
        {
            let (shown, unit) = if f.2 != 0.0 {
                (c.0 * f.2 / f.0, f.3.as_str())
            } else {
                (c.0, f.1.as_str())
            };
            // the ceiling in the floor's unit, where the units differ
            let in_floor_unit = if c.3 == f.3 {
                String::new()
            } else {
                format!(
                    " ({} is {shown}_{unit})",
                    b.ceiling.as_deref().unwrap_or("")
                )
            };
            return Err(format!(
                "the budget's floor '{}' lies above its ceiling '{}'{in_floor_unit}: a budget \
                 admits the costs from its floor to its ceiling, so the floor is at most the \
                 ceiling",
                b.floor.as_deref().unwrap_or(""),
                b.ceiling.as_deref().unwrap_or(""),
            ));
        }
        let (bv, base, wmag, wunit) = anchor;
        // the written unit's factor (base per unit) from the unit
        // itself: a zero bound (`{min:0_t;}`) carries none
        let scale = crate::value::quantity::parse_unit_text(&format!("1 {wunit}"))
            .map(|(f, _, _, _)| f)
            .filter(|f| *f != 0.0 && f.is_finite())
            .unwrap_or(if wmag != 0.0 { bv / wmag } else { 1.0 });
        Ok(BudgetBounds {
            floor: floor.map(|f| f.0),
            ceiling: ceiling.map(|c| c.0),
            base,
            unit: wunit,
            scale,
            written,
            function: function.unwrap_or(CostFunction::Sum),
            brace: String::new(),
            met: BudgetMet::default(),
        })
    }

    /// A cost in the budget's base unit as a quantity written in its
    /// unit.
    pub(crate) fn quantity(&self, cost: f64) -> Value {
        Value::Quantity {
            value: cost,
            base: self.base.clone(),
            written: Some((cost / self.scale, self.unit.clone().into())),
            glued: false,
        }
    }

    /// The edge's weight of the budget's dimension, read from the
    /// edge's declared weights (spec: the edge model, ruling
    /// 2026-11-07) — never from its properties; `None` where the
    /// edge carries none of that dimension.
    pub(crate) fn weight(
        &self,
        adapter: &impl ArborAdapter,
        edge: &EdgeCtx,
        forward: bool,
    ) -> Result<Option<f64>, String> {
        let found: Vec<f64> = edge
            .weights(adapter, forward)
            .into_iter()
            .filter_map(|w| match w {
                Value::Quantity { value, base, .. } if base == self.base => Some(value),
                _ => None,
            })
            .collect();
        match found.as_slice() {
            [] => Ok(None),
            [w] => Ok(Some(*w)),
            _ => Err(format!(
                "two weights of one dimension ({}) on the edge '{}' — a budget sums one",
                self.base, edge.label
            )),
        }
    }
}

pub(crate) struct WalkBraces<'a> {
    /// The group's braces in writing order.
    pub(crate) braces: &'a [&'a Quant],
    /// The budget braces' bounds, in writing order.
    pub(crate) budgets: &'a [BudgetBounds],
    /// The index into `budgets` of the last brace, when it is a
    /// budget: the total the reach orders by.
    pub(crate) primary: Option<usize>,
    /// The number of rounds the walk's start carries: those of the
    /// groups around this one.
    pub(crate) base: usize,
    /// The node the walk began at, for a refusal that names it.
    pub(crate) from: NodeId,
    /// The braces of the group this one is nested in, and through it
    /// of every group around: their budgets weigh this walk's legs.
    pub(crate) around: Option<&'a WalkBraces<'a>>,
}

/// Set the round of the walk whose start carries `base` rounds: the
/// path's rounds are those and this one. A group nested in the walk
/// walks rounds of its own on the way and leaves the path with its
/// last, so this is called where a repetition starts and again where
/// it ends.
fn at_round(p: &mut GPath, base: usize, round: usize) {
    p.rounds.truncate(base);
    p.rounds.push(round);
}

impl WalkBraces<'_> {
    pub(crate) fn facts(&self, path: &GPath) -> WalkFacts {
        let mut facts = walk_facts(path, self.braces, self.budgets, self.primary);
        // the walks around this one, each by its own braces: the
        // path keeps their costs outermost first, the shapes are
        // linked from the nearest outward
        let mut outer = Vec::new();
        let mut level = self.around;
        let mut k = path.outer.len();
        while let Some(around) = level {
            if k == 0 {
                break;
            }
            k -= 1;
            let (costs, total) = &path.outer[k];
            let from = path.starts.get(k).copied().unwrap_or(0);
            outer.push(level_facts(
                costs,
                *total,
                path.steps_taken.saturating_sub(from),
                around.braces,
                around.budgets,
                around.primary,
            ));
            level = around.around;
        }
        outer.resize(path.outer.len(), (None, Vec::new()));
        outer.reverse();
        facts.outer = outer;
        facts
    }

    /// Whether a leg is weighed: this group's braces, or those of a
    /// group around it, hold a budget.
    pub(crate) fn weighs(&self) -> bool {
        !self.budgets.is_empty() || self.around.is_some_and(|a| a.weighs())
    }
}

/// One level's budgets weigh a leg: each brace folds the edge's
/// weight into its cost under its rule (spec: Def. Cost Function).
/// `Ok(true)` where the leg is crossed; `Ok(false)` where it is not,
/// the edge carrying no weight of a brace's dimension (a missing
/// weight is no weight, never a free step) or a ceiling passed; `Err`
/// the refusal's sentence.
fn weigh_leg(
    adapter: &impl ArborAdapter,
    budgets: &[BudgetBounds],
    primary: Option<usize>,
    costs: &mut Vec<Option<f64>>,
    total: &mut f64,
    edge: &EdgeCtx,
    forward: bool,
) -> Result<bool, String> {
    if costs.len() < budgets.len() {
        costs.resize(budgets.len(), None);
    }
    for (i, b) in budgets.iter().enumerate() {
        let Some(w) = b.weight(adapter, edge, forward)? else {
            b.met.missed(|| edge.weights(adapter, forward));
            return Ok(false);
        };
        b.met.paid();
        if b.function == CostFunction::Sum && w < 0.0 {
            return Err(format!(
                "a negative weight ({w} on '{}') under a budget: the lightest walk needs \
                 weights of zero or more (a cost function that takes it: abs, rise, fall, \
                 max, min)",
                edge.label
            ));
        }
        let c = b.function.fold(costs.get(i).copied().flatten(), w);
        if let Some(slot) = costs.get_mut(i) {
            *slot = Some(c);
        }
        if Some(i) == primary {
            *total = c;
        }
        if b.ceiling.is_some_and(|cl| c > cl) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// One level's facts as its braces read them (spec: Def. Walk, the
/// braces stack): the total under the last brace where it is a
/// budget, and the costs brace by brace, a count brace's the steps
/// of the walk at that level, a budget brace's its cost as a
/// quantity.
#[allow(clippy::type_complexity)]
fn level_facts(
    so_far: &[Option<f64>],
    total: f64,
    steps: usize,
    braces: &[&Quant],
    budgets: &[BudgetBounds],
    primary: Option<usize>,
) -> (Option<(f64, String, f64, String)>, Vec<Value>) {
    let mut costs = Vec::new();
    let mut j = 0;
    for q in braces {
        if q.budget.is_some() {
            let b = &budgets[j];
            // before the first leg a rule that sums (the signed sum,
            // abs, rise, fall) stands at zero, and one that has no
            // value before a leg (max, min) at nothing
            costs.push(match so_far.get(j).copied().flatten() {
                Some(c) => b.quantity(c),
                None if !matches!(b.function, CostFunction::Max | CostFunction::Min) => {
                    b.quantity(0.0)
                }
                None => Value::Null,
            });
            j += 1;
        } else {
            // a count brace's cost: the steps of this walk
            costs.push(Value::Int(steps as i64));
        }
    }
    let total = primary.and_then(|i| {
        let b = &budgets[i];
        if matches!(b.function, CostFunction::Max | CostFunction::Min)
            && so_far.get(i).copied().flatten().is_none()
        {
            return None;
        }
        Some((total, b.base.clone(), total / b.scale, b.unit.clone()))
    });
    (total, costs)
}

/// The walk's facts at `path`: round and steps, the total under the
/// last brace where it is a budget (spec: Def. Walk), and the costs
/// under every brace in brace order (the braces stack): a count
/// brace's step count, a budget brace's cost as a quantity.
pub(crate) fn walk_facts(
    path: &GPath,
    braces: &[&Quant],
    budgets: &[BudgetBounds],
    primary: Option<usize>,
) -> WalkFacts {
    let from = path.starts.last().copied().unwrap_or(0);
    let (total, costs) = level_facts(
        &path.costs,
        path.total,
        path.steps_taken.saturating_sub(from),
        braces,
        budgets,
        primary,
    );
    WalkFacts {
        rounds: path.rounds.clone(),
        starts: path.starts.clone(),
        steps_taken: path.steps_taken,
        total,
        costs,
        outer: Vec::new(),
        trail: path.trail(),
    }
}

impl GPath {
    fn blocks(&self, node: NodeId) -> bool {
        self.visited.binary_search(&node).is_ok()
    }

    /// Whether a return to `node` closes over a step with no promise
    /// ([`GPath::unpromised`]).
    fn unpromised(&self, node: NodeId) -> bool {
        match &self.unpromised {
            Unpromised::None => false,
            Unpromised::Before => node != self.ext.node,
            Unpromised::Nodes(nodes) => nodes.binary_search(&node).is_ok(),
        }
    }

    /// The ground less the node the path stands on.
    fn before_here(&self) -> std::sync::Arc<Vec<NodeId>> {
        match self.visited.binary_search(&self.ext.node) {
            Ok(at) => {
                let mut before = Vec::with_capacity(self.visited.len() - 1);
                before.extend_from_slice(&self.visited[..at]);
                before.extend_from_slice(&self.visited[at + 1..]);
                std::sync::Arc::new(before)
            }
            // (a set walk's path stands on no node of its ground)
            Err(_) => self.visited.clone(),
        }
    }

    /// The path extended by one step to `node`, along `edge`.
    /// `promised` is the way of a step over a link promised acyclic,
    /// forward (`true`) or backward, and `None` for any other step
    /// ([`step_promise`]).
    fn with(&self, node: NodeId, edge: Option<EdgeCtx>, promised: Option<bool>) -> GPath {
        let (unpromised, way, lapses) = match promised {
            // on, the way the promised steps went
            Some(to) if self.way.is_none_or(|way| way == to) => (
                match &self.unpromised {
                    // the first promised step after one with none:
                    // what a return closes over that step to is the
                    // ground before this node
                    Unpromised::Before => Unpromised::Nodes(self.before_here()),
                    kept => kept.clone(),
                },
                Some(to),
                self.lapses,
            ),
            // a turn of the way: a return to a node the path stood on
            // before the one it turns at closes over both ways
            Some(to) => (
                Unpromised::Nodes(self.before_here()),
                Some(to),
                self.lapses + 1,
            ),
            // a step with no promise: a return to any node the path
            // has stood on closes over it
            None => (Unpromised::Before, None, self.lapses + 1),
        };
        let visited = match self.visited.binary_search(&node) {
            Err(i) if !self.set_walk => {
                let mut ground = Vec::with_capacity(self.visited.len() + 1);
                ground.extend_from_slice(&self.visited[..i]);
                ground.push(node);
                ground.extend_from_slice(&self.visited[i..]);
                std::sync::Arc::new(ground)
            }
            // (a set walk keeps no ground, and a node walked before
            // adds none)
            _ => self.visited.clone(),
        };
        GPath {
            ext: GraphExt {
                node,
                steps: self.ext.steps.map(|n| n + 1),
                bindings: Vec::new(),
                arrived: Vec::new(),
                unplaced: false,
                absent: false,
                head: false,
                walk: None,
                trail: None,
                captured: self.ext.captured.clone(),
            },
            visited,
            register: self.register.clone(),
            last_edge: edge,
            set_walk: self.set_walk,
            node_level: self.node_level,
            steps_taken: self.steps_taken + 1,
            rounds: self.rounds.clone(),
            starts: self.starts.clone(),
            total: self.total,
            costs: self.costs.clone(),
            outer: self.outer.clone(),
            unpromised,
            way,
            lapses,
            united: self.united,
            unfolded: self.unfolded,
        }
    }

    /// A digest of the path's history: the nodes it crossed.
    fn trail(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.visited.hash(&mut h);
        h.finish()
    }

    /// The dedup key: node, ground covered, breadcrumbs made, the
    /// arrived-by edge (it feeds future pushes), and under a budget
    /// the costs so far (spec: two threads are one "at the same total
    /// under a budget"). Two walks over one ground that arrive by one
    /// edge may cost differently, the ground crossed in another
    /// order: they were folded, and a higher ceiling lost the cheaper
    /// one (`{;11_EUR}` answered a walk of 4 EUR that `{;12_EUR}` did
    /// not).
    #[allow(clippy::type_complexity)]
    fn key(
        &self,
    ) -> (
        NodeId,
        std::sync::Arc<Vec<NodeId>>,
        Vec<(Option<String>, String)>,
        Option<crate::graph::navigate::EdgeKey>,
        Vec<Option<u64>>,
        Vec<Vec<Option<u64>>>,
    ) {
        let bits = |costs: &[Option<f64>]| -> Vec<Option<u64>> {
            costs.iter().map(|c| c.map(f64::to_bits)).collect()
        };
        (
            self.ext.node,
            self.visited.clone(),
            reg_key(&self.register),
            self.last_edge.as_ref().map(|e| e.key()),
            bits(&self.costs),
            // (and under the budgets of the groups around)
            self.outer.iter().map(|(costs, _)| bits(costs)).collect(),
        )
    }
}

/// The label of the virtual edge a resolution walks: the relation
/// the adapter gives it (html: the `rel` text of the link), else the
/// property's reference label, its name without the `_id` suffix
/// (spec draft.186: a property-declared reference labels its edge
/// by the stripped name, "and the resolution edge"). One rule for
/// the edge a step's predicates read and the edge read after the
/// step: the arm after the step answered the property's full name
/// and never asked the adapter, so `::manager_id-->[$- = "manager"]`
/// matched an edge that `| $-` printed `manager_id`.
pub(crate) fn resolution_label(
    adapter: &impl ArborAdapter,
    source: NodeId,
    property: &str,
) -> String {
    adapter
        .ref_label(source, property)
        .unwrap_or_else(|| reference_label(property).to_string())
}

/// The edge `step` walked from `from` to `succ` — the `$-` referent
/// a pattern command sees. Crosslink labels are re-derived from the
/// adapter (first matching edge; the parallel-edge caveat of
/// `link_property` applies).
pub(crate) fn arrived_edge(
    adapter: &impl ArborAdapter,
    from: NodeId,
    step: &Step,
    succ: NodeId,
) -> Option<EdgeCtx> {
    let edge = match &step.axis {
        Axis::Child | Axis::Descendant(_) | Axis::Universal | Axis::Metadata => EdgeCtx {
            source: adapter.parent(succ).unwrap_or(from),
            label: CHILD.into(),
            target: succ,
            row: None,
        },
        Axis::Parent => EdgeCtx {
            source: from,
            label: PARENT.into(),
            target: succ,
            row: None,
        },
        Axis::Ancestor(_) => {
            // The chain's last step: the child of `succ` on the walk.
            let mut child = from;
            while let Some(p) = adapter.parent(child) {
                if p == succ {
                    break;
                }
                child = p;
            }
            EdgeCtx {
                source: child,
                label: PARENT.into(),
                target: succ,
                row: None,
            }
        }
        Axis::NextSibling | Axis::FollowingSiblings(_) => EdgeCtx {
            source: from,
            label: NEXT.into(),
            target: succ,
            row: None,
        },
        Axis::PrevSibling | Axis::PrecedingSiblings(_) => EdgeCtx {
            source: from,
            label: PREV.into(),
            target: succ,
            row: None,
        },
        Axis::OutLink => {
            let (label, row) =
                select_links(step, &links_of(adapter, from, named_label(step)), |l, _| {
                    adapter.link_consumed(from, l)
                })
                .into_iter()
                .find(|(_, t, _)| *t == succ)
                .map(|(l, _, r)| (l, r))?;
            EdgeCtx {
                source: from,
                label,
                target: succ,
                row,
            }
        }
        Axis::InLink => {
            let (label, row) = select_links(
                step,
                &backlinks_of(adapter, from, named_label(step)),
                |l, s| adapter.link_consumed(s, l),
            )
            .into_iter()
            .find(|(_, s, _)| *s == succ)
            .map(|(l, _, r)| (l, r))?;
            EdgeCtx {
                source: succ,
                label,
                target: from,
                row,
            }
        }
        // The headless arrow: the edge context still records the
        // edge's true direction — the walk just declined to assert
        // it. Outgoing is tried first.
        Axis::BothLink => {
            if let Some((label, row)) =
                select_links(step, &links_of(adapter, from, named_label(step)), |l, _| {
                    adapter.link_consumed(from, l)
                })
                .into_iter()
                .find(|(_, t, _)| *t == succ)
                .map(|(l, _, r)| (l, r))
            {
                EdgeCtx {
                    source: from,
                    label,
                    target: succ,
                    row,
                }
            } else {
                let (label, row) = select_links(
                    step,
                    &backlinks_of(adapter, from, named_label(step)),
                    |l, s| adapter.link_consumed(s, l),
                )
                .into_iter()
                .find(|(_, s, _)| *s == succ)
                .map(|(l, _, r)| (l, r))?;
                EdgeCtx {
                    source: succ,
                    label,
                    target: from,
                    row,
                }
            }
        }
        // The navop wildcard: the edge of `from` that reaches `succ`
        // (the matching label first, as `link_property` reads it).
        // A deep walk's last step is not recorded: the edge into
        // `succ` from its parent, else its first backlink.
        Axis::Any | Axis::AnyDeep(_) => {
            if let Some((_, e)) = incident_edges(adapter, from, step)
                .into_iter()
                .find(|(n, _)| *n == succ)
            {
                return Some(e);
            }
            if let Some(p) = adapter.parent(succ) {
                return Some(EdgeCtx {
                    source: p,
                    label: CHILD.into(),
                    target: succ,
                    row: None,
                });
            }
            let (label, s, row) = backlinks_of(adapter, succ, None).first().cloned()?;
            EdgeCtx {
                source: s,
                label,
                target: succ,
                row,
            }
        }
        Axis::Resolve { property, .. } => EdgeCtx {
            source: from,
            label: match property.clone().or_else(|| adapter.ref_property(from)) {
                Some(p) => resolution_label(adapter, from, &p),
                None => "ref".to_string(),
            },
            target: succ,
            row: None,
        },
        Axis::ReverseResolve { property, .. } => EdgeCtx {
            source: succ,
            label: match property {
                RefProp::Named(p) => Some(p.clone()),
                _ => adapter.ref_property(succ),
            }
            .map_or_else(
                || "ref".to_string(),
                |p| resolution_label(adapter, succ, &p),
            ),
            target: from,
            row: None,
        },
        Axis::ValueMatch {
            property, target, ..
        } => EdgeCtx {
            source: from,
            label: format!("{property}={target}"),
            target: succ,
            row: None,
        },
    };
    Some(edge)
}

/// A group's braces, resolved for a walk (the review of 2026-11-23,
/// graph R2: what [`expand_group`] did first, with no state but its
/// refusals).
struct Braces<'g> {
    /// The group's braces in writing order.
    braces: Vec<&'g Quant>,
    /// The count brace, or the open one where the group writes none.
    count: Quant,
    /// The budget braces' bounds, in writing order.
    budgets: Vec<BudgetBounds>,
    /// The index into `budgets` of the last brace, when it is a
    /// budget: the total the reach orders by.
    primary: Option<usize>,
}

impl<'g> Braces<'g> {
    /// Resolve the group's braces under the quantifier bound. What
    /// cannot be walked is refused by name and answers `None`: two
    /// count braces, a budget that does not resolve, two budgets of
    /// one base, a written ceiling beyond the most one may ask
    /// ([`crate::pipeline::WRITTEN_CEILING`]), an open quantifier's
    /// floor beyond the bound.
    fn resolve(group: &'g Group, n_max: usize) -> Option<Self> {
        // The braces stack (spec: Def. Walk): the count brace bounds the
        // rounds, every budget brace its own cost; the last brace's cost
        // is the total the reach orders by.
        let braces: Vec<&Quant> = std::iter::once(&group.quant)
            .chain(group.more.iter())
            .collect();
        let count_quant: Quant = braces
            .iter()
            .find(|q| q.budget.is_none())
            .map(|q| (*q).clone())
            .unwrap_or(Quant {
                min: 0,
                max: None,
                budget: None,
                function: None,
            });
        if braces.iter().filter(|q| q.budget.is_none()).count() > 1 {
            record_refusal_coded(
                crate::diagnostic::REFUSED,
                "the quantifier",
                crate::syntax::ast::two_braces_of("the step count"),
            );
            return None;
        }
        let mut budgets: Vec<BudgetBounds> = Vec::new();
        for q in &braces {
            if let Some(b) = &q.budget {
                match BudgetBounds::resolve(b, q.function) {
                    Ok(bounds) => budgets.push(BudgetBounds {
                        brace: crate::syntax::unparse::quant_text(q),
                        ..bounds
                    }),
                    Err(e) => {
                        record_refusal_coded(crate::diagnostic::REFUSED, "the quantifier", e);
                        return None;
                    }
                }
            }
        }
        let primary: Option<usize> = braces
            .last()
            .filter(|q| q.budget.is_some())
            .map(|_| budgets.len() - 1);
        for (i, a) in budgets.iter().enumerate() {
            if let Some(b) = budgets[..i].iter().find(|b| b.base == a.base) {
                record_refusal_coded(
                    crate::diagnostic::REFUSED,
                    "the quantifier",
                    format!(
                        "{} ('{{…{}}}' and '{{…{}}}')",
                        crate::syntax::ast::two_braces_of(&a.base),
                        b.written,
                        a.written
                    ),
                );
                return None;
            }
        }
        // A written ceiling stands whatever the bound (ruling
        // 2026-11-28), up to the most one may ask; the bound guards
        // the open forms alone, and an open form whose floor is
        // above it stays refused up front.
        if let Some(n) = count_quant.max {
            if !crate::pipeline::ceiling_stands(n, n_max) {
                record_refusal_coded(
                    QUANTIFIER_BOUND,
                    "the quantifier",
                    format!(
                        "the pattern's explicit ceiling ({n}) exceeds the most a written \
                         ceiling may ask ({}) and the quantifier bound ({n_max}); raise \
                         --quantifier-bound",
                        crate::pipeline::WRITTEN_CEILING
                    ),
                );
                return None;
            }
        } else if count_quant.min > n_max {
            record_refusal_coded(
                QUANTIFIER_BOUND,
                "the quantifier",
                format!(
                    "the pattern's minimum ({min}) exceeds the quantifier bound ({n_max}), \
                     which guards an open quantifier: write a ceiling, '{}' (a written \
                     ceiling stands above the bound), or raise --quantifier-bound",
                    crate::pipeline::ceiling_form(count_quant.min),
                    min = count_quant.min
                ),
            );
            return None;
        }
        Some(Braces {
            braces,
            count: count_quant,
            budgets,
            primary,
        })
    }
}

/// One walk of a group from one anchor: what its parts read and the
/// state they share (the review of 2026-11-23, graph R2: the parts
/// were closures over a dozen locals of [`expand_group`]). The parts
/// are the guard ([`Walk::admits`]), one repetition
/// ([`Walk::advance`]), the two ways through the rounds
/// ([`Walk::by_round`], [`Walk::by_total`]) and the reach
/// ([`Walk::reach`]); [`expand_group`] chooses the form and puts them
/// together.
struct Walk<'a, 's, A: ArborAdapter> {
    adapter: &'a A,
    group: &'a Group,
    trace: &'a Trace,
    outer: Option<&'a Scope<'s, GraphExt>>,
    witness: &'a [Option<NodeId>],
    shape: WalkBraces<'a>,
    /// The count brace.
    count: &'a Quant,
    /// The quantifier bound and the frontier bound.
    n_max: usize,
    f_max: usize,
    /// The form [`walk_form`] chose: the set walk, and under the exact
    /// walk whether the histories merge under the acyclic promise.
    set_walk: bool,
    merge_ok: bool,
    /// The proximal reach under a budget: the lightest walks.
    lightest: bool,
    /// The walk is still under the acyclic promise as a whole: the
    /// group walks link steps alone, and every step taken in it so
    /// far was over a promised link, all of them one way. Each path
    /// tells of its own steps ([`GPath::lapses`], [`GPath::way`]);
    /// the walk reads them round by round, and merges its histories
    /// by position while this holds. (The refusal of a return is
    /// each path's own, [`expand_elems`], in the set walk as in the
    /// exact one: no bound ends such a walk silently, ruling
    /// 2026-11-06.)
    alive: std::cell::Cell<bool>,
    /// The way of the promised steps the walk has taken, once it has
    /// taken one.
    way: std::cell::Cell<Option<bool>>,
    /// The anchor's [`GPath::lapses`]: a path that has more left the
    /// promise inside this walk.
    lapses: u32,
    /// The set walk's frontier: a position already reached — the
    /// anchor at round 0 — is not expanded again, so the frontier is
    /// a set of positions (times threads), never of histories, and the
    /// walk ends on its own when a round reaches nothing new. The
    /// exact walk keeps one path per history (`GPath::blocks`).
    seen: std::cell::RefCell<HashSet<(NodeId, Vec<(Option<String>, String)>)>>,
    /// The paths of the frontier whose repetition walked no step, by
    /// their place in it, as the last [`Walk::advance`] found them. A
    /// repetition in which no step is walked adds no walk, and the
    /// walk does not go on from it (the user, 2026-11-25: "yes, first
    /// reading"): a group nested inside may admit a walk of no steps,
    /// and a quantifier around it then repeated the standing path to
    /// the quantifier bound (`/a((/*)*)+` was refused there, round
    /// 32). The empty repetition fills the quantifier's floor all the
    /// same, the pattern read as a regular expression over the edges
    /// ([`Walk::by_round`]).
    stood: std::cell::RefCell<Vec<usize>>,
}

impl<A: ArborAdapter> Walk<'_, '_, A> {
    /// The group's predicates filter matches BEFORE reach — the
    /// walk continues from the full frontier, but only survivors
    /// are candidates. `(...)+[P]?` is therefore "the proximal
    /// satisfying P": a shortest-path search.
    /// An absent floor is no bound (ruling 2026-11-07): a negative cost
    /// under max or min over a potential passes it; the start alone,
    /// with no leg folded, stands at zero against a written floor.
    fn admits(&self, p: &GPath) -> bool {
        group_admits(
            self.adapter,
            self.group,
            p,
            self.trace,
            self.outer,
            self.witness,
            &self.shape,
        ) && self.shape.budgets.iter().enumerate().all(|(i, b)| {
            b.floor
                .is_none_or(|f| p.costs.get(i).copied().flatten().unwrap_or(0.0) >= f)
        })
    }

    /// One repetition from every path of the frontier: the paths it
    /// reaches, each at this round. The exact walk hands them all on
    /// (merged by position while the acyclic promise holds); the set
    /// walk the first arrival at each new position.
    fn advance(&self, frontier: &[GPath], round: usize) -> Vec<GPath> {
        let (adapter, group, trace) = (self.adapter, self.group, self.trace);
        let (outer, witness) = (self.outer, self.witness);
        let shape = &self.shape;
        let base = shape.base;
        let (n_max, f_max) = (self.n_max, self.f_max);
        let (set_walk, merge_ok) = (self.set_walk, self.merge_ok);
        let (alive, stood) = (&self.alive, &self.stood);
        let mut next = Vec::new();
        stood.borrow_mut().clear();
        // the walks of this repetition, numbered alternative by
        // alternative as each element takes them (`$thread`)
        let mut walks: Vec<Vec<usize>> = vec![Vec::new(); group.alts.len()];
        for (at, path) in frontier.iter().enumerate() {
            // (a fold given up voids the round: no path goes on)
            if FOLD_LOST.get() {
                break;
            }
            // the repetition about to be walked: every path it
            // reaches carries this round. A group nested in this
            // one walks rounds of its own on the way and leaves its
            // last on the path, so the round is set again where the
            // repetition ends: inside the nested walk the round is
            // that walk's, after it this one's.
            let mut seed = path.clone();
            at_round(&mut seed, base, round);
            for (a, alt) in group.alts.iter().enumerate() {
                next.extend(
                    expand_elems(
                        adapter,
                        alt,
                        vec![seed.clone()],
                        trace,
                        outer,
                        witness,
                        shape,
                        Some(&mut walks[a]),
                    )
                    .into_iter()
                    .filter_map(|mut p| {
                        // no step walked: no walk, and none goes on
                        // from here (what the repetition pushed on
                        // its way goes with it)
                        if p.steps_taken == path.steps_taken {
                            let mut stood = stood.borrow_mut();
                            if stood.last() != Some(&at) {
                                stood.push(at);
                            }
                            return None;
                        }
                        at_round(&mut p, base, round);
                        Some(p)
                    }),
                );
            }
        }
        let next = dedup_paths(next);
        // Under the acyclic promise no history can meet itself, so
        // the exact walk expands by node and round: the paths at one
        // position, one thread and one arriving edge merge, their
        // grounds united (a return to any of them is a cycle). The
        // promise is of a link walked one way (spec: Acyclic links),
        // so the walk merges while every step taken in it was over a
        // promised link and all of them went one way: the first path
        // that took a step with no promise or turned ends it, and the
        // histories are kept apart from there on. (The promise was
        // read off each path's arriving edge alone, by its label: a
        // group that named a link with no promise merged once a round
        // had crossed promised edges alone, and `(->p|->u){3}`
        // refused a return over `u`; so did `(->p|<-p){2}`, the one
        // link walked both ways. The cases of 2026-12-18; the review
        // of 2026-12-17, fix F24.)
        if alive.get() {
            let mut way = self.way.get();
            let held = next.iter().all(|p| {
                p.lapses == self.lapses
                    && match (p.way, way) {
                        (Some(a), Some(b)) => a == b,
                        (Some(a), None) => {
                            way = Some(a);
                            true
                        }
                        // (no step taken in the walk: nothing to read)
                        (None, _) => true,
                    }
            });
            if held {
                self.way.set(way);
            } else {
                alive.set(false);
            }
        }
        let next = if merge_ok && alive.get() && self.way.get().is_some() {
            merge_by_position(next)
        } else {
            next
        };
        if !set_walk {
            record_debug(WALK, format!("round {round}"), || {
                format!(
                    "exact walk: {} expansion path{} in flight after the merge \
                     (frontier bound {f_max}, quantifier bound {n_max})",
                    next.len(),
                    if next.len() == 1 { "" } else { "s" }
                )
            });
            return next;
        }
        let mut seen = self.seen.borrow_mut();
        // The proximal reach selects one thread per node (spec:
        // Expansion paths): the first arrival of the round at a new
        // position stays, and the position is spent from then on.
        let mut fresh: Vec<GPath> = Vec::new();
        for p in next {
            let key = (adapter.intrinsic(p.ext.node), reg_key(&p.register));
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key);
            fresh.push(p);
        }
        record_debug(WALK, format!("round {round}"), || {
            format!(
                "set walk: {} arrival{} this round, {} position{} spent",
                fresh.len(),
                if fresh.len() == 1 { "" } else { "s" },
                seen.len(),
                if seen.len() == 1 { "" } else { "s" }
            )
        });
        fresh
    }

    /// The search by total, least first, each node settled at its
    /// least total ([`walk_form`] chose it where it is exact).
    /// `matches` holds the start, where a floor of zero and the guard
    /// admit it; the answer has left the walk ([`exit_walk`]).
    fn by_total(&self, anchor: &GPath, mut matches: Vec<(GPath, usize)>) -> Vec<GPath> {
        let (adapter, group, trace) = (self.adapter, self.group, self.trace);
        let (outer, witness) = (self.outer, self.witness);
        let shape = &self.shape;
        let base = shape.base;
        let (n_max, f_max) = (self.n_max, self.f_max);
        let admits = |p: &GPath| self.admits(p);
        // the answer's total, once a survivor is met (the start
        // itself, where the walk admits no step and the guard it)
        let mut least: Option<f64> = matches.first().map(|(p, _)| p.total);
        // the least total a walk cut at the quantifier bound would
        // have gone on to: the least among the steps it had still to
        // take
        let mut cut: Option<f64> = None;
        // Each node settles at its least total, and EVERY walk that
        // arrives at that total is kept and walked on from: under a
        // reach selector every walk tied at the best total is an
        // answer, two walks to one node included (the user,
        // 2026-11-10: "reporting one result when two give the same
        // cost is wrong"; a node settled once, so the first arrival
        // won by the search's own order). The reach selects among
        // the threads the plain walk answers and merges none ("the
        // reach never merges"): two walks are one where the plain
        // walk has them one, by its own key, the node, the ground
        // covered, the capsa and the arriving edge.
        let start = adapter.intrinsic(anchor.ext.node);
        let mut settled: HashMap<NodeId, f64> = HashMap::from([(start, anchor.total)]);
        let mut arrived: HashSet<_, PathHash> = HashSet::default();
        arrived.insert(anchor.key());
        // Each walk beside its place in the plain walk's order: the
        // position of every step among its round's expansions, so the
        // tied walks answer by round and then by the edges' document
        // order, as the exact walk lists them, whatever order the
        // search met them in (it answered BOM before DEL where the
        // walk lists DEL first).
        // The walks that wait, the least total first and among equal
        // totals the one reached first: a heap. (The least was found
        // by a scan of the whole list at every turn, quadratic in the
        // walks in flight; the review of 2026-11-23, graph R7.)
        let mut pending: std::collections::BinaryHeap<Waiting> =
            std::collections::BinaryHeap::new();
        let mut reached: u64 = 0;
        let mut placed: Vec<Vec<u32>> = matches.iter().map(|_| Vec::new()).collect();
        let mut at_start: u32 = 0;
        let first = {
            let mut seed = anchor.clone();
            at_round(&mut seed, base, 1);
            seed
        };
        for alt in &group.alts {
            for mut p in expand_elems(
                adapter,
                alt,
                vec![first.clone()],
                trace,
                outer,
                witness,
                shape,
                // (walks taken one at a time by cost have no order to
                // number: a body that reads `$thread` is not searched)
                None,
            ) {
                // after a nested walk's rounds, this walk's again
                at_round(&mut p, base, 1);
                pending.push(Waiting {
                    total: p.total,
                    reached,
                    path: p,
                    place: vec![at_start],
                });
                reached += 1;
                at_start += 1;
            }
        }
        let mut rounds = 0usize;
        while !pending.is_empty() {
            rounds += 1;
            // no silent end: the search answers, or says why not
            // (the two bounds are given by the caller: their product
            // wrapped past 2^64 and refused a search at round one)
            if rounds > n_max.saturating_mul(f_max) {
                record_refusal_coded(
                    FRONTIER_BOUND,
                    format!("round {rounds}"),
                    format!(
                        "the search for the lightest walk settled {} positions without an \
                         end (the quantifier bound {n_max} times the frontier bound {f_max}); \
                         give the quantifier a ceiling, {{;M}}",
                        rounds - 1
                    ),
                );
                return Vec::new();
            }
            // the least total first
            let Waiting { path, place, .. } = pending.pop().expect("non-empty");
            // past the answer's total nothing ties with it
            if least.is_some_and(|l| path.total > l) {
                break;
            }
            let at = adapter.intrinsic(path.ext.node);
            match settled.get(&at) {
                // a dearer arrival at a node already settled
                Some(&least) if path.total > least => continue,
                Some(_) => {}
                None => {
                    settled.insert(at, path.total);
                }
            }
            // every arrival at the settled total is a walk of its
            // own, answered where it is admitted and walked on from
            if !arrived.insert(path.key()) {
                continue;
            }
            if admits(&path) {
                least = Some(path.total);
                matches.push((path.clone(), 0));
                placed.push(place.clone());
            }
            let mut next: Vec<GPath> = Vec::new();
            let onward = {
                let mut seed = path.clone();
                at_round(
                    &mut seed,
                    base,
                    path.rounds.get(base).copied().unwrap_or(0) + 1,
                );
                seed
            };
            for alt in &group.alts {
                next.extend(
                    expand_elems(
                        adapter,
                        alt,
                        vec![onward.clone()],
                        trace,
                        outer,
                        witness,
                        shape,
                        None,
                    )
                    .into_iter()
                    .map(|mut p| {
                        at_round(&mut p, base, onward.rounds.get(base).copied().unwrap_or(1));
                        p
                    }),
                );
            }
            if walk_void() {
                return Vec::new();
            }
            // At the quantifier bound a walk is not taken further.
            // What it would have gone on to is kept: the least total
            // among its next steps, those the search would have
            // taken (a step to a node settled lighter is no walk of
            // the search).
            if path.steps_taken >= n_max {
                let onward = next
                    .iter()
                    .filter(|p| {
                        settled
                            .get(&adapter.intrinsic(p.ext.node))
                            .is_none_or(|&least| p.total <= least)
                    })
                    .map(|p| p.total)
                    .fold(None, |least: Option<f64>, t| {
                        Some(least.map_or(t, |l| l.min(t)))
                    });
                if let Some(t) = onward {
                    cut = Some(cut.map_or(t, |c| c.min(t)));
                }
                continue;
            }
            for (k, p) in next.into_iter().enumerate().filter(|(_, p)| {
                settled
                    .get(&adapter.intrinsic(p.ext.node))
                    .is_none_or(|&least| p.total <= least)
            }) {
                let mut at = place.clone();
                at.push(k as u32);
                pending.push(Waiting {
                    total: p.total,
                    reached,
                    path: p,
                    place: at,
                });
                reached += 1;
            }
            if pending.len() > f_max
                && let Some(nodes) =
                    past_the_frontier(adapter, pending.iter().map(|w| &w.path), f_max)
            {
                record_refusal_coded(
                    FRONTIER_BOUND,
                    format!("round {rounds}"),
                    frontier_exceeded(
                        f_max,
                        rounds,
                        pending.len(),
                        nodes,
                        (self.count.min, self.count.max),
                    ),
                );
                return Vec::new();
            }
        }
        // A walk cut at the bound whose next step stands at or below
        // the answer's total could have gone on to a survivor as
        // light or lighter: refused, as the exact walk refuses a
        // closure it could not finish (the search ended in silence
        // there). At the answer's own total too: a walk that ties is
        // an answer alike, and one cut there left the tie unsaid.
        // The total judged is the next step's, not the one the walk
        // stood at: judged where it stood, a tie could not be told
        // from the answer itself, whose own next steps are all
        // heavier and undercut nothing.
        if let Some(c) = cut
            && least.is_none_or(|l| c <= l)
        {
            record_refusal_coded(
                QUANTIFIER_BOUND,
                format!("round {n_max}"),
                format!(
                    "quantifier bound reached at round {n_max} with edges \
                     still to take — the lightest walk would be silently \
                     incomplete; write a count ceiling beside the budget, '{}' (a written \
                     ceiling stands above the bound), or raise --quantifier-bound",
                    crate::pipeline::ceiling_form(self.count.min)
                ),
            );
            return Vec::new();
        }
        // the walk's order: by round, then by the edges' order
        let mut answers: Vec<(GPath, Vec<u32>)> =
            matches.into_iter().map(|(p, _)| p).zip(placed).collect();
        answers.sort_by(|(_, a), (_, b)| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        return exit_walk(answers.into_iter().map(|(p, _)| p).collect(), shape);
    }

    /// The rounds of the set walk and of the exact one, from 1 to the
    /// ceiling: the matches, each with the repetitions it walked.
    /// `matches` holds the start, where a floor of zero and the guard
    /// admit it. `None` where the walk is refused.
    fn by_round(
        &self,
        anchor: GPath,
        mut matches: Vec<(GPath, usize)>,
    ) -> Option<Vec<(GPath, usize)>> {
        let (adapter, group) = (self.adapter, self.group);
        let base = self.shape.base;
        let (n_max, f_max) = (self.n_max, self.f_max);
        let (set_walk, lightest) = (self.set_walk, self.lightest);
        let count_quant = self.count;
        let stood = &self.stood;
        let admits = |p: &GPath| self.admits(p);
        let advance = |frontier: &[GPath], round: usize| self.advance(frontier, round);
        let hi = if set_walk {
            usize::MAX
        } else {
            count_quant.max.unwrap_or(n_max)
        };
        let mut frontier = vec![anchor];
        let mut answered = false;
        // What the guard said of each walk, by the key the plain walk
        // has two paths one by. "One sequence of edges that divides
        // between nested repetitions in more than one way is one walk
        // and one thread, and its counters are those of the division
        // with the fewest outer repetitions" (spec, Def. Walk). The
        // rounds run from the fewest, so the first round that may
        // answer a walk is that division's: the guard is asked of
        // the walk there, with its own counters, and what it said
        // stands for the walk in every later round, where a path
        // under the same key is another division of it. Each
        // division was asked, so a guard kept a walk by a round that
        // is not the walk's: `/a((/*){1;2}){1;2}[$iter = 2]`
        // answered the node two steps down, whose `$iter` is 1. (The
        // review of 2026-12-17, graph B5.) The rounds a walk is a
        // match of are as they were. Kept where a repetition can be
        // of more than one length, a body that holds a group or has
        // several alternatives: with one length a walk has one
        // division.
        //
        // Under the distal reach the guard is asked of each division
        // still: which round is a walk's there, every division's or
        // the fewest, is not said (`((->x)*)+!` answers the end of a
        // chain, by the division of the most repetitions), and a
        // guard that judged by the fewest beside a reach that
        // selects by the most would print a counter its own guard
        // refused.
        let divides = !group.predicates.is_empty()
            && group.reach != Reach::Distal
            && (group.alts.len() > 1
                || group
                    .alts
                    .iter()
                    .flatten()
                    .any(|e| matches!(e, PathElem::Group(_))));
        let mut said: HashMap<_, bool, PathHash> = HashMap::default();
        let mut judged = |p: &GPath| -> bool {
            if divides {
                *said.entry(p.key()).or_insert_with(|| admits(p))
            } else {
                admits(p)
            }
        };
        for count in 1..=hi {
            let reached = advance(&frontier, count);
            // a refusal met on a step (a cycle under the promise, a
            // negative weight) voids the walk, whatever it matched,
            // and so does a fold given up
            if walk_void() {
                return None;
            }
            // A path whose repetition walked no step stands where it
            // stood: empty repetitions fill what the floor still asks,
            // so it is a match with the repetitions it has walked, which
            // an empty one is never counted among (the start, where none
            // was walked, reads `$iter` and `$steps` zero). At or past
            // the floor the path was a match already when it was reached.
            let mut filled = false;
            if count <= count_quant.min {
                let before = matches.len();
                for &at in stood.borrow().iter() {
                    let mut standing = frontier[at].clone();
                    at_round(&mut standing, base, count - 1);
                    if judged(&standing) {
                        matches.push((standing, count - 1));
                    }
                }
                filled = matches.len() > before;
            }
            frontier = reached;
            // (the proximal reach: the nearest tier with a survivor)
            if filled && group.reach == Reach::Proximal && !lightest {
                answered = true;
                break;
            }
            if frontier.is_empty() {
                break;
            }
            // The frontier bound: paths in flight after the round's
            // merge, beyond one for each node they stand at. A set walk
            // never nears it (at most one arrival per edge); an exact
            // walk over data with many routes to a node does, and
            // refuses by name.
            if frontier.len() > f_max
                && let Some(nodes) = past_the_frontier(adapter, frontier.iter(), f_max)
            {
                record_refusal_coded(
                    FRONTIER_BOUND,
                    format!("round {count}"),
                    frontier_exceeded(
                        f_max,
                        count,
                        frontier.len(),
                        nodes,
                        (count_quant.min, count_quant.max),
                    ),
                );
                return None;
            }
            if count >= count_quant.min {
                let before = matches.len();
                matches.extend(
                    frontier
                        .iter()
                        .filter(|p| judged(p))
                        .map(|p| (p.clone(), count)),
                );
                // Proximal keeps only the smallest matched count: the
                // first tier with a survivor is the answer — stop
                // expanding. Under a budget the answer is the least
                // total, which a later round may hold: the walk runs on.
                if group.reach == Reach::Proximal && !lightest && matches.len() > before {
                    answered = true;
                    break;
                }
            }
        }
        // An open-ended walk that spent all N_max rounds with paths
        // still in flight: probe one more round. If anything is still
        // walkable the closure is truncated — refuse out loud instead
        // of returning it as if complete.
        if !set_walk && count_quant.max.is_none() && !answered && !frontier.is_empty() {
            if !advance(&frontier, n_max + 1).is_empty() {
                record_refusal_coded(
                    QUANTIFIER_BOUND,
                    format!("round {n_max}"),
                    format!(
                        "quantifier bound reached at round {n_max} with edges \
                         still to take — the closure would be silently \
                         incomplete; write a ceiling, '{}' (a written ceiling stands \
                         above the bound), or raise --quantifier-bound",
                        crate::pipeline::ceiling_form(count_quant.min)
                    ),
                );
                return None;
            }
        }
        Some(matches)
    }

    /// The reach: of the matches, each with the repetitions it
    /// walked, those the group's reach keeps and then its braces'
    /// selectors.
    fn reach(&self, matches: Vec<(GPath, usize)>) -> Vec<GPath> {
        let (adapter, group) = (self.adapter, self.group);
        let (braces, budgets) = (self.shape.braces, self.shape.budgets);
        let budgeted = self.shape.primary.is_some();
        let extreme = match group.reach {
            Reach::All => None,
            Reach::Proximal => matches.iter().map(|&(_, c)| c).min(),
            Reach::Distal => matches.iter().map(|&(_, c)| c).max(),
        };
        // Under a budget the distal reach is the heaviest walk within it
        // and the proximal the lightest, the count of steps aside.
        let mut kept: Vec<(GPath, usize)> = if budgeted && group.reach != Reach::All {
            let totals = matches.iter().map(|(p, _)| p.total);
            let extreme = if group.reach == Reach::Distal {
                totals.fold(f64::NEG_INFINITY, f64::max)
            } else {
                totals.fold(f64::INFINITY, f64::min)
            };
            matches
                .into_iter()
                .filter(|(p, _)| p.total == extreme)
                .collect()
        } else {
            matches
                .into_iter()
                .filter(|&(_, c)| extreme.is_none_or(|e| c == e))
                .collect()
        };
        // A reach selector per brace (ruling 2026-11-10: "last brace first,
        // first brace tie-breaker"): the last brace's has selected; each
        // earlier brace that carries one then selects among the walks
        // still tied, from right to left, the least of its own cost under
        // `?` and the greatest under `!` (a count brace by its rounds). A
        // brace without a selector orders nothing.
        for (k, selector) in group.selectors.iter().enumerate().rev() {
            if *selector == Reach::All || kept.len() < 2 {
                continue;
            }
            let Some(brace) = braces.get(k) else {
                continue;
            };
            // the brace's place among the budgets, where it is one
            let slot = brace
                .budget
                .is_some()
                .then(|| braces[..k].iter().filter(|q| q.budget.is_some()).count());
            let cost = |p: &GPath, rounds: usize| -> f64 {
                match slot {
                    Some(i) => p.costs.get(i).copied().flatten().unwrap_or(0.0),
                    None => rounds as f64,
                }
            };
            let costs = kept.iter().map(|(p, c)| cost(p, *c));
            let extreme = if *selector == Reach::Distal {
                costs.fold(f64::NEG_INFINITY, f64::max)
            } else {
                costs.fold(f64::INFINITY, f64::min)
            };
            kept.retain(|(p, c)| cost(p, *c) == extreme);
        }
        let out: Vec<GPath> = kept.into_iter().map(|(p, _)| p).collect();
        // The reach selectors keep the equidistant set (ruling 2026-11-07): the
        // proximal reach every survivor of the first round that has one,
        // the distal every survivor of the last, per starting thread;
        // under a budget the nodes at the least total and at the greatest
        // within the bound. Each node once, its first walk at the tier
        // (spec: Expansion paths); no document-order tie-break beyond
        // that — one node is `@| [1]` after the reach. Every other form
        // answers every walk.
        //
        // Under a walk that carries a cost the reach never merges (the
        // user, 2026-11-10): it selects among the threads the plain walk
        // answers, which are one where the walk's own key has them one
        // (the node, the ground covered, the capsa, the arriving edge),
        // so two tied walks over two edges are two answers, alike or
        // not, and `$-` reads each walk's own edge. The reach by step
        // count alone stays the node set it is, one thread per node and
        // capsa.
        let out: Vec<GPath> = if group.reach == Reach::All || !budgets.is_empty() {
            out
        } else {
            let mut once: HashSet<(NodeId, Vec<(Option<String>, String)>)> = HashSet::new();
            out.into_iter()
                .filter(|p| once.insert((adapter.intrinsic(p.ext.node), reg_key(&p.register))))
                .collect()
        };
        out
    }
}

/// A walk that waits in the search by total ([`Walk::by_total`]): the
/// least total first and among equal totals the one reached first.
struct Waiting {
    total: f64,
    reached: u64,
    path: GPath,
    place: Vec<u32>,
}
impl Ord for Waiting {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // (reversed: the heap hands out its greatest)
        other
            .total
            .total_cmp(&self.total)
            .then_with(|| other.reached.cmp(&self.reached))
    }
}
impl PartialOrd for Waiting {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Waiting {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}
impl Eq for Waiting {}

/// Expand a path-pattern group from one anchor path. Repetitions run
/// from 1 to the quantifier's ceiling (open forms: the adapter's
/// bound `N_max`); each repetition is the union over the group's
/// alternatives; results collect at every count `>= min`, with
/// count 0 contributing the anchor itself when the quantifier
/// admits zero repetitions (`*`, `{0;n}`). The group's reach then
/// keeps all matches, or only those at the smallest (`?`) or
/// largest (`!`) repetition count.
///
/// The bound is a refusal, not an ellipsis: an open-ended walk that
/// still has edges to take when `N_max` rounds are spent refuses
/// rather than passing off its first `N_max` rounds as the
/// closure. A walk whose frontier drains before the bound — or a
/// proximal reach that found its first tier — is complete and
/// stays silent. A written `{m;n}` runs to its own ceiling, above
/// the bound as below it (ruling 2026-11-28), and reaching it with
/// edges left is the depth the author asked for, no refusal.
pub(crate) fn expand_group(
    adapter: &impl ArborAdapter,
    group: &Group,
    anchor: GPath,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    // the braces of the group this one is nested in, whose budgets
    // weigh its legs too; `None` for a group that stands in no other
    around: Option<&WalkBraces<'_>>,
) -> Vec<GPath> {
    let n_max = quantifier_bound(adapter);
    let Some(Braces {
        braces,
        count: count_quant,
        budgets,
        primary,
    }) = Braces::resolve(group, n_max)
    else {
        return Vec::new();
    };
    // (what the budgets' legs showed is told when the walk ends)
    let _walked = BudgetsWalked(&budgets);
    // the levels this walk stands under: the rounds of the groups
    // around it, which its own round joins
    let base = anchor.rounds.len();
    let shape = WalkBraces {
        braces: &braces,
        budgets: &budgets,
        primary,
        base,
        from: anchor.ext.node,
        around,
    };
    // a budget of a group around this one weighs this walk's legs: a
    // form that keeps one arrival of several, or never makes the
    // dearer walks, would choose among walks that cost differently
    // there
    let weighed_around = around.is_some_and(|a| a.weighs());
    let f_max = frontier_bound(adapter);
    // A budget (spec: The budget quantifier): the bounds resolved
    // under the run's units; a budgeted walk is exact.
    let mut anchor = anchor;
    // A budget weighs every leg walked under it, those of a group
    // nested inside among them: the nested walk begins costs of its
    // own and the path keeps the costs of the walks around it beside
    // (`GPath::outer`). (Until 0.75 the nested walk began the only
    // costs anew, so the outer budget bounded nothing and `$total`
    // read the first leg: `A((->x){1}){;15_EUR}` answered every node
    // at 0_EUR, and 0.74 refused the form.)
    // So this walk's costs begin here; those of the walk around it
    // are kept beside, the next level out.
    if around.is_some() {
        anchor.outer.truncate(base.saturating_sub(1));
        let total = anchor.total;
        anchor
            .outer
            .push((std::mem::take(&mut anchor.costs), total));
    } else {
        anchor.outer.clear();
    }
    anchor.costs = vec![None; budgets.len()];
    anchor.total = 0.0;
    // this walk counts its steps from here
    anchor.starts.truncate(base);
    anchor.starts.push(anchor.steps_taken);
    // The SET WALK (spec: Expansion paths): a group with no push and
    // no mark, under an open quantifier whose floor is at most one,
    // for all matches or the proximal reach — the forms whose answer
    // is a node set the distance expansion gives exactly. It reaches
    // each node once, at the fewest rounds, and runs to its fixpoint:
    // the graph bounds its rounds, not the quantifier bound. Every
    // other form — a ceiling, a floor above one, the distal reach —
    // and every recording walk is an EXACT WALK: one acyclic walk
    // per history, under the quantifier bound. An exact group inside
    // a set walk records its own ground and hands set paths back; a
    // group inside an exact walk is exact, however deep.
    // Every walk is answered (spec: Expansion paths): the set walk
    // stays an internal expansion where the answer cannot tell, the
    // proximal reach alone — one thread per node at its first round.
    // What consumes the walk reads nodes alone — a reach selector selects
    // per node, a collapsing reducer or a graph table follows the
    // branch — so a node-level expansion is exact: the plain open
    // walk by node (every node reachable at all is reachable by an
    // acyclic walk), the exact forms under the acyclic promise.
    let node_level = anchor.node_level || group.reach != Reach::All;
    // A body that reads `$thread` reads the number of each walk among
    // those in flight in its repetition, the exact walk's, one per
    // history (ruling 2026-11-23). Each shorter form has fewer in
    // flight and would number those: the group is walked exactly.
    // (Asked last and once, where a shorter form would otherwise
    // run: the question walks the group's own syntax.)
    let reads_thread = {
        let asked = std::cell::OnceCell::new();
        move || *asked.get_or_init(|| crate::syntax::local_ordinal::group_reads_thread(group))
    };
    // What the group reads of its walk, asked like the thread's
    // number: last, once, where a shorter form would otherwise run.
    let reads = {
        let asked = std::cell::OnceCell::new();
        move || *asked.get_or_init(|| group_reads(group))
    };
    // The lightest walks under a budget (spec: The budget
    // quantifier, the proximal reach): the survivors of LEAST total,
    // the tie set, as the distal reach keeps those of greatest
    // (ruling 2026-11-10: "proximal should give multiple results
    // only in case of a tie"; every node was answered at its own
    // least total, five towns where one is the nearest).
    let lightest = primary.is_some() && group.reach == Reach::Proximal;
    // How the group is walked: exactly, or in a form with fewer walks
    // in flight where nothing the group reads could tell. One choice,
    // made here ([`walk_form`]).
    let form = walk_form(
        group,
        &Standing {
            in_set_walk: anchor.set_walk,
            node_level,
            lightest,
            braces: braces.len(),
            budgets: &budgets,
            weighed_around,
        },
        &reads,
        &reads_thread,
    );
    let set_walk = form == WalkForm::Set;
    let anchor_was_set = anchor.set_walk;
    let anchor_ground = anchor.visited.clone();
    let anchor_united = anchor.united;
    // The acyclic promise (spec: Model Files, Acyclic links): every
    // step of the group over a link promised acyclic, all one way. A
    // set walk keeps no history, so the promise has nothing to spare
    // it. Over link steps alone the walk reads its paths round by
    // round ([`Walk::alive`]): it is under the promise while every
    // step taken was over a promised link and all went one way, and
    // leaves it at the first path that tells otherwise.
    let links_only = !set_walk && group_walks_links(group);
    // (the refusal of a return under the promise is each path's own,
    // on every form; the merge of the histories is the exact walk's
    // alone, where [`walk_form`] found nothing that could tell them
    // apart, and no walk that is taken again after a fold was given
    // up, [`take_group`])
    let merge_ok = matches!(form, WalkForm::Exact { merge: true }) && !anchor.unfolded;
    // the set walk's frontier starts at the anchor, a position
    // reached at round 0 (`Walk::seen`)
    let mut seen: HashSet<(NodeId, Vec<(Option<String>, String)>)> = HashSet::new();
    if set_walk {
        seen.insert((
            adapter.intrinsic(anchor.ext.node),
            reg_key(&anchor.register),
        ));
    }
    let walk = Walk {
        adapter,
        group,
        trace,
        outer,
        witness,
        shape,
        count: &count_quant,
        n_max,
        f_max,
        set_walk,
        merge_ok,
        lightest,
        alive: std::cell::Cell::new(links_only),
        way: std::cell::Cell::new(None),
        lapses: anchor.lapses,
        seen: std::cell::RefCell::new(seen),
        stood: std::cell::RefCell::new(Vec::new()),
    };
    anchor.set_walk = set_walk;
    let mut matches: Vec<(GPath, usize)> = Vec::new();
    // the start under a floor of zero: no repetition made, round
    // zero (ruling 2026-11-21: `$iter` = 0 there). The guard is
    // asked of the start as it stands in the walk, its round set:
    // asked of the anchor it found no walk around its read, and
    // `(/*){;2}[$steps = 1]` was refused where a floor of one
    // answers (0.73.0; `[$-:steps = 1]` there answered in 0.72).
    if count_quant.min == 0 {
        let mut start = anchor.clone();
        at_round(&mut start, base, 0);
        if walk.admits(&start) {
            matches.push((start, 0));
        }
    }
    // (the search by total, least first, each node settled at its
    // least total: [`walk_form`] chose it where it is exact)
    if form == WalkForm::ByTotal {
        return walk.by_total(&anchor, matches);
    }
    let Some(matches) = walk.by_round(anchor, matches) else {
        return Vec::new();
    };
    let mut out = exit_walk(walk.reach(matches), &walk.shape);
    // An exact group inside a set walk: its results rejoin the set
    // walk with the anchor's ground, as set paths.
    if anchor_was_set && !set_walk {
        for p in &mut out {
            p.set_walk = true;
            p.visited = anchor_ground.clone();
            p.united = anchor_united;
        }
    }
    out
}

/// The walk's results leave the group with the walk's facts on them
/// (spec: Walk facts): the one command after the group reads `$-`
/// and `$iter`, `$steps`, `$total`, `@total` for the walk that ended
/// there.
fn exit_walk(mut out: Vec<GPath>, shape: &WalkBraces) -> Vec<GPath> {
    for p in &mut out {
        p.ext.walk = Some(Box::new(shape.facts(p)));
        // the walk is over: the path goes on under the groups
        // around it alone
        p.rounds.truncate(shape.base);
        p.starts.truncate(shape.base);
        // and under the costs of the walk around it, the legs walked
        // here folded into them
        if shape.around.is_some()
            && let Some((costs, total)) = p.outer.pop()
        {
            p.costs = costs;
            p.total = total;
        }
    }
    out
}

/// How a quantified group is walked (spec: Expansion paths). The
/// exact walk makes one acyclic walk per history and is right for
/// every group; each of the other forms keeps fewer walks in flight
/// and is taken only where nothing the group reads can tell the
/// difference. The choice was made in three places, each asking its
/// own part of what the group reads, and four wrong answers came of
/// it (the review of 2026-11-23): it is made here, once.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WalkForm {
    /// The set walk: one arrival per node, at the fewest rounds,
    /// run to its fixpoint.
    Set,
    /// One walk per history. Under an acyclic promise the histories
    /// that arrive at one node by one edge are merged where `merge`
    /// says nothing read could tell them apart.
    Exact { merge: bool },
    /// The search by total under a cost budget: least first, each
    /// node settled at its least total.
    ByTotal,
}

/// Where a group stands when its form is chosen: what the entering
/// path and the braces say, beside the group's own syntax.
struct Standing<'a> {
    /// The entering path belongs to a set walk: a group inside an
    /// exact walk is exact, however deep.
    in_set_walk: bool,
    /// What consumes the walk reads nodes alone.
    node_level: bool,
    /// The proximal reach under a budget: the lightest survivors.
    lightest: bool,
    /// The number of the group's braces.
    braces: usize,
    /// The group's budget braces.
    budgets: &'a [BudgetBounds],
    /// A budget of a group around this one weighs its legs: a form
    /// that keeps one arrival of several, or never makes the dearer
    /// walks, would choose among walks that cost differently there.
    weighed_around: bool,
}

/// The form a group is walked in. What the group reads of its walk
/// (`reads`) and whether its body reads `$thread` (`reads_thread`)
/// are asked last and once, where a shorter form would otherwise
/// run: each question walks the group's own syntax.
fn walk_form(
    group: &Group,
    at: &Standing<'_>,
    reads: &dyn Fn() -> GroupReads,
    reads_thread: &dyn Fn() -> bool,
) -> WalkForm {
    let no_budget = at.budgets.is_empty() && !at.weighed_around;
    // THE SET WALK: a plain group in a form that asks for a node set
    // (`set_form`), for the proximal reach or a node-level reading
    // of all matches, under no budget.
    if at.in_set_walk
        && group_is_plain(group)
        && set_form(group)
        && (group.reach == Reach::Proximal || (group.reach == Reach::All && at.node_level))
        && no_budget
        // a guard that reads the walk tells two arrivals at a node
        // apart, and the set walk keeps the first alone; so does a
        // step's condition that reads the repetition or the count
        // (`(->*[$iter != 2 || P])+` lost a node the counted form
        // answers)
        && !reads().guard_facts
        && !reads().guard_edge
        && !reads().body_facts
        && !reads_thread()
    {
        return WalkForm::Set;
    }
    // THE SEARCH BY TOTAL is exact where one brace bounds the walk
    // and nothing can prefer a dearer arrival: no count brace and no
    // second budget, no floor, a cost that grows with every dearer
    // way in (the sums; not `min`, which can fall, nor `max`, which
    // can tie), alternatives of one step each, a
    // guard that reads the node alone, and a body that does not read
    // `$thread` (the search takes its walks one at a time by cost
    // and never makes the dearer ones, which the number counts). A
    // group that records its way (`(->* .(::code))`) is searched
    // too: the routes answered are those of the lightest walks,
    // every one that ties. Weights are non-negative there (a
    // negative one refuses on the step). Any other form runs the
    // exact walk and keeps its lightest survivors. (The search ran
    // for every form: `{;15_h}{*_EUR}[P]?` answered nothing where
    // the cheap way in ran out of hours, `{;1}{*_EUR}?` answered a
    // walk of two steps, a floor and `min:` were not looked at.)
    if at.lightest
        && at.braces == 1
        && at.budgets.len() == 1
        && at.budgets[0].floor.is_none()
        // (`max:` never falls along a walk, and still the search is
        // not exact under it: the search settles a node at its
        // least total and never makes a dearer arrival, which is
        // right where a dearer way in gives a dearer walk, a sum.
        // Under the extreme leg a walk dearer on the way may TIE at
        // the end, its long leg come early where another's comes
        // late, and "walks that tie are answers alike" (spec: A
        // budget; ruling 2026-11-10). Two roads to Susa, of 7 and
        // of 23 stages, both with a longest stage of 137 parasangs:
        // the plain walk and the distal reach answered both, the
        // proximal one. Lang's finding of 2026-11-29, from the
        // manual's review.)
        && !matches!(
            at.budgets[0].function,
            CostFunction::Min | CostFunction::Max
        )
        && one_recorded_step_alternatives(group)
        && !reads().guard_facts
        && !reads().guard_edge
        // a step's condition that reads the repetition or the count
        // (`(->*[$iter <= 2]){;300_EUR}[P]?` answered nothing)
        && !reads().body_facts
        // the search settles a node at its least total whatever the
        // capsa: a guard that reads what the walk recorded would
        // never be asked of the dearer walk it holds for
        && !(reads().guard_capsa && !group_is_plain(group))
        && !reads_thread()
        // (a budget around this group may end the lightest walk
        // here where a dearer one goes on)
        && !at.weighed_around
    {
        return WalkForm::ByTotal;
    }
    // THE EXACT WALK, and its merge under an acyclic promise. The
    // promise changes no answer (spec: Acyclic links): it merges the
    // histories only where nothing read could tell them apart, a
    // node-level reading, no budget (the totals would tell) and no
    // read of `$thread` in the body (the merged histories are walks
    // of their own in the next repetition's numbers). Nor where the
    // guard or a step's condition reads a fact of the walk: two
    // histories at one node by one edge may differ in their count of
    // steps (a group nested inside makes them), and
    // `((->x){1;2}){2}[$steps = 3]` answered under a plain model and
    // not under the promise. The one arriving edge is the merge's
    // own key and may be read.
    WalkForm::Exact {
        merge: at.node_level
            && no_budget
            && !reads().guard_facts
            && !reads().body_facts
            && !reads_thread(),
    }
}

/// Whether a quantifier's form asks for a node set alone: an open
/// quantifier with a floor of at most one, under all matches or the
/// proximal reach — the forms whose answer the distance expansion
/// gives exactly, since the nodes some acyclic walk reaches are the
/// nodes a shortest walk reaches (spec: Expansion paths). An exact
/// count, a ceiling, a floor above one or the distal reach ask about
/// acyclic walks of a given length and expand exactly.
/// The alternatives are one step each: a set walk keeps no ground,
/// so inside `(->a->b)` nothing blocks a node met in mid-repetition,
/// and the walk reached nodes no acyclic walk reaches
/// (`/towns/S(->a->b)+ @| collapse` answered Q, P, U where the exact
/// walk answers Q).
pub(crate) fn set_form(group: &Group) -> bool {
    // one brace, a count: a budget asks about a cost, which the set
    // walk does not keep (the bounds were read off the first brace
    // whatever it was, and the one caller asked for no budget beside)
    group.more.is_empty()
        && group.quant.budget.is_none()
        && group.quant.min <= 1
        && group.quant.max.is_none()
        && group.reach != Reach::Distal
        && one_step_alternatives(group)
}

/// Whether every alternative of the group is one step, and
/// beside it nothing but the pushes and marks that record the way.
/// A repetition then moves by one edge, with no node in between.
fn one_recorded_step_alternatives(group: &Group) -> bool {
    group.alts.iter().all(|alt| {
        alt.iter()
            .filter(|e| matches!(e, PathElem::Step(_)))
            .count()
            == 1
            && alt.iter().all(|e| {
                matches!(
                    e,
                    PathElem::Step(_) | PathElem::Push { .. } | PathElem::Mark(_)
                )
            })
    })
}

/// Whether every alternative of the group is one step.
fn one_step_alternatives(group: &Group) -> bool {
    group
        .alts
        .iter()
        .all(|alt| matches!(alt.as_slice(), [PathElem::Step(_)]))
}

/// Whether a step's condition reads an arriving edge or a fact of
/// the walk (`$STEPS` among them): the streamed walk tests its nodes
/// with no thread behind them and no count of steps, and read
/// `$STEPS` as zero (`/nodes/*[$STEPS > 0] @| count` answered 0).
pub(crate) fn condition_reads_walk(e: &PredExpr) -> bool {
    use crate::syntax::ast::visit::Visitor;
    let mut reads = EdgeReads(false);
    reads.pred(e);
    reads.0
}

/// Whether any of `commands` reads an arriving edge (`$-`, `@-`) or
/// a fact of the walk (`$iter`, `$steps`, `$total`, `@total`): what
/// follows a walk then tells two arrivals at a node apart.
pub(crate) fn commands_read_edges(commands: &[Command]) -> bool {
    use crate::syntax::ast::visit::Visitor;
    let mut reads = EdgeReads(false);
    for c in commands {
        reads.command(c);
    }
    reads.0
}

/// What a group reads that tells two walks to one node apart, in its
/// own body and in its guard: asked by every shorter form of the walk
/// before it runs. A guard that reads the node alone answers alike
/// for every walk that ends there; one that reads the walk tells two
/// arrivals apart, so a search that keeps one arrival per node
/// cannot run it (spec: Expansion paths, the predicates filter the
/// matches before the reach selects;
/// `/airports/FRA(->*)+[$-::code = "CA016"]?` answered nothing where
/// `{1;3}` answers SIN). (Each form asked a different part of it: the set
/// walk and the search asked the guard for the walk's facts, none
/// asked the body, the merge under the promise asked neither, and
/// four answers came out wrong; the review of 2026-11-23.)
#[derive(Clone, Copy, Default)]
struct GroupReads {
    /// The body reads a fact of the walk (`$iter`, `$steps`,
    /// `$total`, `$STEPS`) in a step's condition or a push: the
    /// repetition and the count differ between two arrivals.
    body_facts: bool,
    /// The guard reads a fact of the walk, or every arriving edge
    /// (`@-`).
    guard_facts: bool,
    /// The guard reads the one arriving edge (`$-`).
    guard_edge: bool,
    /// The guard reads the capsa the walk made: a regula, a mark,
    /// the invoking thread.
    guard_capsa: bool,
}

/// The reads of one piece of a group's syntax, by kind.
#[derive(Default)]
struct WalkReads {
    facts: bool,
    edge: bool,
    edges: bool,
    capsa: bool,
}

impl crate::syntax::ast::visit::Visitor for WalkReads {
    fn operand(&mut self, o: &Operand) {
        use crate::syntax::ast::{Anchor, RegRef};
        match o {
            Operand::WalkFact { .. } | Operand::StepsTaken => self.facts = true,
            Operand::Edge { .. } => self.edge = true,
            Operand::Edges { .. } => self.edges = true,
            // the session's memory is no part of the walk's capsa
            Operand::Recall(RegRef::Session(_) | RegRef::SessionRecord) => {}
            Operand::Recall(_) | Operand::Invoking(_) => self.capsa = true,
            Operand::Rel {
                anchor:
                    Anchor::Mark(_)
                    | Anchor::MarkIndex(_)
                    | Anchor::MarkTop
                    | Anchor::MarkBack(_)
                    | Anchor::MarksAll
                    | Anchor::MarksNamed(_),
                ..
            } => self.capsa = true,
            _ => {}
        }
        crate::syntax::ast::visit::walk_operand(self, o);
    }
}

fn group_reads(group: &Group) -> GroupReads {
    use crate::syntax::ast::visit::Visitor;
    let mut body = WalkReads::default();
    for alt in &group.alts {
        for e in alt {
            body.elem(e);
        }
    }
    let mut guard = WalkReads::default();
    for p in &group.predicates {
        guard.predicate(p);
    }
    GroupReads {
        body_facts: body.facts,
        guard_facts: guard.facts || guard.edges,
        guard_edge: guard.edge,
        guard_capsa: guard.capsa,
    }
}

/// The one question the walk's shortcuts ask before they run: is an
/// arriving edge read?
struct EdgeReads(bool);

impl crate::syntax::ast::visit::Visitor for EdgeReads {
    fn operand(&mut self, o: &Operand) {
        if matches!(
            o,
            Operand::Edge { .. }
                | Operand::Edges { .. }
                | Operand::WalkFact { .. }
                | Operand::StepsTaken
        ) {
            self.0 = true;
        } else {
            crate::syntax::ast::visit::walk_operand(self, o);
        }
    }
}

/// Whether a pattern records nothing along the walk: no push and no
/// mark in any alternative, nested groups included. A recording walk
/// yields one result per walk, so it is exact whatever its form.
pub(crate) fn group_is_plain(group: &Group) -> bool {
    group.alts.iter().flatten().all(|e| match e {
        PathElem::Step(_) => true,
        PathElem::Group(g) => group_is_plain(g),
        PathElem::Mark(_) | PathElem::Push { .. } | PathElem::Hole(_) | PathElem::Param(_) => false,
    })
}

/// `::name` on a node: the document's property, or — when the
/// adapter declares the key an alias and the node
/// has no such property — its metadata. Data always wins.
///
/// With whether the node has the property: one that is there and
/// null reads as one that is absent.
fn property_read(adapter: &impl ArborAdapter, node: NodeId, name: &str) -> (Value, bool) {
    if let Some(v) = adapter.property(node, name) {
        return (v, true);
    }
    if adapter.aliased_metadata(node).contains(&name)
        && let Some(v) = adapter.metadata(node, name)
    {
        return (v, true);
    }
    (Value::Null, false)
}

/// Whether a path's endpoint passes the group's predicates, with
/// the path's arrived-by edge in scope as `$-`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn group_admits(
    adapter: &impl ArborAdapter,
    group: &Group,
    path: &GPath,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    shape: &WalkBraces,
) -> bool {
    if !group.traits.is_empty() && !trait_clauses_ok(adapter, path.ext.node, &group.traits) {
        return false;
    }
    if group.predicates.is_empty() {
        return true;
    }
    let exprs: Vec<&PredExpr> = group
        .predicates
        .iter()
        .filter_map(|p| match p {
            Predicate::Expr(e) => Some(e),
            _ => None,
        })
        .collect();
    // The path's own register: the marks the walk made are read
    // from it (`$$.x` inside the group's guard); the walk's facts
    // beside the edge.
    let facts = shape.facts(path);
    // The thread that entered the group: its number at its own
    // level, and `$THREAD`. A group nested in another group's
    // alternative is entered by a walk of that group, and its guard
    // stands in the outer group: `$thread` there is that walk's
    // number (it read the entering thread's, the review of
    // 2026-11-23).
    let (taking, walking) = crate::pipeline::stepping();
    let (thread_count, group_count) = crate::pipeline::stepping_counts(outer.is_some());
    let (thread_count, group_count) = (
        crate::pipeline::KeptCount::of(thread_count),
        crate::pipeline::KeptCount::of(group_count),
    );
    let scope = Scope {
        prov: None,
        group_ordinal: walking.or(taking),
        thread_ordinal: match outer {
            Some(by) => by.thread_ordinal,
            None => crate::pipeline::judging_top().or(taking),
        },
        thread_count,
        group_count,
        outer,
        register: &path.register,
        crossing: path.last_edge.as_ref(),
        walk: Some(&facts),
        witness: (!witness.is_empty()).then_some(witness),
        ..Scope::at(&path.ext)
    };
    // Under a correlation witness the guard is evaluated per
    // thread, like a step predicate (see `apply_predicates`).
    if !witness.is_empty() {
        return exprs
            .iter()
            .all(|e| eval_pred_expr_at(adapter, path.ext.node, e, trace, witness, scope));
    }
    exists_binding(
        adapter,
        path.ext.node,
        &exprs,
        trace,
        &mut Vec::new(),
        scope,
    )
}

/// Whether the group walks crosslinks alone: every step of every
/// alternative, nested groups included, is a link step by a label or
/// a wildcard — the walks the acyclic promise can spare their
/// histories. A child step or a navop wildcard leaves a walk its
/// histories.
fn group_walks_links(group: &Group) -> bool {
    group.alts.iter().flatten().all(|elem| match elem {
        PathElem::Hole(_) | PathElem::Param(_) => false,
        PathElem::Mark(_) | PathElem::Push { .. } => true,
        PathElem::Group(g) => group_walks_links(g),
        PathElem::Step(step) => {
            matches!(step.axis, Axis::OutLink | Axis::InLink | Axis::BothLink)
                && matches!(step.matcher, Matcher::Name(_) | Matcher::Any)
                && step.labels.is_empty()
        }
    })
}

/// The promise a step is taken under (spec: Model Files, Acyclic
/// links): the declaration that promises its link acyclic, asked of
/// the adapter at `from`, where the path stands, and the way the
/// link is walked, forward (`true`) or backward. `None` for a link
/// that carries no promise and for every step that is no link step:
/// a tree step, and the navop wildcard, which may take one.
fn step_promise(
    adapter: &impl ArborAdapter,
    from: NodeId,
    step: &Step,
    edge: Option<&EdgeCtx>,
    to: NodeId,
) -> Option<(String, bool)> {
    match &step.axis {
        Axis::OutLink | Axis::InLink | Axis::BothLink => {
            let edge = edge?;
            let decl = adapter.acyclic_link(from, &edge.label)?;
            // (a link from a node to itself is walked forward)
            Some((decl, edge.target == to))
        }
        // a resolution step (`::manager_id-->`) walks the reference
        // under its label: the written one, else the property's
        // default label, else the property
        Axis::Resolve { property, label } => {
            let decl = label
                .as_deref()
                .and_then(|l| adapter.acyclic_link(from, l))
                .or_else(|| {
                    let p = property.as_deref()?;
                    adapter
                        .acyclic_link(from, crate::adapter::reference_label(p))
                        .or_else(|| adapter.acyclic_link(from, p))
                })?;
            Some((decl, true))
        }
        _ => None,
    }
}

thread_local! {
    /// A path of a walk folded under the acyclic promise met a return
    /// the fold cannot place: the walks in flight are void, and the
    /// group that stands in no other is taken again history by
    /// history ([`take_group`]).
    static FOLD_LOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// How many folds have been given up, for the tests to read.
    pub(crate) static FOLDS_GIVEN_UP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the walk in flight is void: a refusal was met on a step (a
/// cycle under the promise, a negative weight), or a fold was given
/// up ([`FOLD_LOST`]).
fn walk_void() -> bool {
    crate::value::ambient::refusal_pending() || FOLD_LOST.get()
}

/// The walks of a group that stands in no other, from the anchor
/// `enter` makes (asked `true` for a walk that folds nothing).
///
/// The acyclic promise changes no answer (spec: Model Files, Acyclic
/// links): it lets a walk read by node go by node and round, the
/// histories at one position one path with their grounds united
/// ([`merge_by_position`]). That is exact while no path returns. A
/// return that closes over promised steps alone, all one way, is the
/// data breaking the promise, refused for any of the histories. Any
/// other return, over a link with no promise, a tree step or a turn
/// of the way, breaks none: it blocks the histories that stood on the
/// node and no other, and a united ground cannot tell which those
/// are. The fold is given up there, and the group is walked again
/// from its start with every history kept, as it is with no promise.
/// (The merged paths went on with their united grounds after the walk
/// had left the promise, and blocked histories that had not been at
/// the node: the cases of 2026-12-18; the review of 2026-12-17, fix
/// F24.)
fn take_group(
    adapter: &impl ArborAdapter,
    group: &Group,
    enter: impl Fn(bool) -> GPath,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
) -> Vec<GPath> {
    // (a walk inside a step's condition of a walk in flight is a walk
    // of its own: what it finds is not the outer walk's, and what the
    // outer one found is kept for it)
    let before = FOLD_LOST.replace(false);
    let walks = expand_group(adapter, group, enter(false), trace, outer, witness, None);
    let lost = FOLD_LOST.replace(before);
    if !lost || crate::value::ambient::refusal_pending() {
        return walks;
    }
    #[cfg(test)]
    FOLDS_GIVEN_UP.set(FOLDS_GIVEN_UP.get() + 1);
    record_debug(WALK, "the fold", || {
        "a walk folded under the acyclic promise met a return that closes over a step \
         with no promise: the group is walked again, history by history"
            .to_string()
    });
    let before = FOLD_LOST.replace(false);
    let walks = expand_group(adapter, group, enter(true), trace, outer, witness, None);
    FOLD_LOST.set(before);
    walks
}

/// The nearest names first, and no more than a message holds: what
/// a surface has, for the warning that names it.
pub(crate) fn surface_names(have: &[String], asked: &str) -> String {
    const SHOWN: usize = 16;
    if have.is_empty() {
        return "none".to_string();
    }
    let mut names: Vec<&String> = have.iter().collect();
    if names.len() > SHOWN {
        names.sort_by_key(|n| crate::stdlib::levenshtein(n, asked));
    }
    let shown: Vec<&str> = names.iter().take(SHOWN).map(|n| n.as_str()).collect();
    if have.len() > SHOWN {
        format!("{}, … ({} in all)", shown.join(", "), have.len())
    } else {
        shown.join(", ")
    }
}

/// A property a declared surface lacks (ruling 2026-11-10): where
/// the source of `node` declares every property its members have (a
/// table's columns, a CSV's header) and `name` is none of them, a
/// warning names the container and what it has. Such a source is
/// asked once per container and name; one that declares nothing is
/// judged by the run (below); no answer changes.
/// (`/employees/* | ::nosuch` answered null per row in silence, and
/// `[::nosuch = 1]` nothing.) A flag predicate, `[::name]` or
/// `[!::name]`, is itself the question (ruling 2026-11-11): its
/// warning is kept, and raised at the run's end only when nothing
/// the test asked has the name. `//*[::name]` over a database tells
/// the tables that have the column from those that lack it;
/// `/employees/*[::manger_id]` is still told of.
///
/// A source that declares nothing has no surface to ask (ruling
/// 2026-11-25): the run itself is the evidence. A node there that
/// lacks the name is tallied, and the warning falls when the run
/// ends if no node read under the name has it
/// ([`undeclared_miss`]). `there` says the node has the property
/// though it read null (`{"title": null}`), or withholds it: no
/// miss.
/// A property as a message names it: by its name in quotes, and the
/// one with the empty name as the default projection.
pub(crate) fn property_said(name: &str) -> String {
    match name {
        "" => "default projection ('::')".to_string(),
        name => format!("property '{name}'"),
    }
}

/// What the source of `node` says of the property `name` that its
/// kind had in an earlier release and has no more
/// ([`crate::adapter::PROPERTIES_MOVED`]).
fn property_moved(adapter: &impl ArborAdapter, node: NodeId, name: &str) -> Option<String> {
    match adapter.metadata(node, crate::adapter::PROPERTIES_MOVED)? {
        Value::Record(moved) => moved
            .iter()
            .find(|(was, _)| was.as_str() == name)
            .map(|(_, sentence)| sentence.to_string()),
        _ => None,
    }
}

/// [`property_moved`] as the close of a line that lists the
/// properties there.
fn moved_close(adapter: &impl ArborAdapter, node: NodeId, name: &str) -> String {
    property_moved(adapter, node, name).map_or(String::new(), |sentence| format!("; {sentence}"))
}

pub(crate) fn unknown_property(adapter: &impl ArborAdapter, node: NodeId, name: &str, there: bool) {
    if crate::value::ambient::in_presence() {
        let container = adapter.parent(node).unwrap_or(node);
        if crate::value::ambient::presence_asked(container.0, name) {
            return;
        }
        let Some(surface) = adapter.surface(node) else {
            undeclared_miss(adapter, node, name, there);
            return;
        };
        let lacking = surface.properties.as_ref().and_then(|properties| {
            (!properties.iter().any(|p| p == name)).then(|| {
                crate::diagnostic::Diagnostic::warning(
                    crate::diagnostic::UNKNOWN_PROPERTY,
                    surface.container.as_str(),
                    format!(
                        "no {} on {}; its properties: {}{}",
                        property_said(name),
                        surface.container,
                        surface_names(properties, name),
                        moved_close(adapter, node, name)
                    ),
                )
            })
        });
        // a surface that declares no properties neither has the
        // name nor lacks it
        if lacking.is_some() || surface.properties.is_some() {
            crate::value::ambient::presence_ask(container.0, name, lacking);
        } else {
            undeclared_miss(adapter, node, name, there);
        }
        return;
    }
    let container = adapter.parent(node).unwrap_or(node);
    if crate::value::ambient::surface_asked(container.0, name, false) {
        return;
    }
    // a source that declares nothing answers at once and is not
    // remembered: its containers are as many as its nodes
    let Some(surface) = adapter.surface(node) else {
        undeclared_miss(adapter, node, name, there);
        return;
    };
    let Some(properties) = &surface.properties else {
        undeclared_miss(adapter, node, name, there);
        return;
    };
    crate::value::ambient::surface_ask(container.0, name, false);
    if properties.iter().any(|p| p == name) {
        return;
    }
    crate::value::ambient::record_warning_once(
        crate::diagnostic::UNKNOWN_PROPERTY,
        &surface.container,
        format!(
            "no {} on {}; its properties: {}{}",
            property_said(name),
            surface.container,
            surface_names(properties, name),
            moved_close(adapter, node, name)
        ),
    );
}

/// A node of a source that declares no properties read `name`
/// absent: the run's evidence ([`unknown_property`]). A child under
/// the name is the property there, as a node's property names have
/// it (an object's key that holds an object or an array reads null
/// as a property and is walked as a step): found, and no miss. The
/// node is looked at only while nothing read under the name has it.
/// A read the query gives a default for is no evidence
/// ([`with_default`](crate::value::ambient::with_default)).
fn undeclared_miss(adapter: &impl ArborAdapter, node: NodeId, name: &str, there: bool) {
    if there
        || crate::value::ambient::under_default()
        || !crate::value::ambient::property_undecided(name)
    {
        return;
    }
    // a node that is no member of a source that declares its
    // members (a table, a cell), a name a model declares: no evidence
    if !adapter.judged_by_the_run(node, name) {
        return;
    }
    if !adapter.children_named(node, name).is_empty() {
        crate::value::ambient::property_found(name);
        return;
    }
    if crate::value::ambient::property_missed(name, node.0) {
        crate::value::ambient::property_sample(name, adapter.property_names(node));
        if let Some(sentence) = property_moved(adapter, node, name) {
            crate::value::ambient::property_moved(name, sentence);
        }
    }
}

/// A label a declared surface lacks: where the source of `node`
/// declares every label that leaves or reaches its members (a
/// table's keys and those that point at it) and `label` is none of
/// them, a warning names the container and the labels there.
/// (`/employees/*[1](->manager_id)+` answered nothing in silence,
/// the label being `manager`.)
///
/// A label the surface has, borne only by edges that go the other
/// way than the step asks (`outgoing`, `incoming`: `->`, `<-`, both
/// for `--`), is told too (the user's ruling of 2026-11-29, relayed
/// by lang): `/departments/*->department` answered nothing in
/// silence, the label reaching the table and leaving none of its
/// rows.
pub(crate) fn unknown_label(
    adapter: &impl ArborAdapter,
    node: NodeId,
    label: &str,
    outgoing: bool,
    incoming: bool,
    step: usize,
) {
    let container = adapter.parent(node).unwrap_or(node);
    let first = !crate::value::ambient::surface_asked(container.0, label, true);
    // the way is asked of a container once by each step that goes
    // one way: what a container answers one step is no answer to
    // the step after it (`->department->department`)
    let way = u8::from(outgoing) | (u8::from(incoming) << 1);
    let one_way = outgoing != incoming;
    let way_asked = !one_way || crate::value::ambient::label_way_asked(container.0, step, way);
    if !first && way_asked {
        return;
    }
    let Some(surface) = adapter.surface(node) else {
        return;
    };
    if first {
        crate::value::ambient::surface_ask(container.0, label, true);
    }
    if !way_asked {
        crate::value::ambient::label_way_ask(container.0, step, way);
    }
    match label_miss(&surface, label, outgoing, incoming) {
        Some(LabelMiss::Absent(why)) if first => crate::value::ambient::record_warning_once(
            crate::diagnostic::UNKNOWN_LABEL,
            &surface.container,
            why,
        ),
        // told at the run's end, unless this step walks an edge from
        // another node: a union of two tables answers from the one
        // the label leaves, and a repetition's last round finds
        // nothing by design
        Some(LabelMiss::OtherWay(why)) if !way_asked => crate::value::ambient::label_other_way(
            step,
            way,
            crate::diagnostic::Diagnostic::warning(
                crate::diagnostic::UNKNOWN_LABEL,
                &surface.container,
                why,
            ),
        ),
        _ => {}
    }
}

/// How a declared surface fails a label asked of it, with the line
/// that says so.
enum LabelMiss {
    /// No edge of the container bears the label.
    Absent(String),
    /// Edges bear it, the other way than was asked.
    OtherWay(String),
}

/// Whether `surface` lacks `label` as it is asked (`None`: it has
/// it, or its list of labels is open), and the message. The labels
/// are listed each under its arrow, where the source says which way
/// it goes: the list was bare names, and a reader could not tell
/// `->album` from `<-track` (the labels of a table are its own keys
/// and the keys that point at it).
fn label_miss(
    surface: &crate::graph::adapter::Surface,
    label: &str,
    outgoing: bool,
    incoming: bool,
) -> Option<LabelMiss> {
    let labels = surface.labels.as_ref()?;
    let arrowed: Vec<String> = labels
        .iter()
        .flat_map(|l| {
            let mut ways = Vec::new();
            if surface.leaving.contains(l) {
                ways.push(format!("->{l}"));
            }
            if surface.reaching.contains(l) {
                ways.push(format!("<-{l}"));
            }
            if ways.is_empty() {
                ways.push(l.clone());
            }
            ways
        })
        .collect();
    if !labels.iter().any(|l| l == label) {
        return Some(LabelMiss::Absent(format!(
            "no edge of {} is labelled '{label}'; the labels there: {}",
            surface.container,
            surface_names(&arrowed, label)
        )));
    }
    let leaves = surface.leaving.iter().any(|l| l == label);
    let reaches = surface.reaching.iter().any(|l| l == label);
    let (asked, has, arrow) = match (outgoing, incoming) {
        (true, false) if !leaves && reaches => ("leaves", "reaches", "<-"),
        (false, true) if !reaches && leaves => ("reaches", "leaves", "->"),
        _ => return None,
    };
    Some(LabelMiss::OtherWay(format!(
        "no edge labelled '{label}' {asked} {0}: the label {has} it, '{arrow}{label}'; the \
         labels there: {1}",
        surface.container,
        arrowed.join(", ")
    )))
}

/// A label `@| edges` was given that no container of its context
/// bears the way it was asked (the user's ruling of 2026-11-29,
/// relayed by lang: the command is told as a step is): the table
/// came back empty in silence. The context is one question, since
/// the edges among its nodes leave some and reach others: a
/// container that bears the label the way asked answers for all,
/// and one whose labels are open leaves nothing to say. Asked only
/// where the step collected nothing.
pub(crate) fn unknown_label_among(
    adapter: &impl ArborAdapter,
    nodes: &[NodeId],
    label: &str,
    outgoing: bool,
    incoming: bool,
) {
    let mut seen: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    let mut absent: Option<(String, String)> = None;
    let mut other_way: Option<(String, String)> = None;
    for &n in nodes {
        if !seen.insert(adapter.parent(n).unwrap_or(n)) {
            continue;
        }
        let Some(surface) = adapter.surface(n) else {
            return;
        };
        if surface.labels.is_none() {
            return;
        }
        match label_miss(&surface, label, outgoing, incoming) {
            None => return,
            Some(LabelMiss::Absent(why)) => {
                absent.get_or_insert((surface.container, why));
            }
            Some(LabelMiss::OtherWay(why)) => {
                other_way.get_or_insert((surface.container, why));
            }
        }
    }
    // the label that goes the other way is the nearer miss
    if let Some((container, why)) = other_way.or(absent) {
        crate::value::ambient::record_warning_once(
            crate::diagnostic::UNKNOWN_LABEL,
            &container,
            why,
        );
    }
}

/// A node named for a message by its path from the root
/// (`/stations/1`), the names the adapter gives its ancestors.
pub(crate) fn node_path(adapter: &impl ArborAdapter, node: NodeId) -> String {
    let mut segments = Vec::new();
    let mut cur = Some(node);
    while let Some(n) = cur {
        if n == adapter.root() {
            break;
        }
        segments.push(adapter.name(n).unwrap_or_else(|| "*".to_string()));
        cur = adapter.parent(n);
    }
    segments.reverse();
    format!("/{}", segments.join("/"))
}

/// The exact walk under the acyclic promise: the paths of one round
/// standing at one node with one thread and one arriving edge are one
/// expansion path, its ground the union of theirs — the nodes from
/// which this one was reached, any of which reached again is a
/// cycle. The breadcrumbs' provenance unites as in [`dedup_paths`].
/// The arriving edge is the edge with its row, as [`GPath::key`] has
/// it: two rows on one leg are two edges, and the promise is cost,
/// not answers (the row was left out, so under the promise
/// `(->leg){1;2}[$-::id = 2]` lost the second row of a parallel
/// leg).
#[allow(clippy::type_complexity)]
fn merge_by_position(paths: Vec<GPath>) -> Vec<GPath> {
    let mut kept: Vec<GPath> = Vec::new();
    let mut index: HashMap<
        (
            NodeId,
            Vec<(Option<String>, String)>,
            Option<crate::graph::navigate::EdgeKey>,
        ),
        usize,
    > = HashMap::new();
    for p in paths {
        let key = (
            p.ext.node,
            reg_key(&p.register),
            p.last_edge.as_ref().map(|e| e.key()),
        );
        match index.get(&key) {
            Some(&i) => {
                let k = &mut kept[i];
                for (a, b) in k.register.iter_mut().zip(&p.register) {
                    a.prov.origins.union(&b.prov.origins);
                }
                // two grounds that differ: the union holds a node one
                // of the histories never stood on
                if k.visited != p.visited {
                    for &n in p.visited.iter() {
                        if let Err(j) = k.visited.binary_search(&n) {
                            std::sync::Arc::make_mut(&mut k.visited).insert(j, n);
                        }
                    }
                    k.united = true;
                }
                k.united |= p.united;
            }
            None => {
                index.insert(key, kept.len());
                kept.push(p);
            }
        }
    }
    kept
}

/// Fold one alternative's elements over a set of in-flight paths.
/// Steps apply from each path's node and, on an exact walk's path, drop
/// successors the path has already visited; nested groups recurse
/// with the outer path's visited set threaded through (a simple path
/// never revisits a node, however deeply the pattern nests). A set
/// walk's path keeps no history: `expand_group` spends positions.
pub(crate) fn expand_elems(
    adapter: &impl ArborAdapter,
    elems: &[PathElem],
    mut paths: Vec<GPath>,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    shape: &WalkBraces,
    // The walks that stood before each element in the calls before
    // this one of the same repetition and alternative, for `$thread`
    // inside the group (ruling 2026-11-23: "inside a quantified
    // group it numbers the walks of one repetition"); `None` where
    // the walks are taken one at a time by cost.
    mut walks: Option<&mut Vec<usize>>,
) -> Vec<GPath> {
    for (at_elem, elem) in elems.iter().enumerate() {
        // A mark pushes a reference to each in-flight path's node.
        if let PathElem::Mark(name) = elem {
            for path in &mut paths {
                path.register
                    .push(mark_reg(adapter, path.ext.node, name.clone()));
            }
            continue;
        }
        let mut next = Vec::new();
        if let PathElem::Step(step) = elem {
            prefetch_hint(adapter, step, paths.iter().map(|p| p.ext.node));
        }
        let before = walks.as_mut().map(|w| {
            if w.len() <= at_elem {
                w.resize(at_elem + 1, 0);
            }
            let before = w[at_elem];
            w[at_elem] += paths.len();
            before
        });
        for (k, path) in paths.iter().enumerate() {
            // this walk's number among the repetition's walks
            let walking = before.map(|b| b + k + 1);
            match elem {
                // a template hole never reaches a walk: the fill
                // replaces it before anything runs
                PathElem::Hole(_) | PathElem::Param(_) => {}
                PathElem::Step(step) => {
                    // a link step hands its edges over: one walk per
                    // edge (two rows on one leg, a node linked both
                    // ways)
                    // The step's own predicates are evaluated while
                    // it is tried, before the path it makes exists:
                    // inside a quantified group they read the walk's
                    // round and the steps with this one from a frame
                    // (ruling 2026-11-21; they read no fact of the
                    // walk until 0.73).
                    let try_step = || -> Vec<(NodeId, Option<EdgeCtx>)> {
                        let _stepping =
                            crate::pipeline::SteppingBase::new(path.ext.steps.map(|n| n + 1));
                        let _walking = crate::pipeline::walking_as(walking);
                        if let Some(edges) = link_edges(
                            adapter,
                            path.ext.node,
                            step,
                            trace,
                            outer,
                            witness,
                            &path.ext,
                            &path.register,
                        ) {
                            edges.into_iter().map(|(s, e)| (s, Some(e))).collect()
                        } else {
                            let mut succs = Vec::new();
                            apply_step(
                                adapter,
                                path.ext.node,
                                step,
                                trace,
                                outer,
                                witness,
                                &path.ext,
                                &path.register,
                                &mut succs,
                            );
                            succs
                                .into_iter()
                                .map(|s| (s, arrived_edge(adapter, path.ext.node, step, s)))
                                .collect()
                        }
                    };
                    let succs = if path.rounds.is_empty() {
                        try_step()
                    } else {
                        crate::pipeline::with_quantifier(
                            crate::pipeline::QFrame::Step {
                                rounds: path.rounds.clone(),
                                steps: path
                                    .starts
                                    .iter()
                                    .map(|from| (path.steps_taken + 1).saturating_sub(*from))
                                    .collect(),
                                enclosing: outer.map_or(0, |o| o.walk_levels()),
                            },
                            try_step,
                        )
                    };
                    for (s, edge) in succs {
                        // the promise the step is taken under: the
                        // declaration of a link promised acyclic, and
                        // the way it is walked
                        let promised = step_promise(adapter, path.ext.node, step, edge.as_ref(), s);
                        // A simple path never revisits a node. Under
                        // the acyclic promise a return is the data
                        // breaking it, refused naming the declaration
                        // (spec: Model Files, Acyclic links), where it
                        // closes over promised steps alone, all taken
                        // one way: the closing step is promised and
                        // goes the way the promised steps before it
                        // went, and the node is one the path has stood
                        // on since its last step with no promise and
                        // its last turn. The promise is of a link
                        // walked one way, so any other return breaks
                        // none and is no walk, as with no promise. (A
                        // link from a node to itself is a cycle of its
                        // own, whatever came before.)
                        if path.blocks(s) {
                            if let Some((decl, to)) = &promised
                                && (s == path.ext.node || path.way.is_none_or(|way| way == *to))
                                && !path.unpromised(s)
                            {
                                record_refusal_coded(
                                    crate::diagnostic::REFUSED,
                                    "the walk",
                                    format!(
                                        "a cycle under the promise '{decl}': the walk from \
                                         {} returns to {} after {} step{}",
                                        // (the ground is kept sorted:
                                        // its first node is the lowest,
                                        // not the start)
                                        node_path(adapter, shape.from),
                                        node_path(adapter, s),
                                        path.steps_taken + 1,
                                        if path.steps_taken == 0 { "" } else { "s" }
                                    ),
                                );
                                return Vec::new();
                            }
                            // a ground united under the fold cannot
                            // tell which of its histories stood on
                            // the node: the fold is given up
                            // ([`take_group`])
                            if path.united {
                                FOLD_LOST.set(true);
                                return Vec::new();
                            }
                            continue;
                        }
                        let mut p = path.with(s, edge, promised.map(|(_, to)| to));
                        // Under a budget an edge is crossed with its
                        // weight, or not at all: a missing weight is no
                        // weight, never a free step; past the ceiling the
                        // path ends here. Every budget brace weighs the leg
                        // under its rule (spec: Def. Cost Function), this
                        // group's and then those of every group around it,
                        // the nearest first.
                        if shape.weighs() {
                            let Some(edge) = &p.last_edge else { continue };
                            let forward = edge.target == p.ext.node;
                            let mut crossed = weigh_leg(
                                adapter,
                                shape.budgets,
                                shape.primary,
                                &mut p.costs,
                                &mut p.total,
                                edge,
                                forward,
                            );
                            let mut level = shape.around;
                            let mut k = p.outer.len();
                            while matches!(crossed, Ok(true)) {
                                let Some(around) = level else { break };
                                if k == 0 {
                                    break;
                                }
                                k -= 1;
                                let (costs, total) = &mut p.outer[k];
                                crossed = weigh_leg(
                                    adapter,
                                    around.budgets,
                                    around.primary,
                                    costs,
                                    total,
                                    edge,
                                    forward,
                                );
                                level = around.around;
                            }
                            match crossed {
                                Ok(true) => {}
                                Ok(false) => continue,
                                Err(why) => {
                                    record_refusal_coded(
                                        crate::diagnostic::REFUSED,
                                        "the quantifier",
                                        why,
                                    );
                                    return Vec::new();
                                }
                            }
                        }
                        next.push(p);
                    }
                }
                PathElem::Group(inner) => {
                    // the walk that enters the nested group, for the
                    // nested group's guard (`$thread` there)
                    let _walking = crate::pipeline::walking_as(walking);
                    next.extend(expand_group(
                        adapter,
                        inner,
                        path.clone(),
                        trace,
                        outer,
                        witness,
                        Some(shape),
                    ));
                }
                PathElem::Mark(_) => unreachable!("handled above"),
                // A breadcrumb: evaluate from the path's node — with
                // the walked edge as `$-` — and push. The path does
                // not move.
                PathElem::Push { name, body } => {
                    // The body sees no marks (as before the frontier
                    // carried them): a bare attachment at the node.
                    let state = GraphExt::continuing(path.ext.node);
                    let facts = shape.facts(path);
                    // the push is made by the walk that stands here:
                    // its number in the repetition is `$thread`, and
                    // `$THREAD` is the thread that entered the group
                    // (both read null here in the first 0.74.0-dev
                    // build, where `$iter` and `$steps` answered)
                    let entering = crate::pipeline::stepping_ordinal();
                    // (the counts that go with the two numbers: the
                    // walks of a repetition have none at hand)
                    let (thread_count, entering_count) =
                        crate::pipeline::stepping_counts(outer.is_some());
                    let scope = Scope {
                        prov: None,
                        outer,
                        crossing: path.last_edge.as_ref(),
                        walk: Some(&facts),
                        witness: (!witness.is_empty()).then_some(witness),
                        group_ordinal: walking.or(entering),
                        thread_ordinal: match outer {
                            Some(by) => by.thread_ordinal,
                            None => crate::pipeline::judging_top().or(entering),
                        },
                        thread_count: crate::pipeline::KeptCount::of(thread_count),
                        group_count: crate::pipeline::KeptCount::of(match walking {
                            Some(_) => Some(crate::pipeline::Count::GroupWalks),
                            None => entering_count,
                        }),
                        ..Scope::at(&state)
                    };
                    let (value, prov) = match body {
                        PushBody::Query(q) => {
                            subcontext_traced(q, adapter, path.ext.node, trace, Some(&scope))
                        }
                        PushBody::Expr(e) => {
                            let (v, o) = capture(|| {
                                operand_value_at(adapter, path.ext.node, e, trace, witness, scope)
                            });
                            (v, Prov::leaf(o))
                        }
                    };
                    let mut p = path.clone();
                    p.register.push(Reg {
                        prov,
                        site: Origin::at((path.ext.node).into(), command_now()),
                        placed: true,
                        name: name.clone(),
                        value,
                    });
                    next.push(p);
                }
            }
        }
        // Dedup by the full path key — never by node alone: two
        // exact-walk paths at the same node with different histories
        // (ground covered, breadcrumbs, arrived-by edge) have
        // different futures. A set walk's path carries the anchor's
        // ground alone, so its key is position, capsa and edge.
        paths = dedup_paths(next);
        if paths.is_empty() {
            break;
        }
    }
    paths
}

/// Deduplicate in-flight paths while preserving first-seen order.
/// The hasher of the walk's own tables, keyed by a path's key: the
/// ground it covers is hashed for every path at every element, a
/// vector of every node walked, and the default hasher, which is
/// built to withstand chosen keys, took most of a long walk's time
/// (the review of 2026-11-23, graph R7: sampled on a search across a
/// grid of ten thousand nodes, more stacks stood in it than in the
/// walk). The keys here are the engine's own node numbers. Multiply
/// and rotate, a word at a time.
#[derive(Default, Clone, Copy)]
pub(crate) struct PathHasher(u64);

impl PathHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl std::hash::Hasher for PathHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.add(n as u64);
    }
    fn write_u32(&mut self, n: u32) {
        self.add(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

/// The builder of [`PathHasher`], for a table keyed by a path's key.
pub(crate) type PathHash = std::hash::BuildHasherDefault<PathHasher>;

pub(crate) fn dedup_paths(paths: Vec<GPath>) -> Vec<GPath> {
    // (one path has nothing to be folded with)
    if paths.len() < 2 {
        return paths;
    }
    let mut kept: Vec<GPath> = Vec::new();
    let mut index: HashMap<_, usize, PathHash> = HashMap::default();
    for p in paths {
        let key = p.key();
        match index.get(&key) {
            Some(&i) => {
                let k = &mut kept[i];
                for (a, b) in k.register.iter_mut().zip(&p.register) {
                    a.prov.origins.union(&b.prov.origins);
                }
                // Two histories over one ground are one path, and
                // what it knows of the acyclic promise is what either
                // knew: the one that left the promise less often
                // stands for both, and of two that left it alike, a
                // node either could return to under the promise is
                // one the path can.
                k.united |= p.united;
                if p.lapses < k.lapses {
                    k.unpromised = p.unpromised;
                    k.way = p.way;
                    k.lapses = p.lapses;
                } else if p.lapses == k.lapses {
                    k.unpromised = k.unpromised.meet(&p.unpromised);
                }
            }
            None => {
                index.insert(key, kept.len());
                kept.push(p);
            }
        }
    }
    kept
}

/// Project one node to a scalar value.
pub(crate) fn project(adapter: &impl ArborAdapter, node: NodeId, proj: &Projection) -> Value {
    match proj {
        Projection::Property(Some(name)) => {
            let (v, has) = property_read(adapter, node, name);
            // a property the source withholds reads absent, and the
            // run knows (spec: omitted data)
            let withheld = matches!(v, Value::Null) && adapter.property_withheld(node, name);
            if withheld {
                crate::value::ambient::record_omitted();
                crate::pipeline::note_omitted();
            }
            // something read under the name has it: the evidence
            // that the name is no mistake, where no surface says
            if has {
                crate::value::ambient::property_found(name);
            }
            // a name the source's declared surface lacks is told,
            // and one a source that declares nothing lacks is kept
            // for the run's verdict
            if matches!(v, Value::Null) {
                unknown_property(adapter, node, name, has || withheld);
            }
            v
        }
        Projection::Property(None) => default_read(adapter, node),
        // An unknown core field is refused naming the core fields
        // (draft 164), as an unknown unit is; `:fields` lists them.
        Projection::CoreMeta(key) => core_meta(adapter, node, key).unwrap_or_else(|| {
            no_core_field(key);
            Value::Null
        }),
        Projection::AdapterMeta(key) => adapter.metadata(node, key).unwrap_or(Value::Null),
    }
}

/// The default projection of `node`, the bare `::`: the property
/// with the empty name (spec: Digests, and the user's ruling of
/// 2026-12-22, AT3). A node that has none reads null, and the read
/// is told under UNKNOWN_PROPERTY on the terms of any other name: at
/// once where the source declares its members' properties, and at
/// the run's end where it declares nothing and no node read has one.
/// It read null with no word.
fn default_read(adapter: &impl ArborAdapter, node: NodeId) -> Value {
    // (a member under the empty name is that property: the bare `::`
    // of `{"": "anon"}` read null)
    match crate::graph::navigate::default_property(adapter, node) {
        Some(v) => {
            crate::value::ambient::property_found("");
            v
        }
        None => {
            // A value that could not be read is told by its reader
            // (READING, "its value is null"): the node has a default
            // projection, and the read is no slip of the query's.
            let unread = crate::value::ambient::source_told_at(crate::diagnostic::READING, || {
                crate::name_path(adapter, node)
            });
            if !unread {
                unknown_property(adapter, node, "", false);
            }
            Value::Null
        }
    }
}

/// `:key` names no core field: the refusal of the run.
fn no_core_field(key: &str) {
    crate::value::ambient::record_refusal(format!(
        "':{key}' is no core field; the core fields are {} (':fields' lists them); a property is '::{key}', adapter metadata ':::{key}'; a field of the record in hand is read from the topic, '$_:{key}'",
        crate::graph::navigate::CORE_FIELDS.join(", ")
    ));
}

/// What a read of `proj` on `node` tells of the projection's NAME,
/// with no value made: for a walk that counts its nodes and reads
/// none of them (`/books/*::titel @| count`, counted as the walk
/// goes). A core field the engine does not have is refused, a
/// property the source's declared surface lacks is told of, and one
/// a node of a source that declares nothing lacks is kept for the
/// run's verdict, each as the read itself has it ([`project`]):
/// what a name is told of does not depend on whether the value was
/// wanted. What a read notes of a VALUE (a withheld property's
/// omission) is not noted: the count does not depend on it.
pub(crate) fn tell_of_name(adapter: &impl ArborAdapter, node: NodeId, proj: &Projection) {
    match proj {
        Projection::Property(Some(name)) => {
            let (v, has) = property_read(adapter, node, name);
            if has {
                crate::value::ambient::property_found(name);
            }
            if matches!(v, Value::Null) {
                let withheld = adapter.property_withheld(node, name);
                unknown_property(adapter, node, name, has || withheld);
            }
        }
        Projection::CoreMeta(key) => {
            // (a field the engine lists is there whatever it answers,
            // and is not computed to learn so: a digest is a walk of
            // its own, and a counted walk made one for every node)
            let listed = crate::graph::navigate::CORE_FIELDS.contains(&key.as_str());
            if !listed && core_meta(adapter, node, key).is_none() {
                no_core_field(key);
            }
        }
        // (the default projection is told of as a name is)
        Projection::Property(None) => {
            default_read(adapter, node);
        }
        Projection::AdapterMeta(_) => {}
    }
}

/// The prefix the step's plan carries (ruling 2026-11-05): the
/// pipeline's, where the step in progress is the branch's last
/// and the step tests nothing of its own after the adapter's cut.
fn plan_limit(step: &Step) -> Option<usize> {
    if !step.predicates.is_empty() || !step.traits.is_empty() || !step.labels.is_empty() {
        return None;
    }
    crate::pipeline::with_run(|s| if s.limit_armed { s.prefix_limit } else { None })
}

/// The warning that a path's first step names no mounted source
/// (UNKNOWN_SOURCE), once a name for the run.
pub(crate) fn unknown_source(name: &str, sources: &[String]) {
    let step = crate::syntax::unparse::name_text(name);
    crate::value::ambient::record_warning_once(
        crate::diagnostic::UNKNOWN_SOURCE,
        &format!("/{step}"),
        format!(
            "'/{step}' names no mounted source; the sources: {}",
            sources
                .iter()
                .map(|s| format!("/{s}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
}

/// A child step under a name that none of the children a source
/// declares for the node carries (UNKNOWN_TABLE; the user's ruling of
/// 2026-12-22, "L105: agreed, (a) - warning"): a table that a
/// database has not, a sheet that a workbook has not. The step
/// answers nothing, as it did in silence, and the run says so, once a
/// node and name, with the names that are there, the nearest first
/// where they are many. Asked of a node whose source declares its
/// children whole ([`ArborAdapter::declared_children`]); a child that a
/// document lacks is an ordinary answer, and a node that declares
/// nothing is asked nothing more and is not recorded, such nodes
/// being as many as the misses. (`/books/* @| count` over a database
/// whose table is `book` answered 0 with no word.)
pub(crate) fn unknown_child(adapter: &impl ArborAdapter, host: NodeId, name: &str) {
    let Some(declared) = adapter.declared_children(host) else {
        return;
    };
    // once a node and name (the key is no property's and no label's:
    // a slash opens it)
    let asked = format!("/{name}");
    if crate::value::ambient::surface_asked(host.0, &asked, false) {
        return;
    }
    crate::value::ambient::surface_ask(host.0, &asked, false);
    // The step's own lookup is asked again, by the name alone: a
    // plan's answer is empty too where its tests left nothing of a
    // child that stands.
    if !adapter.children_named(host, name).is_empty() {
        return;
    }
    let step = crate::syntax::unparse::name_text(name);
    let path = format!("{}/{step}", node_path(adapter, host).trim_end_matches('/'));
    crate::value::ambient::record_warning_once(
        crate::diagnostic::UNKNOWN_TABLE,
        &path,
        format!(
            "'{path}' names no {}; the {} there: {}",
            declared.one,
            declared.many,
            surface_names(&declared.names, name)
        ),
    );
}

/// Apply one step to a single source node, appending results to `out`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_step(
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    match &step.axis {
        Axis::Child => {
            // Literal names take the adapter's name-addressed fast
            // path. The adapter owns the name test there (its
            // contract) — which permits deliberate aliasing, like
            // git revision syntax resolving to a hash-named commit
            // — so only the nameless tests re-run.
            // A transparent link lends its target's children to the
            // explicit step (the descendant walk never asks).
            let host = adapter.child_host(node);
            // The leading equality (`/*[::col = v]`, `/name[::k =
            // v]`) is part of the plan: an adapter that indexes the
            // property answers it, and the engine runs the rest.
            let conjuncts = match step.predicates.first() {
                Some(Predicate::Expr(e)) => indexable_equality(e)
                    .map(|(prop, value)| vec![Conjunct::Equals(prop, value)])
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let plan = StepPlan {
                traits: Vec::new(),
                cap: Default::default(),
                axis: PlanAxis::Child,
                name: match &step.matcher {
                    Matcher::Name(n) => Some(n),
                    _ => None,
                },
                conjuncts,
                limit: plan_limit(step),
                order: None,
            };
            let mut consumed_first = false;
            let selected = adapter.select(host, &plan).map(|sel| {
                consumed_first = sel.applied.first().copied().unwrap_or(false);
                sel.nodes
            });
            // (whether a child of the step's name stands there at
            // all, whatever the step's tests make of it)
            let mut named_child = false;
            let mut matched: Vec<NodeId> = match (&step.matcher, selected) {
                // A child plan's answer is the adapter's name test;
                // the nameless tests still run.
                (Matcher::Name(_), Some(nodes)) => {
                    named_child = !nodes.is_empty();
                    nodes
                        .into_iter()
                        .map(|(c, _)| c)
                        .filter(|&c| tests_ok(adapter, c, step))
                        .collect()
                }
                (Matcher::Name(n), None) => {
                    let named = adapter.children_named(host, n);
                    named_child = !named.is_empty();
                    named
                        .into_iter()
                        .filter(|&c| tests_ok(adapter, c, step))
                        .collect()
                }
                (_, Some(nodes)) => nodes
                    .into_iter()
                    .map(|(c, _)| c)
                    .filter(|&c| matches_step(adapter, c, step))
                    .collect(),
                (_, None) => adapter
                    .children(host)
                    .into_iter()
                    .filter(|&c| matches_step(adapter, c, step))
                    .collect(),
            };
            // A child step from a root that holds named mounts, under
            // a name no source carries (UNKNOWN_SOURCE; the user's
            // ruling of 2026-12-01): the path names no source, and
            // the run says so with the names there are. Over an apex
            // mount a child that is not there is a missing node, and
            // nothing is said. (The step's own lookup is asked again,
            // by the name alone: a plan's answer is empty too where
            // its tests left nothing of a child that stands.)
            if !named_child
                && let Matcher::Name(name) = &step.matcher
                && host == adapter.root()
                && let Some(sources) = adapter.mount_names()
                && adapter.children_named(host, name).is_empty()
            {
                unknown_source(name, &sources);
            }
            // A child step under a name that none of the children the
            // source declares for the node carries: a table a database
            // has not, a sheet a workbook has not (UNKNOWN_TABLE; the
            // user's ruling of 2026-12-22). The answer is the empty
            // one it was. A wildcard, a pattern and a descendant step
            // name nothing, and a name that stands is no miss, whatever
            // the step's tests leave of it.
            if !named_child && let Matcher::Name(name) = &step.matcher {
                unknown_child(adapter, host, name);
            }
            // A step that names what holds the text under a notation
            // reaches a text the node holds as a property where no
            // child of the name stands: a cell of a row, named by
            // its column, `/row/payload<json>/k` (spec: Grafting).
            // The parsed document's root is the node reached. (A
            // CSV's cell is a property, and the step matched nothing
            // in silence.)
            if !named_child && let Some((name, notation)) = asserted_notation(step) {
                match adapter.graft_property(host, name, notation) {
                    Some(Ok(root)) => matched.push(root),
                    Some(Err(crate::GraftRefusal::NotWritten { text, .. })) => {
                        not_in_notation(step, notation, host, &text)
                    }
                    Some(Err(crate::GraftRefusal::Refused(_))) | None => {}
                }
            }
            let rest;
            let step = if consumed_first {
                rest = Step {
                    predicates: step.predicates[1..].to_vec(),
                    ..step.clone()
                };
                &rest
            } else {
                step
            };
            out.extend(apply_predicates(
                adapter,
                matched,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                |&n| {
                    Some(EdgeCtx {
                        source: node,
                        label: CHILD.into(),
                        target: n,
                        row: None,
                    })
                },
            ));
        }
        Axis::Descendant(reach) => descendant_step(
            reach, adapter, node, step, trace, outer, witness, state, register, out,
        ),
        Axis::Universal => {
            // The whole arbor: the root (the anchor node) and its
            // descendants in document order, then the nodes outside
            // the tree in the adapter's order, each with what stands
            // beneath it; one step, so the tests run on each. (A
            // non-tree node was tested and not descended from: what
            // it held was a node of the arbor the search "of the
            // whole arbor" did not reach. No adapter had one.)
            let mut found: Vec<(NodeId, usize)> = Vec::new();
            if matches_step(adapter, node, step) {
                found.push((node, 0));
            }
            descendants(adapter, node, 1, step, &mut found);
            for n in adapter.non_tree_nodes() {
                if matches_step(adapter, n, step) {
                    found.push((n, 0));
                }
                descendants(adapter, n, 1, step, &mut found);
            }
            let found = apply_predicates(
                adapter,
                found,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&(n, _)| n,
                |&(n, _)| {
                    Some(EdgeCtx {
                        source: adapter.parent(n).unwrap_or(node),
                        label: CHILD.into(),
                        target: n,
                        row: None,
                    })
                },
            );
            out.extend(found.into_iter().map(|(n, _)| n));
        }
        Axis::Metadata => {
            // Out of the root, to what stands outside the tree: the
            // adapter's own list of the nodes that hang on no other
            // (a note, a scheme, a span), in its order, tested one by
            // one. No node of the tree is visited, whatever the step
            // names, and what stands beneath a node reached is the
            // next step's (the user's rulings of 2026-11-27: a
            // second root "with all non-tree nodes under it", spelled
            // `^\`, "beyond the root", and named the metadata step).
            // The list is the
            // adapter's whole: one document's alone, in a directory, is
            // the second half of the ruling.
            let found: Vec<NodeId> = adapter
                .non_tree_nodes()
                .into_iter()
                .filter(|&n| matches_step(adapter, n, step))
                .collect();
            out.extend(apply_predicates(
                adapter,
                found,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                |&n| {
                    Some(EdgeCtx {
                        source: node,
                        label: CHILD.into(),
                        target: n,
                        row: None,
                    })
                },
            ));
        }
        Axis::Parent => {
            let matched: Vec<NodeId> = adapter
                .parent(node)
                .into_iter()
                .filter(|&p| matches_step(adapter, p, step))
                .collect();
            out.extend(apply_predicates(
                adapter,
                matched,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                // Walked direction: from the child up.
                |&p| {
                    Some(EdgeCtx {
                        source: node,
                        label: PARENT.into(),
                        target: p,
                        row: None,
                    })
                },
            ));
        }
        Axis::Ancestor(reach) => {
            // Collected nearest-first, so `[n]` indexes by proximity.
            // `preds` remembers each ancestor's predecessor on the
            // walked chain — the source of its arrived-by edge.
            let mut found = Vec::new();
            let mut preds: HashMap<NodeId, NodeId> = HashMap::new();
            let mut prev = node;
            let mut cur = adapter.parent(node);
            let mut dist = 1usize;
            while let Some(anc) = cur {
                if matches_step(adapter, anc, step) {
                    found.push((anc, dist));
                    preds.insert(anc, prev);
                }
                prev = anc;
                cur = adapter.parent(anc);
                dist += 1;
            }
            let found = apply_predicates(
                adapter,
                found,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&(n, _)| n,
                |&(n, _)| {
                    Some(EdgeCtx {
                        source: preds.get(&n).copied().unwrap_or(node),
                        label: PARENT.into(),
                        target: n,
                        row: None,
                    })
                },
            );
            out.extend(by_reach(found, *reach));
        }
        Axis::NextSibling => {
            let matched: Vec<NodeId> = sibling(adapter, node, 1)
                .into_iter()
                .filter(|&s| matches_step(adapter, s, step))
                .collect();
            out.extend(apply_predicates(
                adapter,
                matched,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                |&sib| {
                    Some(EdgeCtx {
                        source: node,
                        label: NEXT.into(),
                        target: sib,
                        row: None,
                    })
                },
            ));
        }
        Axis::PrevSibling => {
            let matched: Vec<NodeId> = sibling(adapter, node, -1)
                .into_iter()
                .filter(|&s| matches_step(adapter, s, step))
                .collect();
            out.extend(apply_predicates(
                adapter,
                matched,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                |&sib| {
                    Some(EdgeCtx {
                        source: node,
                        label: PREV.into(),
                        target: sib,
                        row: None,
                    })
                },
            ));
        }
        // Following/preceding siblings at any distance: matcher
        // first, then reach picks among the matches by distance
        // (nearest = adjacent side, farthest = the far end), in
        // document order.
        Axis::FollowingSiblings(reach) | Axis::PrecedingSiblings(reach) => {
            let following = matches!(step.axis, Axis::FollowingSiblings(_));
            let mut found: Vec<(NodeId, usize)> = Vec::new();
            if let Some(parent) = adapter.parent(node) {
                let sibs = adapter.children(parent);
                if let Some(pos) = sibs.iter().position(|&s| s == node) {
                    let range: Vec<NodeId> = if following {
                        sibs[pos + 1..].to_vec()
                    } else {
                        sibs[..pos].to_vec()
                    };
                    for (i, s) in range.iter().enumerate() {
                        if matches_step(adapter, *s, step) {
                            // Distance from the node, so `?` is the
                            // adjacent side for both directions.
                            let dist = if following { i + 1 } else { range.len() - i };
                            found.push((*s, dist));
                        }
                    }
                }
            }
            let found = apply_predicates(
                adapter,
                found,
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&(n, _)| n,
                |&(sib, _)| {
                    Some(EdgeCtx {
                        source: node,
                        label: if following { NEXT.into() } else { PREV.into() },
                        target: sib,
                        row: None,
                    })
                },
            );
            out.extend(by_reach(found, *reach));
        }
        // the link axes: one successor per edge, the headless step
        // both ways — `link_edges` is the arm, the edges it hands
        // over read by the walks that keep them
        Axis::OutLink | Axis::InLink => {
            out.extend(
                link_edges(adapter, node, step, trace, outer, witness, state, register)
                    .expect("a link axis")
                    .into_iter()
                    .map(|(n, _)| n),
            );
        }
        // `--` — both directions under one matcher: the node's
        // outgoing crosslinks and its backlinks, each edge kept
        // with its true direction so the edge context (`$-`) still
        // reports source and target faithfully.
        Axis::BothLink => both_link_step(
            adapter, node, step, trace, outer, witness, state, register, out,
        ),
        // `~` — every edge touching the node, the far ends the step
        // keeps; `~~` the walk over every edge ending at such a step.
        Axis::Any => any_edge_step(
            adapter, node, step, trace, outer, witness, state, register, out,
        ),
        Axis::AnyDeep(reach) => any_deep_step(
            reach, adapter, node, step, trace, outer, witness, state, register, out,
        ),
        Axis::Resolve {
            property,
            label: hint,
        } => resolve_step(
            property, hint, adapter, node, step, trace, outer, witness, state, register, out,
        ),
        Axis::ReverseResolve {
            label,
            scope,
            property,
        } => reverse_resolve_step(
            label, scope, property, adapter, node, step, trace, outer, witness, state, register,
            out,
        ),
        Axis::ValueMatch {
            property,
            scope,
            target,
        } => value_match_step(
            property, scope, target, adapter, node, step, trace, outer, witness, state, register,
            out,
        ),
    }
}

/// `//` — the descendants, by reach. `apply_step`'s arm.
pub(crate) fn descendant_step(
    reach: &Reach,
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    let below = Below::of(adapter, node, step);
    let consumed_first = below.consumed_first;
    let mut found = Vec::new();
    below.each(adapter, node, step, |n, depth| found.push((n, depth)));
    let rest;
    let step = if consumed_first {
        rest = Step {
            predicates: step.predicates[1..].to_vec(),
            ..step.clone()
        };
        &rest
    } else {
        step
    };
    let found = apply_predicates(
        adapter,
        found,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |&(n, _)| n,
        // The arrived-by edge of a descendant match is its
        // own incoming tree edge.
        |&(n, _)| {
            Some(EdgeCtx {
                source: adapter.parent(n).unwrap_or(node),
                label: CHILD.into(),
                target: n,
                row: None,
            })
        },
    );
    out.extend(by_reach(found, *reach));
}

/// The edges touching `node` whose far end `step` keeps: the tree
/// edges by the far end's name (a child's, the parent's — the name
/// algebra and the nameless tests as on `/` and `\`), the crosslinks
/// by their label (as on `->` and `<-`, the nameless tests on the far
/// end). Each with its edge context, in the order children, parent,
/// outgoing, incoming. Siblings are an order, not edges.
pub(crate) fn incident_edges(
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
) -> Vec<(NodeId, EdgeCtx)> {
    let mut out = Vec::new();
    for c in adapter.children(node) {
        if matches_step(adapter, c, step) {
            out.push((
                c,
                EdgeCtx {
                    source: node,
                    label: CHILD.into(),
                    target: c,
                    row: None,
                },
            ));
        }
    }
    if let Some(p) = adapter.parent(node)
        && matches_step(adapter, p, step)
    {
        out.push((
            p,
            EdgeCtx {
                source: node,
                label: PARENT.into(),
                target: p,
                row: None,
            },
        ));
    }
    for (label, t, row) in
        select_links(step, &links_of(adapter, node, named_label(step)), |l, _| {
            adapter.link_consumed(node, l)
        })
    {
        if tests_ok(adapter, t, step) {
            out.push((
                t,
                EdgeCtx {
                    source: node,
                    label,
                    target: t,
                    row,
                },
            ));
        }
    }
    // The incoming half is what the navop wildcard cannot leave out:
    // over a source that cannot walk its links back the step is
    // refused (spec: The adapter contract).
    if backward_refused(adapter, node, "~", named_label(step)) {
        return Vec::new();
    }
    for (label, s, row) in select_links(
        step,
        &backlinks_of(adapter, node, named_label(step)),
        |l, s| adapter.link_consumed(s, l),
    ) {
        if tests_ok(adapter, s, step) {
            out.push((
                s,
                EdgeCtx {
                    source: s,
                    label,
                    target: node,
                    row,
                },
            ));
        }
    }
    out
}

/// The step `~*`: every edge, any far end.
fn wild_edge_step() -> Step {
    Step {
        axis: Axis::Any,
        matcher: Matcher::Any,
        labels: Vec::new(),
        traits: Vec::new(),
        predicates: Vec::new(),
        rounded: false,
    }
}

/// `~` — the navop wildcard: every edge touching the node, either
/// direction, the far ends the step keeps. `apply_step`'s arm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn any_edge_step(
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    let matched = incident_edges(adapter, node, step);
    let kept = apply_predicates(
        adapter,
        matched,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |(n, _)| *n,
        |(_, e)| Some(e.clone()),
    );
    out.extend(kept.into_iter().map(|(n, _)| n));
}

/// `~~` — the deep navop wildcard, `(~*)*~name`: the plain walk over
/// every edge from the node (each node reached once, at the fewest
/// rounds, the node itself at depth 0), then the matching step from
/// every node reached, at the tier after its depth; the reach picks
/// the nearest or the farthest tier. `apply_step`'s arm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn any_deep_step(
    reach: &Reach,
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    let wild = wild_edge_step();
    let mut seen: HashSet<NodeId> = HashSet::from([adapter.intrinsic(node)]);
    let mut reached: Vec<(NodeId, usize)> = vec![(node, 0)];
    let mut frontier = vec![node];
    let mut depth = 0;
    while !frontier.is_empty() {
        depth += 1;
        let mut next = Vec::new();
        for n in &frontier {
            for (far, _) in incident_edges(adapter, *n, &wild) {
                if seen.insert(adapter.intrinsic(far)) {
                    next.push(far);
                }
            }
        }
        reached.extend(next.iter().map(|n| (*n, depth)));
        frontier = next;
    }
    let mut found: Vec<((NodeId, EdgeCtx), usize)> = Vec::new();
    for (n, d) in &reached {
        for hit in incident_edges(adapter, *n, step) {
            found.push((hit, d + 1));
        }
    }
    let kept = apply_predicates(
        adapter,
        found,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |((n, _), _)| *n,
        |((_, e), _)| Some(e.clone()),
    );
    out.extend(crate::graph::navigate::dedup(by_reach(
        kept.into_iter().map(|((n, _), d)| (n, d)).collect(),
        *reach,
    )));
}

/// `<->` — the links in both directions. `apply_step`'s arm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn both_link_step(
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    out.extend(
        link_edges(adapter, node, step, trace, outer, witness, state, register)
            .expect("the headless axis")
            .into_iter()
            .map(|(n, _)| n),
    );
}

/// A link step's successors, each with the edge it crosses: `->` the
/// outgoing links, `<-` the incoming, `--` both, `~` every edge
/// touching the node, the tree's among them (the edge context
/// recording the edge's true direction — the walk just declined to
/// assert it). `None` for any other axis. One successor per EDGE:
/// a node reached by two rows of an edge-declared table, or linked
/// both ways, is reached twice, one thread per edge (spec: Expansion
/// paths, Edge rows), which is why the step hands its edges over
/// rather than leaving them to be re-derived from the node
/// (`arrived_edge` finds the first).
#[allow(clippy::too_many_arguments)]
pub(crate) fn link_edges(
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
) -> Option<Vec<(NodeId, EdgeCtx)>> {
    // `~`, the navop wildcard, hands its edges over as a link step
    // does (the review of 2026-11-10, graph B7): `~x` is
    // `(/x|\x|->x|<-x)`, one thread per edge. The step had each edge
    // in hand and answered nodes, and the edge was derived again from
    // the node, the first that matched: two flights between two
    // airports were one thread with the first one's fare, so
    // `(~*){*_EUR}[P]?` answered a dearer total than `(--*)`.
    if matches!(step.axis, Axis::Any) {
        let matched = incident_edges(adapter, node, step);
        // (the surface is not asked here: the wildcard's name may be
        // a child's or the parent's, which are data, `/employees~99`)
        return Some(apply_predicates(
            adapter,
            matched,
            step,
            trace,
            outer,
            witness,
            state,
            register,
            |(n, _)| *n,
            |(_, e)| Some(e.clone()),
        ));
    }
    let (outgoing, incoming) = match step.axis {
        Axis::OutLink => (true, false),
        Axis::InLink => (false, true),
        Axis::BothLink => (true, true),
        _ => return None,
    };
    // A source with links it cannot walk back refuses the backward
    // step and the headless one (spec: The adapter contract).
    if incoming
        && backward_refused(
            adapter,
            node,
            if outgoing { "--" } else { "<-" },
            named_label(step),
        )
    {
        return Some(Vec::new());
    }
    let mut matched: Vec<(String, NodeId, bool, Option<NodeId>)> = Vec::new();
    // A bare wildcard passes over the references an edge declaration
    // consumed ([`select_links`]): they are kept by their label and
    // the row that holds them, for the step that walks nothing else
    // (REFERENCES_SKIPPED). A bare wildcard keeps every other link,
    // so the two lists differ in length by those passed over, and
    // they are looked for only then.
    let bare = step.labels.is_empty() && matches!(step.matcher, Matcher::Any);
    let mut passed: Vec<(String, NodeId)> = Vec::new();
    if outgoing {
        let links = links_of(adapter, node, named_label(step));
        let kept = select_links(step, &links, |l, _| adapter.link_consumed(node, l));
        if bare && kept.len() < links.len() {
            passed.extend(
                links
                    .iter()
                    .filter(|(l, _, _)| adapter.link_consumed(node, l))
                    .map(|(l, _, _)| (l.clone(), node)),
            );
        }
        matched.extend(
            kept.into_iter()
                .map(|(label, target, row)| (label, target, true, row)),
        );
    }
    if incoming {
        let links = backlinks_of(adapter, node, named_label(step));
        let kept = select_links(step, &links, |l, s| adapter.link_consumed(s, l));
        if bare && kept.len() < links.len() {
            passed.extend(
                links
                    .iter()
                    .filter(|(l, s, _)| adapter.link_consumed(*s, l))
                    .map(|(l, s, _)| (l.clone(), *s)),
            );
        }
        matched.extend(
            kept.into_iter()
                .map(|(label, source, row)| (label, source, false, row)),
        );
    }
    if bare {
        let place = step as *const _ as usize;
        if !matched.is_empty() {
            crate::value::ambient::wildcard_hit(place);
        } else if let Some((_, holder)) = passed.first() {
            let holder = *holder;
            let labels: Vec<String> = passed.into_iter().map(|(l, _)| l).collect();
            crate::value::ambient::wildcard_passed(
                place,
                match (outgoing, incoming) {
                    (true, false) => "->",
                    (false, true) => "<-",
                    _ => "--",
                },
                &labels,
                || crate::syntax::unparse::step(step),
                || match adapter.surface(holder) {
                    Some(surface) => surface.container,
                    None => adapter
                        .parent(holder)
                        .and_then(|p| adapter.name(p))
                        .unwrap_or_else(|| "the source".to_string()),
                },
            );
        }
    }
    // a label the source's declared surface lacks is told, and one
    // that goes the other way where this step walks no edge at all
    if let Some(label) = named_label(step) {
        let place = step as *const _ as usize;
        if matched.is_empty() {
            unknown_label(adapter, node, label, outgoing, incoming, place);
        } else if outgoing != incoming {
            crate::value::ambient::label_hit(place, u8::from(outgoing) | (u8::from(incoming) << 1));
        }
    }
    matched.retain(|(_, other, _, _)| tests_ok(adapter, *other, step));
    let edge_of = |label: &String, other: NodeId, out: bool, row: Option<NodeId>| {
        if out {
            EdgeCtx {
                source: node,
                label: label.clone(),
                target: other,
                row,
            }
        } else {
            EdgeCtx {
                source: other,
                label: label.clone(),
                target: node,
                row,
            }
        }
    };
    let kept = apply_predicates(
        adapter,
        matched,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |(_, n, _, _)| *n,
        |(label, other, out, row)| Some(edge_of(label, *other, *out, *row)),
    );
    Some(
        kept.into_iter()
            .map(|(label, other, out, row)| (other, edge_of(&label, other, out, row)))
            .collect(),
    )
}

/// `-->` — follow a reference property to its target. `apply_step`'s arm.
pub(crate) fn resolve_step(
    property: &Option<String>,
    hint: &Option<String>,
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    // A property holding a node reference (spec: The Capsa, "Node
    // references") resolves to its node directly: no declared
    // identity is consulted, and a source that defines none still
    // answers.
    if let Some(p) = property
        && let Some(Value::Node(n)) = adapter.property(node, p)
    {
        let target = NodeId(n.id);
        if adapter.has_node(target) && tests_ok(adapter, target, step) {
            out.extend(apply_predicates(
                adapter,
                vec![target],
                step,
                trace,
                outer,
                witness,
                state,
                register,
                |&n| n,
                |&t| {
                    Some(EdgeCtx {
                        source: node,
                        label: p.clone(),
                        target: t,
                        row: None,
                    })
                },
            ));
        }
        return;
    }
    // The bare arrow (`//a-->`) asks the adapter which
    // property carries this node's reference; a named
    // property spells it. No property at all resolves
    // nothing — an unreferencing node simply yields empty.
    // A source with no notion of a reference cannot answer:
    // an empty set would read as "this points nowhere".
    if !adapter.resolves_references() {
        record_refusal(
            "resolution follows references, and this source defines none \
                 (no keys, no reference properties): match by value instead — \
                 '::a=>(/scope/*::b)' — or declare the reference in a model \
                 ('ref /scope/*::a --> target;')"
                .into(),
        );
        return;
    }
    let prop = property.clone().or_else(|| adapter.ref_property(node));
    let Some(prop) = prop else { return };
    let property = &prop;
    // A property that declares no target resolves only under
    // a reference label: without one the answer is refused,
    // whatever the data holds.
    if hint.is_none() && adapter.resolve_needs_label(node, property) {
        record_refusal(format!(
            "'::{property}-->' needs a reference label here: the property \
                 declares no target, so name the container it points into — \
                 '::{property}-->target'"
        ));
        return;
    }
    let mut resolved: Vec<NodeId> = adapter
        .resolve(node, property, hint.as_deref())
        .into_iter()
        .collect();
    if resolved.is_empty() {
        // The property may hold an external reference — a
        // document outside the arbor, and perhaps a location
        // within it. The adapter has read both out of its
        // own reference syntax; the engine looks at neither:
        // a mounted target answers with the node its own
        // adapter finds at the location (nothing when the
        // location is not found); an unmounted one is
        // recorded among the run's unresolved external
        // references, for the host's acquisition loop. No
        // IO here, ever.
        if let Some(ext) = adapter.external_ref(node, property, hint.as_deref()) {
            let frag = ext.within;
            match find_tree(
                adapter,
                &ext.document,
                node,
                trace,
                outer,
                witness,
                register,
            ) {
                // the document mounted but the location not found
                // yields nothing, as a fragment miss does — no
                // landing on the document's root (ruling 2026-11-06)
                Ok(root) => {
                    let landed = match frag {
                        Some(f) => adapter.resolve_fragment(root, &f),
                        None => Some(root),
                    };
                    resolved.extend(landed);
                }
                Err(Some(identity)) => record_ref(identity),
                Err(None) => {}
            }
        }
    }
    let matched: Vec<NodeId> = resolved
        .into_iter()
        .filter(|&t| tests_ok(adapter, t, step))
        .collect();
    out.extend(apply_predicates(
        adapter,
        matched,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |&n| n,
        // the edge the step's predicates read: labeled as it is
        // after the step
        |&t| {
            Some(EdgeCtx {
                source: node,
                label: resolution_label(adapter, node, property),
                target: t,
                row: None,
            })
        },
    ));
}

/// `<--` — what points here: every node whose property resolves to this one. `apply_step`'s arm.
pub(crate) fn reverse_resolve_step(
    label: &Option<String>,
    scope: &Option<crate::syntax::ast::ScopePath>,
    property: &RefProp,
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    // "What points here?" — every node whose property resolves
    // to `node`. A declared reference (a catalog foreign key, a
    // model `ref`) answers through the adapter's reverse index;
    // a scope path bounds the search to the nodes it selects;
    // with neither, the whole arbor is walked, which an adapter
    // must open to (an empty answer could not be told from an
    // absence of referrers), else the query is refused.
    // A model `index SCOPE::prop;` over this very scope names
    // the candidates without the walk; each is still tested
    // below, so the answer is the walk's.
    let indexed = match (scope, property) {
        (Some(sp), RefProp::Named(p)) => {
            adapter.index_referrers(&sp.text(), p, label.as_deref(), node)
        }
        _ => None,
    };
    // With no reference label written, the adapter may name
    // one under which a referrer's property is also resolved
    // when the question is about this node (a database reads
    // a column with no declared key as a key into the node's
    // table). The engine supplies none of its own.
    let implied = label.clone().or_else(|| adapter.reverse_label(node));
    // The candidates: the scope's nodes — found once a run
    // where the scope looks nowhere outward, and narrowed to
    // those known to resolve here when the property is named
    // — or, with no scope, the declared referrers, else the
    // whole arbor where the adapter opens to the walk.
    let narrowed = |memo: &ScopeMemo| match property {
        RefProp::Named(p) => memo_referrers(
            adapter,
            memo,
            p,
            |_| vec![p.clone()],
            label.as_deref(),
            implied.as_deref(),
            node,
        ),
        // The declared reference properties depend on the
        // container the target stands in: one map per
        // container.
        RefProp::Default => memo_referrers(
            adapter,
            memo,
            &format!(
                "\u{0}default:{}",
                adapter.parent(node).map_or(u64::MAX, |p| p.0)
            ),
            |u| adapter.reference_properties(u, node),
            label.as_deref(),
            implied.as_deref(),
            node,
        ),
        // Any property: no implied container (see below).
        RefProp::Any => memo_referrers(
            adapter,
            memo,
            "\u{0}any",
            |u| adapter.property_names(u),
            label.as_deref(),
            None,
            node,
        ),
    };
    let mut memo: Option<std::rc::Rc<ScopeMemo>> = None;
    let candidates: Vec<NodeId> = match scope {
        Some(_) if indexed.is_some() => indexed.unwrap_or_default(),
        Some(sp) => {
            let text = sp.text();
            let walk = || {
                navigate_from(
                    &sp.0,
                    adapter,
                    adapter.root(),
                    trace,
                    outer,
                    witness,
                    register,
                )
            };
            if scope_is_static(&text) {
                let m = scope_memo(adapter, &text, walk);
                let c = narrowed(&m);
                memo = Some(m);
                c
            } else {
                walk()
            }
        }
        None => {
            let named = match property {
                RefProp::Named(p) => Some(p.as_str()),
                _ => None,
            };
            match adapter.reverse_resolve(node, named, label.as_deref()) {
                Some(sources) if *property != RefProp::Any => {
                    let found: Vec<(NodeId, String)> = sources
                        .into_iter()
                        .filter(|&u| tests_ok(adapter, u, step))
                        .map(|u| {
                            let p = named
                                .map(str::to_string)
                                .or_else(|| {
                                    adapter.reference_properties(u, node).into_iter().next()
                                })
                                .unwrap_or_else(|| "ref".to_string());
                            (u, p)
                        })
                        .collect();
                    out.extend(reverse_found(
                        adapter, node, found, step, trace, outer, witness, state, register,
                    ));
                    return;
                }
                _ => {
                    if !adapter.walks_for_references() {
                        record_refusal(
                            "reverse resolution over the whole arbor: this source \
                                 does not open to the walk — give the arrow a scope, \
                                 '<--(/path/*::y)', or declare the reference in a model"
                                .into(),
                        );
                        return;
                    }
                    let m = scope_memo(adapter, "", || whole_arbor(adapter));
                    let c = narrowed(&m);
                    memo = Some(m);
                    c
                }
            }
        }
    };
    // A source with no notion of a reference cannot answer:
    // an empty set would read as "nothing points here".
    if !adapter.resolves_references() {
        record_refusal(
            "reverse resolution follows references, and this source defines \
                 none (no keys, no reference properties): match by value \
                 instead — 't::id=>(/scope/*::y)' — or declare the reference \
                 in a model ('ref /scope/*::y --> target;')"
                .into(),
        );
        return;
    }
    // Under `::*` with no label written the question is
    // settled by declaration, before any property is read:
    // can a reference declared on the scoped nodes — a
    // catalog key, a model `ref`, a reference property the
    // format defines — land in this node's container? If
    // none can, an empty answer would read as an absence of
    // referrers, and the query is refused. The predicates of
    // the scope do not decide it: the same query behaves the
    // same way whatever the data holds.
    let asks_declaration = match property {
        RefProp::Any => label.is_none(),
        // `t<--` and `t<--(SCOPE)` read the reference property
        // the scoped nodes declare: where none does, there is
        // nothing to read.
        RefProp::Default => true,
        RefProp::Named(_) => false,
    };
    if asks_declaration {
        let declares = |u: NodeId| match property {
            RefProp::Default => !adapter.reference_properties(u, node).is_empty(),
            _ => adapter.can_refer_to(u, node) == Some(true),
        };
        let declared = |ns: &[NodeId]| ns.iter().any(|&u| u != node && declares(u));
        // Asked of the whole scope, once a run per container
        // where the scope is memoized.
        let memo_key = (
            *property == RefProp::Any,
            adapter.parent(node).map_or(u64::MAX, |p| p.0),
        );
        let known = memo
            .as_ref()
            .and_then(|m| m.declared.borrow().get(&memo_key).copied());
        let mut ok = match (known, &memo) {
            (Some(k), _) => k,
            (None, Some(m)) => declared(&m.nodes),
            (None, None) => declared(&candidates),
        };
        if !ok
            && known.is_none()
            && let Some(sp) = scope
        {
            let bare = without_predicates(&sp.0);
            let all = navigate_from(
                &bare,
                adapter,
                adapter.root(),
                trace,
                outer,
                witness,
                register,
            );
            ok = declared(&all);
            if !ok && all.is_empty() && !bare.is_empty() {
                // An empty scope has no node to ask: its
                // containers answer where the source keeps a
                // schema (a table with no rows still has its
                // keys); where none says no, the search runs.
                let containers = navigate_from(
                    &bare[..bare.len() - 1],
                    adapter,
                    adapter.root(),
                    trace,
                    outer,
                    witness,
                    register,
                );
                let answers: Vec<Option<bool>> = containers
                    .iter()
                    .map(|&c| adapter.can_refer_to(c, node))
                    .collect();
                ok = answers.contains(&Some(true)) || !answers.contains(&Some(false));
            }
        }
        if let Some(m) = &memo {
            m.declared.borrow_mut().insert(memo_key, ok);
        }
        if !ok {
            let msg = if *property == RefProp::Any {
                let remedy = implied
                    .as_deref()
                    .map(|c| format!(", or write the reference label, '<--{c}(…::*)'"))
                    .unwrap_or_default();
                format!(
                    "reverse resolution through any property ('::*'): nothing \
                         declared on the scoped nodes can refer to this node's \
                         container, so an empty result would not mean that nothing \
                         points here — name the property, '<--(…::y)'{remedy}"
                )
            } else {
                let place = if scope.is_some() {
                    "the scoped nodes declare"
                } else {
                    "this source declares"
                };
                format!(
                    "reverse resolution with no property named: {place} no \
                         reference property that can point at this node's \
                         container, so there is nothing to read — name the \
                         property, '<--(…::y)'"
                )
            };
            record_refusal(msg);
            return;
        }
    }
    let mut found: Vec<(NodeId, String)> = Vec::new();
    for u in candidates {
        if u == node {
            continue;
        }
        let props: Vec<String> = match property {
            RefProp::Named(p) => vec![p.clone()],
            RefProp::Default => adapter.reference_properties(u, node),
            RefProp::Any => adapter.property_names(u),
        };
        if let Some(p) = props.into_iter().find(|p| {
            // The implied container serves a property the
            // query names; under `::*` it would let any
            // property whose value happens to equal the key
            // count as a reference, so there a property must
            // resolve on its own (or under a written label).
            adapter.resolve(u, p, label.as_deref()) == Some(node)
                || (label.is_none()
                    && *property != RefProp::Any
                    && adapter.resolve(u, p, implied.as_deref()) == Some(node))
        }) && tests_ok(adapter, u, step)
        {
            found.push((u, p));
        }
    }
    out.extend(reverse_found(
        adapter, node, found, step, trace, outer, witness, state, register,
    ));
}

/// `=>` — the value match: the nodes of the scope whose target equals this node's property. `apply_step`'s arm.
pub(crate) fn value_match_step(
    property: &String,
    scope: &Option<crate::syntax::ast::ScopePath>,
    target: &String,
    adapter: &impl ArborAdapter,
    node: NodeId,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    out: &mut Vec<NodeId>,
) {
    // The nodes of the scope whose `target` equals this
    // node's `property`: plain equality, no resolution, no key.
    // Unscoped, the whole arbor on the reverse arrow's terms.
    let Some(own) = adapter.property(node, property) else {
        return;
    };
    // A null on either side matches nothing (spec: Value Match;
    // ruling 2026-11-10, as in a join's condition): a property that
    // is there and null paired with every node whose cell is null.
    if matches!(own, Value::Null) {
        return;
    }
    let candidates: Vec<NodeId> = match scope {
        // A model `index SCOPE::prop;` over this scope hands
        // the nodes holding the value; else the scope is
        // read once a run and its nodes are found by the
        // value's key. Each is still tested below.
        Some(sp) => {
            let text = sp.text();
            let lookup = if adapter.withheld_properties().iter().any(|w| w == target) {
                None
            } else {
                adapter.index_lookup(&text, target, &own)
            };
            match lookup {
                Some(hits) => hits,
                None => {
                    let walk = || {
                        navigate_from(
                            &sp.0,
                            adapter,
                            adapter.root(),
                            trace,
                            outer,
                            witness,
                            register,
                        )
                    };
                    if scope_is_static(&text) {
                        let memo = scope_memo(adapter, &text, walk);
                        memo_holders(adapter, &memo, target, &own)
                    } else {
                        walk()
                    }
                }
            }
        }
        None => {
            if !adapter.walks_for_references() {
                record_refusal(
                    "value match over the whole arbor: this source does not \
                         open to the walk — give the match a scope, '=>(/path/*::b)'"
                        .into(),
                );
                return;
            }
            let memo = scope_memo(adapter, "", || whole_arbor(adapter));
            memo_holders(adapter, &memo, target, &own)
        }
    };
    let scale = |e: &str| adapter.unit_scale(e);
    let matched: Vec<NodeId> = candidates
        .into_iter()
        .filter(|&u| {
            adapter
                .property(u, target)
                .is_some_and(|v| !matches!(v, Value::Null) && value_eq(&own, &v, &scale))
                && tests_ok(adapter, u, step)
        })
        .collect();
    out.extend(apply_predicates(
        adapter,
        matched,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |&n| n,
        |&u| {
            Some(EdgeCtx {
                source: node,
                label: format!("{property}={target}"),
                target: u,
                row: None,
            })
        },
    ));
}

/// The referrers a reverse resolution found, through the step's
/// predicates, each arriving by the stored edge (the referrer's
/// property points at the current node).
#[allow(clippy::too_many_arguments)]
pub(crate) fn reverse_found(
    adapter: &impl ArborAdapter,
    node: NodeId,
    found: Vec<(NodeId, String)>,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
) -> Vec<NodeId> {
    apply_predicates(
        adapter,
        found,
        step,
        trace,
        outer,
        witness,
        state,
        register,
        |&(n, _)| n,
        |&(source, ref p)| {
            Some(EdgeCtx {
                source,
                label: resolution_label(adapter, source, p),
                target: node,
                row: None,
            })
        },
    )
    .into_iter()
    .map(|(n, _)| n)
    .collect()
}

/// The steps a condition's own operands begin with where they
/// follow a crosslink from the node under test: `::fk-->` in
/// `[::fk-->::name = "x"]`, `->label` in `[->label::n > 1]`. For
/// [`prefetch_hint`], which the condition's step sends for every
/// node it is about to judge. An operand deeper in the condition
/// (inside arithmetic, a call, a subcontext) is not looked for: it
/// is read a node at a time, as before.
fn reference_starts<'a>(e: &'a PredExpr, out: &mut Vec<&'a Step>) {
    let mut operand = |o: &'a Operand| match o {
        Operand::Rel {
            steps,
            anchor: crate::syntax::ast::Anchor::Current,
            ..
        } => {
            if let Some(PathElem::Step(start)) = steps.first()
                && matches!(
                    start.axis,
                    Axis::OutLink
                        | Axis::InLink
                        | Axis::Resolve { label: None, .. }
                        | Axis::ReverseResolve { scope: None, .. }
                )
                && !out.iter().any(|seen| std::ptr::eq(*seen, start))
            {
                out.push(start);
            }
        }
        // a condition in parentheses judges the same node
        Operand::Group(inner) => reference_starts(inner, out),
        _ => {}
    };
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => {
            reference_starts(a, out);
            reference_starts(b, out);
        }
        PredExpr::Not(a) => reference_starts(a, out),
        PredExpr::Compare(l, _, r, _) => {
            operand(l);
            operand(r);
        }
        PredExpr::Chain(operands, _, _) => operands.iter().for_each(operand),
        PredExpr::Truthy(o) => operand(o),
    }
}

/// Tell the adapter which crosslinks a step is about to follow from
/// which nodes — a batching hint, no semantics.
pub(crate) fn prefetch_hint(
    adapter: &impl ArborAdapter,
    step: &Step,
    nodes: impl Iterator<Item = NodeId>,
) {
    let dirs: &[crate::graph::adapter::LinkDir] = match step.axis {
        Axis::OutLink => &[crate::graph::adapter::LinkDir::Out],
        Axis::InLink => &[crate::graph::adapter::LinkDir::In],
        Axis::BothLink | Axis::Any | Axis::AnyDeep(_) => &[
            crate::graph::adapter::LinkDir::Out,
            crate::graph::adapter::LinkDir::In,
        ],
        // A resolution with no label follows the declared keys —
        // the outgoing crosslinks — so the same hint serves it.
        Axis::Resolve { label: None, .. } => &[crate::graph::adapter::LinkDir::Out],
        // A reverse resolution with no scope follows the declared
        // keys the other way, the incoming crosslinks, so the hint
        // serves it too: a sweep of `<--` reads its referrers for the
        // whole context together, as `<-label` does. Unhinted, a
        // store was asked a row at a time: 64 statements a table,
        // and then the table whole (200 orders over a million items
        // took 7.3 s where the link step took 0.15 s).
        Axis::ReverseResolve { scope: None, .. } => &[crate::graph::adapter::LinkDir::In],
        _ => return,
    };
    let nodes: Vec<NodeId> = nodes.collect();
    if nodes.len() < 2 {
        return;
    }
    // What the step names of the links it follows: a link step's
    // one label, a resolution's property. The store then reads that
    // reference alone, not every reference of the context's nodes.
    let by = match &step.axis {
        Axis::Resolve {
            property: Some(p), ..
        } => Some(crate::graph::adapter::LinkBy::Property(p)),
        Axis::ReverseResolve {
            property: crate::syntax::ast::RefProp::Named(p),
            ..
        } => Some(crate::graph::adapter::LinkBy::Property(p)),
        Axis::OutLink | Axis::InLink | Axis::BothLink | Axis::Any => {
            named_label(step).map(crate::graph::adapter::LinkBy::Label)
        }
        _ => None,
    };
    for d in dirs {
        match by {
            Some(by) => adapter.prefetch_links_by(&nodes, *d, by),
            None => adapter.prefetch_links(&nodes, *d),
        }
    }
}

/// Collect `node` and all of its descendants (the whole subtree).
pub(crate) fn collect_subtree(adapter: &impl ArborAdapter, node: NodeId, out: &mut Vec<NodeId>) {
    // An explicit stack, so a tree as deep as the source allows
    // (XML nested hundreds of thousands of levels) walks within
    // the thread's stack. Children are pushed reversed to keep
    // document order.
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(adapter.children(n).into_iter().rev());
    }
}

/// What a deep step seeks, for the adapter's pruning hint
/// ([`ArborAdapter::may_hold_below`]): the literal name, and the trait
/// alternatives no clause negates or wildcards (a negated or wildcard
/// alternative keeps the whole walk, as does a name algebra).
pub(crate) struct Sought<'a> {
    name: Option<&'a str>,
    traits: Vec<&'a str>,
    hinted: bool,
}

impl<'a> Sought<'a> {
    pub(crate) fn of(step: &'a Step) -> Self {
        let name = match &step.matcher {
            Matcher::Name(n) if step.labels.is_empty() => Some(n.as_str()),
            _ => None,
        };
        let prunable = step.traits.iter().all(|c| {
            c.alts
                .iter()
                .all(|a| !a.starts_with('!') && !crate::syntax::ast::trait_has_wildcard(a))
        });
        let traits: Vec<&str> = if prunable {
            step.traits
                .iter()
                .flat_map(|c| c.alts.iter().map(String::as_str))
                .collect()
        } else {
            Vec::new()
        };
        let hinted = name.is_some() || (prunable && !traits.is_empty());
        Sought {
            name,
            traits,
            hinted,
        }
    }

    /// Whether the walk descends below `node`: always, unless the
    /// step gives a hint and the adapter says nothing sought stands
    /// beneath.
    pub(crate) fn may_hold_below(&self, adapter: &impl ArborAdapter, node: NodeId) -> bool {
        !self.hinted || adapter.may_hold_below(node, self.name, &self.traits)
    }
}

/// Collect proper descendants of `node` matching `step`'s tests (name,
/// traits — not predicates), in document order, tagged with
/// their depth (direct children are depth 1).
pub(crate) fn descendants(
    adapter: &impl ArborAdapter,
    node: NodeId,
    depth: usize,
    step: &Step,
    out: &mut Vec<(NodeId, usize)>,
) {
    walk_descendants(adapter, node, depth, step, |n, d| out.push((n, d)));
}

/// [`descendants`], each handed to `visit` as the walk meets it: the
/// one walk of a subtree, for the step that collects its matches and
/// for the one that counts them and keeps none
/// (`correlate::streamed_nodes`). The descendants are those of the
/// node itself, read by `children` alone, as the trait says of a
/// link's host: "The descendant walk never consults this […] a cycle
/// of links cannot trap it".
pub(crate) fn walk_descendants(
    adapter: &impl ArborAdapter,
    node: NodeId,
    depth: usize,
    step: &Step,
    mut visit: impl FnMut(NodeId, usize),
) {
    // An explicit stack (see `collect_subtree`): depth-first in
    // document order, no recursion per level.
    let mut stack: Vec<(NodeId, usize)> = adapter
        .children(node)
        .into_iter()
        .rev()
        .map(|c| (c, depth))
        .collect();
    let sought = Sought::of(step);
    while let Some((child, d)) = stack.pop() {
        if matches_step(adapter, child, step) {
            visit(child, d);
        }
        if !sought.may_hold_below(adapter, child) {
            continue;
        }
        stack.extend(
            adapter
                .children(child)
                .into_iter()
                .rev()
                .map(|c| (c, d + 1)),
        );
    }
}

/// The descendants of a node that a `//` step's name and traits keep,
/// before its predicates: the adapter's answer where it indexes the
/// name (its answer is the walk's, by contract; the nameless tests
/// still run), with a leading equality where it indexes the property
/// too (`//name[::prop = "lit"]`, the corpus reading's positional
/// index), and else the walk of the subtree. The rule of the step,
/// written once: [`descendant_step`] collects them, and the counted
/// walk visits them (`correlate::streamed_nodes`, which kept a copy
/// of it; the review of 2026-12-17, graph R1).
pub(crate) struct Below {
    indexed: Option<Vec<(NodeId, usize)>>,
    /// Whether the index applied the step's first predicate: the
    /// rest of the step's predicates run as usual.
    pub(crate) consumed_first: bool,
}

impl Below {
    pub(crate) fn of(adapter: &impl ArborAdapter, node: NodeId, step: &Step) -> Below {
        let mut consumed_first = false;
        let indexed = match &step.matcher {
            Matcher::Name(n) => {
                let conjuncts = match step.predicates.first() {
                    Some(Predicate::Expr(e)) => indexable_equality(e)
                        .map(|(prop, value)| vec![Conjunct::Equals(prop, value)])
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let plan = StepPlan {
                    traits: Vec::new(),
                    cap: Default::default(),
                    axis: PlanAxis::Descendant,
                    name: Some(n),
                    conjuncts,
                    limit: plan_limit(step),
                    order: None,
                };
                adapter.select(node, &plan).map(|sel| {
                    consumed_first = sel.applied.first().copied().unwrap_or(false);
                    sel.nodes
                })
            }
            _ => None,
        };
        Below {
            indexed,
            consumed_first,
        }
    }

    /// Each of them in document order, with its depth.
    pub(crate) fn each(
        self,
        adapter: &impl ArborAdapter,
        node: NodeId,
        step: &Step,
        mut visit: impl FnMut(NodeId, usize),
    ) {
        match self.indexed {
            Some(hits) => {
                for (n, depth) in hits {
                    if tests_ok(adapter, n, step) {
                        visit(n, depth);
                    }
                }
            }
            None => walk_descendants(adapter, node, 1, step, visit),
        }
    }
}

/// A leading predicate lowered for pricing: `::prop OP literal` on
/// the current node, any comparison, any literal. Text equalities
/// are [`indexable_equality`]'s (an index answers them); the rest
/// are comparisons a listing or a store's statistics may price.
pub(crate) fn indexable_comparison(
    e: &PredExpr,
) -> Option<(&str, crate::graph::adapter::Cmp, &Value)> {
    use crate::graph::adapter::Cmp;
    if let Some((p, v)) = indexable_equality(e) {
        return Some((p, Cmp::Eq, v));
    }
    let PredExpr::Compare(l, op, r, _) = e else {
        return None;
    };
    let Operand::Rel {
        steps,
        projection: Some(Projection::Property(Some(prop))),
        anchor: Anchor::Current,
    } = l
    else {
        return None;
    };
    if !steps.is_empty() {
        return None;
    }
    let Operand::Lit(v) = r else {
        return None;
    };
    if matches!(v, Value::Null | Value::List(_)) {
        return None;
    }
    let cmp = match op {
        CmpOp::Eq => Cmp::Eq,
        CmpOp::Ne => Cmp::Ne,
        CmpOp::Lt => Cmp::Lt,
        CmpOp::Le => Cmp::Le,
        CmpOp::Gt => Cmp::Gt,
        CmpOp::Ge => Cmp::Ge,
        CmpOp::Contains => Cmp::Contains,
        _ => return None,
    };
    Some((prop.as_str(), cmp, v))
}

/// The step's trait filters as literal names, when every clause
/// is one plain name. A negation or a segment wildcard (`*`,
/// `tag:.`) keeps the whole step on the walk, where
/// [`trait_clauses_ok`] tests it.
pub(crate) fn literal_traits(step: &Step) -> Vec<&str> {
    let mut out = Vec::new();
    for clause in &step.traits {
        match clause.alts.as_slice() {
            [one] if !one.starts_with('!') && !crate::syntax::ast::trait_has_wildcard(one) => {
                out.push(one.as_str())
            }
            _ => return Vec::new(),
        }
    }
    out
}

/// `[::prop = "text"]` — the one predicate shape an adapter's
/// property index can answer (a named property of the node itself
/// against a text literal); anything else keeps the walk.
pub(crate) fn indexable_equality(e: &PredExpr) -> Option<(&str, &Value)> {
    let PredExpr::Compare(l, CmpOp::Eq, r, _) = e else {
        return None;
    };
    let Operand::Rel {
        steps,
        projection: Some(Projection::Property(Some(prop))),
        anchor: Anchor::Current,
    } = l
    else {
        return None;
    };
    if !steps.is_empty() {
        return None;
    }
    match r {
        Operand::Lit(v @ Value::Str(_)) => Some((prop.as_str(), v)),
        _ => None,
    }
}

/// Whether `node` passes `step`'s tests: the name matcher, the trait
/// filters. Predicates are *not* checked here —
/// they apply to the step's collected result list (`apply_predicates`).
pub(crate) fn matches_step(adapter: &impl ArborAdapter, node: NodeId, step: &Step) -> bool {
    matches_name(adapter, node, &step.matcher)
        && algebra_ok(adapter, node, step)
        && tests_ok(adapter, node, step)
}

/// Whether `node` passes the name algebra of a step on a node axis
/// (`/(*.rs && !test_*)`, spec: Name algebra): every clause holds
/// of the node's name, the complement read among the step's own
/// candidates, which is where the caller stands. A crosslink step
/// reads its labels instead (`select_links`), and a step without
/// an algebra passes.
pub(crate) fn algebra_ok(adapter: &impl ArborAdapter, node: NodeId, step: &Step) -> bool {
    step.axis.is_link()
        || step.labels.iter().all(|c| {
            c.alts
                .iter()
                .any(|a| matches_name(adapter, node, &a.matcher) != a.neg)
        })
}

/// The nameless part of `matches_step` (the trait filters), for
/// crosslink axes where the matcher applies to the edge label
/// instead of the node name.
pub(crate) fn tests_ok(adapter: &impl ArborAdapter, node: NodeId, step: &Step) -> bool {
    traits_ok(adapter, node, step)
}

/// Whether `node` would match `elem` as a step of a path, decided
/// at the node and nowhere else: the name matcher, the trait
/// clauses and the conditional predicates, with no
/// step performed and no context beyond the node (a predicate may
/// still look around from it). A name-alternation group matches
/// when any alternative does and the group's own clauses hold. A
/// model's declared trait is this test, so the engine never walks
/// the arbor to answer `<declared>`.
pub fn node_matches_elem(adapter: &impl ArborAdapter, node: NodeId, elem: &PathElem) -> bool {
    // (no thread takes a step here: `$THREAD` reads none)
    let _no_thread = crate::pipeline::stepping_as(None, None);
    let trace = Correlation::default();
    let edge = |n: &NodeId| {
        Some(EdgeCtx {
            source: adapter.parent(*n).unwrap_or(*n),
            label: CHILD.into(),
            target: *n,
            row: None,
        })
    };
    match elem {
        // a template hole never reaches a walk: the fill
        // replaces it before anything runs
        PathElem::Hole(_) | PathElem::Param(_) => false,
        PathElem::Step(step) => {
            matches_step(adapter, node, step)
                && !apply_predicates(
                    adapter,
                    vec![node],
                    step,
                    &trace,
                    None,
                    &[],
                    &GraphExt::continuing(adapter.root()),
                    &[],
                    |&n| n,
                    edge,
                )
                .is_empty()
        }
        PathElem::Group(g) => {
            let any_alt = g.alts.iter().any(|alt| match alt.as_slice() {
                [PathElem::Step(s)] => matches_step(adapter, node, s),
                _ => false,
            });
            if !any_alt {
                return false;
            }
            // The group's own clauses, through a step that carries
            // them (ordinal predicates are refused upstream).
            let own = Step {
                axis: Axis::Universal,
                matcher: Matcher::Any,
                labels: Vec::new(),
                traits: g.traits.clone(),
                predicates: g.predicates.clone(),
                rounded: false,
            };
            tests_ok(adapter, node, &own)
                && !apply_predicates(
                    adapter,
                    vec![node],
                    &own,
                    &trace,
                    None,
                    &[],
                    &GraphExt::continuing(adapter.root()),
                    &[],
                    |&n| n,
                    edge,
                )
                .is_empty()
        }
        _ => false,
    }
}

/// Apply `step`'s predicates to its result list at one node (the tested
/// matches from a single source node, in axis order), sequentially:
///
/// - An ordinal predicate `[n]` keeps the `n`-th element of the list
///   as filtered so far (`[-1]` the last) — the ordinal among the step's
///   results, not sibling position (that is `[:index = n]`). Out
///   of range keeps nothing.
/// - A range predicate, under the same numbering: closed, `[a..b]`
///   and `[a..b..s]`, the elements its numbers name, in the order it
///   lists them; one end omitted, `[a..]` and `[..b]`, that side of
///   the list. A list of ordinals, `[a; b]`, each in the order
///   written, as often as written. A number that names nothing
///   keeps nothing.
/// - A contiguous run of conditional predicates is one conjunction
///   sharing a single correlation binding: a node is kept iff some
///   one tuple of trace-context nodes satisfies *every* `[...]` in
///   the run at once, so `$*k` means the same node across them.
///
/// An ordinal predicate therefore cuts the list between runs, and
/// is the one place where bracket order matters: `//user[::age >
/// 17][1]` is the first adult, `//user[1][::age > 17]` is the first
/// user if an adult.
pub(crate) fn apply_predicates<T: Clone>(
    adapter: &impl ArborAdapter,
    mut items: Vec<T>,
    step: &Step,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    witness: &[Option<NodeId>],
    state: &GraphExt,
    register: &[Reg],
    node_of: impl Fn(&T) -> NodeId,
    edge_of: impl Fn(&T) -> Option<EdgeCtx>,
) -> Vec<T> {
    if step.predicates.is_empty() {
        return items;
    }
    // The walk's state the predicates evaluate in: the path's marks
    // and witness, built once per call (a navigation scope stands on
    // no thread; its node is the served one, passed beside it).
    // The thread taking the step, read once (ruling 2026-11-23: a
    // node under test is no thread until the predicates have passed
    // it). On the main path its number is `$THREAD`; inside
    // parentheses `$THREAD` is the entering thread's, which the
    // scope behind the walk has, and the number is `$thread`: a
    // subcontext's own thread, or inside a group the walk's number
    // in its repetition.
    // (read once, with the counts below: this is asked for every row)
    let at = crate::pipeline::stepping_now(outer.is_some());
    let (taking, walking) = (at.taking, at.walking);
    // (a path read as an operand inside another step's condition has
    // no scope behind it: the top thread is the judged step's, which
    // that step holds for the span of its predicates. It read its
    // own first thread: `/shelves/*[/books/*[$THREAD = 2]]` answered
    // nothing.)
    let top = match outer {
        Some(by) => by.thread_ordinal,
        None => at.judging_top.or(taking),
    };
    // the counts that go with the two numbers (`$NTHREADS`,
    // `$nthreads`; the user's ruling of 2026-12-02): the threads
    // taking the step
    let _judging = crate::pipeline::judging_for(top, at.thread_count);
    let (thread_count, group_count) = (
        crate::pipeline::KeptCount::of(at.thread_count),
        crate::pipeline::KeptCount::of(at.group_count),
    );
    let taking = walking.or(taking);
    let mut i = 0;
    while i < step.predicates.len() {
        match &step.predicates[i] {
            pred @ (Predicate::Index(_) | Predicate::Range(..) | Predicate::Positions(_)) => {
                items = positional(items, pred);
                i += 1;
            }
            // (resolved at the invocation, and refused where the
            // definition is read if a parameter is left in it: the
            // arm is the match's own, and no query reaches it)
            Predicate::RangeForm(_, _) => {
                items.clear();
                i += 1;
            }
            // A computed bracket reads no node: its value, read once
            // in the walk's scope, is the ordinal or the ordinal
            // list; any other value is a condition on every item.
            // (A number made of `$THREAD` or `$thread` is one, ruling
            // 2026-11-23: the thread taking the step is read here,
            // and `[$THREAD]` picks its k-th node.)
            Predicate::Computed(op) => {
                i += 1;
                let Some(first) = items.first() else { continue };
                let scope = Scope {
                    prov: None,
                    outer,
                    register,
                    crossing: None,
                    walk: None,
                    witness: (!witness.is_empty()).then_some(witness),
                    group_ordinal: taking,
                    thread_ordinal: top,
                    thread_count,
                    group_count,
                    ..Scope::at(state)
                };
                let at = node_of(first);
                let read = |o: &Operand| {
                    super::operand::operand_value_at(adapter, at, o, trace, witness, scope)
                };
                match crate::pipeline::computed_pick(op, &read) {
                    Ok(Some(pred)) => items = positional(items, &pred),
                    // (a bound that is no whole number: the bracket
                    // picks nothing, and the run is told why)
                    Err(why) => {
                        crate::pipeline::record_refusal(why);
                        items.clear();
                    }
                    Ok(None) => {
                        let truthy = PredExpr::Truthy(op.clone());
                        items.retain(|item| {
                            let scope = Scope {
                                prov: None,
                                outer,
                                register,
                                crossing: None,
                                walk: None,
                                witness: (!witness.is_empty()).then_some(witness),
                                group_ordinal: taking,
                                thread_ordinal: top,
                                thread_count,
                                group_count,
                                ..Scope::at(state)
                            };
                            eval_pred_expr_at(
                                adapter,
                                node_of(item),
                                &truthy,
                                trace,
                                witness,
                                scope,
                            )
                        });
                    }
                }
            }
            Predicate::Expr(_) => {
                let mut run: Vec<&PredExpr> = Vec::new();
                while let Some(Predicate::Expr(e)) = step.predicates.get(i) {
                    // a condition that reads its own ordinal (`$ord`)
                    // counts what the predicates to its left kept, as
                    // a number in its place would: it opens a run
                    if !run.is_empty() && crate::syntax::local_ordinal::reads(e) {
                        break;
                    }
                    run.push(e);
                    i += 1;
                }
                // The references the conditions follow from each
                // node they judge are told to the adapter for all
                // the nodes together, as a step outside a condition
                // tells its own: a store then reads them in one
                // statement. Unhinted, `[::user_id-->::city = "x"]`
                // asked a row at a time, 64 statements of one key
                // and then the far table whole.
                if items.len() > 1 {
                    let mut starts = Vec::new();
                    for e in &run {
                        reference_starts(e, &mut starts);
                    }
                    for start in starts {
                        prefetch_hint(adapter, start, items.iter().map(&node_of));
                    }
                }
                // the number each node is asked under (`$ord`): its
                // place in the list as the predicates before this run
                // left it
                let mut asked = 0usize;
                items.retain(|item| {
                    asked += 1;
                    let edge = edge_of(item);
                    // Navigation predicates have no thread of
                    // their own; `$$…` still reaches the
                    // invoking subcontext's capsa. Edge steps
                    // define `$-` for their own predicates.
                    // The path's own capsa: its breadcrumb register
                    // (seeded from the invoking thread inside a subcontext —
                    // the shared capsa) and its marks; `_` is the
                    // invoking position.
                    let scope = Scope {
                        prov: None,
                        group_ordinal: taking,
                        thread_ordinal: top,
                        thread_count,
                        group_count,
                        local_ordinal: Some(asked),
                        outer,
                        register,
                        crossing: edge.as_ref(),
                        walk: None,
                        witness: (!witness.is_empty()).then_some(witness),
                        ..Scope::at(&state)
                    };
                    // Under a correlation witness — a pipeline
                    // command's operand path, or a nested path in
                    // an ON clause — `$*k` is THIS thread's bound
                    // node, and the predicates are evaluated
                    // under it, null-propagating, exactly as the
                    // command's own filter is. Re-searching the
                    // trace here would admit a node under
                    // whichever tuple happened to fit — the same
                    // answer for every thread.
                    if !witness.is_empty() {
                        return run.iter().all(|e| {
                            eval_pred_expr_at(adapter, node_of(item), e, trace, witness, scope)
                        });
                    }
                    // The step's conjunction binds its captures (spec:
                    // the pattern comparison, 2026-11-06): a group a
                    // pattern comparison makes in one predicate reads
                    // as `$1`… in the step's later predicates. Without
                    // a join to witness, the predicates run in order,
                    // each under the captures so far.
                    if trace.contexts.is_empty() {
                        let node = node_of(item);
                        // the captures an earlier run of this step's
                        // predicates made (across a positional one)
                        // (and, where this step has bound none yet,
                        // what the path carries from a step before)
                        let mut captured: Option<std::sync::Arc<crate::pipeline::Captured>> =
                            crate::pipeline::with_run(|s| s.walk_captures.get(&node).cloned())
                                .map(std::sync::Arc::new)
                                .or_else(|| state.captured.clone());
                        // whether a predicate of THIS run captured
                        let mut fresh = false;
                        for e in &run {
                            let scope = match &captured {
                                Some(held) => Scope {
                                    captured: Some(held),
                                    ..scope
                                },
                                None => scope,
                            };
                            if !eval_pred_expr_at(adapter, node, e, trace, &[], scope) {
                                return false;
                            }
                            if let Some(c) = crate::pipeline::extract_captures(
                                e,
                                adapter,
                                &GraphExt::continuing(node),
                                trace,
                                scope,
                            ) {
                                captured = Some(std::sync::Arc::new(c));
                                fresh = true;
                            }
                        }
                        // What the run ended with is what the thread
                        // made of the node takes: "the last successful
                        // match under `&&`" (spec: the pattern
                        // comparison), a contiguous run of brackets
                        // being one conjunction. (The groups were
                        // extracted a second time after the run, of
                        // the FIRST bracket that captures and in a
                        // scope with no ordinal: of `[::t == (/(F)aust/)]
                        // [::t == (/F(a)ust/)]` the thread kept `F`,
                        // where `&&` and two `@| […]` keep `a`, and a
                        // match that reads `$ord` bound nothing. The
                        // review of 2026-12-17, graph B10.)
                        if fresh && let Some(held) = &captured {
                            let held = (**held).clone();
                            crate::pipeline::with_run(|s| {
                                s.walk_captures.insert(node, held);
                            });
                        }
                        return true;
                    }
                    // No witness yet (a driver path, a subcontext's own
                    // navigation): the existential over the trace.
                    exists_binding(adapter, node_of(item), &run, trace, &mut Vec::new(), scope)
                });
                // A pattern comparison among the predicates binds its
                // groups for the thread made of the node (the review's
                // row 9293, 2026-11-06): the walk records them here,
                // the thread takes them where it is made. (A run with
                // no join in its trace has recorded its own above, as
                // it ran; here the last predicate that captures, as
                // there.)
                if witness.is_empty() && !trace.contexts.is_empty() {
                    for item in &items {
                        let node = node_of(item);
                        let edge = edge_of(item);
                        let scope = Scope {
                            prov: None,
                            outer,
                            register,
                            crossing: edge.as_ref(),
                            walk: None,
                            witness: None,
                            ..Scope::at(&state)
                        };
                        if let Some(c) = run.iter().rev().find_map(|e| {
                            crate::pipeline::extract_captures(
                                e,
                                adapter,
                                &GraphExt::continuing(node),
                                trace,
                                scope,
                            )
                        }) {
                            crate::pipeline::with_run(|s| {
                                s.walk_captures.insert(node, c);
                            });
                        }
                    }
                }
            }
        }
    }
    items
}

/// Search the product of the trace contexts for one tuple of bound
/// nodes under which *every* predicate in `exprs` holds. `bound`
/// accumulates one node per already-fixed trace context; a `$*k`
/// reference resolves to `bound[k-1]`. Returns as soon as a satisfying
/// tuple is found (existential), or false if none exists — including
/// when a trace context is empty, since then no tuple exists.
///
/// An *outer* context (`<=>?`) additionally offers a null binding,
/// tried only after every real candidate at its level failed. Under
/// a null binding, predicates that reference that context are
/// vacuous (a LEFT JOIN's ON clause never kills the driving row);
/// predicates that don't reference it still filter as usual.
pub(crate) fn exists_binding(
    adapter: &impl ArborAdapter,
    node: NodeId,
    exprs: &[&PredExpr],
    trace: &Trace,
    bound: &mut Vec<Option<NodeId>>,
    scope: Scope<'_, GraphExt>,
) -> bool {
    if bound.len() == trace.contexts.len() {
        let hit = exprs.iter().all(|e| {
            mentions_null_ctx(e, bound) || eval_pred_expr_at(adapter, node, e, trace, bound, scope)
        });
        // Remember the admitting tuple — the *witness* — so the
        // pipeline's `$*k` operands can read the joined side back.
        if hit && !bound.is_empty() {
            trace
                .witnesses
                .borrow_mut()
                .entry(node.0)
                .or_insert_with(|| bound.clone());
        }
        return hit;
    }
    for &t in &trace.contexts[bound.len()] {
        bound.push(Some(t));
        let hit = exists_binding(adapter, node, exprs, trace, bound, scope);
        bound.pop();
        if hit {
            return true;
        }
    }
    if trace.outer.get(bound.len()).copied().unwrap_or(false) {
        bound.push(None);
        let hit = exists_binding(adapter, node, exprs, trace, bound, scope);
        bound.pop();
        if hit {
            return true;
        }
    }
    false
}

/// Whether a predicate expression references a trace context that is
/// currently bound to null — the exprs an outer join's null binding
/// makes vacuous. A `$*k` reference counts directly or through a
/// path's nested step predicates (`$*1/sub[$*2::x]`, `./sub[$*1::k
/// = 1]`); a pipe tail's commands and a push body's query are
/// contexts of their own.
pub(crate) fn mentions_null_ctx(e: &PredExpr, bound: &[Option<NodeId>]) -> bool {
    struct NullCtx<'a> {
        bound: &'a [Option<NodeId>],
        found: bool,
    }
    impl visit::Visitor for NullCtx<'_> {
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Ctx { index: Some(k), .. }
                    if matches!(self.bound.get(k.saturating_sub(1)), Some(None)) =>
                {
                    self.found = true;
                }
                Operand::Piped { expr, .. } => self.operand(expr),
                _ => visit::walk_operand(self, o),
            }
        }
        fn elem(&mut self, e: &PathElem) {
            if !matches!(
                e,
                PathElem::Push {
                    body: PushBody::Query(_),
                    ..
                }
            ) {
                visit::walk_elem(self, e);
            }
        }
    }
    let mut v = NullCtx {
        bound,
        found: false,
    };
    v.pred(e);
    v.found
}

/// Whether a crosslink `label` satisfies `matcher`. `Any` matches any
/// label.
pub(crate) fn matches_label(matcher: &Matcher, label: &str) -> bool {
    matches!(matcher, Matcher::Any) || matcher.matches(label)
}

/// The crosslinks among `links` (label, other node, row) a step
/// keeps. By its matcher, one per edge; by its label selection
/// (`->(a && !b)`), one per other node, the selection reading the
/// labels the crosslinks to that node carry together (spec: Label
/// Selections) — the edge kept carries the first of them.
pub(crate) fn select_links(
    step: &Step,
    links: &[(String, NodeId, Option<NodeId>)],
    consumed: impl Fn(&str, NodeId) -> bool,
) -> Vec<(String, NodeId, Option<NodeId>)> {
    if step.labels.is_empty() {
        // A bare wildcard skips the references an edge declaration
        // consumed; a label named, a pattern or a selection reaches
        // them (spec: Edge rows). `consumed` is asked with the far
        // end, so a backward site can name the link's source.
        let wild = matches!(step.matcher, Matcher::Any);
        return links
            .iter()
            .filter(|(l, n, _)| matches_label(&step.matcher, l) && !(wild && consumed(l, *n)))
            .cloned()
            .collect();
    }
    // the name algebra reads the labels one edge carries: a row is
    // one edge of its own, a plain link's labels those to its far end
    // The label algebra over single-label edges (spec: the edge model,
    // ruling 2026-11-07). A clause with a positive alternative names a
    // class of edges — those whose own label satisfies it — and the
    // conjunction of classes `->(a && b)` is "a node reached by an edge
    // of every class": the edges of any class whose other end lies in
    // every class's set of ends, one edge each, one thread each
    // (`$-:label` a and b); `||` within a clause is the union of the
    // classes. A wholly negated clause (`!b`, `!(a || b)`) is the
    // complement among the edges themselves: an edge whose own label
    // is none of the named.
    let fits = |c: &crate::syntax::ast::LabelClause, l: &str| {
        c.matches(std::slice::from_ref(&l.to_string()))
    };
    let (negative, positive): (Vec<_>, Vec<_>) = step
        .labels
        .iter()
        .partition(|c| c.alts.iter().all(|a| a.neg));
    let class_ends: Vec<Vec<NodeId>> = positive
        .iter()
        .map(|c| {
            links
                .iter()
                .filter(|(l, _, _)| fits(c, l))
                .map(|(_, n, _)| *n)
                .collect()
        })
        .collect();
    links
        .iter()
        .filter(|(l, n, _)| {
            negative.iter().all(|c| fits(c, l))
                && (positive.is_empty()
                    || (positive.iter().any(|c| fits(c, l))
                        && class_ends.iter().all(|ends| ends.contains(n))))
        })
        .cloned()
        .collect()
}

/// Whether `node` satisfies all of `step`'s `<...>` trait clauses.
pub(crate) fn traits_ok(adapter: &impl ArborAdapter, node: NodeId, step: &Step) -> bool {
    let ok = trait_clauses_ok(adapter, node, &step.traits);
    if !ok {
        notation_asserted(adapter, node, step);
    }
    ok
}

/// A step that names its node and carries one notation trait alone,
/// `/books/*/meta<json>`, asserts the notation (spec: Grafting): a
/// text there that is not written in it grafts nothing, the step
/// matches nothing, and the run says so, once for the step as
/// written, with the count of such texts and the first. A wildcard
/// step, a negation and an expression of the trait algebra select,
/// and nothing is told of the leaves they leave out. (The step
/// matched nothing in silence, and the query answered as if the
/// data had none.)
fn notation_asserted(adapter: &impl ArborAdapter, node: NodeId, step: &Step) {
    let Some((_, notation)) = asserted_notation(step) else {
        return;
    };
    if let Some(text) = adapter.not_in_notation(node, notation) {
        not_in_notation(step, notation, node, &text);
    }
}

/// The name and the one trait of a step that names its node and
/// carries a single positive trait alone, which asserts a notation
/// where the trait names one.
fn asserted_notation(step: &Step) -> Option<(&str, &str)> {
    let Matcher::Name(name) = &step.matcher else {
        return None;
    };
    if !step.labels.is_empty() {
        return None;
    }
    let [clause] = step.traits.as_slice() else {
        return None;
    };
    let [notation] = clause.alts.as_slice() else {
        return None;
    };
    if notation.starts_with('!') || crate::syntax::ast::trait_has_wildcard(notation) {
        return None;
    }
    Some((name, notation))
}

/// One text the step's notation does not read, counted under the
/// step as written, without the brackets that pick among what it
/// matched.
fn not_in_notation(step: &Step, notation: &str, at: NodeId, text: &str) {
    let written = Step {
        predicates: Vec::new(),
        ..step.clone()
    };
    crate::value::ambient::record_not_in_notation(
        &crate::syntax::unparse::step(&written),
        notation,
        Some(at.0),
        text,
    );
}

/// Every `<...>` clause holds on `node` (a step's, or a quantified
/// group's).
pub(crate) fn trait_clauses_ok(
    adapter: &impl ArborAdapter,
    node: NodeId,
    clauses: &[crate::syntax::ast::TraitClause],
) -> bool {
    if clauses.is_empty() {
        return true;
    }
    // the node's whole trait list is read only where an alternative
    // carries a wildcard (`<tag:.>`, `<*>`); a literal alternative
    // asks `has_trait`, which an adapter answers without listing (a
    // web page's list includes its document's traits, and listing
    // it parses the document)
    let needs_list = clauses.iter().any(|c| {
        c.alts
            .iter()
            .any(|a| crate::syntax::ast::trait_has_wildcard(a))
    });
    let traits = if needs_list {
        adapter.traits(node)
    } else {
        Vec::new()
    };
    clauses
        .iter()
        .all(|c| c.matches_with(&traits, |name| adapter.has_trait(node, name)))
}
