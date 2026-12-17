//! The run of a query over an arbor: its branches navigated, its
//! correlations (`<=>`) evaluated and bound, its pipeline applied,
//! with the short cuts an adapter answers (a count, a prefix, a
//! table built as the walk goes).

use super::*;
use crate::graph::adapter::{Conjunct, PlanAxis, StepPlan};
use crate::pipeline::operand::NullKeys;

/// Evaluate `query` starting navigation from `start`, with `base`
/// correlation contexts already in scope. Prior `<=>` expressions are
/// evaluated first and appended to the trace.
pub(crate) fn eval_query(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    base: &Trace,
) -> QueryResult {
    eval_query_outer(query, adapter, start, base, None)
}

/// [`eval_query`] with the invoking thread's scope, when evaluating
/// a subcontext's body — what `$.name` / `$$_` / `$THREAD` reach.
pub(crate) fn eval_query_outer(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    base: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
) -> QueryResult {
    // Whether the query is value-typed is a static property: it holds
    // if any branch projects (`::`) or any pipeline command produces
    // values. This must not depend on how many nodes matched\,---\,
    // `//a::text` over a document with no `<a>` is still an (empty)
    // list of values, not a node set. Node-preserving commands
    // (selection by ordinal, keyed aggregates) keep a node context a
    // node context.
    let (caps, projected) = eval_query_caps_outer(query, adapter, start, base, outer);
    to_result(caps, projected, adapter)
}

/// The count an adapter answers for a query that is a chain of
/// bare child steps from `start` (or the root) ending in one step (a literal name or `*`, at
/// most one leading equality, no other predicates, no traits, no
/// marks) closed by `@| count` and nothing else — `/invoices/* @|
/// count`, `//token[::lower = "tom"] @| count`.
fn counted(query: &Query, adapter: &impl AstAdapter, start: NodeId) -> Option<usize> {
    if !query.correlations.is_empty() || query.branches.len() != 1 {
        return None;
    }
    let [Command::Agg(call)] = query.pipeline.as_slice() else {
        return None;
    };
    if call.name != "count" || !call.args.is_empty() {
        return None;
    }
    let b = &query.branches[0];
    if b.projection.is_some() {
        return None;
    }
    let mut from = match b.anchor {
        Anchor::Current => start,
        Anchor::Root => adapter.root(),
        _ => return None,
    };
    let (last, lead) = b.steps.split_last()?;
    for elem in lead {
        let PathElem::Step(step) = elem else {
            return None;
        };
        let Matcher::Name(name) = &step.matcher else {
            return None;
        };
        if !matches!(step.axis, Axis::Child)
            || !step.predicates.is_empty()
            || !step.traits.is_empty()
        {
            return None;
        }
        let mut found = adapter.children_named(adapter.child_host(from), name);
        if found.len() != 1 {
            return None;
        }
        from = found.pop()?;
    }
    let PathElem::Step(step) = last else {
        return None;
    };
    if !step.traits.is_empty() {
        return None;
    }
    let axis = match step.axis {
        Axis::Child => PlanAxis::Child,
        Axis::Descendant(Reach::All) => PlanAxis::Descendant,
        _ => return None,
    };
    let name = match &step.matcher {
        Matcher::Name(n) => Some(n.as_str()),
        Matcher::Any => None,
        _ => return None,
    };
    let conjuncts = match step.predicates.as_slice() {
        [] => Vec::new(),
        [Predicate::Expr(e)] => {
            let (prop, value) = indexable_equality(e)?;
            vec![Conjunct::Equals(prop, value)]
        }
        _ => return None,
    };
    let plan = StepPlan {
        traits: Vec::new(),
        cap: Default::default(),
        axis,
        name,
        conjuncts,
        limit: None,
        order: None,
    };
    adapter.count(adapter.child_host(from), &plan)
}

/// Clears the prefix hint when the query that set it returns.
struct PrefixClear(bool);

impl Drop for PrefixClear {
    fn drop(&mut self) {
        if self.0 {
            crate::pipeline::with_run(|s| {
                s.prefix_limit = None;
                s.limit_armed = false;
            });
        }
    }
}

/// The prefix a query keeps right after its one branch's last step
/// (ruling 2026-11-05): `@| [n]`, `@| [..n]`, `@| [1..n]`, `@| first`,
/// `@| first(n)` as the pipeline's first command, over a branch of
/// plain steps whose last carries no test of its own (a predicate, a
/// trait or a label would thin what the adapter cut).
pub(crate) fn prefix_limit(query: &Query) -> Option<usize> {
    if !query.correlations.is_empty() || query.branches.len() != 1 {
        return None;
    }
    let b = &query.branches[0];
    let last = match b.steps.last()? {
        PathElem::Step(s) => s,
        _ => return None,
    };
    if !last.predicates.is_empty()
        || !last.traits.is_empty()
        || !last.labels.is_empty()
        || !b.steps.iter().all(|e| matches!(e, PathElem::Step(_)))
    {
        return None;
    }
    let n = match query.pipeline.first()? {
        Command::Select(Predicate::Index(n)) => *n,
        Command::Select(Predicate::Range(None, Some(e), None)) => *e,
        // a closed range of ordinals counted from the start reaches
        // as far as its larger bound, whichever it is written first
        // (`[3..1]` is the third, the second, the first: it read the
        // end as the count, and would stop the walk after one)
        Command::Select(Predicate::Range(Some(a), Some(e), _)) if *a >= 1 && *e >= 1 => *a.max(e),
        Command::Agg(call) if call.name == "first" => match call.args.first() {
            None => 1,
            Some(crate::syntax::ast::Arg::Lit(Value::Int(n))) => *n,
            _ => return None,
        },
        _ => return None,
    };
    (n >= 1).then_some(n as usize)
}

/// `@| count` over a plain path, counted as the walk goes: a query
/// that is one anchored branch of child and descendant steps (any
/// name, traits and per-node predicates; no ordinal predicate,
/// no mark; a projection allowed, since `count` counts its inputs
/// and a null value is one) closed by `@| count` alone. The lead
/// steps keep a frontier of node ids; the last step's matches are
/// tested and counted one at a time, never collected, so a count
/// over a million nodes costs the walk and nothing per node. The
/// adapter's index answers the last step's `//name[::prop = lit]`
/// as it does on the materializing path.
fn streamed_count(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
) -> Option<(usize, Origins)> {
    let [Command::Agg(call)] = query.pipeline.as_slice() else {
        return None;
    };
    if call.name != "count" || !call.args.is_empty() {
        return None;
    }
    let projection = query.branches.first().and_then(|b| b.projection.as_ref());
    let mut named = projection.map(NameAsked::of);
    let command = command_now();
    // The count's origins are its inputs' (spec: Provenance of a
    // Value, "an aggregate takes the union of its inputs'", and "the
    // count is always kept, so no source of a value goes unnamed"):
    // the node counted, or the read of its projection with the
    // property's name, as the thread the collecting path makes of it
    // has. They are kept in a run that tracks and in no other. Until
    // 0.78 a counted walk with no projection kept none, so under
    // `--prov` `/t/row @| count` answered 891 from nowhere while
    // `/t/row[..9] @| count`, which collects, named its nine (lang's
    // finding of 2026-12-07).
    let tracking = crate::thread::prov::tracking();
    let mut count = 0usize;
    let mut origins = Origins::default();
    streamed_nodes(query, adapter, start, trace, outer, &mut |n| {
        count += 1;
        if tracking {
            origins.insert(Origin {
                position: n.into(),
                command,
                field: crate::pipeline::field_read(projection),
            });
        }
        if let Some(named) = &mut named {
            named.at(adapter, n);
        }
    })?;
    Some((count, origins))
}

/// The projection of a counted walk, asked for its NAME and no more
/// (finding 2026-11-25): the count reads no node's value, and what a
/// read tells of a name it told only where the value was made.
/// `/books/*::titel @| count` answered 5 in silence where `/books/*
/// | ::titel @| count` warned, `/employees/*::nosuch @| count` 7
/// where the piped form named the table's columns, and `/books/*
/// :nosuch @| count` 5 where the piped form is refused.
///
/// The cost the counted walk was built for stays: a core field is
/// asked once; a container that declares its members' properties
/// once (its surface answers for every member); a source that
/// declares nothing only until a node has the name, so a name that
/// is right costs one read, and one that no node has costs the
/// reads the piped form makes.
struct NameAsked<'p> {
    projection: &'p Projection,
    /// The container whose members the walk is at, and whether it
    /// declares their properties.
    container: Option<NodeId>,
    declared: bool,
    /// The container at hand was asked (a declared one), the core
    /// field was.
    asked: bool,
    /// A node of a source that declares nothing has the name: no
    /// other such node is evidence.
    found: bool,
}

impl<'p> NameAsked<'p> {
    fn of(projection: &'p Projection) -> Self {
        NameAsked {
            projection,
            container: None,
            declared: false,
            asked: false,
            found: false,
        }
    }

    fn at(&mut self, adapter: &impl AstAdapter, node: NodeId) {
        match self.projection {
            Projection::Property(Some(name)) => {
                let container = adapter.parent(node).unwrap_or(node);
                if self.container != Some(container) {
                    self.container = Some(container);
                    self.declared = adapter
                        .surface(node)
                        .is_some_and(|s| s.properties.is_some());
                    self.asked = false;
                }
                if self.declared {
                    if !self.asked {
                        self.asked = true;
                        crate::graph::steps::tell_of_name(adapter, node, self.projection);
                    }
                } else if !self.found {
                    crate::graph::steps::tell_of_name(adapter, node, self.projection);
                    self.found = !crate::value::ambient::property_undecided(name);
                }
            }
            Projection::CoreMeta(_) => {
                if !self.asked {
                    self.asked = true;
                    crate::graph::steps::tell_of_name(adapter, node, self.projection);
                }
            }
            Projection::Property(None) | Projection::AdapterMeta(_) => {}
        }
    }
}

/// `@| #` over a plain path (ruling 2026-11-06, the columnar round):
/// the table built as the walk goes — each node the last step keeps
/// read as `@| #` reads a node, the record of its properties, its
/// fields laid under the header in order of first appearance, a
/// field a row lacks null — no thread and no record held per row;
/// the rest of the pipeline then runs over the one table. The
/// provenance is the union of the nodes' origins, bounded as every
/// origins set is; the trace shows no threads, as for the counted
/// walk. `None` where the query is not that shape, or a node reads
/// as no record (a sample's scalars take the thread path).
fn streamed_table(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
) -> Option<(Value, Prov)> {
    if query
        .branches
        .first()
        .is_some_and(|b| b.projection.is_some())
    {
        return None;
    }
    // the bare `@| #` alone: `@| #(::a; ::b)` right after a path is a
    // one-row table literal in the aggregate scope, not a per-node
    // projector (the per-row form is `@| # | #(:a; :b)`, over the
    // streamed table)
    let call = match query.pipeline.first()? {
        // options alone (`-i=:col`, `--name=…`) are applied to the
        // built table as the table command applies them
        // an option holding an expression (`-c=$.cols`) reads it in a
        // thread's scope, which is the thread path's
        Command::Agg(call)
            if call.name == "#"
                && call.args.iter().all(|a| {
                    matches!(
                        a,
                        crate::syntax::ast::Arg::Opt { value: None, .. }
                            | crate::syntax::ast::Arg::Opt {
                                value: Some(Operand::Lit(_)),
                                ..
                            }
                    )
                }) =>
        {
            call
        }
        _ => return None,
    };
    let command = command_now();
    let mut origins = Origins::default();
    // (the node of each row, in the rows' order: the table's parts,
    // held as the nodes alone)
    let mut rows: Vec<Position> = Vec::new();
    let mut scalar = false;
    // the store: a record per node pushed as it is read, no row held
    // in row form at any point, the typing pass once at the end
    // a source whose rows are of one shape hands each row's cells as
    // text, parsed into the typed columns as they arrive (the
    // one-pass typed build); any other node is read as its record
    let mut shape: Option<Option<Vec<String>>> = None;
    let mut builder = crate::TableBuilder::new();
    streamed_nodes(query, adapter, start, trace, outer, &mut |n| {
        if scalar {
            return;
        }
        // the first node kept says whether its source hands rows of
        // one shape: the builder takes that shape before any row
        if shape.is_none() {
            let cols = adapter.row_columns(n);
            if let Some(cols) = &cols {
                builder = crate::TableBuilder::shaped(Some(cols.clone()), Vec::new());
            }
            shape = Some(cols);
        }
        if matches!(shape, Some(Some(_)))
            && adapter.row_text(n, &mut |cells| builder.push_text_row(cells))
        {
            origins.insert(Origin::at(n.into(), command));
            rows.push(n.into());
            return;
        }
        match crate::graph::serialize::node_to_json(adapter, n) {
            // a cell that is no scalar (a nested record, a list) is
            // the thread path's refusal, naming the field and the
            // row: that path takes over
            Value::Record(fields) if !fields.iter().all(|(_, v)| crate::stdlib::flat_cell(v)) => {
                scalar = true
            }
            Value::Record(fields) => {
                builder.push_record(fields.into_iter());
                origins.insert(Origin::at(n.into(), command));
                rows.push(n.into());
            }
            _ => scalar = true,
        }
    })?;
    if scalar {
        return None;
    }
    let table = Value::table(
        builder
            .finish()
            .unwrap_or_else(|_| unreachable!("no column is declared")),
    );
    if call.args.is_empty() {
        // The bare `@| #` lays the nodes out as rows in their order:
        // the table has a part for each row, the row read whole at
        // its node, as the thread path's table has (the user's ruling
        // of 2026-12-05, AS111). An answer must not depend on which
        // of the two paths built the table.
        return Some((
            table,
            Prov {
                origins,
                parts: crate::Parts::rows(rows, command),
            },
        ));
    }
    // a refused option (an index column the table lacks) takes the
    // thread path, which refuses the same way: with an option the
    // table may pick, order or label, and answers the union
    let table = crate::stdlib::table_command(call, table).ok()?;
    Some((table, Prov::leaf(origins)))
}

/// The nodes a plain path's last step keeps, visited as the walk
/// goes — the engine behind the counted walk and the streamed table:
/// one anchored branch of child and descendant steps (any name,
/// traits and per-node predicates; no ordinal predicate, no
/// mark), no correlation, at the top level. `None` where the query is
/// not that shape, before any node is visited.
fn streamed_nodes(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    visit: &mut dyn FnMut(NodeId),
) -> Option<()> {
    // A nested query (a record's field, a predicate's operand)
    // evaluates under the invoking thread's register, marks and
    // witness; only a top-level count streams.
    if outer.is_some() || !trace.contexts.is_empty() {
        return None;
    }
    if !query.correlations.is_empty() || query.branches.len() != 1 {
        return None;
    }
    let b = &query.branches[0];
    // A projected path (`//token<word>::lower @| count`) counts its
    // nodes too — `count` is the number of inputs, a null value
    // among them — so the value is never made; what a projection
    // changes is the provenance: a computed reduction over values
    // keeps the union of their origins, so the counted nodes are
    // recorded (bounded, as every origins set is).
    let from = match b.anchor {
        Anchor::Current => start,
        Anchor::Root => adapter.root(),
        _ => return None,
    };
    let steps: Vec<&Step> = b
        .steps
        .iter()
        .map(|e| match e {
            PathElem::Step(s) => Some(s),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let (last, lead) = steps.split_last()?;
    let streamable = |step: &Step| {
        // A descendant lead step walks its subtree for the frontier
        // (the adapter's name index where it has one); nested bases
        // are deduplicated there, and the last step's tally
        // deduplicates its own matches across them.
        matches!(step.axis, Axis::Child | Axis::Descendant(Reach::All))
            && step
                .predicates
                .iter()
                // (a condition that reads an ordinal is asked in a
                // list and for a thread, which the ordinary walk has;
                // one that reads the count of steps or the arriving
                // edge is asked of a thread that walked)
                .all(|p| {
                    matches!(
                        p,
                        Predicate::Expr(e)
                            if !crate::syntax::local_ordinal::reads_an_ordinal(e)
                                && !crate::graph::steps::condition_reads_walk(e)
                    )
                })
    };
    if !lead.iter().all(|s| streamable(s)) || !streamable(last) {
        return None;
    }
    let edge_of = |n: NodeId| {
        Some(EdgeCtx {
            source: adapter.parent(n).unwrap_or(n),
            label: CHILD.into(),
            target: n,
            row: None,
        })
    };
    // The lead steps: a frontier of ids, each step's matches
    // tested and filtered as the walk would, deduplicated.
    let mut frontier = vec![from];
    for step in lead {
        let mut next: Vec<NodeId> = Vec::new();
        for &at in &frontier {
            let host = adapter.child_host(at);
            let found: Vec<NodeId> = match step.axis {
                Axis::Child => match &step.matcher {
                    Matcher::Name(name) if step.traits.is_empty() => {
                        adapter.children_named(host, name)
                    }
                    _ => adapter
                        .children(host)
                        .into_iter()
                        .filter(|&c| matches_step(adapter, c, step))
                        .collect(),
                },
                // `//paragraph//token @| count`: the lead's
                // descendants by the adapter's name index where it
                // keeps one, else a walk of the subtree in document
                // order, matching as the step would — ids only, so
                // a million-token subtree costs the walk.
                _ => {
                    let indexed = match &step.matcher {
                        Matcher::Name(name) if step.traits.is_empty() => adapter
                            .descendants_named(host, name)
                            .map(|v| v.into_iter().map(|(n, _)| n).collect::<Vec<_>>()),
                        _ => None,
                    };
                    indexed.unwrap_or_else(|| {
                        let sought = crate::graph::steps::Sought::of(step);
                        let mut out = Vec::new();
                        let mut stack: Vec<NodeId> = adapter.children(host);
                        stack.reverse();
                        while let Some(n) = stack.pop() {
                            if matches_step(adapter, n, step) {
                                out.push(n);
                            }
                            if !sought.may_hold_below(adapter, n) {
                                continue;
                            }
                            let mut kids = adapter.children(adapter.child_host(n));
                            kids.reverse();
                            stack.extend(kids);
                        }
                        out
                    })
                }
            };
            let kept = apply_predicates(
                adapter,
                found,
                step,
                trace,
                outer,
                &[],
                &GraphExt::continuing(adapter.root()),
                &[],
                |&n| n,
                |&n| edge_of(n),
            );
            next.extend(kept);
        }
        let mut seen = std::collections::HashSet::new();
        next.retain(|n| seen.insert(*n));
        frontier = next;
        if frontier.is_empty() {
            return Some(());
        }
    }
    // The last step, visited one node at a time.
    let mut seen: Option<std::collections::HashSet<NodeId>> = (frontier.len() > 1
        && !matches!(last.axis, Axis::Child))
    .then(std::collections::HashSet::new);
    let mut tally = |n: NodeId, step: &Step| {
        if let Some(seen) = seen.as_mut()
            && !seen.insert(n)
        {
            return;
        }
        let kept = if step.predicates.is_empty() {
            1
        } else {
            apply_predicates(
                adapter,
                vec![n],
                step,
                trace,
                outer,
                &[],
                &GraphExt::continuing(adapter.root()),
                &[],
                |&n| n,
                |&n| edge_of(n),
            )
            .len()
        };
        if kept > 0 {
            visit(n);
        }
    };
    for &at in &frontier {
        match last.axis {
            Axis::Child => {
                let host = adapter.child_host(at);
                for c in adapter.children(host) {
                    if matches_step(adapter, c, last) {
                        tally(c, last);
                    }
                }
            }
            _ => {
                // The adapter's index for `//name[::prop = lit]`,
                // as the materializing step uses it; the hit list
                // is ids alone.
                let mut consumed_first = false;
                let indexed = match &last.matcher {
                    Matcher::Name(n) => {
                        let conjuncts = match last.predicates.first() {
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
                            limit: None,
                            order: None,
                        };
                        adapter.select(at, &plan).map(|sel| {
                            consumed_first = sel.applied.first().copied().unwrap_or(false);
                            sel.nodes
                        })
                    }
                    _ => None,
                };
                let rest;
                let step = if consumed_first {
                    rest = Step {
                        predicates: last.predicates[1..].to_vec(),
                        ..(*last).clone()
                    };
                    &rest
                } else {
                    *last
                };
                match indexed {
                    Some(hits) => {
                        for (n, _) in hits {
                            if tests_ok(adapter, n, step) {
                                tally(n, step);
                            }
                        }
                    }
                    None => {
                        let sought = crate::graph::steps::Sought::of(step);
                        let mut stack: Vec<NodeId> = adapter.children(at);
                        stack.reverse();
                        while let Some(c) = stack.pop() {
                            if matches_step(adapter, c, step) {
                                tally(c, step);
                            }
                            if !sought.may_hold_below(adapter, c) {
                                continue;
                            }
                            let kids = adapter.children(c);
                            stack.extend(kids.into_iter().rev());
                        }
                    }
                }
            }
        }
    }
    Some(())
}

/// [`eval_query`]'s thread-level form: the final threads plus the
/// static value-vs-node typing, before reduction to a result.
pub(crate) fn eval_query_caps(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    base: &Trace,
) -> (Vec<GraphThread>, bool) {
    eval_query_caps_outer(query, adapter, start, base, None)
}

pub(crate) fn eval_query_caps_outer(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    base: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
) -> (Vec<GraphThread>, bool) {
    let (caps, projected) = run_query_caps(query, adapter, start, base, outer);
    // A query that ends in a session push answers nothing, in every
    // host (ruling 2026-11-24: "nothing everywhere"): the push has
    // the value, and no thread is left to print. (`qua` and the
    // quai prompt printed the value, the notebook runner no line.)
    // In the middle of a pipeline the push passes the topic on, and
    // a body in parentheses that ends in one hands its value to what
    // stands around it: only the query's own last command is asked.
    if outer.is_none() && matches!(query.pipeline.last(), Some(Command::SessionPush(_))) {
        return (Vec::new(), projected);
    }
    (caps, projected)
}

/// UNKNOWN_SOURCE for the query's own paths (the user's ruling of
/// 2026-12-01): a branch that opens at a root holding named mounts
/// with a child step under a name no source carries names no
/// source, and the run says so with the names there are. Over an
/// apex mount a child that is not there is a missing node, and
/// nothing is said. (A path inside a body is told by the step's own
/// walk, [`crate::graph::steps::apply_step`].)
fn unknown_sources(query: &Query, adapter: &impl AstAdapter, start: NodeId) {
    let root = adapter.root();
    for b in &query.branches {
        let from = match b.anchor {
            Anchor::Current => start,
            Anchor::Root => root,
            _ => continue,
        };
        if from != root {
            continue;
        }
        let Some(PathElem::Step(step)) = b.steps.first() else {
            continue;
        };
        let (Axis::Child, Matcher::Name(name)) = (&step.axis, &step.matcher) else {
            continue;
        };
        if !adapter
            .children_named(adapter.child_host(from), name)
            .is_empty()
        {
            continue;
        }
        let Some(sources) = adapter.mount_names() else {
            return;
        };
        crate::graph::steps::unknown_source(name, &sources);
    }
}

/// UNKNOWN_UNIT for a literal handed to `magnitude` or `convert` (the
/// user's rulings of 2026-12-01): `= 3U | magnitude`, `= 3U |
/// convert(mm)`. The literal is a number glued to letters that name
/// no unit the run knows, so it is a text, the command reads no
/// quantity from it and answers null; the run says so, as it does
/// where such a literal stands beside an arithmetic operator. The
/// query's own literal alone, read from the query's text: a text
/// that reaches the command from the data is the data's matter.
fn unknown_unit_commands(query: &Query, adapter: &impl AstAdapter) {
    let scale =
        |e: &str| crate::value::ambient::unit_scale(e).unwrap_or_else(|| adapter.unit_scale(e));
    for pair in query.pipeline.windows(2) {
        if let [
            Command::Expr(Operand::Lit(Value::Str(text))),
            reads @ Command::Func(call),
        ] = pair
            && matches!(call.name.as_str(), "magnitude" | "convert")
            && let Some(letters) = crate::stdlib::arith::unknown_unit_of(text, &scale)
        {
            crate::value::ambient::record_warning_once(
                crate::diagnostic::UNKNOWN_UNIT,
                &format!("{text} {}", crate::syntax::unparse::command(reads)),
                crate::pipeline::operand::unknown_unit_said(text, letters),
            );
        }
    }
}

/// The run behind [`eval_query_caps_outer`].
fn run_query_caps(
    query: &Query,
    adapter: &impl AstAdapter,
    start: NodeId,
    base: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
) -> (Vec<GraphThread>, bool) {
    // A query's own paths are held against the mounted sources
    // before any of the ways below walks them: each way has its own
    // walk, and a count that an adapter answers walks nothing.
    if outer.is_none() && base.contexts.is_empty() {
        unknown_sources(query, adapter, start);
        unknown_unit_commands(query, adapter);
    }
    // `/name @| count` and `//name @| count` over one bare step: an
    // adapter that counts (a table's `COUNT(*)`, an index bucket)
    // answers without the nodes being made. A run that tracks its
    // values' origins needs the nodes, which are the count's origins:
    // it goes on to the counted walk below.
    if !crate::thread::prov::tracking()
        && let Some(n) = counted(query, adapter, start)
    {
        return (
            vec![GraphThread::bare(
                GraphExt::continuing(adapter.root()),
                Some(Value::Int(n as i64)),
            )],
            true,
        );
    }
    // Any other `@| count` over a plain path: counted as the walk
    // goes, the matches never collected.
    if let Some((n, origins)) = streamed_count(query, adapter, start, base, outer) {
        let mut c = GraphThread::bare(
            GraphExt::continuing(adapter.root()),
            Some(Value::Int(n as i64)),
        );
        if !origins.is_empty() {
            c.prov = Prov::leaf(origins);
            // (the count is the aggregate that heads the pipeline:
            // the query before it is its path)
            c.prov
                .stamp_query(&mut || crate::value::ambient::query_before(0).map(Into::into));
        }
        return (vec![c], true);
    }
    // `@| #` over a plain path: the table built as the walk goes, the
    // rest of the pipeline over it (ruling 2026-11-06). The thread
    // has no position, as the table command's own thread has none
    // (spec: Aggregating Pipe): it was held at the root here, so an
    // arrow step in a field after it walked from the root where the
    // same query over a path with a predicate stood on no node.
    if outer.is_none()
        && base.contexts.is_empty()
        && let Some((table, prov)) = streamed_table(query, adapter, start, base, outer)
    {
        let mut c = GraphThread::bare(GraphExt::unplaced(adapter.root()), Some(table));
        if !prov.origins.is_empty() {
            c.prov = prov;
        }
        let mode = crate::syntax::parser::command_mode_out(
            &query.pipeline[0],
            crate::syntax::parser::PipeMode::Nav,
        );
        let caps = apply_commands(
            &query.pipeline[1..],
            mode,
            1,
            true,
            vec![c],
            adapter,
            base,
            outer,
        );
        return (caps, pipeline_projected(query));
    }
    // The prefix the pipeline keeps right after the branch's last
    // step, for the adapters that list lazily (ruling 2026-11-05);
    // a nested query never touches the hint of the query it serves
    let prefix = if outer.is_none() && base.contexts.is_empty() {
        prefix_limit(query)
    } else {
        None
    };
    if prefix.is_some() {
        crate::pipeline::with_run(|s| s.prefix_limit = prefix);
    }
    if outer.is_none() && base.contexts.is_empty() {
        crate::pipeline::with_run(|s| s.walk_captures.clear());
    }
    let _clear = PrefixClear(prefix.is_some());
    let first_new = base.contexts.len();
    let mut contexts = base.contexts.clone();
    let mut outers = base.outer.clone();
    let mut everys = base.every.clone();
    everys.resize(first_new, false);
    // Driver-first: the query's own branches drive; each joined
    // expression materializes as a context, its correlated final-
    // step predicates (the ON clause) lifted out for the gate below.
    let mut on_preds: Vec<Vec<PredExpr>> = Vec::new();
    // the marks each joined expression marks its witness under
    // (ruling 2026-11-14)
    let marks: Vec<Vec<Option<String>>> =
        query.correlations.iter().map(Query::join_marks).collect();
    for corr in &query.correlations {
        let (nav, on) = split_on(corr);
        let ctx = match eval_query(&nav, adapter, start, &Correlation::default()) {
            QueryResult::Nodes(ns) => ns,
            QueryResult::Values(_) => Vec::new(),
        };
        contexts.push(ctx);
        outers.push(corr.outer);
        everys.push(corr.every);
        on_preds.push(on);
    }
    let trace = Correlation {
        contexts,
        outer: outers,
        every: everys,
        witnesses: Default::default(),
        join_keys: Default::default(),
    };
    // A graph table right after the branches reads nodes alone: the
    // walk may expand by node where that is exact (spec: Expansion
    // paths, Acyclic links). So does a bare `collapse` where nothing
    // after it reads the edges it gathers. A node reached by three
    // edges collapses to one thread whose `@-` has three elements,
    // and `collapse(-e)` is one thread per node and arriving edge:
    // either needs every arrival, and the walk by node kept one (two
    // rows from S to T collapsed to `@(1)` where the exact walk
    // gathers `@(1; 2)`).
    let node_level = match query.pipeline.first() {
        Some(Command::Agg(call)) if matches!(call.name.as_str(), "nodes" | "edges") => true,
        Some(Command::Agg(call)) if call.name == "collapse" => {
            call.args.is_empty() && !crate::graph::steps::commands_read_edges(&query.pipeline[1..])
        }
        _ => false,
    };
    let mut caps = union_branches(&query.branches, adapter, start, &trace, outer, node_level);
    // The expression head's thread stands on no node until the query
    // navigates (spec: Expression Head; the user's ruling of
    // 2026-12-08, IM13): `$$_` is null there, a read of the thread's
    // node is null and told, and a path goes on from the root, which
    // the attachment keeps as its placeholder. The head is the
    // tree's own mark (`Query::head`). It was known by its shape,
    // which `^ | expr` shares, and its thread was held at the root.
    if query.head {
        for c in &mut caps {
            c.ext.unplaced = true;
            c.ext.head = true;
        }
    }
    // The expression head's thread opens with the topic the run was
    // given (`qc` reading its pipe): the top-level query only, and
    // only the head's shape — one row from the root anchor with no
    // navigation — so a `^` anchor inside a subcontext keeps a null topic.
    if outer.is_none()
        && query.correlations.is_empty()
        && !query.branches.is_empty()
        && query.branches.iter().all(|b| {
            matches!(b.anchor, Anchor::Root) && b.steps.is_empty() && b.projection.is_none()
        })
    {
        if let Some(seed) = run_option(|o| o.topic.clone()) {
            for c in caps.iter_mut().filter(|c| c.topic.is_none()) {
                c.topic = Some(seed.clone());
            }
        }
    }
    // The join binds where it was written: the driver's commands
    // before the first `<=>` run first, the gate binds against the
    // threads as they then stand, and the rest of the pipeline
    // follows.
    let at = query.join_at.min(query.pipeline.len());
    // The command ordinal is the origin coordinate: set at the top
    // level only (a subcontext's commands inherit the command that runs it).
    let top = outer.is_none();
    // the mode the pipeline enters in is static (spec: Execution
    // Modes): a projected branch in value mode, plain navigation in
    // navigation mode; the join's tail continues where the head left
    // (a branch with a chain of its own holds a value as a projected
    // one does)
    let start = if query.branches.iter().any(|b| b.yields_values()) {
        crate::syntax::parser::PipeMode::Value
    } else {
        crate::syntax::parser::PipeMode::Nav
    };
    let mid = query.pipeline[..at]
        .iter()
        .fold(start, |m, c| crate::syntax::parser::command_mode_out(c, m));
    caps = apply_commands(
        &query.pipeline[..at],
        start,
        0,
        top,
        caps,
        adapter,
        &trace,
        outer,
    );
    if !query.correlations.is_empty() {
        let read = witnesses_read(&query.pipeline[at..], &on_preds, &marks);
        caps = correlate_gate(
            adapter, caps, &trace, first_new, &on_preds, &marks, outer, &read,
        );
    }
    caps = apply_commands(
        &query.pipeline[at..],
        mid,
        at,
        top,
        caps,
        adapter,
        &trace,
        outer,
    );
    (caps, pipeline_projected(query))
}

/// Per joined expression of a chain: whether its witness is read
/// after it binds — `$$k` in the commands that follow the join, or
/// in the ON of a later entry (whose own binding then depends on
/// it). A join that only filters reads none, and the bare test of
/// the slot (`[$$k]`, `[!$$k]`, alone or under `&&`, `||`, `!`) is
/// the join filtering: it asks whether a witness was bound, the
/// anti-join's question, and its answer is the same whichever
/// candidate was (lang's finding on the candidate, 2026-11-11). A
/// property of the slot tested for null is a read. A witness marked
/// under a name is read by that name too (`$$.al`), and by any
/// read of the node side by ordinal or whole.
fn witnesses_read(
    tail: &[Command],
    on_preds: &[Vec<PredExpr>],
    marks: &[Vec<Option<String>>],
) -> Vec<WitnessRead> {
    struct Reads<'a>(Vec<WitnessRead>, &'a [Vec<Option<String>>]);
    impl Reads<'_> {
        /// A read of the mark `name`: of the joined expression that
        /// marks its witness under it.
        fn named(&mut self, name: &str) {
            for (slot, names) in self.0.iter_mut().zip(self.1) {
                if *slot == WitnessRead::No && names.iter().any(|n| n.as_deref() == Some(name)) {
                    *slot = WitnessRead::Mark;
                }
            }
        }
        /// A read of the node side by ordinal or whole (`$$.2`,
        /// `@@.`, `%%.`, `((@))`): of every witness that is marked.
        fn any(&mut self) {
            for (slot, names) in self.0.iter_mut().zip(self.1) {
                if *slot == WitnessRead::No && !names.is_empty() {
                    *slot = WitnessRead::Mark;
                }
            }
        }
    }
    impl crate::syntax::ast::visit::Visitor for Reads<'_> {
        fn pred(&mut self, e: &PredExpr) {
            match e {
                PredExpr::Truthy(Operand::Ctx {
                    index: Some(_),
                    steps,
                    projection: None,
                }) if steps.is_empty() => return,
                // the same question asked of the mark: `[$$.al]`,
                // `[!$$.al]`
                PredExpr::Truthy(Operand::Rel {
                    anchor: Anchor::Mark(_),
                    steps,
                    projection: None,
                }) if steps.is_empty() => return,
                _ => {}
            }
            crate::syntax::ast::visit::walk_pred(self, e);
        }
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Ctx { index: Some(k), .. } => {
                    if let Some(slot) = k.checked_sub(1).and_then(|i| self.0.get_mut(i)) {
                        *slot = WitnessRead::Slot;
                    }
                }
                Operand::Recall(RegRef::Named(name)) => self.named(name),
                Operand::Recall(
                    RegRef::NodeWhole | RegRef::NodeRecord | RegRef::NodeFullRecord,
                ) => self.any(),
                _ => {}
            }
            crate::syntax::ast::visit::walk_operand(self, o);
        }
        fn anchor(&mut self, a: &Anchor) {
            match a {
                Anchor::Mark(name) | Anchor::MarksNamed(name) => self.named(name),
                Anchor::MarkIndex(_) | Anchor::MarkTop | Anchor::MarkBack(_) | Anchor::MarksAll => {
                    self.any()
                }
                _ => {}
            }
            crate::syntax::ast::visit::walk_anchor(self, a);
        }
    }
    use crate::syntax::ast::visit::Visitor;
    let mut v = Reads(vec![WitnessRead::No; on_preds.len()], marks);
    for command in tail {
        v.command(command);
    }
    for on in on_preds {
        for e in on {
            v.pred(e);
        }
    }
    v.0
}

/// How the query reads a joined expression's witness after it
/// binds: not at all, by its number (`$$k`), or as the mark the
/// expression marks it under (`$$.al`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WitnessRead {
    No,
    Slot,
    Mark,
}

/// The register with a joined expression's witness marked under its
/// names: what the conditions joined after it read, and what the
/// thread carries once the join has bound.
fn with_marks(
    adapter: &impl AstAdapter,
    register: &mut Vec<Reg>,
    witness: Option<NodeId>,
    names: &[Option<String>],
) {
    // no witness, no mark (`<=>?`): the name then reads as any name
    // the thread never pushed
    if let Some(node) = witness {
        for name in names {
            register.push(crate::graph::navigate::mark_reg(
                adapter,
                node,
                name.clone(),
            ));
        }
    }
}

/// Split a joined expression into its plain navigation and its ON
/// clause: the final-step predicates that mention `$*k` or `$$…`
/// are lifted out, to be evaluated per driving thread by
/// [`correlate_gate`]; everything else materializes once.
pub(crate) fn split_on(entry: &Query) -> (Query, Vec<PredExpr>) {
    let mut nav = entry.clone();
    let mut on = Vec::new();
    for b in &mut nav.branches {
        // the final step, the expression's marks after it aside
        let last = b.final_elem();
        if let Some(PathElem::Step(s)) = last.map(|j| &mut b.steps[j]) {
            s.predicates.retain_mut(|p| match p {
                Predicate::Expr(e)
                    if crate::syntax::parser::max_ctx_pred_expr(e) > 0
                        || crate::syntax::parser::pred_mentions_outer(e) =>
                {
                    on.push(e.clone());
                    false
                }
                _ => true,
            });
        }
    }
    (nav, on)
}

/// The join gate: for each driving thread, search the joined
/// contexts for the tuples satisfying every ON clause — entry `i`'s
/// predicates evaluated against entry `i`'s candidate node, with
/// the driver reachable as `$$…` and earlier entries as `$*k`. A
/// key comparison with a null on either side does not hold
/// (ruling 2026-11-10, `eval_join_condition`).
///
/// A plain entry (`<=>`) keeps the first of its candidates under
/// which the rest of the chain binds, in document order: one
/// witness, the driver's cardinality unchanged. A starred entry
/// (`<=>*`, ruling 2026-11-11) keeps every such candidate, and the
/// thread forks into one thread per tuple, entry by entry in each
/// context's order: the SQL JOIN. An outer entry (`<=>?`, `<=>*?`)
/// offers a null binding where it has no candidate, its own ON
/// vacuous under it. A thread no tuple admits is dropped.
///
/// `read` says, per entry, whether the query reads its witness
/// after the join: a plain entry that binds the first of several
/// candidates for some driver is then told ([`SEVERAL_WITNESSES`]),
/// the answer depending on which one was bound.
///
/// [`SEVERAL_WITNESSES`]: crate::diagnostic::SEVERAL_WITNESSES
pub(crate) fn correlate_gate(
    adapter: &impl AstAdapter,
    caps: Vec<GraphThread>,
    trace: &Trace,
    first_new: usize,
    on_preds: &[Vec<PredExpr>],
    marks: &[Vec<Option<String>>],
    outer: Option<&Scope<'_, GraphExt>>,
    read: &[WitnessRead],
) -> Vec<GraphThread> {
    // per entry: the drivers for which a plain `<=>` chose among
    // several candidates
    let mut chosen = vec![0usize; on_preds.len()];
    // per entry: the pairs a `!=` on a null key left out
    let mut null_keys = vec![NullKeyed::default(); on_preds.len()];
    let mut out = Vec::with_capacity(caps.len());
    // the drivers are the context's threads: its count goes with
    // their ordinals (`$NTHREADS`, `$nthreads` in the condition)
    let among = crate::pipeline::Count::of_context(caps.len());
    for (k, c) in caps.into_iter().enumerate() {
        let tuples = {
            // The driver's state as the ON clause sees it: its
            // marks and arrivals, borrowed, under no witness (that
            // is what is being found): the empty witness in the
            // slot hides the driver's own bindings.
            let driver = Scope {
                whole: false,
                prov: Some(&c.prov),
                register: &c.register,
                members: c.members_in(None),
                topic: c.topic.as_ref(),
                // a join condition reads the driver's ordinal
                // (ruling 2026-11-23): `$THREAD` at the top of the
                // query, and inside a subcontext the entering
                // thread's, the driver's own number being `$thread`
                group_ordinal: Some(k + 1),
                thread_ordinal: match outer {
                    Some(by) => by.thread_ordinal,
                    None => Some(k + 1),
                },
                thread_count: crate::pipeline::KeptCount::of(outer.is_none().then_some(among)),
                group_count: crate::pipeline::KeptCount::of(Some(among)),
                local_ordinal: None,
                seat: None,
                captured: c.captured.as_ref(),
                peers: None,
                outer,
                driver: None,
                ext: &c.ext,
                view: c.ext.view(),
                crossing: None,
                walk: None,
                witness: Some(&[]),
            };
            // Base contexts (an enclosing trace) stay unbound —
            // the placement rules keep ON clauses from
            // referencing them.
            let mut bound: Vec<Option<NodeId>> = vec![None; first_new];
            let mut tuples = Vec::new();
            bind_entries(
                adapter,
                &driver,
                on_preds,
                marks,
                trace,
                first_new,
                &mut bound,
                &mut tuples,
                &mut null_keys,
            );
            // a second candidate under a plain entry whose witness
            // the query reads: looked for only then, and only as
            // far as the first one found
            if let Some(first) = tuples.first() {
                for (i, on) in on_preds.iter().enumerate() {
                    let ctx_idx = first_new + i;
                    if read.get(i).copied().unwrap_or(WitnessRead::No) == WitnessRead::No
                        || trace.every.get(ctx_idx).copied().unwrap_or(false)
                    {
                        continue;
                    }
                    let Some(kept) = first[ctx_idx] else { continue };
                    let before = &first[..ctx_idx];
                    // the condition reads the expressions joined
                    // before it under their marks
                    let mut marked = Vec::new();
                    if marks[..i].iter().any(|m| !m.is_empty()) {
                        marked = driver.register.to_vec();
                        for (j, names) in marks[..i].iter().enumerate() {
                            with_marks(adapter, &mut marked, first[first_new + j], names);
                        }
                    }
                    let driver = if marked.is_empty() {
                        driver
                    } else {
                        Scope {
                            register: &marked,
                            ..driver
                        }
                    };
                    let another = join_candidates(adapter, &driver, on, trace, ctx_idx, before)
                        .into_iter()
                        .filter(|cand| *cand != kept)
                        .any(|cand| {
                            let mut probe = before.to_vec();
                            probe.push(Some(cand));
                            let scope = candidate_scope(&driver);
                            // (a look for a second witness: what it
                            // meets of a null key is not counted)
                            let nulls = NullKeys::default();
                            crate::stdlib::compare::untold(|| {
                                on.iter().all(|e| {
                                    eval_join_condition_at(
                                        adapter, cand, e, trace, &probe, scope, &nulls,
                                    )
                                })
                            })
                        });
                    if another {
                        chosen[i] += 1;
                    }
                }
            }
            tuples
        };
        let Some(first) = tuples.first() else {
            continue;
        };
        trace
            .witnesses
            .borrow_mut()
            .entry(c.ext.node.0)
            .or_insert_with(|| first.clone());
        let last = tuples.len() - 1;
        let mut c = Some(c);
        for (n, tuple) in tuples.into_iter().enumerate() {
            // the last tuple takes the thread itself
            let mut thread = if n == last {
                c.take().expect("one capsa per tuple")
            } else {
                c.as_ref().expect("one capsa per tuple").clone()
            };
            // each witness under its expression's marks, after the
            // marks the driver made before the join, the joined
            // expressions in their order
            for (i, names) in marks.iter().enumerate() {
                with_marks(adapter, &mut thread.register, tuple[first_new + i], names);
            }
            thread.ext.bindings = tuple;
            out.push(thread);
        }
    }
    for (i, n) in chosen.into_iter().enumerate() {
        if n > 0 {
            // the witness as the query reads it: by its number, or
            // by the mark it stands under
            let named = marks[i].iter().flatten().next();
            let witness = match (read.get(i), named) {
                (Some(WitnessRead::Mark), Some(name)) => {
                    format!("$$.{}", crate::syntax::ast::display_name(name))
                }
                _ => format!("$${}", i + 1),
            };
            crate::value::ambient::record_warning_once(
                crate::diagnostic::SEVERAL_WITNESSES,
                &witness,
                format!(
                    "'<=>' bound the first of several candidates for {n} driver{}, and the \
                     query reads the witness ({witness}): the answer depends on the joined \
                     expression's order; '<=>*' binds every candidate",
                    if n == 1 { "" } else { "s" },
                ),
            );
        }
    }
    // A `!=` on a null key (spec: Null keys; the user's ruling of
    // 2026-11-28): the rule stands and the answer with it, and the
    // entry is told, once, with the pairs it left out and the two
    // ways to ask for them.
    for (i, told) in null_keys.iter().enumerate() {
        let Some(first) = told.first else { continue };
        let ctx_idx = first_new + i;
        let form = format!(
            "<=>{}{}",
            if trace.every.get(ctx_idx).copied().unwrap_or(false) {
                "*"
            } else {
                ""
            },
            if trace.outer.get(ctx_idx).copied().unwrap_or(false) {
                "?"
            } else {
                ""
            },
        );
        // the entry as the query names it: by the mark it stands
        // under, or by its number
        let witness = match marks[i].iter().flatten().next() {
            Some(name) => format!("$$.{}", crate::syntax::ast::display_name(name)),
            None => format!("$${}", i + 1),
        };
        let (own, theirs, op, own_first) = plain_key_pair(first)
            .unwrap_or_else(|| ("::p".to_string(), "::p".to_string(), "!=", true));
        // the same test after the correlation, its sides in the
        // order they were written
        let after = if own_first {
            format!("{witness}{own} {op} {theirs}")
        } else {
            format!("{theirs} {op} {witness}{own}")
        };
        let n = told.pairs;
        crate::value::ambient::record_warning_once(
            crate::diagnostic::NULL_KEY,
            &witness,
            format!(
                "'{form}' left out {n} pair{} because '{}' was unknown, a side holding no \
                 value: test after the correlation ('@| [{after}]'), or add a test of \
                 presence to the condition ('|| {own} = null' for the candidate, '|| \
                 $$0{theirs} = null' for the driver)",
                if n == 1 { "" } else { "s" },
                crate::syntax::unparse::pred_expr(first),
            ),
        );
    }
    out
}

/// The scope a join's candidate is judged in: the driver's register,
/// topic, captures and names and its numbers, the driver itself as
/// `_`, standing where the driver stands. Written once: it was three
/// literals, and each new field of a scope was added to each by hand.
fn candidate_scope<'a>(driver: &'a Scope<'a, GraphExt>) -> Scope<'a, GraphExt> {
    Scope {
        prov: None,
        register: driver.register,
        topic: driver.topic,
        captured: driver.captured,
        driver: Some(driver),
        group_ordinal: driver.group_ordinal,
        thread_ordinal: driver.thread_ordinal,
        thread_count: driver.thread_count,
        group_count: driver.group_count,
        outer: driver.outer,
        ..Scope::at(driver.ext)
    }
}

/// The candidates of joined context `ctx_idx` worth testing for
/// one driver. Where the ON holds an equality between a property of
/// the candidate and a value of the driver or of an expression
/// joined before (`::id = $$0::author_id`, `::id = $$.t::album_id`,
/// `::id = $$1::artist_id`),
/// the context is indexed once by that property's equality key and
/// only the nodes under the driver's key are returned — with the
/// nodes whose value has no key, which must be tested every time —
/// in the context's own order, so the first witness is the one the
/// full scan would find. Every candidate is still tested against
/// the whole ON. Without such an equality, or when the driver's
/// value has no key, the whole context is returned: the nested
/// loop, as before.
pub(crate) fn join_candidates(
    adapter: &impl AstAdapter,
    driver: &Scope<'_, GraphExt>,
    on: &[PredExpr],
    trace: &Trace,
    ctx_idx: usize,
    bound: &[Option<NodeId>],
) -> Vec<NodeId> {
    let context = &trace.contexts[ctx_idx];
    // A top-level conjunct `::p = <driver value>`, either way round.
    fn equality<'a>(e: &'a PredExpr) -> Option<(&'a str, &'a Operand, &'a Operand)> {
        match e {
            PredExpr::And(a, b) => equality(a).or_else(|| equality(b)),
            PredExpr::Compare(l, CmpOp::Eq, r) => {
                let own = |o: &'a Operand| match o {
                    Operand::Rel {
                        steps,
                        projection: Some(Projection::Property(Some(p))),
                        anchor: Anchor::Current,
                    } if steps.is_empty() => Some(p.as_str()),
                    _ => None,
                };
                // the other side reads the driver or an expression
                // joined before, never the candidate: `$$0::k`, a
                // mark of the thread (`$$.t::k`, `$$.2::k`: the
                // driver's, or an earlier joined expression's), an
                // earlier witness by its number (`$$1::k`)
                let across = |o: &Operand| match o {
                    Operand::Driver(_) => true,
                    Operand::Rel {
                        steps,
                        anchor:
                            Anchor::Mark(_)
                            | Anchor::MarkIndex(_)
                            | Anchor::MarkTop
                            | Anchor::MarkBack(_),
                        ..
                    } => steps.is_empty(),
                    Operand::Ctx {
                        index: Some(k),
                        steps,
                        ..
                    } => *k > 0 && steps.is_empty(),
                    _ => false,
                };
                match (own(l), across(r), own(r), across(l)) {
                    (Some(p), true, _, _) => Some((p, l, r)),
                    (_, _, Some(p), true) => Some((p, r, l)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    let Some((prop, own_side, driver_side)) = on.iter().find_map(equality) else {
        return context.clone();
    };
    let scope = candidate_scope(driver);
    let at = driver.view.node.unwrap_or_else(|| adapter.root());
    // A null key matches nothing (ruling 2026-11-10): the equality
    // is a conjunct of the condition, so a driver with no key has no
    // candidate here (an outer entry then takes its null binding).
    let wanted: Vec<Value> = eval_operand_at(adapter, at, driver_side, trace, bound, scope)
        .into_iter()
        .filter(|v| !matches!(v, Value::Null))
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let keys: Option<Vec<String>> = wanted.iter().map(Value::equality_key).collect();
    let Some(keys) = keys else {
        return context.clone();
    };
    let memo_key = (ctx_idx, prop.to_string());
    let known = trace.join_keys.borrow().get(&memo_key).cloned();
    let index = match known {
        Some(ix) => ix,
        None => {
            let mut keyed: HashMap<String, Vec<usize>> = HashMap::new();
            let mut unkeyed = Vec::new();
            for (pos, &cand) in context.iter().enumerate() {
                let values = eval_operand_at(
                    adapter,
                    cand,
                    own_side,
                    trace,
                    &[],
                    Scope::at(&GraphExt::continuing(cand)),
                );
                let ks: Option<Vec<String>> = values.iter().map(Value::equality_key).collect();
                match ks {
                    Some(ks) => {
                        for k in ks {
                            let at = keyed.entry(k).or_default();
                            if at.last() != Some(&pos) {
                                at.push(pos);
                            }
                        }
                    }
                    None => unkeyed.push(pos),
                }
            }
            let ix = std::rc::Rc::new(ValueKeys { keyed, unkeyed });
            trace.join_keys.borrow_mut().insert(memo_key, ix.clone());
            ix
        }
    };
    let mut at: Vec<usize> = index.unkeyed.clone();
    for k in keys {
        if let Some(hits) = index.keyed.get(&k) {
            at.extend(hits);
        }
    }
    at.sort_unstable();
    at.dedup();
    at.into_iter().map(|pos| context[pos]).collect()
}

/// Depth-first search over the joined contexts, one entry at a
/// time. `bound` holds the partial tuple; entry `i` binds context
/// `first_new + i`. Every complete tuple the search keeps is pushed
/// onto `tuples`: under a plain entry the first candidate that
/// leads to one ends that entry's search, under a starred entry
/// (`<=>*`) every candidate is followed. Answers whether a tuple
/// was kept below this point.
///
/// `null_keys` counts, per entry, the pairs judged here that a `!=`
/// on a null key left out ([`NullKeyed`]).
pub(crate) fn bind_entries<'a>(
    adapter: &impl AstAdapter,
    driver: &Scope<'_, GraphExt>,
    on_preds: &'a [Vec<PredExpr>],
    marks: &[Vec<Option<String>>],
    trace: &Trace,
    first_new: usize,
    bound: &mut Vec<Option<NodeId>>,
    tuples: &mut Vec<Vec<Option<NodeId>>>,
    null_keys: &mut [NullKeyed<'a>],
) -> bool {
    let i = bound.len() - first_new;
    if i == on_preds.len() {
        tuples.push(bound.clone());
        return true;
    }
    let ctx_idx = bound.len();
    let every = trace.every.get(ctx_idx).copied().unwrap_or(false);
    let candidates: Vec<NodeId> =
        join_candidates(adapter, driver, &on_preds[i], trace, ctx_idx, bound);
    let mut found = false;
    for cand in candidates {
        bound.push(Some(cand));
        // One thread, two nodes: the condition reads the driver's
        // register, marks and captures with the candidate as the
        // current node; `_` is the driver.
        let scope = candidate_scope(driver);
        let nulls = NullKeys::default();
        let admitted = on_preds[i]
            .iter()
            .all(|e| eval_join_condition_at(adapter, cand, e, trace, bound, scope, &nulls));
        // A pair the condition left out, a `!=` in it unknown for a
        // side with no value (spec: Null keys): judged once more
        // with that comparison read as it is anywhere else, and
        // counted where that reading admits it. Only such a pair is
        // read twice.
        if !admitted {
            if let Some(first) = nulls.met.get() {
                let ordinary = NullKeys {
                    ordinary: true,
                    ..NullKeys::default()
                };
                // (a second reading: what else it meets was told)
                if crate::stdlib::compare::untold(|| {
                    on_preds[i].iter().all(|e| {
                        eval_join_condition_at(adapter, cand, e, trace, bound, scope, &ordinary)
                    })
                }) {
                    null_keys[i].pairs += 1;
                    null_keys[i].first.get_or_insert(first);
                }
            }
        }
        let ok = admitted
            && if marks[i].is_empty() {
                bind_entries(
                    adapter, driver, on_preds, marks, trace, first_new, bound, tuples, null_keys,
                )
            } else {
                // the candidate under its marks, for the conditions
                // joined after it (`[::id = $$.al::artist_id]`)
                let mut register = driver.register.to_vec();
                with_marks(adapter, &mut register, Some(cand), &marks[i]);
                let marked = Scope {
                    whole: false,
                    register: &register,
                    ..*driver
                };
                bind_entries(
                    adapter, &marked, on_preds, marks, trace, first_new, bound, tuples, null_keys,
                )
            };
        bound.pop();
        if ok {
            found = true;
            if !every {
                return true;
            }
        }
    }
    if !found && trace.outer.get(ctx_idx).copied().unwrap_or(false) {
        bound.push(None);
        found = bind_entries(
            adapter, driver, on_preds, marks, trace, first_new, bound, tuples, null_keys,
        );
        bound.pop();
    }
    found
}

/// The pairs one entry's condition left out because a `!=` in it was
/// unknown for a side with no value, among the pairs the search
/// judged (`NULL_KEY`): how many, and the first such comparison, as
/// the message prints it. A search that has its witness judges no
/// more, so a plain entry counts nothing after it.
#[derive(Default, Clone, Copy)]
pub(crate) struct NullKeyed<'a> {
    pairs: usize,
    first: Option<&'a PredExpr>,
}

/// A negative comparison of a key, or a negated equality, as its
/// remedies spell it: the candidate's own read (`::owner`), what is
/// read of the driver (`::owner` of `$$0::owner`), the operator of
/// the test after the correlation, and whether the candidate's read
/// stands first; where the comparison is that plain pair, either
/// way round. Any other shape is answered by the general form, the
/// property written `p`.
fn plain_key_pair(e: &PredExpr) -> Option<(String, String, &'static str, bool)> {
    // `!(a = b)`: the equality inside, a parenthesis apart
    fn inner(e: &PredExpr) -> &PredExpr {
        match e {
            PredExpr::Not(a) => inner(a),
            PredExpr::Truthy(Operand::Group(a)) => inner(a),
            other => other,
        }
    }
    let PredExpr::Compare(l, op, r) = inner(e) else {
        return None;
    };
    let op = match op {
        // (an equality is here only negated)
        CmpOp::Ne
        | CmpOp::NotMatch
        | CmpOp::NotContains
        | CmpOp::NotLt
        | CmpOp::NotLe
        | CmpOp::NotGt
        | CmpOp::NotGe
        | CmpOp::NotWithin
        | CmpOp::NotEncloses
        | CmpOp::NotMeets => op.symbol(),
        // (a positive test is here only negated: the test after the
        // correlation is written with the operator that holds where
        // it does not, `!=` for an equality, `!<` for `<`)
        positive => positive.negative().symbol(),
    };
    // `::p`, read of the node the operand stands on
    fn read(o: &Operand) -> Option<String> {
        match o {
            Operand::Rel {
                steps,
                projection: Some(Projection::Property(Some(_))),
                anchor: Anchor::Current,
            } if steps.is_empty() => Some(crate::syntax::unparse::operand(o)),
            _ => None,
        }
    }
    let of_driver = |o: &Operand| match o {
        Operand::Driver(inner) => read(inner),
        _ => None,
    };
    match (read(l), of_driver(r), read(r), of_driver(l)) {
        (Some(own), Some(theirs), _, _) => Some((own, theirs, op, true)),
        (_, _, Some(own), Some(theirs)) => Some((own, theirs, op, false)),
        _ => None,
    }
}

/// Navigate every branch from `start`, projecting where asked, and
/// union the resulting threads (deduped by node).
pub(crate) fn union_branches(
    branches: &[Branch],
    adapter: &impl AstAdapter,
    start: NodeId,
    trace: &Trace,
    outer: Option<&Scope<'_, GraphExt>>,
    node_level: bool,
) -> Vec<GraphThread> {
    let mut caps = Vec::new();
    for branch in branches {
        // the threads of this branch, before they join the union
        let mut own: Vec<GraphThread> = Vec::new();
        // A root-anchored branch (`^` / `()`) navigates from the
        // root — the same node at the top level, the reach-back
        // from inside a subcontext. The mark anchors navigate
        // from the invoking thread's marked node(s) — the plural
        // forms fork one navigation per pocket; the invoker's
        // register (references included) also seeds the navigation,
        // so nested predicates and deeper anchors keep seeing them.
        // A subcontext forks the thread it serves, as a step does: the same
        // register and captures ride in; the node is new.
        let top = GraphExt::continuing(start);
        let seed_register: &[Reg] = outer.map(|s| s.register).unwrap_or(&[]);
        // The scope an id anchor's expression evaluates in: the
        // invoker's, at the top level none.
        let anchor_scope = Scope {
            register: seed_register,
            ..outer.copied().unwrap_or(Scope::at(&top))
        };
        for from in anchor_nodes(adapter, &branch.anchor, start, trace, &[], anchor_scope) {
            for (ext, register) in navigate_paths(
                &branch.steps,
                adapter,
                from,
                trace,
                outer,
                &[],
                seed_register,
                node_level && branch.projection.is_none(),
                None,
                // The walk numbers the threads that take its steps
                // (ruling 2026-11-23): on the main path the number
                // is `$THREAD`; on a subcontext's own path it is
                // `$thread`, and `$THREAD` the entering thread's.
                crate::graph::steps::StepOrdinals::Own,
            ) {
                let walked = crate::pipeline::with_run(|s| s.walk_captures.get(&ext.node).cloned());
                let topic = branch
                    .projection
                    .as_ref()
                    .map(|p| project(adapter, ext.node, p));
                // The branch's own projection is a level of the
                // lineage after its last step (spec: threads, "a
                // glued projection a level of its own"), at the head
                // as after a pipe. A navigation command recorded it;
                // the head's path did not, and `/books/*::title @|
                // threads` drew no `::title` level and an empty
                // topic at its leaves (lang's finding of 2026-11-28).
                // Only where a lineage is kept: the level's text was
                // written out for every thread of every run, a
                // string made and dropped a row, and a push with a
                // body (`.s(::status)`) is a branch a thread (the
                // release candidate's timings, 2026-11-30).
                let trail = match &branch.projection {
                    Some(p) if crate::graph::threads::recording() => crate::graph::threads::step(
                        &ext.trail,
                        &crate::syntax::unparse::projection(p),
                        false,
                        Some(ext.node),
                        topic.as_ref(),
                    ),
                    _ => ext.trail.clone(),
                };
                own.push(GraphThread {
                    prov: if branch.projection.is_some() {
                        Prov::read(
                            ext.node.into(),
                            command_now(),
                            crate::pipeline::field_read(branch.projection.as_ref()),
                        )
                    } else {
                        Prov::default()
                    },
                    register,
                    topic,
                    members: crate::thread::Members::None,
                    captured: match &walked {
                        Some(walked) => Some(std::sync::Arc::new(walked.clone())),
                        None => outer.and_then(|s| s.captured.cloned()),
                    },
                    ext: GraphExt {
                        bindings: trace
                            .witnesses
                            .borrow()
                            .get(&ext.node.0)
                            .cloned()
                            .unwrap_or_default(),
                        trail,
                        ..ext
                    },
                });
            }
        }
        // `/a::head:year || /b::title` — in a union each branch's
        // closing projection takes its own chain of fields and
        // brackets: read on this branch's threads as over a pipe
        // (`| :year`, `| $_[1]`), before the union is made, so the
        // threads of another branch keep what they projected.
        // (a projector glued to a branch with no projection is read
        // on node threads, as its pipe form is after a path: AS177)
        if !branch.fields.is_empty() {
            own = apply_commands(
                &branch.fields,
                match branch.projection {
                    Some(_) => crate::syntax::parser::PipeMode::Value,
                    None => crate::syntax::parser::PipeMode::Nav,
                },
                0,
                false,
                own,
                adapter,
                trace,
                outer,
            );
        }
        caps.extend(own);
    }
    // Dedup the indistinguishable alone (spec: Expansion paths):
    // the same node reached by the same edge with the same facts
    // and the same register is one thread; another route, another
    // edge or another capsa is another thread.
    dedup_merge(caps)
}

/// The identity a thread's arrival has for the dedup: its arriving
/// link edges and the walk's facts, where a walk ended here. A tree
/// edge (child, parent, sibling) is no part of it: the tree axes
/// answer a node set, one thread per node however many contexts
/// climbed, descended or stepped sideways to it.
pub(crate) type ArrivalKey = (
    Vec<crate::graph::navigate::EdgeKey>,
    Option<(usize, Option<u64>, u64)>,
);

pub(crate) fn arrival_key(ext: &GraphExt) -> ArrivalKey {
    (
        ext.arrived
            .iter()
            .filter(|e| !matches!(e.label.as_str(), CHILD | PARENT | NEXT | PREV))
            // the edge's row keeps two rows on one leg two threads
            .map(|e| e.key())
            .collect(),
        // the round is no part of it: one sequence of edges is one
        // walk however a nested group divides it into repetitions
        // (until 0.73 the round was the step count, and stood here
        // beside it)
        ext.walk.as_ref().map(|w| {
            (
                w.steps_taken,
                w.total.as_ref().map(|(v, ..)| v.to_bits()),
                w.trail,
            )
        }),
    )
}

/// Dedup threads by (node, arrival, register), first-seen order,
/// merging a dropped duplicate's origins into the survivor: the
/// same value reached the same way was read there too.
pub(crate) fn dedup_merge(caps: Vec<GraphThread>) -> Vec<GraphThread> {
    // one thread has nothing to be folded with. (A push with a body
    // runs its body once a thread, and each run made the table, the
    // thread's key, its register's key and a copy of its bindings
    // for the one thread it answered: the release candidate's
    // timings, 2026-11-30.)
    if caps.len() < 2 {
        return caps;
    }
    let mut kept: Vec<GraphThread> = Vec::new();
    // threads at one node, by arrival and register; among them, one
    // per topic — a union's node and the value another branch reads
    // at that node (`/b/1 || /b/*::title`) are two answers
    // (and by witness: the threads of a starred correlation stand on
    // one node and differ by the tuple they bound, ruling 2026-11-11)
    #[allow(clippy::type_complexity)]
    let mut index: HashMap<(NodeId, ArrivalKey, RegKey, Vec<Option<NodeId>>), Vec<usize>> =
        HashMap::new();
    for c in caps {
        let key = (
            c.ext.node,
            arrival_key(&c.ext),
            reg_key(&c.register),
            c.ext.bindings.clone(),
        );
        let slots = index.entry(key).or_default();
        match slots.iter().find(|&&i| kept[i].topic == c.topic) {
            Some(&i) => {
                merge_prov(&mut kept[i], &c);
                crate::graph::threads::merge_into(&mut kept[i].ext.trail, c.ext.trail.clone());
            }
            None => {
                slots.push(kept.len());
                kept.push(c);
            }
        }
    }
    kept
}

/// Fold `other`'s origins (topic and regulae) into `into`.
pub(crate) fn merge_prov(into: &mut GraphThread, other: &GraphThread) {
    into.prov.origins.union(&other.prov.origins);
    for (a, b) in into.register.iter_mut().zip(&other.register) {
        a.prov.origins.union(&b.prov.origins);
    }
}

/// A correlation trace: the node contexts of prior `<=>` expressions,
/// available to predicates as `$*1`, `$*2`, … — plus the witness
/// map: for each node a correlation predicate admitted, the tuple
/// of bound nodes that satisfied it (the *witness*), which the
/// pipeline's `$*k` operands read back.
#[derive(Default)]
pub(crate) struct Correlation {
    /// Per-context outer flags (`<=>?`): an outer context may bind
    /// null when no real tuple admits a row.
    pub(crate) outer: Vec<bool>,
    /// Per-context every flags (`<=>*`): every satisfying node of
    /// the context binds, one thread each.
    pub(crate) every: Vec<bool>,
    pub(crate) contexts: Vec<Vec<NodeId>>,
    pub(crate) witnesses: std::cell::RefCell<std::collections::HashMap<u64, Vec<Option<NodeId>>>>,
    /// Per joined context and property: the context's nodes by the
    /// equality key of that property — the hash side of a join
    /// whose ON holds `::p = _::q`, built on first use.
    pub(crate) join_keys:
        std::cell::RefCell<std::collections::HashMap<(usize, String), std::rc::Rc<ValueKeys>>>,
}

pub(crate) type Trace = Correlation;
