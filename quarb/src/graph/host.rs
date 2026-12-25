//! The graph as the pipeline's host: every adapter is one. The
//! pipeline asks for what it needs of a node through a thread's
//! attachment and never names the node; this is where the question
//! meets the adapter and the graph's own evaluation.
use super::*;
use crate::value::Table;

/// A bare projection read in a subcontext fed its context as a whole
/// ([`Scope::whole`]; ruling 2026-11-20): the list of the members'
/// properties, one item a member in the context's order, as
/// `@@_::prop` answers it, with the members' origins. `None` for
/// anything else: a path with steps (it starts from every member's
/// node, [`operand_from`]), another anchor, a scope that is a
/// thread's own. Until 0.73 such a read answered the first member's
/// property alone, with no word: `/row @| (::Fare | sum)` was the
/// first row's fare.
///
/// A member that stands on no node has none to read: its item is
/// null, and the read is told as the thread's own is there
/// ([`told_off_node`]), after a reduction and after an expression
/// head (the user's ruling of 2026-11-25 on a reduced thread, "bare
/// ::name - null", and of 2026-12-23, IM16, on its line). The root
/// was read in its place, the attachment's placeholder: `/books/*
/// @| count @| %(t = ::title)` answered the root's own title, `t =
/// @("Epics")`, where `@| count | %(t = ::title)` is null and told.
fn whole_projection<A: ArborAdapter>(
    adapter: &A,
    steps: &[PathElem],
    anchor: &Anchor,
    projection: Option<&Projection>,
    scope: &Scope<'_, GraphExt>,
) -> Option<(Value, Prov)> {
    let p = projection?;
    if !scope.whole || !steps.is_empty() || !matches!(anchor, Anchor::Current) {
        return None;
    }
    let mut provs = Vec::with_capacity(scope.members.len());
    let field = field_read(Some(p));
    let items: Vec<Value> = scope
        .members
        .iter()
        .map(|m| {
            if m.ext.unplaced {
                told_off_node(&m.ext, Some(p));
                provs.push(Prov::default());
                return Value::Null;
            }
            let n = m.ext.node;
            note_read(n.into(), field);
            provs.push(Prov::read(n.into(), command_now(), field));
            project(adapter, n, p)
        })
        .collect();
    Some((Value::list(items), Prov::list(provs)))
}

/// Whether a read from where the thread stands has no node to read:
/// the thread's own node where it has no place, and anything at all
/// from a neighbour that is not there.
///
/// A reduction's result is a value and has no place (spec:
/// Aggregation pipe; the user's ruling of 2026-11-25, "bare ::name -
/// null"): a read of the thread's node, `::name` with no path before
/// it, is null, as `:name` and `$$_::name` are. It read the root's
/// property in silence. A path with steps is another matter, and
/// goes on from the root as the spec says. An absent neighbour (a
/// windowed push's body at the context's edge) has no root to go on
/// from either.
fn reads_no_node(ext: &GraphExt, steps: &[PathElem], anchor: &Anchor) -> bool {
    matches!(anchor, Anchor::Current) && (ext.absent || (ext.unplaced && steps.is_empty()))
}

/// Whether the path opens with an arrow step from where the thread
/// stands, in a run that has no source, and the thread stands on no
/// node: the step matches nothing there, as on any thread that
/// stands on none.
fn arrow_from_no_node(ext: &GraphExt, steps: &[PathElem], anchor: &Anchor) -> bool {
    use crate::syntax::ast::Axis;
    crate::pipeline::no_source()
        && ext.unplaced
        && matches!(anchor, Anchor::Current)
        && matches!(
            steps.first(),
            Some(PathElem::Step(s))
                if matches!(s.axis, Axis::OutLink | Axis::InLink | Axis::BothLink)
        )
}

/// What a thread that stands on no node stands after, for the line
/// of a read of its node (NOT_A_NODE): the expression head where the
/// thread is the head's and has not navigated, and a reduction
/// otherwise, a thread being left with no place by nothing else. In
/// a run that has no source the head is what every such thread
/// stands after, a reduction's among them: the query opens with an
/// expression head and reads no data, and the calculator, which is
/// the tool after the head, says the head's words of every read.
/// `None` for a thread on a node and for a neighbour that is not
/// there, whose reads are null with no word (the windowed push's
/// edge).
fn standing_off(ext: &GraphExt) -> Option<crate::value::ambient::OffNode> {
    use crate::value::ambient::OffNode;
    if !ext.unplaced || ext.absent {
        return None;
    }
    Some(if ext.head || crate::pipeline::no_source() {
        OffNode::Head
    } else {
        OffNode::Reduction
    })
}

/// NOT_A_NODE for a read that [`reads_no_node`] answered with
/// nothing: the read as written is tallied for the run's one line,
/// with what the thread stands after ([`standing_off`]). After an
/// expression head (spec: Expression Head, "a read of the thread's
/// node, a property or a core field, is null as well and is told
/// when the run ends"; the user's ruling of 2026-12-08, IM13), and
/// after a reduction, in the words it has after a head (the user's
/// ruling of 2026-12-23, IM16: "agreed, warn"). Until 0.80 a
/// reduction's thread answered in silence. An absent neighbour still
/// does. Asked only where the read has already found no node, so a
/// thread that stands on one pays nothing for it.
#[cold]
fn told_off_node(ext: &GraphExt, projection: Option<&Projection>) {
    if let Some(p) = projection
        && let Some(after) = standing_off(ext)
    {
        crate::value::ambient::read_off_node(crate::syntax::unparse::projection(p), after);
    }
}

impl<A: ArborAdapter> Host for A {
    type Ext = GraphExt;
    type Trace = Correlation;

    fn root_ext(&self) -> GraphExt {
        GraphExt::continuing(self.root())
    }
    fn unplaced_ext(&self) -> GraphExt {
        GraphExt::unplaced(self.root())
    }
    fn absent_ext(&self) -> GraphExt {
        GraphExt::absent(self.root())
    }
    fn placed(&self, ext: &GraphExt) -> bool {
        !ext.unplaced
    }
    fn at_head(&self, ext: &GraphExt) -> bool {
        ext.head
    }
    fn off_node(&self, ext: &GraphExt) -> Option<crate::value::ambient::OffNode> {
        standing_off(ext)
    }
    fn scale_of(&self, expr: &str) -> Option<(f64, String)> {
        // The run's declared units first (the model's, installed for
        // the run by `with_unit_scale`), as every single-value
        // coercion reads them; the adapter's own otherwise — so a
        // reducer's stream reads `'18 parasang'` as `convert` does.
        crate::value::ambient::unit_scale(expr).unwrap_or_else(|| self.unit_scale(expr))
    }
    fn property_of(&self, ext: &GraphExt, name: &str) -> Option<Value> {
        // the default projection is the property with the empty
        // name (the user's ruling of 2026-12-22, AT3)
        if name.is_empty() {
            return crate::graph::navigate::default_property(self, ext.node);
        }
        self.property(ext.node, name)
    }
    fn properties_of(&self, ext: &GraphExt) -> Vec<(String, Value)> {
        self.properties(ext.node)
    }
    fn property_names_of(&self, ext: &GraphExt) -> Vec<String> {
        crate::graph::navigate::record_names(self, ext.node)
    }
    fn prefetch(&self, threads: &[Thread<GraphExt>], names: &[&str]) {
        let nodes: Vec<NodeId> = threads.iter().map(|c| c.ext.node).collect();
        self.prefetch_properties(&nodes, names);
    }
    fn prov_at(&self, ext: &GraphExt) -> Prov {
        if ext.unplaced {
            return Prov::at(Position::default(), command_now());
        }
        Prov::at(ext.node.into(), command_now())
    }
    fn origin_at(&self, ext: &GraphExt) -> Origin {
        Origin::at(
            if ext.unplaced {
                Position::default()
            } else {
                (ext.node).into()
            },
            command_now(),
        )
    }
    fn quantifier_bound(&self) -> usize {
        quantifier_bound(self)
    }
    fn node_ref(&self, ext: &GraphExt) -> Option<Value> {
        (!ext.unplaced).then(|| node_ref(self, ext.node))
    }
    fn intrinsic_key(&self, ext: &GraphExt) -> NodeId {
        ArborAdapter::intrinsic(self, ext.node)
    }
    fn node_form(&self, ext: &GraphExt) -> Option<crate::syntax::expand::Form> {
        if ext.unplaced {
            return None;
        }
        self.form_of(ext.node)
    }
    fn prose_between(&self, start: &GraphExt, end: Option<&GraphExt>) -> Option<String> {
        if start.unplaced || end.is_some_and(|e| e.unplaced) {
            return None;
        }
        // the place the one edge that reached the node carries
        // (`$-::at`: a span's end where the reading holds no tokens)
        let place = |ext: &GraphExt| match ext.arrived.as_slice() {
            [edge] => match edge.property(self, "at") {
                Some(Value::Int(at)) => Some(at),
                _ => None,
            },
            _ => None,
        };
        ArborAdapter::prose_between(
            self,
            start.node,
            place(start),
            end.map(|e| e.node),
            end.and_then(place),
        )
    }
    fn witnessed(&self, ext: &GraphExt) -> bool {
        !ext.bindings.is_empty()
    }
    fn node_scalar(&self, ext: &GraphExt) -> Value {
        if ext.unplaced {
            return Value::Null;
        }
        node_scalar(self, ext.node)
    }
    fn project(&self, ext: &GraphExt, proj: &Projection) -> Value {
        if ext.unplaced {
            return Value::Null;
        }
        project(self, ext.node, proj)
    }
    fn origins_meta(&self, o: &Origins, key: &str) -> Option<Value> {
        origins_meta(self, o, key)
    }
    fn rel(
        &self,
        ext: &GraphExt,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> Vec<Value> {
        if let Some((list, _)) = whole_projection(self, steps, anchor, projection, &scope) {
            return vec![list];
        }
        // the neighbour that is not there is read as nothing (a
        // body fed no neighbours read the empty list, above), and so
        // is the node of a thread that has no place
        if reads_no_node(ext, steps, anchor) {
            told_off_node(ext, projection);
            return Vec::new();
        }
        // (the root read in a run that has no source, `^::title`)
        if let Some(p) = projection
            && crate::graph::navigate::refused_root(anchor, steps, || {
                crate::syntax::unparse::projection(p)
            })
        {
            return Vec::new();
        }
        // An arrow step where the thread stands on no node matches
        // nothing, and the run tells it when it ends (NOT_A_NODE; the
        // user's ruling AS149), naming the negation where `-:name`
        // was written. In a run that has no source it is that still,
        // where a path is refused: no walk is begun, nothing is
        // read, and the line that says what `-:` is stays.
        if arrow_from_no_node(ext, steps, anchor) {
            return Vec::new();
        }
        let nodes = rel_nodes(
            self,
            ext.node,
            steps,
            anchor,
            trace,
            witness_of(&scope),
            scope,
            false,
        );
        // (a read of a property records the property's name with the
        // coordinate: spec, Provenance of a Value)
        let field = field_read(projection);
        for &n in &nodes {
            note_read(n.into(), field);
        }
        match projection {
            Some(p) => nodes.iter().map(|&n| project(self, n, p)).collect(),
            // The node side of the register read bare (`$$.name`,
            // `$$.N`, `((@))`) and an edge's end (`$-:source`):
            // references, as `$$_` is.
            None if steps.is_empty()
                && matches!(
                    anchor,
                    Anchor::Mark(_)
                        | Anchor::MarkIndex(_)
                        | Anchor::MarkTop
                        | Anchor::MarkBack(_)
                        | Anchor::MarksAll
                        | Anchor::MarksNamed(_)
                        | Anchor::EdgeEnd(_)
                ) =>
            {
                nodes.iter().map(|&n| node_ref(self, n)).collect()
            }
            None => vec![Value::Bool(true); nodes.len()],
        }
    }
    fn rel_exists(
        &self,
        ext: &GraphExt,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> bool {
        if reads_no_node(ext, steps, anchor) {
            told_off_node(ext, projection);
            return false;
        }
        if let Some(p) = projection
            && crate::graph::navigate::refused_root(anchor, steps, || {
                crate::syntax::unparse::projection(p)
            })
        {
            return false;
        }
        if arrow_from_no_node(ext, steps, anchor) {
            return false;
        }
        // nodes alone are read: a walk expands by node (spec:
        // Expansion paths)
        let nodes = rel_nodes(
            self,
            ext.node,
            steps,
            anchor,
            trace,
            witness_of(&scope),
            scope,
            true,
        );
        for &n in &nodes {
            note(n.into());
        }
        match projection {
            // the property a path leads to is tested for presence:
            // the steps asked above, the last read asks nothing
            Some(p @ Projection::Property(Some(name))) => {
                let mut found = false;
                let holds = crate::value::ambient::with_presence(|| {
                    nodes.iter().any(|&n| {
                        let v = project(self, n, p);
                        found |= !matches!(v, Value::Null);
                        v.is_truthy()
                    })
                });
                if found {
                    crate::value::ambient::presence_found(name);
                }
                holds
            }
            Some(p) => nodes.iter().any(|&n| project(self, n, p).is_truthy()),
            None => !nodes.is_empty(),
        }
    }
    fn rel_threads(
        &self,
        ext: &GraphExt,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> Vec<(GraphExt, Option<Value>, Prov)> {
        self.rel_threads_captured(ext, steps, anchor, projection, trace, scope)
            .into_iter()
            .map(|(x, topic, prov, _)| (x, topic, prov))
            .collect()
    }
    fn rel_threads_captured(
        &self,
        ext: &GraphExt,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> Vec<(
        GraphExt,
        Option<Value>,
        Prov,
        Option<crate::pipeline::Captured>,
    )> {
        // at the head of a subcontext fed its context as a whole: one
        // thread, the list its topic, so `(::n | sum)` sums it as
        // `(:n | sum)` sums a field of the records
        if let Some((list, prov)) = whole_projection(self, steps, anchor, projection, &scope) {
            return vec![(self.restate(&scope, ext), Some(list), prov, None)];
        }
        if reads_no_node(ext, steps, anchor) {
            told_off_node(ext, projection);
            return Vec::new();
        }
        // the operand's path goes on from the thread's count of
        // steps, and each node it reaches carries its own (`$STEPS`
        // in the operand's pipe)
        let (reached, counts) = crate::pipeline::gather_operand_steps(|| {
            crate::pipeline::with_steps_base(ext.steps, || {
                rel_arrived_captured(
                    self,
                    ext.node,
                    steps,
                    anchor,
                    trace,
                    witness_of(&scope),
                    scope,
                    false,
                )
            })
        });
        reached
            .into_iter()
            .map(|(reached, captured)| {
                let n = reached.node;
                let topic = projection.map(|p| project(self, n, p));
                let mut at = GraphExt::continuing(n);
                at.steps = counts.get(&n.0).copied().or(ext.steps);
                let mut at = self.restate(&scope, &at);
                // A path that took a step arrived by its own edges,
                // and they are the thread's in the operand's pipe
                // (`(--tie | $-::scenes @| sum)`), as in a
                // subcontext's body. (The thread was given the
                // arrival of the thread the operand is written on,
                // and `$-` after the step read null.) A path of no
                // step stands where that thread stood, and keeps its
                // arrival.
                if !steps.is_empty() {
                    at.arrived = reached.arrived;
                }
                (
                    at,
                    topic,
                    Prov::read(n.into(), command_now(), field_read(projection)),
                    captured,
                )
            })
            .collect()
    }
    fn ctx(
        &self,
        ext: &GraphExt,
        index: Option<usize>,
        steps: &[PathElem],
        projection: Option<&Projection>,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> Vec<Value> {
        let bound = witness_of(&scope);
        let base = match index {
            Some(k) => bound.get(k.saturating_sub(1)).copied(),
            None => Some(Some(ext.node)),
        };
        let base = match base {
            None => return Vec::new(),
            Some(None) => return vec![Value::Null],
            Some(Some(n)) => n,
        };
        let nodes = if steps.is_empty() {
            vec![base]
        } else {
            navigate_from(
                steps,
                self,
                base,
                trace,
                nested_outer(&scope),
                bound,
                scope.register,
            )
        };
        let field = field_read(projection);
        for &n in &nodes {
            note_read(n.into(), field);
        }
        match projection {
            Some(p) => nodes.iter().map(|&n| project(self, n, p)).collect(),
            // A bound node read bare (`$$1`) is a reference.
            None if steps.is_empty() && index.is_some() => {
                nodes.iter().map(|&n| node_ref(self, n)).collect()
            }
            None => vec![Value::Bool(true); nodes.len()],
        }
    }
    fn edges(&self, scope: Scope<'_, GraphExt>, projection: Option<&Projection>) -> Vec<Value> {
        let vs: Vec<Value> = scope
            .ext
            .arrived
            .iter()
            .map(|edge| match projection {
                None | Some(Projection::Property(None)) => Value::Str(edge.label.clone()),
                Some(Projection::Property(Some(prop))) => {
                    edge.property(self, prop).unwrap_or(Value::Null)
                }
                Some(_) => Value::Null,
            })
            .collect();
        vec![Value::list(vs)]
    }
    fn edge(&self, scope: Scope<'_, GraphExt>, projection: Option<&Projection>) -> Vec<Value> {
        let Some(edge) = scope.crossing else {
            return vec![Value::Null];
        };
        let v = match projection {
            None | Some(Projection::Property(None)) => Value::Str(edge.label.clone()),
            Some(Projection::Property(Some(prop))) => {
                edge.property(self, prop).unwrap_or(Value::Null)
            }
            // the edge facts (spec: Edge facts): what the walk knows
            // of the edge, null outside a quantified group
            // `$-:label`: the edge's one label (spec: the edge model,
            // ruling 2026-11-07) — what bare `$-` answers
            Some(Projection::CoreMeta(key)) if key == "label" => Value::Str(edge.label.clone()),
            // `$-:weights`: the edge's declared weights, in the canonical
            // dimension order, crossed as the thread crossed the edge
            Some(Projection::CoreMeta(key)) if key == "weights" => {
                let mut set = edge.weights(self, scope.ext.node == edge.target);
                set.sort_by(|a, b| {
                    let base = |v: &Value| match v {
                        Value::Quantity { base, .. } => base.clone(),
                        _ => String::new(),
                    };
                    crate::value::quantity::dimension_order(&base(a), &base(b))
                });
                Value::list(set)
            }
            // the walk's facts are read by their own words since
            // 0.73 (`$iter`, `$steps`, `$total`, `@total`), and the
            // parser refuses them here
            Some(_) => Value::Null,
        };
        vec![v]
    }
    fn capsae(&self, scope: Scope<'_, GraphExt>, projection: Option<&Projection>) -> Vec<Value> {
        let Some(peers) = scope.context() else {
            return vec![Value::Null];
        };
        let Some(proj) = projection else {
            // the topics: the snapshot's list, built once
            // ([`crate::pipeline::Peers::whole`])
            return vec![peers.whole(crate::pipeline::Whole::Topics, || {
                Value::list(
                    peers
                        .caps
                        .iter()
                        .map(|p| {
                            self.note_peer(p, crate::pipeline::Whole::Topics);
                            crate::pipeline::effective_topic(p, self)
                        })
                        .collect(),
                )
            })];
        };
        // a property of every peer's node: read on each, each read the
        // evidence of its name, so it is read as often as it is asked
        let vs: Vec<Value> = peers
            .caps
            .iter()
            .map(|p| {
                // (a peer that stands on no node has none to read:
                // null, as the thread's own read is, and told as that
                // read is, after a head and after a reduction. The
                // root was read in its place: `= 1 | @@_::title`
                // answered the root's title, where `= 1 | ::title` is
                // null and told. The review of 2026-12-17, evaluation
                // W3.)
                if p.ext.unplaced {
                    told_off_node(&p.ext, Some(proj));
                    return Value::Null;
                }
                note_read(p.ext.node.into(), field_read(Some(proj)));
                project(self, p.ext.node, proj)
            })
            .collect();
        vec![Value::list(vs)]
    }
    fn positions(&self, scope: Scope<'_, GraphExt>, projection: Option<&Projection>) -> Vec<Value> {
        match projection {
            Some(_) => self.capsae(scope, projection),
            None => {
                let Some(peers) = scope.context() else {
                    return vec![Value::Null];
                };
                vec![peers.whole(crate::pipeline::Whole::Positions, || {
                    Value::list(
                        peers
                            .caps
                            .iter()
                            .map(|p| {
                                self.note_peer(p, crate::pipeline::Whole::Positions);
                                // (the plural of `$$_`: null for a
                                // peer that stands on no node, the
                                // head's thread or a reduction's.
                                // The root was named: `= 1 | @@_`
                                // answered `@(/)`. Evaluation W3.)
                                Host::node_ref(self, &p.ext).unwrap_or(Value::Null)
                            })
                            .collect(),
                    )
                })]
            }
        }
    }
    fn note_peer(&self, peer: &Thread<GraphExt>, which: crate::pipeline::Whole) {
        match which {
            // a topic's origins are the value's; a thread that never
            // projected stands at its node
            crate::pipeline::Whole::Topics if peer.topic.is_some() => note_all(&peer.prov.origins),
            _ => note(peer.ext.node.into()),
        }
    }
    fn operand_keys(
        &self,
        ext: &GraphExt,
        at: &Operand,
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> Vec<NodeId> {
        operand_nodes(self, ext.node, at, trace, witness_of(&scope), scope)
    }
    fn restate(&self, scope: &Scope<'_, GraphExt>, at: &GraphExt) -> GraphExt {
        GraphExt {
            node: at.node,
            steps: at.steps,
            bindings: scope.ext.bindings.clone(),
            arrived: scope.ext.arrived.clone(),
            unplaced: at.unplaced,
            absent: at.absent,
            head: at.head,
            walk: None,
            trail: at.trail.clone(),
            captured: None,
        }
    }
    fn graft(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<GraphExt, crate::GraftRefusal>> {
        Some(self.graft_text(text, notation)?.map(GraphExt::continuing))
    }
    fn graft_at(
        &self,
        ext: &GraphExt,
        notation: Option<&str>,
    ) -> Option<Result<GraphExt, crate::GraftRefusal>> {
        if ext.unplaced {
            return None;
        }
        Some(
            self.graft_node(ext.node, notation)?
                .map(GraphExt::continuing),
        )
    }
    fn exists_binding(
        &self,
        ext: &GraphExt,
        conds: &[&PredExpr],
        trace: &Correlation,
        scope: Scope<'_, GraphExt>,
    ) -> bool {
        // A thread with no place has no node for a witness to be
        // searched from: its conditions hold or do not, and a read
        // of its node in them is null ([`reads_no_node`]). (The
        // search began at the root its attachment keeps as a
        // placeholder, and `@| count | [::title]` held where the
        // root had a title.)
        if ext.unplaced {
            return conds
                .iter()
                .all(|e| eval_pred_expr(self, ext, e, trace, scope));
        }
        let hit = exists_binding(self, ext.node, conds, trace, &mut Vec::new(), scope);
        // Judged under the bindings of a correlation, one tuple after
        // another: the subject a match kept may be that of a tuple
        // refused, and the groups are read of the thread's own.
        if !trace.contexts.is_empty() {
            crate::pipeline::forget_match_subject();
        }
        hit
    }
    fn subcontext_traced(
        &self,
        body: &Query,
        ext: &GraphExt,
        trace: &Correlation,
        outer: Option<&Scope<'_, GraphExt>>,
    ) -> (Value, Prov) {
        // the subcontext continues its thread's count of steps (`$STEPS`)
        crate::pipeline::with_steps_base(ext.steps, || {
            subcontext_traced(body, self, ext.node, trace, outer)
        })
    }
    fn navigate(
        &self,
        branch: &Branch,
        caps: Vec<Thread<GraphExt>>,
        trace: &Correlation,
        outer: Option<&Scope<'_, GraphExt>>,
        peers: Option<&Peers<GraphExt>>,
    ) -> Vec<Thread<GraphExt>> {
        let mut out = Vec::new();
        // the threads are numbered across their walks, for `$THREAD` at
        // a step: at the first step each thread's ordinal in the
        // context, after it the threads in flight in their order
        let mut before: Vec<usize> = vec![0];
        // (a run of commands handed one thread counts from its place)
        let first = crate::pipeline::ordinal_base();
        // the threads that take the path's first step are the
        // context's: their count, as its snapshot answers it
        // (`$NTHREADS` in that step's condition)
        let among = Some(match peers {
            Some(peers) => peers
                .counted()
                .map_or(crate::pipeline::Count::Handed, crate::pipeline::Count::Of),
            None => crate::pipeline::Count::of_context(caps.len()),
        });
        for (k, c) in caps.iter().enumerate() {
            // The thread's own pockets; an unset anchor yields
            // nothing, like every anchor miss. `(@)` re-seeds
            // the thread from every pocket — one fork per
            // marked node, registers and marks carried.
            let anchor_scope = c.scope_unnumbered(peers, outer);
            // (a navigation in a query that opens with an expression
            // head: no source, nothing to start from, the run refused)
            // (a command that stands on the root, `| ^`, `| ^::title`,
            // names it: no placeholder stands after a pipe)
            if crate::graph::navigate::refused_without_source(&branch.anchor, &branch.steps)
                || crate::graph::navigate::refused_root(&branch.anchor, &branch.steps, || {
                    branch
                        .projection
                        .as_ref()
                        .map(crate::syntax::unparse::projection)
                        .unwrap_or_default()
                })
            {
                return Vec::new();
            }
            for from in anchor_nodes(self, &branch.anchor, c.ext.node, trace, &[], anchor_scope) {
                // at the first step the thread's own ordinal in the
                // context, whatever its anchor answered: a thread
                // whose anchor missed is counted, and one whose
                // anchor answered twice is one thread (the count was
                // of the walks, so after a miss every thread read a
                // number too low)
                before[0] = first + k;
                // the thread's captures are in reach of the predicates
                // on its way, as its regulae are
                let _from = crate::pipeline::SteppingBase::new(c.ext.steps);
                let walked = crate::pipeline::with_enclosing_captures(c.captured.as_ref(), || {
                    navigate_paths(
                        &branch.steps,
                        self,
                        from,
                        trace,
                        outer,
                        // The thread's witness is passed with the step, so
                        // step predicates on the way read `$*k` per
                        // thread (the results carry it on, below).
                        &c.ext.bindings,
                        &c.register,
                        false,
                        c.ext.trail.clone(),
                        crate::graph::steps::StepOrdinals::Across(&mut before, among),
                    )
                });
                for (ext, register) in walked {
                    let topic = branch
                        .projection
                        .as_ref()
                        .map(|p| project(self, ext.node, p));
                    // the branch's own projection is a level of the
                    // lineage after the last step
                    let trail = match &branch.projection {
                        Some(p) if crate::graph::threads::recording() => {
                            crate::graph::threads::step(
                                &ext.trail,
                                &crate::syntax::unparse::projection(p),
                                false,
                                Some(ext.node),
                                topic.as_ref(),
                            )
                        }
                        _ => ext.trail.clone(),
                    };
                    out.push(GraphThread {
                        prov: if branch.projection.is_some() {
                            Prov::read(
                                ext.node.into(),
                                command_now(),
                                field_read(branch.projection.as_ref()),
                            )
                        } else {
                            Prov::default()
                        },
                        register,
                        topic,
                        members: crate::thread::Members::None,
                        captured: c.captured.clone(),
                        ext: GraphExt {
                            bindings: c.ext.bindings.clone(),
                            trail,
                            ..ext
                        },
                    });
                }
            }
        }
        // A step folds the threads that arrive alike — one per (node,
        // arrival, register), the tree axes a node set (spec:
        // Expansion paths). A bare anchor is no step: `| $$.H`,
        // `| $$.H::name` re-seat each thread on its marked node and
        // keep every thread, as the no-merge rule keeps every walk —
        // two threads at one node with one register are two threads
        // until `@| collapse`.
        if branch.steps.is_empty() && !matches!(branch.anchor, Anchor::Current) {
            return out;
        }
        dedup_merge(out)
    }
    fn node_to_json(&self, ext: &GraphExt) -> Value {
        node_to_json(self, ext.node)
    }
    fn node_to_json_text(&self, ext: &GraphExt) -> String {
        node_to_json_text(self, ext.node)
    }
    fn row_shape(&self, ext: &GraphExt) -> Option<Vec<String>> {
        ArborAdapter::row_columns(self, ext.node)
    }
    fn node_to_xml(&self, ext: &GraphExt) -> String {
        node_to_xml(self, ext.node)
    }
    fn is_table_node(&self, ext: &GraphExt) -> bool {
        crate::graph::tabula::is_table_or_section(self, ext.node)
    }
    fn node_table(
        &self,
        ext: &GraphExt,
        opts: &crate::graph::tabula::ReadOptions,
    ) -> Result<Table, String> {
        crate::graph::tabula::node_table_with(self, ext.node, opts)
    }
    fn scientific(&self, ext: &GraphExt) -> bool {
        crate::graph::tabula::scientific_at(self, ext.node)
    }
    fn render_node(&self, ext: &GraphExt, kind: &str) -> String {
        let kind = crate::graph::koine::Render::from_name(kind)
            .expect("command names are valid render names");
        crate::graph::koine::render_node(self, ext.node, kind)
    }
    fn value_to_xml(&self, v: &Value, tag: &str) -> String {
        value_to_xml(v, tag)
    }
    fn render_values(&self, values: &[Value], kind: &str) -> String {
        let kind = crate::graph::koine::Render::from_name(kind)
            .expect("command names are valid render names");
        crate::graph::koine::render_values(values, kind)
    }
    fn render_threads(
        &self,
        threads: &[Thread<GraphExt>],
        spec: &crate::graph::threads::ThreadsSpec,
    ) -> Result<String, String> {
        Ok(crate::graph::threads::render(self, threads, spec, &|n| {
            node_scalar(self, n)
        }))
    }
    fn note_step(&self, command: &Command, inputs: &[GraphExt], outputs: &mut [Thread<GraphExt>]) {
        crate::graph::threads::record_step(command, inputs, outputs);
    }
    fn render_tree(
        &self,
        starts: &[GraphExt],
        spec: &crate::graph::tree::TreeSpec,
        column: &dyn Fn(&GraphExt, &Operand) -> Value,
    ) -> Result<String, String> {
        let nodes: Vec<NodeId> = starts.iter().map(|e| e.node).collect();
        Ok(crate::graph::tree::render(self, &nodes, spec, &|n, op| {
            column(&GraphExt::continuing(n), op)
        }))
    }
    fn graph_values(
        &self,
        starts: &[GraphExt],
        what: &crate::graph::edges::GraphTable,
        seeds: &[NodeId],
        trace: &Correlation,
    ) -> Result<Vec<Value>, String> {
        let nodes: Vec<NodeId> = starts.iter().map(|e| e.node).collect();
        match what {
            crate::graph::edges::GraphTable::Pagerank {
                spec,
                damping,
                rounds,
            } => Ok(crate::graph::edges::pagerank_values(
                self, &nodes, spec, *damping, *rounds, trace,
            )?
            .into_iter()
            .map(Value::Float)
            .collect()),
            crate::graph::edges::GraphTable::Distance { spec, .. } => {
                crate::graph::edges::distance_values(self, &nodes, spec, seeds, trace)
            }
            crate::graph::edges::GraphTable::Kcore { spec } => {
                crate::graph::edges::kcore_values(self, &nodes, spec, trace)
            }
            crate::graph::edges::GraphTable::Betweenness {
                spec,
                normalized,
                edges: false,
            } => crate::graph::edges::betweenness_values(self, &nodes, spec, *normalized, trace),
            crate::graph::edges::GraphTable::Conncomp { spec } => {
                crate::graph::edges::conncomp_values(self, &nodes, spec, trace)
            }
            crate::graph::edges::GraphTable::Artpoints { spec } => {
                crate::graph::edges::artpoints_values(self, &nodes, spec, trace)
            }
            crate::graph::edges::GraphTable::Route { spec, .. } => {
                crate::graph::edges::route_values(self, &nodes, spec, seeds, trace)
            }
            crate::graph::edges::GraphTable::Closeness { spec, harmonic } => {
                crate::graph::edges::closeness_values(self, &nodes, spec, *harmonic, trace)
            }
            crate::graph::edges::GraphTable::Communities { spec, resolution } => {
                crate::graph::edges::communities_values(self, &nodes, spec, *resolution, trace)
            }
            crate::graph::edges::GraphTable::Triangles { spec, coefficient } => {
                crate::graph::edges::triangles_values(self, &nodes, spec, *coefficient, trace)
            }
            _ => Err("the graph library answers a value per node".into()),
        }
    }
    fn graph_reduce(
        &self,
        starts: &[GraphExt],
        what: &crate::graph::edges::GraphTable,
        part: &[usize],
        trace: &Correlation,
    ) -> Result<Value, String> {
        let nodes: Vec<NodeId> = starts.iter().map(|e| e.node).collect();
        match what {
            crate::graph::edges::GraphTable::Modularity {
                spec, resolution, ..
            } => {
                crate::graph::edges::modularity_value(self, &nodes, spec, *resolution, part, trace)
            }
            _ => Err("the graph library answers one value only for modularity".into()),
        }
    }
    fn graph_size(
        &self,
        starts: &[GraphExt],
        what: &crate::graph::edges::GraphTable,
        trace: &Correlation,
    ) -> (usize, usize) {
        let mut nodes: Vec<NodeId> = Vec::new();
        for e in starts {
            if !nodes.contains(&e.node) {
                nodes.push(e.node);
            }
        }
        match what.spec() {
            Some(spec) => crate::graph::edges::graph_size(self, &nodes, spec, trace),
            None => (nodes.len(), 0),
        }
    }
    fn graph_bound(&self) -> usize {
        ArborAdapter::graph_bound(self)
    }
    fn ext_at(&self, node: NodeId) -> GraphExt {
        GraphExt::continuing(node)
    }
    fn graph_declarations(&self) -> Vec<crate::graph::edges::GraphDeclaration> {
        ArborAdapter::graph_declarations(self)
    }
    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        starts: &[GraphExt],
    ) -> Option<Vec<Value>> {
        let nodes: Vec<NodeId> = starts.iter().map(|e| e.node).collect();
        ArborAdapter::graph_measure(self, scope, step, measure, &nodes)
    }
    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        starts: &[GraphExt],
        values: &[Value],
    ) {
        let nodes: Vec<NodeId> = starts.iter().map(|e| e.node).collect();
        ArborAdapter::store_graph_measure(self, scope, step, measure, &nodes, values)
    }
    fn graph_table(
        &self,
        starts: &[GraphExt],
        what: &crate::graph::edges::GraphTable,
        trace: &Correlation,
    ) -> Result<Table, String> {
        // the context's nodes, each once in order of first arrival:
        // several threads may stand on one (spec: Expansion paths)
        let mut nodes: Vec<NodeId> = Vec::new();
        for e in starts {
            if !nodes.contains(&e.node) {
                nodes.push(e.node);
            }
        }
        match what {
            crate::graph::edges::GraphTable::Edges(spec) => {
                crate::graph::edges::edges_table(self, &nodes, spec, trace)
            }
            crate::graph::edges::GraphTable::Nodes => {
                Ok(crate::graph::edges::nodes_table(self, &nodes))
            }
            crate::graph::edges::GraphTable::Bridges { spec } => {
                crate::graph::edges::bridges_table(self, &nodes, spec, trace)
            }
            crate::graph::edges::GraphTable::Betweenness {
                spec,
                normalized,
                edges: true,
            } => {
                crate::graph::edges::edge_betweenness_table(self, &nodes, spec, *normalized, trace)
            }
            _ => Err("the graph library answers a value per node, not a table".into()),
        }
    }
}

/// Turn the final thread context into a query result. `projected` is
/// the query's static value-vs-node typing (see [`eval_query`]); it
/// decides the empty case, where no thread is left to inspect.
pub(crate) fn to_result(
    caps: Vec<GraphThread>,
    projected: bool,
    adapter: &impl ArborAdapter,
) -> QueryResult {
    if projected || caps.iter().any(|c| c.topic.is_some()) {
        // a thread still standing on a node among the values (the
        // branch of a union without a projector, `//h2 || //nav:name`)
        // answers the node itself, printed as a node is
        QueryResult::Values(
            caps.into_iter()
                .map(|c| match c.topic {
                    Some(v) => v,
                    None if c.ext.unplaced => Value::Null,
                    None => node_ref(adapter, c.ext.node),
                })
                .collect(),
        )
    } else {
        QueryResult::Nodes(caps.into_iter().map(|c| c.ext.node).collect())
    }
}

/// A final thread with its provenance: the node it stands at, its
/// topic (`None` for a node result), and where the topic's value
/// — per field, for a record — was read.
#[derive(Clone, Debug)]
pub struct Traced {
    pub node: NodeId,
    pub topic: Option<Value>,
    pub prov: Prov,
}

/// A node's provenance as the query answers it: the adapter's
/// entries (one empty entry where it records nothing), each with
/// its path filled from the arbor root where no layer set it, and
/// the instant ladder completed — the datum's own timestamp, else
/// the source's modification time (both the adapters' work), else
/// the moment of reading, the invocation instant. Under a
/// reproducible run ([`RunOptions::reproducible`]) the last two
/// rungs are held back: only what the data itself recorded is reported.
///
/// A node made from a value ([`ArborAdapter::elevated`]) answers that
/// value's provenance, an entry for each origin (spec: Elevation and
/// aliasing): its adapter hands the entries as the origins' own nodes
/// answer them here ([`origin_provenance`]), and nothing is filled
/// in. A value that has no origin has no entry, and the node's place
/// in the arbor is no path of its data.
pub fn resolved_provenance<A: ArborAdapter + ?Sized>(adapter: &A, node: NodeId) -> ProvenanceList {
    let mut list = adapter.provenance_list(node);
    if adapter.elevated(node) {
        return list;
    }
    if list.entries.is_empty() {
        // (nothing recorded but, perhaps, where the node stands: a
        // layer says a path the names alone do not give, the `!` at a
        // graft's boundary, and a list holds no entry that is a path
        // and nothing else)
        list.entries.push(Provenance {
            path: adapter.provenance(node).path,
            ..Provenance::default()
        });
    }
    // (reproducible by the host's word for the run, or by the
    // session's setting as it stands: `session(--reproducible)`)
    let (reproducible, access, apex) = run_option(|o| {
        let session = o
            .session
            .as_ref()
            .is_some_and(|s| s.try_borrow().is_ok_and(|s| s.reproducible));
        (o.reproducible || session, o.now, o.apex_modified)
    });
    let mut path: Option<String> = None;
    for e in &mut list.entries {
        if e.path.is_none() {
            // (the locator path, with the ordinal where a name
            // repeats: ruling 2026-12-05, D5.1. A layer that answers
            // many paths fills its own, from what it holds of the
            // siblings; this is the one path of an adapter asked
            // bare.)
            e.path = Some(
                path.get_or_insert_with(|| locator_path(adapter, node))
                    .clone(),
            );
        }
        if reproducible {
            if matches!(
                e.instant_from,
                Some(InstantFrom::Source | InstantFrom::Access)
            ) {
                e.instant = None;
                e.instant_from = None;
            }
        } else if e.instant.is_none() {
            // The ladder's second rung before its third: a node of
            // an apex mount (no layer named its source) whose source
            // is a file answers the file's modification time, as a
            // named mount supplies it, and the moment of reading
            // only where the source records no time.
            if e.source.is_none()
                && let Some((secs, nanos)) = apex
            {
                e.instant = Some((secs, nanos, Some(0)));
                e.instant_from = Some(InstantFrom::Source);
            } else if let Some((secs, nanos)) = access {
                e.instant = Some((secs, nanos, Some(0)));
                e.instant_from = Some(InstantFrom::Access);
            }
        }
    }
    list
}

/// A value's provenance keys over its origin set: `source` the
/// anchoring (first) origin's, `dpid` likewise, `instant` the latest
/// (a derived value is as fresh as its newest input), `provenance`
/// the canonical list `?a@ts#x;b#y` (entries deduplicated by
/// source and dpid, first-read order), `origins` one canonical text
/// per origin, `elided` how many the bound dropped.
pub(crate) fn origins_meta(adapter: &impl ArborAdapter, o: &Origins, key: &str) -> Option<Value> {
    // (the keys that hand an entry to a reader hand it with the
    // digests the run asked for; a read of one other component
    // takes none)
    let digests = match key {
        "provenance" | "%provenance" | "@provenance" => entry_digests(),
        _ => crate::EntryDigests::default(),
    };
    let (entries, elided) = origin_entries(adapter, o, digests);
    match key {
        "source" => Some(
            entries
                .first()
                .and_then(|p| p.source.clone())
                .map_or(Value::Null, Value::Str),
        ),
        "dpid" => Some(
            entries
                .first()
                .and_then(|p| p.dpid.clone())
                .map_or(Value::Null, Value::Str),
        ),
        "path" => Some(
            entries
                .first()
                .and_then(|p| p.path.clone())
                .map_or(Value::Null, Value::Str),
        ),
        "instant" => Some(
            entries
                .iter()
                .filter_map(|p| p.instant)
                .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)))
                .map_or(Value::Null, |(secs, nanos, offset_min)| Value::Instant {
                    secs,
                    nanos,
                    offset_min,
                    calendar: Default::default(),
                }),
        ),
        "provenance" => Some(Provenance::canonical_list(&entries).map_or(Value::Null, Value::Str)),
        // The record: the same answers the singular keys give.
        "%provenance" => {
            let newest = entries
                .iter()
                .filter(|p| p.instant.is_some())
                .max_by(|a, b| {
                    (a.instant.unwrap().0, a.instant.unwrap().1)
                        .cmp(&(b.instant.unwrap().0, b.instant.unwrap().1))
                });
            // … plus the elided count and the canonical text, so
            // the record is the whole of the singular keys (spec:
            // Record Fields, draft 157).
            // (the first entry's components, with the newest instant
            // among the entries and its rung)
            let Value::Record(mut fields) = prov_record(&Provenance {
                instant: newest.and_then(|p| p.instant),
                instant_from: newest.and_then(|p| p.instant_from),
                ..entries.first().cloned().unwrap_or_default()
            }) else {
                unreachable!("prov_record builds a record")
            };
            fields.push(("elided".to_string(), Value::Int(elided as i64)));
            fields.push((
                "text".to_string(),
                Provenance::canonical_list(&entries).map_or(Value::Null, Value::Str),
            ));
            Some(Value::Record(fields))
        }
        "@provenance" => Some(Value::list(entries.iter().map(prov_record).collect())),
        // The coordinates: the first origin's id, its record, all.
        // An origin read at a node of a model's role is answered as
        // the source node the role stands for, the node `:id` names
        // ([`intrinsic_origin`]).
        "origin" => Some(o.known.first().map_or(Value::Null, |x| {
            Value::Int(intrinsic_origin(adapter, *x).position.0 as i64)
        })),
        "%origin" => Some(o.known.first().map_or(Value::Null, |x| {
            origin_record(intrinsic_origin(adapter, *x))
        })),
        // (one a coordinate, whatever properties were read at it,
        // and by whichever of its names the node was reached)
        "@origin" => {
            let known: Vec<Origin> = o
                .known
                .iter()
                .map(|x| intrinsic_origin(adapter, *x))
                .collect();
            Some(Value::list(
                known
                    .iter()
                    .enumerate()
                    .filter(|(i, x)| !known[..*i].iter().any(|k| k.same_coordinate(x)))
                    .map(|(_, x)| origin_record(*x))
                    .collect(),
            ))
        }
        "elided" => Some(Value::Int(elided as i64)),
        _ => None,
    }
}

/// The origins' provenance entries, resolved through the adapter's
/// layers (an origin that itself records a list contributes every
/// entry), deduplicated by (source, dpid) in first-read order, with
/// the count elided: by the origin bound, and by the origins' own
/// records. An origin that answers nothing contributes nothing.
///
/// Each entry of one datum bears the digests of its node that
/// `digests` names (spec: Digests), for the reads that hand the
/// entries to a reader. An entry that stands for many bears none:
/// the specification gives it a place and a count, and says of no
/// digest of such an entry what it is taken over. Every entry names
/// its source, the run's one source mounted alone among them
/// ([`reader_source`]).
pub(crate) fn origin_entries(
    adapter: &impl ArborAdapter,
    o: &Origins,
    digests: crate::EntryDigests,
) -> (Vec<Provenance>, u32) {
    // A value with more origins than it keeps has one entry for each
    // source INSTEAD, the entry that stands for many (spec: Provenance
    // of a Value; the user's ruling of 2026-12-05, D9): the node
    // above the value's data points in that source, and their
    // number. The two kinds do not mix. Until 0.78 such a value
    // listed the first eight origins and a count of the rest.
    //
    // An origin at a node that was itself made from a value is that
    // value's origins ([`led_through`]): the entries name the data in
    // the sources, whatever a model made of it on the way.
    let led = led_through(adapter, o, 0);
    let o = led.as_ref().unwrap_or(o);
    if let Some(spans) = &o.many {
        return (
            spans
                .iter()
                .map(|span| many_entry(adapter, span, o.query.as_deref()))
                .collect(),
            0,
        );
    }
    let mut out: Vec<Provenance> = Vec::new();
    // (what the origins' own records left unlisted: a kaiv line's
    // `;+N`)
    let mut elided = 0u32;
    // (a node read for several properties is resolved once)
    let mut resolved: Vec<(NodeId, ProvenanceList)> = Vec::new();
    for origin in &o.known {
        let n = NodeId::from(origin.position);
        let list = match resolved.iter().find(|(at, _)| *at == n) {
            Some((_, list)) => list.clone(),
            None => {
                let list = resolved_provenance(adapter, n);
                elided = elided.saturating_add(list.elided);
                resolved.push((n, list.clone()));
                list
            }
        };
        // One entry a datum (spec: Provenance of a Value): a node,
        // which the source and the path name, and the property the
        // value was read from there. The entry answers as its node
        // does, with the property's name as its field. Until 0.78 the
        // path was the names alone, so the rows of a file were one
        // entry, and an entry did not say which property it was.
        let mut p = list.own();
        p.source = reader_source(p.source.take());
        // (the row read whole is the node, with no property)
        p.field = origin.field.name();
        let key = |e: &Provenance| (e.source.clone(), e.path.clone(), e.field.clone());
        let pk = key(&p);
        match out.iter_mut().find(|q| key(q) == pk) {
            Some(q) => {
                // The same datum read twice: the latest observation.
                if p.instant.map(|i| (i.0, i.1)) > q.instant.map(|i| (i.0, i.1)) {
                    q.instant = p.instant;
                    q.instant_from = p.instant_from;
                }
            }
            None => {
                // (taken once for a datum, and once in the run for
                // a node)
                bear(adapter, n, digests, &mut p);
                out.push(p)
            }
        }
    }
    (out, elided)
}

/// The digests an entry made for a reader bears in this run
/// ([`crate::Run::entry_digests`]): none unless the host asked.
pub(crate) fn entry_digests() -> crate::EntryDigests {
    run_option(|o| o.entry_digests)
}

/// The source of an entry as a reader is told it: the layer that
/// mounts sources under names answers a node's source, and under the
/// run's one source mounted alone no layer does, so the run's own
/// name for that source stands ([`crate::Run::apex_source`]; the
/// user's ruling of 2026-12-23, "Provenance must be agnostic to how
/// a source was mounted"). Until 0.80 it was null there. Null still
/// where the host gave the run no name. (A node's locator is not
/// made of this: under one source mounted alone the name is no step
/// of a path.)
pub(crate) fn reader_source(source: Option<String>) -> Option<String> {
    source.or_else(|| run_option(|o| o.apex_source.clone()))
}

/// The digests of `node` that `digests` names, on the entry `p`:
/// each is what the field of its name answers on the node, taken
/// once in a run.
fn bear(
    adapter: &impl ArborAdapter,
    node: NodeId,
    digests: crate::EntryDigests,
    p: &mut Provenance,
) {
    if digests.node {
        p.node_digest = super::digest::node_digest(adapter, node);
    }
    if digests.ancestry {
        p.ancestry_digest = super::digest::ancestry_digest(adapter, node);
    }
    if digests.subtree {
        p.subtree_digest = super::digest::subtree_digest(adapter, node);
    }
}

/// A node's one entry as a reader is handed it (spec: Data
/// Provenance): its own entry of [`resolved_provenance`], named by
/// its source ([`reader_source`]), with the digests of the node that
/// the run asked for ([`entry_digests`]), and what the node's own
/// records left unlisted.
pub(crate) fn own_entry(adapter: &impl ArborAdapter, node: NodeId) -> (Provenance, u32) {
    let list = resolved_provenance(adapter, node);
    let mut own = list.own();
    own.source = reader_source(own.source.take());
    bear(adapter, node, entry_digests(), &mut own);
    (own, list.elided)
}

/// The origins of the value that `node` was made from, where it is a
/// node made from a value ([`ArborAdapter::elevated`]): the node
/// answers the provenance keys as that value answers them
/// ([`origins_meta`]), so that a provenance leads through a model to
/// the data it was read from (spec: Elevation and aliasing; the
/// user's ruling of 2026-12-23, "resolve to actual sources"). `None`
/// for every other node, which answers its own entry.
pub(crate) fn made_from(adapter: &impl ArborAdapter, node: NodeId) -> Option<Origins> {
    adapter.elevated(node).then(|| adapter.elevated_from(node))
}

/// A node's entries as a reader is handed them: its one entry, its
/// own ([`own_entry`]), and of a node made from a value
/// ([`made_from`]) the entries of that value's origins, each with the
/// digests of the node it names that the run asks for
/// ([`entry_digests`]), as the value itself answers them
/// ([`origin_entries`]): none for a value that has no origin.
pub(crate) fn node_entries(adapter: &impl ArborAdapter, node: NodeId) -> Vec<Provenance> {
    match made_from(adapter, node) {
        Some(origins) => origin_entries(adapter, &origins, entry_digests()).0,
        None => vec![own_entry(adapter, node).0],
    }
}

/// The provenance of a value by its origins, as a list: an entry for
/// each origin, as its node answers it under `adapter`
/// ([`resolved_provenance`]) with the property read there, and the
/// entry that stands for many where the origins are past their bound.
/// Empty for a value that has no origin. What an adapter answers as
/// the provenance of a node it made from that value
/// ([`ArborAdapter::elevated`]); no entry bears a digest, which the
/// engine takes where an entry is handed to a reader.
pub fn origin_provenance(adapter: &impl ArborAdapter, origins: &Origins) -> ProvenanceList {
    let (entries, elided) = origin_entries(adapter, origins, crate::EntryDigests::default());
    ProvenanceList { entries, elided }
}

/// The deepest chain of nodes made from values of nodes made from
/// values that a provenance is led through: a model's constructors
/// read the containers declared before them, so a chain is as long as
/// a model's statements at most, and an adapter whose answers formed
/// a circle must not trap the reading.
const LED_DEEPEST: usize = 64;

/// `o` with every origin at a node that its adapter made
/// ([`ArborAdapter::elevated`]) replaced by the origins of the value it
/// was made from, in its place among the others, and so on through a
/// node made from the value of such a node (a model over a model).
/// `None` where no origin is at such a node, which costs a question
/// for each data point and nothing more.
///
/// Past its bound a value keeps the count of its data points and not
/// their names, and the entry that stands for them names the ACTUAL
/// sources too, as the entries of one such node do (the user's words
/// of 2026-12-23, "Agreed on elevated nodes: resolve to actual
/// sources", which avoids the model's layer). A set that passes its
/// bound in a run counts the data points of such a node in the
/// node's place as the node comes in (`count_point` in
/// quarb/src/thread/prov.rs, by [`made_point`]), so its spans hold
/// no such node and nothing is led through here. This is for a set
/// whose spans do: one made where no run answered for its nodes.
/// Where such a span still tells its data points apart
/// ([`Span::points`]), the origins of each node are taken and joined
/// with the rest into one set, as a run joins them
/// ([`origins_combined`]), and what that set answers is answered:
/// within the bound an entry a datum, past it an entry for each
/// source, the count of the data points the nodes were made from,
/// each once, and the path those share. Until 0.80 a count of
/// twelve nodes that a model elevated answered the model's container
/// and their number, `/genres×12`, and no source.
///
/// A span of such nodes that knows them by their range alone cannot
/// list them: it stands as it is, and its entry names the container
/// by its place, with the number of the nodes and no source.
///
/// [`Span::points`]: crate::thread::prov::Span::points
fn led_through(adapter: &impl ArborAdapter, o: &Origins, depth: usize) -> Option<Origins> {
    if depth >= LED_DEEPEST {
        return None;
    }
    let made = |p: Position| adapter.elevated(NodeId::from(p));
    let through = |p: Position| -> Origins {
        let from = adapter.elevated_from(NodeId::from(p));
        led_through(adapter, &from, depth + 1).unwrap_or(from)
    };
    let mut sets: Vec<Origins> = Vec::new();
    match &o.many {
        None => {
            if !o.known.iter().any(|x| made(x.position)) {
                return None;
            }
            for x in &o.known {
                sets.push(match made(x.position) {
                    true => through(x.position),
                    false => Origins {
                        known: vec![*x],
                        ..Origins::default()
                    },
                });
            }
            // (what the set counted and did not keep goes with it)
            sets.push(Origins {
                more: o.more,
                ..Origins::default()
            });
        }
        Some(spans) => {
            // (the points of each span that tells them apart and
            // holds such a node)
            let led: Vec<Option<Vec<Position>>> = spans
                .iter()
                .map(|span| {
                    span.points()
                        .filter(|points| points.iter().any(|p| made(*p)))
                })
                .collect();
            if led.iter().all(Option::is_none) {
                return None;
            }
            for (span, points) in spans.iter().zip(led) {
                match points {
                    // (a data point that was read stays one: the
                    // span keeps its node, and no property)
                    Some(points) => sets.extend(points.into_iter().map(|p| match made(p) {
                        true => through(p),
                        false => Origins {
                            known: vec![Origin::at(p, 0)],
                            ..Origins::default()
                        },
                    })),
                    // (a span of another source, and one that knows
                    // its points by their range alone, as it stands)
                    None => sets.push(Origins {
                        many: Some(std::sync::Arc::new(vec![span.clone()])),
                        more: u32::try_from(span.count).unwrap_or(u32::MAX),
                        ..Origins::default()
                    }),
                }
            }
        }
    }
    let mut out = origins_combined(adapter, &sets);
    // (its mark of a withheld property goes with the set, and so
    // does the query that returns the values an aggregate reduced)
    out.omitted |= o.omitted;
    if out.many.is_some() {
        out.query = o.query.clone();
    }
    Some(out)
}

/// The origins of a value combined of the values that `sets` are the
/// origins of, in their order: what a run keeps of them
/// ([`Origins::union`]), under the bound of the run in progress, or
/// between two runs of the one that ended last, whose results a host
/// is then reading. The node above the data points of a set past its
/// bound is found by `adapter`'s own parents.
///
/// For an adapter that makes a node from several values that are
/// one, as a model does of the rows that hold one genre: the node's
/// origins ([`ArborAdapter::elevated_from`]) are those of them all. The
/// sets are combined whether the run in progress tracks its values'
/// origins or not: they are origins already, and a run asked for
/// them.
pub fn origins_combined<'a>(
    adapter: &impl ArborAdapter,
    sets: impl IntoIterator<Item = &'a Origins>,
) -> Origins {
    /// Puts back the tracking and the bound that stood, on a panic
    /// too.
    struct Stood(bool, usize);
    impl Drop for Stood {
        fn drop(&mut self) {
            crate::thread::prov::restore_tracking(self.0);
            crate::thread::prov::restore_origin_bound(self.1);
        }
    }
    let bound = match crate::graph::run::in_a_run() {
        true => crate::thread::prov::origin_bound(),
        false => run_option(|o| {
            o.session
                .as_ref()
                .and_then(|s| s.try_borrow().ok().and_then(|s| s.origins))
                .or(o.origins)
        })
        .unwrap_or(crate::thread::prov::ORIGIN_CAP),
    };
    let _stood = Stood(
        crate::thread::prov::set_tracking(Some(true)),
        crate::thread::prov::set_origin_bound(Some(bound)),
    );
    crate::value::ambient::with_point(&|id, full| point_read(adapter, id, full), || {
        crate::value::ambient::with_made(&|id| made_point(adapter, id), || {
            crate::value::ambient::with_common_ancestor(
                &|a, b| common_ancestor(adapter, NodeId(a), NodeId(b)).map(|n| n.0),
                || {
                    let mut out = Origins::default();
                    for set in sets {
                        out.union(set);
                    }
                    out
                },
            )
        })
    })
}

/// What a set of origins past its bound asks of a node as it comes
/// in ([`crate::value::ambient::made_from`]): the origins of the
/// value it was made from, led through to the data, where it is a
/// node its adapter made, and `None` for a node that was read. A
/// question of the adapter for each point counted, and the model's
/// work for the first such node of a container.
fn made_point(adapter: &impl ArborAdapter, id: u64) -> Option<Origins> {
    let from = made_from(adapter, NodeId(id))?;
    Some(led_through(adapter, &from, 0).unwrap_or(from))
}

/// What a set of origins past its bound asks of a data point as it
/// comes in, for the path its points share (L127): the point's
/// parent and its name, and its path under its source where `full`.
/// `None` for a node made from a value, which is of no source.
fn point_read(
    adapter: &impl ArborAdapter,
    id: u64,
    full: bool,
) -> Option<crate::value::ambient::PointRead> {
    let node = NodeId(id);
    if adapter.elevated(node) {
        return None;
    }
    let path = match full {
        true => Some(resolved_provenance(adapter, node).own().path?),
        false => None,
    };
    Some((adapter.parent(node).map(|p| p.0), adapter.name(node), path))
}

/// What the paths of `points` share (spec: Provenance of a Value; the
/// user's ruling of 2026-12-23 on L126, "agreed, (a)", on his own
/// words: "/row is the deepest common path element ... we can be more
/// specific than that"): step by step from the source's root while
/// they agree in the step's name, a step with its ordinal where they
/// agree in that too. Twelve rows of a delimited file share `/row`,
/// two lines of one scene `/act[2]/scene[1]/line`, and the keyed rows
/// of a table the table, `/payments`. Read as a query it returns the
/// nodes among which the data points stand. `None` where a point
/// answers no path, or is a node made from a value.
fn shared_path(adapter: &impl ArborAdapter, points: &[crate::thread::Position]) -> Option<String> {
    let mut shared: Option<Vec<(char, String, Option<String>)>> = None;
    // The point before: its parent, its name, and the number of steps
    // of its path.
    let mut last: Option<(Option<NodeId>, Option<String>, usize)> = None;
    for point in points {
        let node = NodeId::from(*point);
        if adapter.elevated(node) {
            return None;
        }
        // A sibling of the point before has that point's steps but the
        // last, which bears its name or another: its parent and its
        // name are asked, and no path is written. So the span itself
        // reads a point that comes in once it knows its points by
        // their range alone (`Shared::meet`). (Every point's path was
        // written out and taken apart here: the entry of a sum over a
        // million rows cost about 6,000 instructions a row to read,
        // and the run under --prov 38% more than on 0.79.0.)
        if let Some(held) = &mut shared
            && let Some((last_parent, last_name, last_len)) = &mut last
        {
            let parent = adapter.parent(node);
            if parent.is_some() && parent == *last_parent {
                let name = adapter.name(node);
                let at = last_len.saturating_sub(1);
                if held.len() > at {
                    if name == *last_name {
                        held[at].2 = None;
                    } else {
                        held.truncate(at);
                    }
                }
                *last_name = name;
                if held.is_empty() {
                    break;
                }
                continue;
            }
        }
        let path = resolved_provenance(adapter, node).own().path?;
        let steps = crate::thread::prov::path_steps(&path)?;
        last = Some((adapter.parent(node), adapter.name(node), steps.len()));
        shared = Some(match shared {
            None => steps
                .into_iter()
                .map(|(mark, name, ordinal)| (mark, name.to_string(), Some(ordinal.to_string())))
                .collect(),
            Some(held) => held
                .into_iter()
                .zip(steps)
                .take_while(|((mark, name, _), (m, n, _))| mark == m && name == n)
                .map(|((mark, name, ordinal), (_, _, o))| {
                    let ordinal = ordinal.filter(|held| held == o);
                    (mark, name, ordinal)
                })
                .collect(),
        });
        if shared.as_ref().is_some_and(Vec::is_empty) {
            break;
        }
    }
    let shared = shared?;
    if shared.is_empty() {
        return Some("/".to_string());
    }
    let mut out = String::new();
    for (mark, name, ordinal) in shared {
        out.push(mark);
        out.push_str(&name);
        out.push_str(ordinal.as_deref().unwrap_or(""));
    }
    Some(out)
}

/// The entry that stands for the many data points of one source: the
/// source, the path that the data points share ([`shared_path`]),
/// their count, and whether the count is an upper bound. `query` is
/// the text that returns them, for an aggregate at the top level.
///
/// While the span tells its points apart the path is taken here,
/// when the entry is read, and paid by this read alone. Where it
/// knows them by their range alone, which is where a count may be an
/// upper bound, the span has kept what their paths share as they
/// came in (`Span::shared_path`; the user's ruling of 2026-12-23 on
/// L127). Until 0.80 the path was that of the nearest node above the
/// points for every such entry, `/` for twelve rows of a file,
/// `/row` now.
fn many_entry(
    adapter: &impl ArborAdapter,
    span: &crate::thread::prov::Span,
    query: Option<&str>,
) -> Provenance {
    let at = NodeId::from(span.ancestor.unwrap_or_else(|| span.any_node()));
    // A node that its adapter made is of no source, and what it
    // answers is its value's, or nothing: no provenance is asked of
    // it, and the entry names no source. Where it is the node above
    // the data points, a model's container over the nodes it holds,
    // the entry names its place in the arbor, as a reference to it
    // does.
    let (source, above) = match adapter.elevated(at) {
        true => (None, span.ancestor.map(|_| locator_path(adapter, at))),
        // (the source is named through one of its nodes: the layers
        // above it answer its name)
        false => {
            let own = resolved_provenance(adapter, at).own();
            (reader_source(own.source), span.ancestor.and(own.path))
        }
    };
    let above = above.unwrap_or_else(|| "/".to_string());
    let path = match span.points() {
        Some(points) => shared_path(adapter, &points).unwrap_or(above),
        // (kept as the points came in, L127. Never shorter than the
        // path of the node above them all: the kept steps are cut to
        // nothing where a point could not be asked.)
        None => match span.shared_path() {
            Some(kept) if kept.len() > above.len() => kept,
            _ => above,
        },
    };
    Provenance {
        source,
        path: Some(path),
        count: Some(span.count),
        at_most: Some(!span.exact),
        query: query.map(str::to_string),
        ..Provenance::default()
    }
}

/// The quantifier bound in force: the run's, else the adapter's.
pub(crate) fn quantifier_bound(adapter: &impl ArborAdapter) -> usize {
    run_option(|o| o.quantifier_bound).unwrap_or_else(|| adapter.quantifier_bound())
}

/// The frontier bound in force: the run's, else the adapter's.
pub(crate) fn frontier_bound(adapter: &impl ArborAdapter) -> usize {
    run_option(|o| o.frontier_bound).unwrap_or_else(|| adapter.frontier_bound())
}

/// Evaluate `query` from the root.
#[cfg(test)]
pub fn eval(query: &Query, adapter: &impl ArborAdapter) -> QueryResult {
    eval_with(query, adapter, None)
}

/// Evaluate a macro's body over its expansion arbor (and the
/// dataset beside it, for a data-aware macro). The arbor is what the
/// macro was handed, its operands reflected, and no source of a run:
/// a body is a quarq as a rule, `q(| %(${/cols/*}))`, which opens
/// with a value as an expression head does, and its template reads
/// that arbor. So the rule of a query that opens with a head, no
/// source and no navigation, is not asked of it.
pub(crate) fn eval_expansion(query: &Query, adapter: &impl ArborAdapter) -> QueryResult {
    in_run(query, adapter, None, false, || {
        crate::pipeline::set_no_source(false);
        eval_query(query, adapter, adapter.root(), &Correlation::default())
    })
}

/// [`eval`] under `options` (`None`: the enclosing run's, or the
/// defaults at the top).
pub(crate) fn eval_with(
    query: &Query,
    adapter: &impl ArborAdapter,
    options: Option<Run>,
) -> QueryResult {
    in_run(query, adapter, options, false, || {
        eval_query(query, adapter, adapter.root(), &Correlation::default())
    })
}

/// What every door onto an arbor sets up before it evaluates: the run
/// entered, the lineage for `@| threads` begun when the query asks
/// for it, and the mounted document's declared units in reach of
/// every quantity coercion of the run, the table builder's included.
/// One place: the traced door once began no lineage, and `--kaiv … @|
/// threads` drew the root alone.
fn in_run<R>(
    query: &Query,
    adapter: &impl ArborAdapter,
    options: Option<Run>,
    traced: bool,
    evaluate: impl FnOnce() -> R,
) -> R {
    // A run begun inside another with no options of its own is a
    // part of it, and has a source only where that run has one.
    let within = options.is_none() && crate::pipeline::no_source();
    let _run = enter(tracked(query, options, traced));
    // A query that opens with an expression head has no source (the
    // user's ruling of 2026-12-22): what steps from the root, or from
    // a thread that stands on no node, is refused where it starts
    // ([`crate::graph::navigate::refused_without_source`]).
    crate::pipeline::set_no_source(query.head || within);
    crate::graph::threads::begin(query);
    // (the places of the arbor's nodes, for the comparisons that
    // order nodes: read as they are asked for, kept for the run)
    let places = crate::graph::place::Places::of(adapter);
    crate::value::ambient::with_unit_scale(&|e| adapter.unit_scale(e), || {
        crate::value::ambient::with_node_place(&|id| places.place(id), || {
            // (the node above two others, for a set of origins past
            // its bound: asked a data point, answered by a climb)
            crate::value::ambient::with_common_ancestor(
                &|a, b| common_ancestor(adapter, NodeId(a), NodeId(b)).map(|n| n.0),
                || {
                    // (a data point's parent, name and path, for what
                    // the points of a set past its bound share)
                    crate::value::ambient::with_point(
                        &|id, full| point_read(adapter, id, full),
                        || {
                            // (the origins of a node its adapter
                            // made, counted in its place where a set
                            // past its bound takes it)
                            crate::value::ambient::with_made(&|id| made_point(adapter, id), || {
                                // (the query before one of its
                                // commands, for the entry of an
                                // aggregate that stands for many)
                                crate::value::ambient::with_query_before(
                                    &|n| {
                                        let mut head = query.clone();
                                        head.pipeline.truncate(n);
                                        Some(crate::syntax::unparse::unparse(&head))
                                    },
                                    evaluate,
                                )
                            })
                        },
                    )
                },
            )
        })
    })
}

/// The run's options with its tracking decided (the user's ruling of
/// 2026-12-05, D18: tracking only when asked; `graph::track`): a run
/// tracks where its door hands provenance (`traced`), where its host
/// said so, where its own query needs its values' origins, and
/// inside a run that tracks, whose values its own flow into.
fn tracked(query: &Query, options: Option<Run>, traced: bool) -> Option<Run> {
    let within = crate::graph::run::in_a_run() && crate::thread::prov::tracking();
    let mut run = match options {
        Some(run) => run,
        // (a run begun inside another with no options of its own
        // keeps that run's, its tracking with them, unless its own
        // query needs more)
        None if crate::graph::run::in_a_run() => {
            if within || !crate::graph::track::tracks(query, traced) {
                return None;
            }
            inherited()
        }
        None => inherited(),
    };
    let asked = traced || within || run.track == Some(true);
    run.track = Some(crate::graph::track::tracks(query, asked));
    Some(run)
}

/// A run's threads as the traced doors hand them: each with the node
/// it stands on, its topic and the topic's provenance. A thread with
/// no topic is a node result, as the plain door has it
/// ([`to_result`]): a thread still standing on a node among the
/// values, the branch of a union without a projector, answers the
/// node itself. Only a thread that stands on no node (`unplaced`)
/// and holds no value answers null.
///
/// Until 0.78 every thread of a projected query without a topic
/// answered null here, so the same query printed a node on the plain
/// door and `null` where provenance was asked (`--prov`, `--kaiv`):
/// `/books/*[..2] || /authors/1::name` answered two nulls and a name
/// for two nodes and a name. The asking changes nothing in the
/// answer (spec: The Provenance Layer).
fn traced<X: crate::thread::Attachment>(
    threads: Vec<crate::thread::Thread<X>>,
    projected: bool,
    node: impl Fn(&X) -> NodeId,
    unplaced: impl Fn(&X) -> bool,
) -> Vec<Traced> {
    threads
        .into_iter()
        .map(|c| Traced {
            node: node(&c.ext),
            topic: match c.topic {
                Some(value) => Some(value),
                None if projected && unplaced(&c.ext) => Some(Value::Null),
                None => None,
            },
            prov: c.prov,
        })
        .collect()
}

/// [`eval_traced`] with each value's provenance: where its topic —
/// per field, for a record — was read.
#[cfg(test)]
pub fn eval_traced_prov(query: &Query, adapter: &impl ArborAdapter) -> Vec<Traced> {
    eval_traced_prov_with(query, adapter, None)
}

/// [`eval_traced_prov`] under `options`.
pub(crate) fn eval_traced_prov_with(
    query: &Query,
    adapter: &impl ArborAdapter,
    options: Option<Run>,
) -> Vec<Traced> {
    // (the traced door hands each value with its provenance: it
    // asks for tracking)
    let (caps, projected) = in_run(query, adapter, options, true, || {
        eval_query_caps(query, adapter, adapter.root(), &Correlation::default())
    });
    traced(caps, projected, |ext| ext.node, |ext| ext.unplaced)
}

/// The result of evaluating a query: a node set, or\,---\,after a
/// projection\,---\,a list of scalar values (one per node).
#[derive(Debug, Clone, PartialEq)]
pub enum QueryResult {
    /// Nodes selected by navigation (no projection).
    Nodes(Vec<NodeId>),
    /// Scalars produced by a projection.
    Values(Vec<Value>),
}

/// The calculator's host: no arbor. Every thread stands nowhere, a
/// value is all it carries, and what names a node is refused by
/// name, as the command line refuses it before the run.
pub struct Calc;

fn no_arbor(what: &str) -> String {
    format!("qc is the calculator and has no source: {what} names a node")
}

/// A read of the thread's own node in a calculation, `::title`,
/// `:::type`, with no step before it: the head's thread stands on no
/// node, the read is null and is told when the run ends (NOT_A_NODE),
/// as the same query is told over a source (spec: Expression Head,
/// which asks a refusal of a query that navigates only). `true` where
/// that is the read and it was tallied; a path that walks is the
/// caller's to refuse.
///
/// (`qc '= 3 | ::title'` was refused, "a path names a node", where
/// `qua '= 3 | ::title'` with no source answered null and told, and
/// where both told a core field, `= 3 | :path`. The review of
/// 2026-12-17, fix F39; lang's runs of 2026-12-18.)
fn calc_reads_the_thread(
    steps: &[PathElem],
    anchor: &Anchor,
    projection: Option<&Projection>,
) -> bool {
    if !steps.is_empty() || !matches!(anchor, Anchor::Current) {
        return false;
    }
    if let Some(p) = projection {
        crate::value::ambient::read_off_node(
            crate::syntax::unparse::projection(p),
            crate::value::ambient::OffNode::Head,
        );
    }
    true
}

/// Why the calculator cannot run a query: a head that is not bare
/// (an anchor, a step, a correlation), or a command of the graph's
/// layer in its pipeline (the registry says which).
fn calc_refuses(query: &Query) -> Option<String> {
    if !is_bare(query) {
        return Some(no_arbor("the query's head"));
    }
    query.pipeline.iter().find_map(|c| match c {
        Command::Func(call) | Command::Agg(call)
            if crate::syntax::registry::layer(&call.name)
                == Some(crate::syntax::registry::Layer::Node) =>
        {
            Some(no_arbor(&format!("the command `{}`", call.name)))
        }
        _ => None,
    })
}

impl Host for Calc {
    fn graph_size(&self, _: &[()], _: &crate::graph::edges::GraphTable, _: &()) -> (usize, usize) {
        (0, 0)
    }
    fn ext_at(&self, _: NodeId) {}
    fn graph_reduce(
        &self,
        _: &[()],
        _: &crate::graph::edges::GraphTable,
        _: &[usize],
        _: &(),
    ) -> Result<Value, String> {
        Err(no_arbor("the graph library"))
    }
    fn graph_bound(&self) -> usize {
        10_000_000
    }
    fn graph_declarations(&self) -> Vec<crate::graph::edges::GraphDeclaration> {
        Vec::new()
    }
    fn graph_measure(&self, _: &str, _: &str, _: &str, _: &[()]) -> Option<Vec<Value>> {
        None
    }
    fn store_graph_measure(&self, _: &str, _: &str, _: &str, _: &[()], _: &[Value]) {}
    type Ext = ();
    type Trace = ();

    fn root_ext(&self) {}
    fn unplaced_ext(&self) {}
    fn absent_ext(&self) {}
    fn placed(&self, _: &()) -> bool {
        false
    }
    // (the calculator's query opens with a head and never navigates:
    // a core field read there is on no node and is told, as the same
    // query is told over a source; lang's word of 2026-12-08)
    fn at_head(&self, _: &()) -> bool {
        true
    }
    // (and a reduction's thread there is told the head's words, as
    // every thread of a calculation is)
    fn off_node(&self, _: &()) -> Option<crate::value::ambient::OffNode> {
        Some(crate::value::ambient::OffNode::Head)
    }
    fn scale_of(&self, expr: &str) -> Option<(f64, String)> {
        // The units a model gave the run first (`qc --model`,
        // installed by [`with_units_of`](crate::with_units_of)), as a
        // run over an arbor reads them; the built-in ones otherwise.
        // (It read the built-in table alone, so a unit the parser
        // knew from the model was unknown to the run: `3_U + 2_in`
        // answered the sum in metres under the name `U`.)
        crate::value::ambient::unit_scale(expr)
            .unwrap_or_else(|| crate::value::quantity::scale_expr(expr))
    }
    fn property_of(&self, _: &(), _: &str) -> Option<Value> {
        None
    }
    fn property_names_of(&self, _: &()) -> Vec<String> {
        Vec::new()
    }
    fn properties_of(&self, _: &()) -> Vec<(String, Value)> {
        Vec::new()
    }
    fn prefetch(&self, _: &[Thread<()>], _: &[&str]) {}
    fn prov_at(&self, _: &()) -> Prov {
        Prov::at(Position::default(), command_now())
    }
    fn origin_at(&self, _: &()) -> Origin {
        Origin {
            command: command_now(),
            ..Origin::default()
        }
    }
    fn quantifier_bound(&self) -> usize {
        // the run's bound first (`--quantifier-bound`), as the graph
        // host takes it; the bare adapter's only without one
        quantifier_bound(&crate::graph::adapter::Bare)
    }
    // (the node of the head's thread, `$$_`: null, as over a source,
    // where the thread stands on no node either)
    fn node_ref(&self, _: &()) -> Option<Value> {
        None
    }
    fn node_form(&self, _: &()) -> Option<crate::syntax::expand::Form> {
        None
    }
    fn prose_between(&self, _: &(), _: Option<&()>) -> Option<String> {
        None
    }
    fn witnessed(&self, _: &()) -> bool {
        false
    }
    fn node_scalar(&self, _: &()) -> Value {
        Value::Null
    }
    fn project(&self, _: &(), _: &Projection) -> Value {
        Value::Null
    }
    fn origins_meta(&self, o: &Origins, key: &str) -> Option<Value> {
        origins_meta(&crate::graph::adapter::Bare, o, key)
    }
    fn rel(
        &self,
        _: &(),
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        _: &(),
        _: Scope<'_, ()>,
    ) -> Vec<Value> {
        if !calc_reads_the_thread(steps, anchor, projection) {
            record_refusal(no_arbor("a path"));
        }
        Vec::new()
    }
    fn rel_threads(
        &self,
        _: &(),
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        _: &(),
        _: Scope<'_, ()>,
    ) -> Vec<((), Option<Value>, Prov)> {
        if !calc_reads_the_thread(steps, anchor, projection) {
            record_refusal(no_arbor("a path"));
        }
        Vec::new()
    }
    fn ctx(
        &self,
        _: &(),
        _: Option<usize>,
        _: &[PathElem],
        _: Option<&Projection>,
        _: &(),
        _: Scope<'_, ()>,
    ) -> Vec<Value> {
        record_refusal(no_arbor("a context accessor"));
        Vec::new()
    }
    fn edges(&self, _: Scope<'_, ()>, _: Option<&Projection>) -> Vec<Value> {
        vec![Value::list(Vec::new())]
    }
    fn edge(&self, _: Scope<'_, ()>, _: Option<&Projection>) -> Vec<Value> {
        vec![Value::Null]
    }
    fn capsae(&self, scope: Scope<'_, ()>, _: Option<&Projection>) -> Vec<Value> {
        let Some(peers) = scope.context() else {
            return vec![Value::Null];
        };
        vec![peers.whole(crate::pipeline::Whole::Topics, || {
            Value::list(
                peers
                    .caps
                    .iter()
                    .map(|p| {
                        self.note_peer(p, crate::pipeline::Whole::Topics);
                        p.topic.clone().unwrap_or(Value::Null)
                    })
                    .collect(),
            )
        })]
    }
    fn note_peer(&self, peer: &Thread<()>, _: crate::pipeline::Whole) {
        // (a calculation has no node: a topic's origins or none)
        if peer.topic.is_some() {
            note_all(&peer.prov.origins);
        }
    }
    fn positions(&self, scope: Scope<'_, ()>, projection: Option<&Projection>) -> Vec<Value> {
        // The plural of `$$_` and of a read of the thread's node,
        // each null on the head's thread: a null for each peer, and
        // a read told as the single one is. (It was refused, "the
        // positions '@@_' names a node", where `qua` with no source
        // answers; the calculator is `qua` after the expression
        // head.)
        let Some(peers) = scope.context() else {
            return vec![Value::Null];
        };
        if let Some(p) = projection {
            for _ in &peers.caps {
                crate::value::ambient::read_off_node(
                    crate::syntax::unparse::projection(p),
                    crate::value::ambient::OffNode::Head,
                );
            }
        }
        vec![Value::list(vec![Value::Null; peers.caps.len()])]
    }
    fn operand_keys(&self, _: &(), _: &Operand, _: &(), _: Scope<'_, ()>) -> Vec<()> {
        record_refusal(no_arbor("a node read"));
        Vec::new()
    }
    fn restate(&self, _: &Scope<'_, ()>, _: &()) {}
    fn graft(&self, _: &str, _: Option<&str>) -> Option<Result<(), crate::GraftRefusal>> {
        None
    }
    fn graft_at(&self, _: &(), _: Option<&str>) -> Option<Result<(), crate::GraftRefusal>> {
        None
    }
    fn exists_binding(
        &self,
        ext: &(),
        conds: &[&PredExpr],
        trace: &(),
        scope: Scope<'_, ()>,
    ) -> bool {
        // No witness to search: the conditions hold or do not.
        conds
            .iter()
            .all(|e| eval_pred_expr(self, ext, e, trace, scope))
    }
    fn subcontext_traced(
        &self,
        body: &Query,
        _: &(),
        _: &(),
        outer: Option<&Scope<'_, ()>>,
    ) -> (Value, Prov) {
        let (caps, projected) = eval_bare(body, self, outer);
        if projected {
            let mut vs: Vec<(Value, Prov)> = caps
                .into_iter()
                .map(|c| (c.topic.clone().unwrap_or(Value::Null), c.prov))
                .collect();
            match vs.len() {
                0 => (Value::Null, Prov::default()),
                1 => vs.pop().unwrap(),
                _ => {
                    let (values, provs): (Vec<Value>, Vec<Prov>) = vs.into_iter().unzip();
                    (Value::list(values), Prov::list(provs))
                }
            }
        } else {
            (Value::Int(caps.len() as i64), Prov::default())
        }
    }
    fn navigate(
        &self,
        _: &Branch,
        _: Vec<Thread<()>>,
        _: &(),
        _: Option<&Scope<'_, ()>>,
        _: Option<&Peers<()>>,
    ) -> Vec<Thread<()>> {
        record_refusal(no_arbor("a navigation command"));
        Vec::new()
    }
    fn node_to_json(&self, _: &()) -> Value {
        Value::Null
    }
    fn node_to_json_text(&self, _: &()) -> String {
        "null".to_string()
    }
    fn node_to_xml(&self, _: &()) -> String {
        String::new()
    }
    fn is_table_node(&self, _: &()) -> bool {
        false
    }
    fn node_table(&self, _: &(), _: &crate::graph::tabula::ReadOptions) -> Result<Table, String> {
        Err(no_arbor("a table of a node"))
    }
    fn render_node(&self, _: &(), _: &str) -> String {
        String::new()
    }
    fn value_to_xml(&self, v: &Value, tag: &str) -> String {
        value_to_xml(v, tag)
    }
    fn render_values(&self, values: &[Value], kind: &str) -> String {
        let kind = crate::graph::koine::Render::from_name(kind)
            .expect("command names are valid render names");
        crate::graph::koine::render_values(values, kind)
    }
    fn render_tree(
        &self,
        _: &[()],
        _: &crate::graph::tree::TreeSpec,
        _: &dyn Fn(&(), &Operand) -> Value,
    ) -> Result<String, String> {
        Err(no_arbor("the command `tree`"))
    }
    fn graph_table(
        &self,
        _: &[()],
        what: &crate::graph::edges::GraphTable,
        _: &(),
    ) -> Result<Table, String> {
        Err(no_arbor(match what {
            crate::graph::edges::GraphTable::Edges(_) => "the command `edges`",
            crate::graph::edges::GraphTable::Nodes => "the command `nodes`",
            _ => "the graph library",
        }))
    }
    fn graph_values(
        &self,
        _: &[()],
        _: &crate::graph::edges::GraphTable,
        _: &[()],
        _: &(),
    ) -> Result<Vec<Value>, String> {
        Err(no_arbor("the graph library"))
    }
}

/// Evaluate a query at the calculator: the values it ends with. A
/// query that is not bare (an anchor, a step, a correlation) runs as
/// the pipeline over nothing and is refused where it names a node.
pub fn eval_calc(query: &Query, options: Option<Run>) -> Vec<Value> {
    let (caps, _) = calc_threads(query, options);
    caps.into_iter()
        .map(|c| c.topic.unwrap_or(Value::Null))
        .collect()
}

/// The calculator's run: its threads and whether the pipeline
/// projected; no thread, and the refusal recorded, for a query the
/// calculator cannot run.
fn calc_threads(query: &Query, options: Option<Run>) -> (Vec<crate::thread::Thread<()>>, bool) {
    let _run = enter(options);
    if let Some(why) = calc_refuses(query) {
        record_refusal(why);
        return (Vec::new(), false);
    }
    eval_bare(query, &Calc, None)
}

/// The traced form: every value with its provenance, for the kaiv
/// output and the saved results.
pub fn eval_calc_traced(query: &Query, options: Option<Run>) -> Vec<Traced> {
    let (caps, projected) = calc_threads(query, options);
    // (the calculator's threads stand on no node)
    traced(
        caps,
        projected,
        |_| Origin::default().position.into(),
        |_| true,
    )
}

/// A provenance entry as a record, in the one shape it has on a
/// node and on a value (spec: Data Provenance):
/// `%(source; path; field; instant; instant-from; dpid; node-digest;
/// ancestry-digest; subtree-digest; claim; count; at-most; query)`,
/// absent components null. `field` is the property a value was read
/// from, the three digests are those of the entry's node, each null
/// where the run did not ask for it (spec: Digests; they stand after
/// `dpid`, in the order the string writes them), and `count`,
/// `at-most` and `query` belong to the entry that stands for many.
/// Until 0.78 the record had `source; path; instant; instant-from;
/// dpid`, and until 0.80 no digest.
pub(crate) fn prov_record(p: &Provenance) -> Value {
    let text = |s: &Option<String>| s.clone().map_or(Value::Null, Value::Str);
    Value::record(vec![
        ("source".to_string(), text(&p.source)),
        ("path".to_string(), text(&p.path)),
        ("field".to_string(), text(&p.field)),
        (
            "instant".to_string(),
            p.instant
                .map_or(Value::Null, |(secs, nanos, offset_min)| Value::Instant {
                    secs,
                    nanos,
                    offset_min,
                    calendar: Default::default(),
                }),
        ),
        (
            "instant-from".to_string(),
            p.instant_from
                .map_or(Value::Null, |f| Value::Str(f.name().to_string())),
        ),
        ("dpid".to_string(), text(&p.dpid)),
        ("node-digest".to_string(), text(&p.node_digest)),
        ("ancestry-digest".to_string(), text(&p.ancestry_digest)),
        ("subtree-digest".to_string(), text(&p.subtree_digest)),
        ("claim".to_string(), text(&p.claim)),
        (
            "count".to_string(),
            p.count.map_or(Value::Null, |n| Value::Int(n as i64)),
        ),
        (
            "at-most".to_string(),
            p.at_most.map_or(Value::Null, Value::Bool),
        ),
        ("query".to_string(), text(&p.query)),
    ])
}

/// A provenance string read into the list of its entries
/// (`decode(provenance)`; spec: The Provenance Layer): a record for
/// each entry with the parts that the entry holds and no field for a
/// part that the string does not have, as a layer with structure
/// writes its entry, a list whatever the number of entries. Null for
/// a text that is no provenance string.
pub(crate) fn provenance_read(text: &str) -> Value {
    let Some(entries) = Provenance::read_list(text) else {
        return Value::Null;
    };
    Value::list(
        entries
            .iter()
            .map(|p| {
                let Value::Record(fields) = prov_record(p) else {
                    unreachable!("prov_record builds a record")
                };
                Value::record(
                    fields
                        .into_iter()
                        .filter(|(_, v)| !matches!(v, Value::Null))
                        .collect(),
                )
            })
            .collect(),
    )
}

/// An origin as its coordinate is answered: at the node its position
/// stands for. A node of a model's role has a number of its own,
/// which navigation alone sees, and stands for the source node it
/// aliases (identity is intrinsic, ruling 2026-11-06): `:id` answers
/// that node, an anchor `((!N))` stands on it, and "on a node the
/// origin is the node: its `:%origin:id` is its `:id`" (spec:
/// Provenance of a Value). The role's own number was answered, a
/// negative one, and an anchor on it stood nowhere without a word
/// (lang's finding P5 of 2026-12-07). The set keeps the position as
/// it was read, so a run that asks for no coordinate pays nothing.
pub(crate) fn intrinsic_origin(adapter: &impl ArborAdapter, o: Origin) -> Origin {
    Origin {
        position: adapter.intrinsic(NodeId::from(o.position)).into(),
        ..o
    }
}

/// An origin coordinate as a record: `%(id; command)`.
pub(crate) fn origin_record(o: Origin) -> Value {
    Value::record(vec![
        ("id".to_string(), Value::Int(o.position.0 as i64)),
        ("command".to_string(), Value::Int(o.command as i64)),
    ])
}
