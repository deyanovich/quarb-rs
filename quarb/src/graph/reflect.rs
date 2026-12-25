//! Reflection: the query arbor.
//!
//! A Quarb query is itself a tree — an arbor — so a parsed query can
//! be exposed through the same [`ArborAdapter`] surface every data
//! substrate implements, and Quarb can query Quarb:
//!
//! ```text
//! qua '//cmd::name' report.quarb
//! qua '//step[::axis = "//"] @| count' report.quarb
//! ```
//!
//! Node names are the reflection vocabulary (see the spec's
//! "Reflection: The Query Arbor"): `query`, `branch`, `step`,
//! `pipeline`, the command kinds (`cmd`, `agg`, `push`, `expr`,
//! `expr-push`, `subcontext`, `select`, `filter`, `recall`), the
//! predicate/operand kinds (`predicate`, `and`, `or`, `not`,
//! `compare`, `path`, `literal`, `arith`, `neg`, `parens`, `topic`,
//! `ordinal`, `context`), and `projection` / `trait`. Where a node
//! has a natural syntax spelling (an axis, an operator, a register
//! reference), the property carries the *spelling* — `::axis` is
//! `"//"`, `::op` is `"+"` — so introspection reads in the language's
//! own vocabulary.
//!
//! The vocabulary is **locked (v3)** and is a compatibility surface:
//! node kinds, property keys, and spellings keep their meaning;
//! growth is additive only (new kinds and keys may appear, existing
//! ones never change or vanish). v2 (2026-07-28) respelled the
//! resolution axes canonically (`-->` → `-->`, `<--` → `<--`, ruling
//! #14) and added the `--` axis; v1 consumers reading axis
//! spellings see the new canon. v3 (2026-11-03) spells a node kind
//! as the grammar's rule name with its underscores read as hyphens
//! (`label-index`, `session-record`, `session-read`, `session-push`;
//! the grammar keeps `label_index`), the kebab-case rule for every
//! name the engine invents. The root carries the version as
//! `:::vocabulary`, and [`QueryArbor::inventory`] exposes the
//! kind → property-key map for conformance checking (the
//! `vocabulary` test locks it). `param` is *reserved*: it names a
//! fragment parameter in the walker, but reflection sees expanded
//! queries, so it is never emitted.

use std::cell::RefCell;

use crate::QuarbError;
use crate::error::Result;
use crate::graph::adapter::{ArborAdapter, NodeId};
use crate::graph::host::QueryResult;
use crate::pipeline::gate;
use crate::syntax::ast::{
    Anchor, Arg, Axis, Branch, Command, ConcatMode, Group, Matcher, Operand, PathElem, PredExpr,
    Predicate, Projection, PushBody, Query, Reach, RefProp, RegRef, Step, TraitClause,
};
pub(crate) use crate::syntax::expand::{Answer, Expander, Form, MacroBinding, RegUsage};
use crate::value::Value;
use crate::{lexer, parser};

/// The reflected properties of a navigation anchor, shared by
/// `branch` nodes and `path` operand nodes. The v1 keys
/// (`anchored` for `^`, `mark` for `(name)`) are unchanged; the
/// mark-array anchors reflect additively: `mark-index` for `(N)`,
/// `mark-top` for `(.)`, `marks-all` for `(@)`, `marks-name` for
/// `(@name)`.
fn anchor_props(anchor: &Anchor) -> Vec<(String, Value)> {
    match anchor {
        Anchor::Current => Vec::new(),
        Anchor::Root => vec![("anchored".to_string(), Value::Bool(true))],
        Anchor::Mark(m) => vec![("mark".to_string(), Value::Str(m.clone()))],
        Anchor::MarkIndex(n) => {
            vec![("mark-index".to_string(), Value::Int(*n as i64))]
        }
        Anchor::MarkTop => vec![("mark-top".to_string(), Value::Bool(true))],
        Anchor::MarkBack(n) => vec![("mark-back".to_string(), Value::Int(*n as i64))],
        Anchor::MarksAll => vec![("marks-all".to_string(), Value::Bool(true))],
        Anchor::MarksNamed(m) => {
            vec![("marks-name".to_string(), Value::Str(m.clone()))]
        }
        Anchor::EdgeEnd(end) => vec![("edge-end".to_string(), Value::Str(end.name().to_string()))],
        // The id as a value where it is a literal, its spelling
        // otherwise.
        Anchor::Id(op) => vec![(
            "node-id".to_string(),
            match op.as_ref() {
                crate::syntax::ast::Operand::Lit(v @ Value::Int(_)) => v.clone(),
                other => Value::Str(crate::syntax::unparse::operand_text(other)),
            },
        )],
    }
}

/// One node of the reflected query tree.
struct RNode {
    /// The node kind — the edge name navigation matches.
    name: Option<String>,
    /// Named scalar facts (`::key`), spelled in query syntax where
    /// one exists.
    props: Vec<(String, Value)>,
    parent: Option<usize>,
    children: Vec<usize>,
    /// The construct the node stands for, grafted as a copy when a
    /// macro answers the node (design paper: a handle from each
    /// reflected node to its AST node).
    form: Option<Form>,
}

/// A parsed query exposed as an arbor.
pub struct QueryArbor {
    nodes: Vec<RNode>,
    /// The original query text (root `:::query`).
    source: String,
}

impl QueryArbor {
    /// Parse `text` as a Quarb query and reflect it.
    pub fn parse(text: &str) -> Result<Self> {
        let tokens = lexer::lex(text.trim())?;
        let query = parser::parse(&tokens)?;
        let mut arbor = QueryArbor {
            nodes: Vec::new(),
            source: text.trim().to_string(),
        };
        // A synthetic unnamed root wrapping the top-level query node,
        // matching the other document adapters.
        arbor.intern(None, Vec::new(), None);
        arbor.walk_query(&query, 0, None);
        Ok(arbor)
    }

    fn intern(
        &mut self,
        name: Option<&str>,
        props: Vec<(String, Value)>,
        parent: Option<usize>,
    ) -> usize {
        // A private binder (ruling 2026-11-25: `.&t`, read `$.&t`)
        // reflects under the name it was written with, without the
        // sigil and without the fresh number it runs under, and says
        // so in a property of its own, `private`: a push of any
        // kind, a mark, a read.
        let mut props = props;
        let mut private = false;
        for (key, value) in props.iter_mut() {
            if (key == "name" || key == "ref")
                && let Value::Str(text) = value
                && crate::syntax::ast::is_private_name(text)
            {
                *text = crate::syntax::ast::written_private(text);
                private = true;
            }
        }
        if private {
            props.push(("private".to_string(), Value::Bool(true)));
        }
        let id = self.nodes.len();
        self.nodes.push(RNode {
            name: name.map(str::to_string),
            props,
            parent,
            children: Vec::new(),
            form: None,
        });
        if let Some(p) = parent {
            self.nodes[p].children.push(id);
        }
        id
    }

    fn set_form(&mut self, id: usize, form: Form) {
        self.nodes[id].form = Some(form);
    }

    /// The handle on every node interned under `parent` since
    /// `from` that lacks one: the construct the walk just reflected.
    /// A node that set its own narrower form keeps it.
    fn attach(&mut self, parent: usize, from: usize, form: &dyn Fn() -> Form) {
        let ids: Vec<usize> = self.nodes[parent].children[from..].to_vec();
        for id in ids {
            if self.nodes[id].form.is_none() {
                self.nodes[id].form = Some(form());
            }
        }
    }

    /// The construct a node stands for, cloned.
    pub(crate) fn form_at(&self, node: NodeId) -> Option<Form> {
        self.nodes.get(node.0 as usize).and_then(|n| n.form.clone())
    }

    /// `::form` on every node interned under `parent` since
    /// `from` that lacks one: the construct's own canonical text
    /// (ruling 2026-11-03, draft 204: a macro body splices any
    /// reflected form back into query text). A node that stamped its
    /// own narrower form keeps it.
    fn stamp(&mut self, parent: usize, from: usize, form: &dyn Fn() -> String) {
        let mut text: Option<String> = None;
        let ids: Vec<usize> = self.nodes[parent].children[from..].to_vec();
        for id in ids {
            if self.nodes[id].props.iter().any(|(k, _)| k == "form") {
                continue;
            }
            let t = text.get_or_insert_with(form).clone();
            self.nodes[id]
                .props
                .push(("form".to_string(), Value::Str(t)));
        }
    }

    fn walk_query(&mut self, q: &Query, parent: usize, role: Option<&str>) -> usize {
        let mut props = vec![(
            "form".to_string(),
            Value::Str(crate::syntax::unparse::unparse(q)),
        )];
        if let Some(role) = role {
            props.push(("role".to_string(), Value::Str(role.to_string())));
        }
        if q.outer {
            props.push(("outer".to_string(), Value::Bool(true)));
        }
        if q.every {
            props.push(("every".to_string(), Value::Bool(true)));
        }
        let id = self.intern(Some("query"), props, Some(parent));
        self.set_form(id, Form::Query(q.clone()));
        for corr in &q.correlations {
            self.walk_query(corr, id, Some("correlation"));
        }
        for branch in &q.branches {
            self.walk_branch(branch, id);
        }
        if !q.pipeline.is_empty() {
            let text: Vec<String> = q
                .pipeline
                .iter()
                .map(crate::syntax::unparse::command)
                .collect();
            let pipe = self.intern(
                Some("pipeline"),
                vec![("form".to_string(), Value::Str(text.join(" ")))],
                Some(id),
            );
            self.set_form(pipe, Form::Pipeline(q.pipeline.clone()));
            for command in &q.pipeline {
                self.walk_command(command, pipe);
            }
        }
        id
    }

    fn walk_branch(&mut self, b: &Branch, parent: usize) {
        let mut props = anchor_props(&b.anchor);
        props.push((
            "form".to_string(),
            Value::Str(crate::syntax::unparse::branch(b)),
        ));
        let id = self.intern(Some("branch"), props, Some(parent));
        self.set_form(id, Form::Branch(b.clone()));
        for elem in &b.steps {
            self.walk_elem(elem, id);
        }
        if let Some(p) = &b.projection {
            self.walk_projection(p, id);
        }
        // the branch's own chain after its projection: each a `field`
        // (or a `value-meta`) or an `index` of the topic, as the same
        // read is over a pipe
        for c in &b.fields {
            if let Command::Expr(op) = c {
                self.walk_operand(op, id);
            }
        }
    }

    fn walk_elem(&mut self, e: &PathElem, parent: usize) {
        let from = self.nodes[parent].children.len();
        self.walk_elem_inner(e, parent);
        self.stamp(parent, from, &|| crate::syntax::unparse::elem(e));
        self.attach(parent, from, &|| Form::Elem(e.clone()));
    }

    fn walk_elem_inner(&mut self, e: &PathElem, parent: usize) {
        match e {
            PathElem::Hole(h) => self.walk_hole(h, parent),
            PathElem::Param(name) => {
                self.intern(
                    Some("param"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            PathElem::Mark(name) => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                self.intern(Some("mark"), props, Some(parent));
            }
            PathElem::Step(s) => self.walk_step(s, parent),
            PathElem::Group(g) => self.walk_group(g, parent),
            // A pattern push reflects with the pipeline kinds — it
            // IS a subcontext (or computed) push, in pattern
            // position.
            PathElem::Push { name, body } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                match body {
                    PushBody::Query(q) => {
                        let id = self.intern(Some("subcontext"), props, Some(parent));
                        self.walk_query(q, id, None);
                    }
                    PushBody::Expr(e) => {
                        let id = self.intern(Some("expr-push"), props, Some(parent));
                        self.walk_operand(e, id);
                    }
                }
            }
        }
    }

    fn walk_group(&mut self, g: &Group, parent: usize) {
        // the bounds of the count brace, wherever it stands among the
        // braces (they were read off the first brace: `{;300_EUR}{1;3}`
        // reflected a minimum of 0 and no maximum); a group with
        // budgets alone counts from zero with no ceiling
        let (min, max) = std::iter::once(&g.quant)
            .chain(g.more.iter())
            .find(|q| q.budget.is_none())
            .map_or((0, None), |q| (q.min, q.max));
        let mut props = vec![("min".to_string(), Value::Int(min as i64))];
        if let Some(max) = max {
            props.push(("max".to_string(), Value::Int(max as i64)));
        }
        if let Some(selector) = reach_selector(g.reach) {
            props.push(("reach".to_string(), Value::Str(selector.to_string())));
        }
        // the cost function of the last brace, the one the reach orders
        // by (spec: Def. Cost Function; the term "cost function", ruling
        // 2026-11-08); absent for the signed sum
        if let Some(function) = g.more.last().map_or(g.quant.function, |q| q.function) {
            props.push(("cost".to_string(), Value::Str(function.name().to_string())));
        }
        if !g.more.is_empty() {
            props.push(("braces".to_string(), Value::Int(1 + g.more.len() as i64)));
        }
        props.push((
            "form".to_string(),
            Value::Str(crate::syntax::unparse::group(g)),
        ));
        let id = self.intern(Some("group"), props, Some(parent));
        for alt in &g.alts {
            let text: String = alt.iter().map(crate::syntax::unparse::elem).collect();
            let alt_id = self.intern(
                Some("alt"),
                vec![("form".to_string(), Value::Str(text))],
                Some(id),
            );
            for elem in alt {
                self.walk_elem(elem, alt_id);
            }
        }
        for p in &g.predicates {
            self.walk_predicate(p, id);
        }
    }

    fn walk_step(&mut self, s: &Step, parent: usize) {
        let mut props = vec![
            ("axis".to_string(), Value::Str(axis_spelling(&s.axis))),
            (
                "matcher".to_string(),
                Value::Str(if s.labels.is_empty() {
                    matcher_text(&s.matcher)
                } else {
                    crate::syntax::unparse::labels(&s.labels)
                }),
            ),
            (
                "matcher-kind".to_string(),
                Value::Str(if s.labels.is_empty() {
                    matcher_kind(&s.matcher).to_string()
                } else if s.axis.is_link() {
                    "labels".to_string()
                } else {
                    "algebra".to_string()
                }),
            ),
        ];
        match &s.axis {
            Axis::Resolve { property, label } => {
                if let Some(p) = property {
                    props.push(("property".to_string(), Value::Str(p.clone())));
                }
                if let Some(h) = label {
                    props.push(("label".to_string(), Value::Str(h.clone())));
                }
            }
            Axis::ReverseResolve {
                label,
                scope,
                property,
            } => {
                match property {
                    RefProp::Named(p) => {
                        props.push(("property".to_string(), Value::Str(p.clone())))
                    }
                    RefProp::Any => props.push(("property".to_string(), Value::Str("*".into()))),
                    RefProp::Default => {}
                }
                if let Some(h) = label {
                    props.push(("label".to_string(), Value::Str(h.clone())));
                }
                if let Some(sp) = scope {
                    props.push((
                        "scope".to_string(),
                        Value::Str(sp.0.iter().map(crate::syntax::unparse::elem).collect()),
                    ));
                }
            }
            Axis::ValueMatch {
                property,
                scope,
                target,
            } => {
                props.push(("property".to_string(), Value::Str(property.clone())));
                props.push(("target".to_string(), Value::Str(target.clone())));
                if let Some(sp) = scope {
                    props.push((
                        "scope".to_string(),
                        Value::Str(sp.0.iter().map(crate::syntax::unparse::elem).collect()),
                    ));
                }
            }
            _ => {}
        }
        // A metadata step is written as the two characters together,
        // `^\` (spec: the metadata step), and the unparse of a step
        // leaves the `^` to the anchor that stands before it in a
        // path: alone, the step's text was `\note`, which read as a
        // query is the parent step (the review of 2026-12-17, graph
        // W5). The reflected step's form is the step as written,
        // as its `::axis` is.
        let form = match s.axis {
            Axis::Metadata => format!("^{}", crate::syntax::unparse::step(s)),
            _ => crate::syntax::unparse::step(s),
        };
        props.push(("form".to_string(), Value::Str(form)));
        let id = self.intern(Some("step"), props, Some(parent));
        for t in &s.traits {
            self.walk_trait(t, id);
        }
        for p in &s.predicates {
            self.walk_predicate(p, id);
        }
    }

    /// A typed projector's node (draft 166): a `projection` with its
    /// kind, its key and the `type` word; the unit trait as a value
    /// rides the same node (ruling 2026-11-08).
    fn walk_typed(&mut self, inner: &Operand, word: String, parent: usize) {
        let (kind, key): (&str, Option<String>) = match inner {
            Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
                ("core", Some(name.clone()))
            }
            Operand::Rel {
                projection: Some(p),
                ..
            } => match p {
                Projection::Property(k) => ("property", k.clone()),
                Projection::CoreMeta(k) => ("core", Some(k.clone())),
                Projection::AdapterMeta(k) => ("adapter", Some(k.clone())),
            },
            _ => ("core", None),
        };
        let mut props = vec![("kind".to_string(), Value::Str(kind.to_string()))];
        if let Some(k) = key {
            props.push(("key".to_string(), Value::Str(k)));
        }
        props.push(("type".to_string(), Value::Str(word)));
        self.intern(Some("projection"), props, Some(parent));
    }

    fn walk_trait(&mut self, t: &TraitClause, parent: usize) {
        let alts = Value::list(t.alts.iter().map(|a| Value::Str(a.clone())).collect());
        let id = self.intern(
            Some("trait"),
            vec![
                ("alts".to_string(), alts),
                (
                    "form".to_string(),
                    Value::Str(crate::syntax::unparse::trait_suffix(std::slice::from_ref(
                        t,
                    ))),
                ),
            ],
            Some(parent),
        );
        self.set_form(id, Form::Trait(t.clone()));
    }

    fn walk_predicate(&mut self, p: &Predicate, parent: usize) {
        let from = self.nodes[parent].children.len();
        self.walk_predicate_inner(p, parent);
        self.stamp(parent, from, &|| crate::syntax::unparse::predicate(p));
        self.attach(parent, from, &|| Form::Predicate(p.clone()));
    }

    fn walk_predicate_inner(&mut self, p: &Predicate, parent: usize) {
        match p {
            Predicate::Index(n) => {
                self.intern(
                    Some("predicate"),
                    vec![
                        ("kind".to_string(), Value::Str("index".to_string())),
                        ("value".to_string(), Value::Int(*n)),
                    ],
                    Some(parent),
                );
            }
            Predicate::Range(from, to, stride) => {
                let mut props = vec![("kind".to_string(), Value::Str("range".to_string()))];
                if let Some(f) = from {
                    props.push(("from".to_string(), Value::Int(*f)));
                }
                if let Some(t) = to {
                    props.push(("to".to_string(), Value::Int(*t)));
                }
                if let Some(s) = stride {
                    props.push(("stride".to_string(), Value::Int(*s)));
                }
                self.intern(Some("predicate"), props, Some(parent));
            }
            // a range with a parameter for a bound, as a fragment body
            // holds it before the invocation resolves it: the range
            // kind, the bounds as spelled
            Predicate::RangeForm(from, to) => {
                let spelled = |b: &crate::syntax::ast::Bound| match b {
                    crate::syntax::ast::Bound::Open => None,
                    crate::syntax::ast::Bound::Int(n) => Some(Value::Int(*n)),
                    crate::syntax::ast::Bound::Param(p) => Some(Value::Str(format!("${p}"))),
                };
                let mut props = vec![("kind".to_string(), Value::Str("range".to_string()))];
                if let Some(f) = spelled(from) {
                    props.push(("from".to_string(), f));
                }
                if let Some(t) = spelled(to) {
                    props.push(("to".to_string(), t));
                }
                self.intern(Some("predicate"), props, Some(parent));
            }
            Predicate::Expr(e) => {
                let id = self.intern(
                    Some("predicate"),
                    vec![("kind".to_string(), Value::Str("expr".to_string()))],
                    Some(parent),
                );
                self.walk_pred_expr(e, id);
            }
            Predicate::Positions(items) => {
                let id = self.intern(
                    Some("predicate"),
                    vec![("kind".to_string(), Value::Str("positions".to_string()))],
                    Some(parent),
                );
                for p in items {
                    self.walk_predicate(p, id);
                }
            }
            Predicate::Computed(o) => {
                let id = self.intern(
                    Some("predicate"),
                    vec![("kind".to_string(), Value::Str("computed".to_string()))],
                    Some(parent),
                );
                self.walk_operand(o, id);
            }
        }
    }

    fn walk_pred_expr(&mut self, e: &PredExpr, parent: usize) {
        let from = self.nodes[parent].children.len();
        self.walk_pred_expr_inner(e, parent);
        self.stamp(parent, from, &|| crate::syntax::unparse::pred_expr(e));
        self.attach(parent, from, &|| Form::PredExpr(e.clone()));
    }

    fn walk_pred_expr_inner(&mut self, e: &PredExpr, parent: usize) {
        match e {
            PredExpr::Or(a, b) => {
                let id = self.intern(Some("or"), Vec::new(), Some(parent));
                self.walk_pred_expr(a, id);
                self.walk_pred_expr(b, id);
            }
            PredExpr::And(a, b) => {
                let id = self.intern(Some("and"), Vec::new(), Some(parent));
                self.walk_pred_expr(a, id);
                self.walk_pred_expr(b, id);
            }
            PredExpr::Not(a) => {
                let id = self.intern(Some("not"), Vec::new(), Some(parent));
                self.walk_pred_expr(a, id);
            }
            PredExpr::Compare(l, op, r, _) => {
                let id = self.intern(
                    Some("compare"),
                    vec![("op".to_string(), Value::Str(op.symbol().to_string()))],
                    Some(parent),
                );
                self.walk_operand(l, id);
                self.walk_operand(r, id);
            }
            PredExpr::Chain(operands, ops, _) => {
                let ops = ops
                    .iter()
                    .map(|op| Value::Str(op.symbol().to_string()))
                    .collect();
                let id = self.intern(
                    Some("chain"),
                    vec![("ops".to_string(), Value::list(ops))],
                    Some(parent),
                );
                for o in operands {
                    self.walk_operand(o, id);
                }
            }
            // A bare truthy operand *is* the predicate; no wrapper.
            PredExpr::Truthy(o) => {
                self.walk_operand(o, parent);
            }
        }
    }

    fn walk_operand(&mut self, o: &Operand, parent: usize) {
        let from = self.nodes[parent].children.len();
        self.walk_operand_inner(o, parent);
        self.stamp(parent, from, &|| crate::syntax::unparse::operand_text(o));
        self.attach(parent, from, &|| Form::Operand(o.clone()));
    }

    fn walk_operand_inner(&mut self, o: &Operand, parent: usize) {
        match o {
            // the glued recall reflects as the pipe form it stands for
            Operand::Apply { base, reg, shot } => {
                let command = match shot {
                    Some(shot) => Command::SpliceAs {
                        reg: reg.clone(),
                        shot: *shot,
                    },
                    None => Command::Splice(reg.clone()),
                };
                let piped = Operand::Piped {
                    expr: base.clone(),
                    commands: vec![command],
                };
                self.walk_operand_inner(&piped, parent);
            }
            // A pattern literal reflects as one node whose ::form is
            // the canonical tight spelling (stars outside quotes).
            Operand::Pattern(segs) => {
                let props = vec![(
                    "form".to_string(),
                    Value::Str(crate::syntax::unparse::operand_text(o)),
                )];
                let id = self.intern(Some("pattern"), props, Some(parent));
                for seg in segs {
                    match seg {
                        crate::syntax::ast::PatSeg::Star => {
                            self.intern(
                                Some("star"),
                                vec![("form".to_string(), Value::Str("*".to_string()))],
                                Some(id),
                            );
                        }
                        crate::syntax::ast::PatSeg::Lit(t) => {
                            self.intern(
                                Some("literal"),
                                vec![
                                    ("value".to_string(), Value::Str(t.clone())),
                                    ("type".to_string(), Value::Str("text".to_string())),
                                    (
                                        "form".to_string(),
                                        Value::Str(crate::syntax::unparse::literal(&Value::Str(
                                            t.clone(),
                                        ))),
                                    ),
                                ],
                                Some(id),
                            );
                        }
                    }
                }
            }
            Operand::Match {
                scrutinee,
                arms,
                other,
            } => {
                let id = self.intern(Some("match"), Vec::new(), Some(parent));
                self.walk_operand(scrutinee, id);
                for (test, regex, result) in arms {
                    let test_text = match test {
                        Operand::Lit(Value::Str(pat)) if *regex => {
                            crate::syntax::unparse::regex_literal(pat, true)
                        }
                        _ => crate::syntax::unparse::operand_text(test),
                    };
                    let mut props = vec![(
                        "form".to_string(),
                        Value::Str(format!(
                            "{test_text} ? {}",
                            crate::syntax::unparse::operand_text(result)
                        )),
                    )];
                    if *regex {
                        props.push(("regex".to_string(), Value::Bool(true)));
                    }
                    let arm = self.intern(Some("when"), props, Some(id));
                    self.walk_operand(test, arm);
                    self.walk_operand(result, arm);
                }
                self.walk_operand(other, id);
            }
            Operand::Rel {
                steps,
                projection,
                anchor,
            } => {
                let id = self.intern(Some("path"), anchor_props(anchor), Some(parent));
                for e in steps {
                    self.walk_elem(e, id);
                }
                if let Some(p) = projection {
                    self.walk_projection(p, id);
                }
            }
            // a template expansion (design paper: the quasiquote):
            // its text as the form, its expression beneath
            Operand::Hole(h) => self.walk_hole(h, parent),
            // the quarq literal: its source, the body's commands as
            // its children (spec: Quarqs)
            Operand::Lit(Value::Quarq(q)) => {
                let id = self.intern(
                    Some("quarq"),
                    vec![("source".to_string(), Value::Str(q.source.clone()))],
                    Some(parent),
                );
                for st in q.body.iter() {
                    self.walk_command(st, id);
                }
            }
            Operand::Lit(v) => {
                self.intern(
                    Some("literal"),
                    vec![
                        ("value".to_string(), v.clone()),
                        ("type".to_string(), Value::Str(type_name(v).to_string())),
                    ],
                    Some(parent),
                );
            }
            Operand::Arith { op, left, right } => {
                // the operator as written (one spelling, which the
                // constructor reads back: `ArithOp::from_symbol`)
                let spelling = op.symbol();
                let id = self.intern(
                    Some("arith"),
                    vec![("op".to_string(), Value::Str(spelling.to_string()))],
                    Some(parent),
                );
                self.walk_operand(left, id);
                self.walk_operand(right, id);
            }
            // `a ++ b` reflects as `concat` over its two sides;
            // `overwrite` marks `++!`, `item` marks `+@+`.
            Operand::Concat { mode, left, right } => {
                let props = match mode {
                    ConcatMode::Merge => Vec::new(),
                    ConcatMode::Overwrite => vec![("overwrite".to_string(), Value::Bool(true))],
                    ConcatMode::Keep => vec![("keep".to_string(), Value::Bool(true))],
                    ConcatMode::Item => vec![("item".to_string(), Value::Bool(true))],
                };
                let id = self.intern(Some("concat"), props, Some(parent));
                self.walk_operand(left, id);
                self.walk_operand(right, id);
            }
            // The row on a concatenation's right reflects as the
            // record it spells: a named item as its name and value,
            // a positional one as its value alone.
            Operand::Row(items) => {
                let id = self.intern(Some("record-with"), Vec::new(), Some(parent));
                for (name, item) in items {
                    if let Some(n) = name {
                        self.walk_args(&[Arg::Lit(Value::Str(n.text.clone()))], id);
                    }
                    self.walk_operand(item, id);
                }
            }
            Operand::Neg(inner) => {
                let id = self.intern(Some("neg"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // the bare negation before an operator: the `not` a
            // condition's own negation reflects as, over the atom
            Operand::Not(inner, _) => {
                let id = self.intern(Some("not"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // a deprecated doubled form is the operand it reads
            Operand::Doubled { inner, .. } => self.walk_operand(inner, parent),
            Operand::Desc(inner) => {
                let id = self.intern(Some("desc"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // a projection read through the node a value names:
            // `through`, its `key` the projection's name
            Operand::Through { base, projection } => {
                let key = match projection {
                    Projection::Property(Some(k))
                    | Projection::CoreMeta(k)
                    | Projection::AdapterMeta(k) => k.clone(),
                    Projection::Property(None) => String::new(),
                };
                let id = self.intern(
                    Some("through"),
                    vec![("key".to_string(), Value::Str(key))],
                    Some(parent),
                );
                self.walk_operand(base, id);
            }
            // the projection operator: `project`, its `shape` the
            // constructor's sigil (list, record, table, expr), the
            // base first and the shape's operands after it
            Operand::Projected { base, shape } => {
                let (kind, items): (&str, Vec<&Operand>) = match shape {
                    crate::syntax::ast::ProjShape::Columns { items, index, .. } => (
                        "table",
                        items
                            .iter()
                            .map(|(_, o)| o)
                            .chain(index.iter().map(|b| &**b))
                            .collect(),
                    ),
                    // a key held after two or three colons: the shape
                    // says the level, the key stands beneath
                    crate::syntax::ast::ProjShape::Key { level, key } => (
                        match level {
                            2 => "property-key",
                            _ => "metadata-key",
                        },
                        vec![&**key],
                    ),
                    crate::syntax::ast::ProjShape::Value(v) => (
                        match &**v {
                            Operand::List(_) => "list",
                            Operand::Piped { expr, commands }
                                if matches!(**expr, Operand::Topic)
                                    && matches!(commands.as_slice(), [Command::Func(c)] if c.name == "rec") =>
                            {
                                "record"
                            }
                            _ => "expr",
                        },
                        vec![&**v],
                    ),
                };
                let id = self.intern(
                    Some("project"),
                    vec![("shape".to_string(), Value::Str(kind.to_string()))],
                    Some(parent),
                );
                self.walk_operand(base, id);
                for item in items {
                    self.walk_operand(item, id);
                }
            }
            Operand::Spread(inner) => {
                let id = self.intern(Some("spread"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // `-:Cabin` — the item the star leaves out (0.78), by the
            // name it writes
            // (a list column's, `-:@tags`, says its sigil as a list
            // read does, in `shape`)
            Operand::MinusItem { name, list } => {
                let mut props = vec![("name".to_string(), Value::Str(name.clone()))];
                if *list {
                    props.push(("shape".to_string(), Value::Str("@".to_string())));
                }
                self.intern(Some("minus-item"), props, Some(parent));
            }
            // the gathering is the callee's input reading, no node
            Operand::Gathered(inner) => self.walk_operand(inner, parent),
            // `&::n` in a value's brackets: the projection beneath
            Operand::Deref(inner) => {
                let id = self.intern(Some("deref"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            Operand::Group(e) => {
                let id = self.intern(Some("parens"), Vec::new(), Some(parent));
                self.walk_pred_expr(e, id);
            }
            // `$,name` — the session read (draft 166); `%,` the memory
            Operand::Recall(RegRef::Session(name)) => {
                self.intern(
                    Some("session-read"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            Operand::Recall(RegRef::SessionRecord) => {
                self.intern(Some("session-record"), Vec::new(), Some(parent));
            }
            Operand::Recall(r) => {
                self.intern(
                    Some("recall"),
                    vec![("ref".to_string(), Value::Str(reg_spelling(r)))],
                    Some(parent),
                );
            }
            Operand::Topic => {
                self.intern(Some("topic"), Vec::new(), Some(parent));
            }
            // `_` — the cursor: the record of the two cursor
            // operands, reflected as that record is.
            Operand::Cursor => {
                let id = self.intern(Some("record-with"), Vec::new(), Some(parent));
                self.walk_operand(&Operand::Topic, id);
                self.walk_operand(
                    &Operand::Position(Box::new(Operand::Rel {
                        steps: Vec::new(),
                        projection: None,
                        anchor: Anchor::Current,
                    })),
                    id,
                );
            }
            Operand::Seed => {
                self.intern(Some("seed"), Vec::new(), Some(parent));
            }
            Operand::Field { base, name, .. } => {
                let id = self.intern(
                    Some("field"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
                self.walk_operand(base, id);
            }
            // `:Fare@{:Pclass}[-1]` — the windowed read: the field
            // read it stands on, with the selector as written under
            // `group`, as the windowed push reflects its own, and
            // the span a `span` child of the kind the push's has (a
            // single offset the kind `offset`, a range `range`)
            Operand::WindowedRead { column, keys, span } => {
                let mut props = vec![("name".to_string(), Value::Str(column.clone()))];
                if !keys.is_empty() {
                    props.push((
                        "group".to_string(),
                        Value::Str(crate::syntax::unparse::row_fold_selector(keys)),
                    ));
                }
                let id = self.intern(Some("field"), props, Some(parent));
                self.intern(Some("topic"), Vec::new(), Some(id));
                if let Some(span) = span {
                    use crate::syntax::ast::Span;
                    let (kind, from, to) = match *span {
                        Span::One(k) => ("offset", Some(k), Some(k)),
                        Span::Range(a, b) => ("range", a, b),
                    };
                    let mut props = vec![
                        (
                            "form".to_string(),
                            Value::Str(format!("[{}]", span.spelling())),
                        ),
                        ("kind".to_string(), Value::Str(kind.to_string())),
                    ];
                    if let Some(f) = from {
                        props.push(("from".to_string(), Value::Int(f)));
                    }
                    if let Some(t) = to {
                        props.push(("to".to_string(), Value::Int(t)));
                    }
                    self.intern(Some("span"), props, Some(id));
                }
            }
            // `t[[x; y]]` — the lookup by label (draft 166): the base,
            // then each label
            Operand::LabelIndex { base, labels } => {
                let id = self.intern(Some("label-index"), Vec::new(), Some(parent));
                self.walk_operand(base, id);
                for l in labels {
                    self.walk_operand(l, id);
                }
            }
            // A typed projector (draft 166) is a `projection` node
            // whatever its spelling, with its declared type as
            // `type` (`*` under the star); `map`'s bare trait body
            // has no key.
            Operand::Typed { inner, typing } => {
                let word = match typing.declared() {
                    // (a list column's read under its items' type,
                    // `:@marks<int>`, is of the list's type)
                    Some(t) => t.word().to_string(),
                    // the star; a level is a header's, never a trait
                    // written
                    None => "*".to_string(),
                };
                self.walk_typed(inner, word, parent);
            }
            // the unit trait as a value (ruling 2026-11-08): the same
            // node, its `type` the unit's word
            Operand::InUnit { inner, unit } => {
                self.walk_typed(inner, format!("_{unit}"), parent);
            }
            // the offset trait as a value: its `type` the offset's word
            Operand::InOffset { inner, minutes } => {
                self.walk_typed(inner, crate::value::offset_spelling(*minutes), parent);
            }
            // a type on a read as a value: its `type` the type's word
            Operand::InType { inner, ty, .. } => {
                self.walk_typed(inner, ty.word(), parent);
            }
            Operand::ValueMeta { base, key } => {
                // `:%provenance` / `:@origin`: the shape sigil and
                // the key apart.
                let (shape, bare) = match key.chars().next() {
                    Some(c @ ('%' | '@')) => (c.to_string(), key[1..].to_string()),
                    _ => (String::new(), key.clone()),
                };
                let id = self.intern(
                    Some("value-meta"),
                    vec![
                        ("key".to_string(), Value::Str(bare)),
                        ("shape".to_string(), Value::Str(shape)),
                    ],
                    Some(parent),
                );
                self.walk_operand(base, id);
            }
            Operand::PeerReg { at, reg } => {
                let id = self.intern(
                    Some("peer-reg"),
                    vec![("ref".to_string(), Value::Str(reg_spelling(reg)))],
                    Some(parent),
                );
                if let Some(at) = at {
                    self.walk_operand(at, id);
                }
            }
            Operand::NamedCaptures => {
                self.intern(Some("captures"), Vec::new(), Some(parent));
            }
            Operand::List(items) => {
                let id = self.intern(Some("list"), Vec::new(), Some(parent));
                for item in items {
                    self.walk_operand(item, id);
                }
            }
            Operand::Index { base, rows, cols } => {
                let id = self.intern(Some("index"), Vec::new(), Some(parent));
                self.walk_operand(base, id);
                // The brackets themselves do not reflect (an ordinal,
                // a range, a condition: the node says only that the
                // value is indexed). An expression that holds a
                // dereferenced projection does, beneath the index
                // after its base: `v[&::n + 1]` is the arithmetic
                // over the `deref`, the projection beneath that.
                for spec in std::iter::once(rows).chain(cols.as_ref()) {
                    if let crate::syntax::ast::IndexSpec::Expr(e) = spec
                        && crate::pipeline::operand::holds_deref(e)
                    {
                        self.walk_operand(e, id);
                    }
                }
            }
            Operand::Coalesce { left, right } => {
                let id = self.intern(Some("coalesce"), Vec::new(), Some(parent));
                self.walk_operand(left, id);
                self.walk_operand(right, id);
            }
            Operand::Range { from, to, step } => {
                // (a range open on one side, in brackets alone, says
                // which: its one bound is otherwise either)
                let props = match (from, to) {
                    (None, _) => vec![("open".to_string(), Value::Str("from".to_string()))],
                    (_, None) => vec![("open".to_string(), Value::Str("to".to_string()))],
                    _ => Vec::new(),
                };
                let id = self.intern(Some("range"), props, Some(parent));
                for bound in [from, to, step].into_iter().flatten() {
                    self.walk_operand(bound, id);
                }
            }
            // Sugar over a list: it reflects as the list it is.
            Operand::RecordArray { rows, .. } => {
                let id = self.intern(Some("list"), Vec::new(), Some(parent));
                for row in rows {
                    for (_, item) in row {
                        self.walk_operand(item, id);
                    }
                }
            }
            Operand::Table { rows, .. } => {
                let id = self.intern(Some("table"), Vec::new(), Some(parent));
                for row in rows {
                    match row {
                        crate::syntax::ast::TableRow::List(items) => {
                            for item in items {
                                self.walk_operand(item, id);
                            }
                        }
                        crate::syntax::ast::TableRow::Record(items) => {
                            for (_, item) in items {
                                self.walk_operand(item, id);
                            }
                        }
                    }
                }
            }
            Operand::Now => {
                self.intern(Some("now"), Vec::new(), Some(parent));
            }
            Operand::Edge { projection } => {
                let id = self.intern(Some("edge"), Vec::new(), Some(parent));
                if let Some(p) = projection {
                    self.walk_projection(p, id);
                }
            }
            Operand::Edges { projection } => {
                let id = self.intern(Some("edges"), Vec::new(), Some(parent));
                if let Some(p) = projection {
                    self.walk_projection(p, id);
                }
            }
            Operand::Topics => {
                self.intern(Some("topics"), Vec::new(), Some(parent));
            }
            Operand::Positions { projection } => {
                let id = self.intern(Some("positions"), Vec::new(), Some(parent));
                if let Some(p) = projection {
                    self.walk_projection(p, id);
                }
            }
            Operand::Matrix { node, full } => {
                let side = if *node { "node" } else { "value" };
                let view = if *full { "full" } else { "named" };
                self.intern(
                    Some("matrix"),
                    vec![
                        ("side".to_string(), Value::Str(side.to_string())),
                        ("view".to_string(), Value::Str(view.to_string())),
                    ],
                    Some(parent),
                );
            }
            // `#_` — the context table: the table view of the
            // context, a matrix of the cursor's side.
            Operand::CtxTable => {
                self.intern(
                    Some("matrix"),
                    vec![("side".to_string(), Value::Str("context".to_string()))],
                    Some(parent),
                );
            }
            Operand::Piped { expr, commands } => {
                let id = self.intern(Some("piped"), Vec::new(), Some(parent));
                self.walk_operand(expr, id);
                for st in commands {
                    self.walk_command(st, id);
                }
            }
            // a path with reads glued to its projection: the path,
            // and after it the reads, as the head of a query reflects
            // them (its branch, then the commands on what it projects)
            Operand::RelRead { rel, reads } => {
                self.walk_operand(rel, parent);
                for read in reads {
                    self.walk_command(read, parent);
                }
            }
            // Children in document order: condition, then, else.
            Operand::Cond { cond, then, other } => {
                let id = self.intern(Some("cond"), Vec::new(), Some(parent));
                self.walk_pred_expr(cond, id);
                self.walk_operand(then, id);
                self.walk_operand(other, id);
            }
            Operand::ThreadOrdinal => {
                self.intern(Some("ordinal"), Vec::new(), Some(parent));
            }
            // (`$THREAD` keeps `ordinal`, so reflected arbors of
            // earlier queries keep their shape)
            Operand::GroupOrdinal => {
                self.intern(Some("group-ordinal"), Vec::new(), Some(parent));
            }
            Operand::ThreadCount => {
                self.intern(Some("thread-count"), Vec::new(), Some(parent));
            }
            Operand::GroupCount => {
                self.intern(Some("group-count"), Vec::new(), Some(parent));
            }
            Operand::LocalOrdinal => {
                self.intern(Some("local-ordinal"), Vec::new(), Some(parent));
            }
            Operand::StepsTaken => {
                self.intern(Some("steps"), Vec::new(), Some(parent));
            }
            // `$iter`, `$steps2`, …: a fact of an enclosing
            // quantifier, by its word and its level (2026-11-21).
            // The list, `@total`, is the plural kind `facts`, as
            // `@_` is `topics` beside `topic`.
            Operand::WalkFact { fact, level } => {
                let props = vec![
                    ("name".to_string(), Value::Str(fact.word().to_string())),
                    ("level".to_string(), Value::Int(*level as i64)),
                ];
                let kind = match fact {
                    crate::syntax::ast::WalkFact::Totals => "facts",
                    _ => "fact",
                };
                self.intern(Some(kind), props, Some(parent));
            }
            Operand::Capture(n) => {
                self.intern(
                    Some("capture"),
                    vec![("group".to_string(), Value::Int(*n as i64))],
                    Some(parent),
                );
            }
            // Unreachable: reflection sees expanded queries only.
            Operand::Param(name) => {
                self.intern(
                    Some("param"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            // `$$__` — the invoking position (spec: The Cursor): one
            // `invoking` node per operand, its path or projection as
            // the child. Spelled `outer` before draft 152.
            Operand::Invoking(inner) => {
                let id = self.intern(Some("invoking"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // `$$_` — the position: a `position` node, its tail the
            // child.
            Operand::Position(inner) => {
                let id = self.intern(Some("position"), Vec::new(), Some(parent));
                self.walk_operand(inner, id);
            }
            // `$$0` — the driver: the bound node it is, a `context`
            // at index 0 with its tail's steps and projection.
            Operand::Driver(inner) => {
                let props = vec![("index".to_string(), Value::Int(0))];
                let id = self.intern(Some("context"), props, Some(parent));
                if let Operand::Rel {
                    steps, projection, ..
                } = &**inner
                {
                    for e in steps {
                        self.walk_elem(e, id);
                    }
                    if let Some(p) = projection {
                        self.walk_projection(p, id);
                    }
                }
            }
            // An interpolated string: text segments as literal
            // children, hole expressions as operand children, in
            // order.
            Operand::Interp(segs) => {
                let id = self.intern(Some("interp"), Vec::new(), Some(parent));
                for seg in segs {
                    match seg {
                        crate::syntax::ast::InterpSeg::Text(t) => {
                            self.intern(
                                Some("literal"),
                                vec![
                                    ("value".to_string(), Value::Str(t.clone())),
                                    ("type".to_string(), Value::Str("text".to_string())),
                                    (
                                        "form".to_string(),
                                        Value::Str(crate::syntax::unparse::literal(&Value::Str(
                                            t.clone(),
                                        ))),
                                    ),
                                ],
                                Some(id),
                            );
                        }
                        crate::syntax::ast::InterpSeg::Expr(e) => self.walk_operand(e, id),
                        // Ruling #34 wrappers: the strict expansion and
                        // the default hole, each holding its operand
                        // subtree (the default's fallback second).
                        crate::syntax::ast::InterpSeg::Strict(e, msg) => {
                            let mut props = vec![(
                                "form".to_string(),
                                Value::Str(format!(
                                    "${{{}:?{}}}",
                                    crate::syntax::unparse::operand_text(e),
                                    msg.as_deref().unwrap_or("")
                                )),
                            )];
                            if let Some(m) = msg {
                                props.push(("message".to_string(), Value::Str(m.clone())));
                            }
                            let hid = self.intern(Some("strict"), props, Some(id));
                            self.walk_operand(e, hid);
                        }
                        crate::syntax::ast::InterpSeg::Default(e, f) => {
                            let form = format!(
                                "${{{}:-{}}}",
                                crate::syntax::unparse::operand_text(e),
                                crate::syntax::unparse::operand_text(f)
                            );
                            let hid = self.intern(
                                Some("default"),
                                vec![("form".to_string(), Value::Str(form))],
                                Some(id),
                            );
                            self.walk_operand(e, hid);
                            self.walk_operand(f, hid);
                        }
                    }
                }
            }
            Operand::Ctx {
                index,
                steps,
                projection,
            } => {
                let mut props = Vec::new();
                if let Some(i) = index {
                    props.push(("index".to_string(), Value::Int(*i as i64)));
                }
                let id = self.intern(Some("context"), props, Some(parent));
                for e in steps {
                    self.walk_elem(e, id);
                }
                if let Some(p) = projection {
                    self.walk_projection(p, id);
                }
            }
        }
    }

    fn walk_projection(&mut self, p: &Projection, parent: usize) {
        let (kind, key) = match p {
            Projection::Property(k) => ("property", k.clone()),
            Projection::CoreMeta(k) => ("core", Some(k.clone())),
            Projection::AdapterMeta(k) => ("adapter", Some(k.clone())),
        };
        let mut props = vec![("kind".to_string(), Value::Str(kind.to_string()))];
        if let Some(k) = key {
            props.push(("key".to_string(), Value::Str(k)));
        }
        props.push((
            "form".to_string(),
            Value::Str(crate::syntax::unparse::projection(p)),
        ));
        let id = self.intern(Some("projection"), props, Some(parent));
        self.set_form(id, Form::Projection(p.clone()));
    }

    fn walk_command(&mut self, command: &Command, parent: usize) {
        let from = self.nodes[parent].children.len();
        self.walk_command_inner(command, parent);
        self.stamp(parent, from, &|| crate::syntax::unparse::command(command));
        self.attach(parent, from, &|| Form::Command(command.clone()));
    }

    fn walk_command_inner(&mut self, command: &Command, parent: usize) {
        match command {
            // `| ,name` — the session push (draft 166)
            Command::SessionPush(name) => {
                self.intern(
                    Some("session-push"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            // `| %,` — the session memory as a record
            Command::Recall(RegRef::SessionRecord) => {
                self.intern(Some("session-record"), Vec::new(), Some(parent));
            }
            Command::Recall(RegRef::Session(name)) => {
                self.intern(
                    Some("session-read"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            Command::Func(call) => {
                // An environment command carries its alias as `lib`: the
                // library it calls into (a mounted environment, or a
                // static library's declared prefix).
                let props = match crate::pipeline::env::split_env(&call.name) {
                    Some((alias, name)) => vec![
                        ("lib".to_string(), Value::Str(alias.to_string())),
                        ("name".to_string(), Value::Str(name.to_string())),
                    ],
                    None => vec![("name".to_string(), Value::Str(call.name.clone()))],
                };
                let id = self.intern(Some("cmd"), props, Some(parent));
                self.walk_args(&call.args, id);
            }
            Command::Agg(call) => {
                let props = match crate::pipeline::env::split_env(&call.name) {
                    Some((alias, name)) => vec![
                        ("lib".to_string(), Value::Str(alias.to_string())),
                        ("name".to_string(), Value::Str(name.to_string())),
                    ],
                    None => vec![("name".to_string(), Value::Str(call.name.clone()))],
                };
                let id = self.intern(Some("agg"), props, Some(parent));
                self.walk_args(&call.args, id);
            }
            Command::Nav(b) => {
                let id = self.intern(Some("nav"), Vec::new(), Some(parent));
                self.walk_branch(b, id);
            }
            Command::Push(name) => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                self.intern(Some("push"), props, Some(parent));
            }
            Command::Param { name, .. } => {
                self.intern(
                    Some("param"),
                    vec![("name".to_string(), Value::Str(name.clone()))],
                    Some(parent),
                );
            }
            Command::Hole { hole, .. } => self.walk_hole(hole, parent),
            Command::Subcontext { name, body } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                let id = self.intern(Some("subcontext"), props, Some(parent));
                self.walk_query(body, id, None);
            }
            // `| %(:a; :b)` — the record projector on the topic
            // (ruling 2026-11-01) reflects as the record command it
            // is in every reading but the list's: the vocabulary and
            // the bridges see `cmd rec`, as they did
            Command::Expr(Operand::Projected { base, shape })
                if matches!(**base, Operand::Topic)
                    && let crate::syntax::ast::ProjShape::Value(v) = shape
                    && let Operand::Piped { expr, commands } = &**v
                    && matches!(**expr, Operand::Topic)
                    && let [Command::Func(call)] = commands.as_slice()
                    && matches!(call.name.as_str(), "rec" | "record") =>
            {
                let id = self.intern(
                    Some("cmd"),
                    vec![("name".to_string(), Value::Str(call.name.clone()))],
                    Some(parent),
                );
                self.walk_args(&call.args, id);
            }
            Command::Expr(e) => {
                let id = self.intern(Some("expr"), Vec::new(), Some(parent));
                self.walk_operand(e, id);
            }
            Command::FieldsPush => {
                self.intern(Some("fields-push"), Vec::new(), Some(parent));
            }
            Command::ExprPush { name, expr } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                let id = self.intern(Some("expr-push"), props, Some(parent));
                self.walk_operand(expr, id);
            }
            Command::AggPush {
                name,
                body,
                regs,
                window,
                ..
            } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }

                // per partition: the selector as written, as the fold
                // reflects its own
                if !regs.is_empty() {
                    props.push((
                        "group".to_string(),
                        Value::Str(crate::syntax::unparse::fold_selector(regs)),
                    ));
                }
                let id = self.intern(Some("agg-push"), props, Some(parent));
                // The windowed push: its span and its condition are
                // children before the body. The span is the kind the
                // retired `@| window(-1..1)` had for its range: `from`
                // and `to`, an open end absent. A single offset is a
                // span of the kind `offset`, both its ends the offset:
                // the body is fed one neighbour as a value, not a
                // list of one.
                if let Some(w) = window {
                    use crate::syntax::ast::Span;
                    let (kind, from, to) = match w.span {
                        Span::One(k) => ("offset", Some(k), Some(k)),
                        Span::Range(a, b) => ("range", a, b),
                    };
                    let mut props = vec![
                        (
                            "form".to_string(),
                            Value::Str(format!("[{}]", w.span.spelling())),
                        ),
                        ("kind".to_string(), Value::Str(kind.to_string())),
                    ];
                    if let Some(f) = from {
                        props.push(("from".to_string(), Value::Int(f)));
                    }
                    if let Some(t) = to {
                        props.push(("to".to_string(), Value::Int(t)));
                    }
                    self.intern(Some("span"), props, Some(id));
                    if let Some(cond) = &w.cond {
                        let filter = self.intern(Some("filter"), Vec::new(), Some(id));
                        self.walk_pred_expr(cond, filter);
                    }
                }
                self.walk_operand(body, id);
            }
            Command::AggRecord { call, enriched } => {
                let props = if *enriched {
                    vec![("enriched".to_string(), Value::Bool(true))]
                } else {
                    Vec::new()
                };
                let id = self.intern(Some("agg-record"), props, Some(parent));
                self.walk_args(&call.args, id);
            }
            Command::AggExpr(e) => {
                let id = self.intern(Some("agg-expr"), Vec::new(), Some(parent));
                self.walk_operand(e, id);
            }
            Command::AggRecall(r) => {
                self.intern(
                    Some("agg-recall"),
                    vec![("ref".to_string(), Value::Str(reg_spelling(r)))],
                    Some(parent),
                );
            }
            // the thread filter is a `filter` whichever pipe it was
            // written after: `@| [cond]` (canonical, a condition in
            // select position) and `| [cond]` are one command to
            // whatever reads the query's arbor, the bridges and the
            // planner among them
            Command::Select(Predicate::Expr(e)) | Command::Filter(e) => {
                let id = self.intern(Some("filter"), Vec::new(), Some(parent));
                self.walk_pred_expr(e, id);
            }
            Command::Select(p) => {
                let id = self.intern(Some("select"), Vec::new(), Some(parent));
                self.walk_predicate(p, id);
            }
            Command::Recall(r) => {
                self.intern(
                    Some("recall"),
                    vec![("ref".to_string(), Value::Str(reg_spelling(r)))],
                    Some(parent),
                );
            }
            // `| &$.p` — the held quarq spliced at the recall
            Command::Splice(r) => {
                self.intern(
                    Some("splice"),
                    vec![("ref".to_string(), Value::Str(reg_spelling(r)))],
                    Some(parent),
                );
            }
            // `| &$.p!` / `| &$.p!!` — the suffixed appliers: the
            // splice kind with the suffix as spelled (`!!` was `#`
            // through vocabulary 5)
            Command::SpliceAs { reg: r, shot } => {
                self.intern(
                    Some("splice"),
                    vec![
                        ("ref".to_string(), Value::Str(reg_spelling(r))),
                        (
                            "as".to_string(),
                            Value::Str(if *shot { "!!" } else { "!" }.to_string()),
                        ),
                    ],
                    Some(parent),
                );
            }
            Command::RecordWith(call) => {
                let id = self.intern(Some("record-with"), Vec::new(), Some(parent));
                self.walk_args(&call.args, id);
            }
            Command::RecordPush {
                name,
                call,
                enriched,
            } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                if *enriched {
                    props.push(("enriched".to_string(), Value::Bool(true)));
                }
                let id = self.intern(Some("record-push"), props, Some(parent));
                self.walk_args(&call.args, id);
            }
            Command::Spread { outer } => {
                let props = if *outer {
                    vec![("outer".to_string(), Value::Bool(true))]
                } else {
                    Vec::new()
                };
                self.intern(Some("spread"), props, Some(parent));
            }
            Command::MapPipe(inner) => {
                let id = self.intern(Some("map"), Vec::new(), Some(parent));
                self.walk_command(inner, id);
            }
            // `@|{.g} count` — the fold by a regula: the command's own
            // node, with the selector as written under `group` (null,
            // absent, for the global fold)
            // The fold is its command's node, with the selector in
            // `group`. The node's form is the fold's own text, the
            // selector in it (`@|{.k} count`): the command beneath
            // is walked without its own stamp, which gave the node
            // the text after a bare pipe, `@| count`, and the form a
            // macro splices back lost the partition.
            Command::Fold { regs, command } => {
                let first = self.nodes.len();
                self.walk_command_inner(command, parent);
                if let Some(node) = self.nodes.get_mut(first) {
                    node.props.push((
                        "group".to_string(),
                        Value::Str(crate::syntax::unparse::fold_selector(regs)),
                    ));
                }
            }
            // `t |{:k} count` — the fold over the rows, as the fold
            // by a regula: the command's own node, the selector as
            // written under `group` (`:Sex; :Pclass`), the node's
            // form the fold's own text
            Command::RowFold { keys, command } => {
                let first = self.nodes.len();
                self.walk_command_inner(command, parent);
                if let Some(node) = self.nodes.get_mut(first) {
                    node.props.push((
                        "group".to_string(),
                        Value::Str(crate::syntax::unparse::row_fold_selector(keys)),
                    ));
                }
            }
            Command::Attach { name, command } => {
                let mut props = Vec::new();
                if let Some(n) = name {
                    props.push(("name".to_string(), Value::Str(n.clone())));
                }
                let id = self.intern(Some("attach"), props, Some(parent));
                self.walk_command(command, id);
            }
            Command::Repeat { command, min, max } => {
                let mut props = vec![("min".to_string(), Value::Int(*min as i64))];
                if let Some(n) = max {
                    props.push(("max".to_string(), Value::Int(*n as i64)));
                }
                let id = self.intern(Some("repeat"), props, Some(parent));
                self.walk_command(command, id);
            }
        }
    }

    fn walk_args(&mut self, args: &[Arg], parent: usize) {
        for arg in args {
            let from = self.nodes[parent].children.len();
            self.walk_arg(arg, parent);
            self.stamp(parent, from, &|| crate::syntax::unparse::arg_text(arg));
            self.attach(parent, from, &|| Form::Arg(arg.clone()));
        }
    }

    /// A template expansion's node: `expansion`, its `form` the
    /// hole as written, the expression under it.
    fn walk_hole(&mut self, h: &crate::syntax::ast::Hole, parent: usize) {
        let id = self.intern(
            Some("expansion"),
            vec![("form".to_string(), Value::Str(format!("${{{}}}", h.text)))],
            Some(parent),
        );
        self.walk_operand(&h.expr, id);
    }

    fn walk_arg(&mut self, arg: &Arg, parent: usize) {
        {
            match arg {
                Arg::Hole(h) => self.walk_hole(h, parent),
                // a record's typed key (draft 166) is the literal it is
                Arg::Lit(v) | Arg::Key(v) => {
                    self.intern(
                        Some("literal"),
                        vec![
                            ("value".to_string(), v.clone()),
                            ("type".to_string(), Value::Str(type_name(v).to_string())),
                        ],
                        Some(parent),
                    );
                }
                Arg::Expr(e) => self.walk_operand(e, parent),
                Arg::Range(from, to) => {
                    let mut props = vec![("kind".to_string(), Value::Str("range".to_string()))];
                    if let Some(f) = from {
                        props.push(("from".to_string(), Value::Int(*f)));
                    }
                    if let Some(t) = to {
                        props.push(("to".to_string(), Value::Int(*t)));
                    }
                    self.intern(Some("span"), props, Some(parent));
                }
                Arg::Pairs { keys, values } => {
                    let id = self.intern(Some("pairs"), Vec::new(), Some(parent));
                    self.walk_operand(keys, id);
                    self.walk_operand(values, id);
                }
                Arg::Named { name, value } => {
                    self.intern(
                        Some("option"),
                        vec![
                            ("name".to_string(), Value::Str(name.clone())),
                            ("value".to_string(), value.clone()),
                        ],
                        Some(parent),
                    );
                }
                // An option as written: its name, and the value
                // bound to it as one operand child (a switch has
                // none).
                Arg::Opt { name, value } => {
                    let id = self.intern(
                        Some("option"),
                        vec![("name".to_string(), Value::Str(name.clone()))],
                        Some(parent),
                    );
                    if let Some(v) = value {
                        self.walk_operand(v, id);
                    }
                }
            }
        }
    }

    /// The correlation operands under `query`, in `$*k` order: the
    /// joined expressions (nested query children, in join order)
    /// contribute their operands first, then the driver's own
    /// branches follow. A plain query yields its branches.
    fn correlation_operands(&self, query: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for &c in &self.nodes[query].children {
            match self.nodes[c].name.as_deref() {
                Some("query") => out.extend(self.correlation_operands(c)),
                Some("branch") => out.push(c),
                _ => {}
            }
        }
        out
    }

    /// The register scope root of node `idx`: its nearest ancestor
    /// `query` node. Every reflected query — the top query, a
    /// subcontext, a correlation operand — evaluates with a
    /// register scope of its own at runtime.
    fn scope_query_of(&self, mut idx: usize) -> Option<usize> {
        while let Some(p) = self.nodes[idx].parent {
            if self.nodes[p].name.as_deref() == Some("query") {
                return Some(p);
            }
            idx = p;
        }
        None
    }

    /// Whether node `idx` belongs to the register scope rooted at
    /// `scope`: reachable by climbing without crossing another
    /// `query` node. A nested subcontext or correlation
    /// operand is its own scope — though the subcontext node
    /// itself still binds in the outer one.
    fn in_scope(&self, mut idx: usize, scope: usize) -> bool {
        while let Some(p) = self.nodes[idx].parent {
            if p == scope {
                return true;
            }
            if self.nodes[p].name.as_deref() == Some("query") {
                return false;
            }
            idx = p;
        }
        false
    }

    /// The vocabulary surface of this arbor: every node kind that
    /// occurs, with the sorted union of its property keys — for
    /// conformance checking against the locked vocabulary.
    pub fn inventory(&self) -> Vec<(String, Vec<String>)> {
        let mut map: Vec<(String, Vec<String>)> = Vec::new();
        for node in &self.nodes {
            let Some(kind) = &node.name else { continue };
            let entry = match map.iter_mut().find(|(k, _)| k == kind) {
                Some((_, keys)) => keys,
                None => {
                    map.push((kind.clone(), Vec::new()));
                    &mut map.last_mut().expect("just pushed").1
                }
            };
            for (key, _) in &node.props {
                if !entry.contains(key) {
                    entry.push(key.clone());
                }
            }
        }
        map.sort();
        for (_, keys) in &mut map {
            keys.sort();
        }
        map
    }

    /// A human-readable locator: the node's kind path with `[n]`
    /// disambiguation among same-kind siblings (as the document
    /// adapters do).
    pub fn locator(&self, node: NodeId) -> String {
        let idx = node.0 as usize;
        if idx == 0 || idx >= self.nodes.len() {
            return "/".to_string();
        }
        let mut segments = Vec::new();
        let mut cur = idx;
        while cur != 0 {
            segments.push(self.segment(cur));
            cur = match self.nodes[cur].parent {
                Some(p) => p,
                None => break,
            };
        }
        segments.reverse();
        format!("/{}", segments.join("/"))
    }

    fn segment(&self, idx: usize) -> String {
        let name = self.nodes[idx].name.clone().unwrap_or_default();
        let Some(parent) = self.nodes[idx].parent else {
            return name;
        };
        let siblings: Vec<usize> = self.nodes[parent]
            .children
            .iter()
            .copied()
            .filter(|&c| self.nodes[c].name == self.nodes[idx].name)
            .collect();
        if siblings.len() > 1 {
            let pos = siblings.iter().position(|&c| c == idx).unwrap_or(0) + 1;
            format!("{name}[{pos}]")
        } else {
            name
        }
    }
}

/// Build a macro's expansion arbor: an unnamed root with one child
/// per parameter, named after it. Each argument form's reflected
/// subtree hangs under its parameter node (a `@rest` node carries
/// one subtree per collected argument); every reflected node
/// carries `::form`, its canonical text, so a macro body can splice
/// any form back into query text, and the root answers
/// `:::vocabulary` as the reflection root does.
pub(crate) fn expansion_arbor(bindings: &[(String, MacroBinding)]) -> QueryArbor {
    let mut arbor = QueryArbor {
        nodes: Vec::new(),
        source: String::new(),
    };
    arbor.intern(None, Vec::new(), None);
    for (name, binding) in bindings {
        let forms: &[Operand] = match binding {
            MacroBinding::One(op) => std::slice::from_ref(op),
            MacroBinding::Rest(ops) => ops,
        };
        let mut props = Vec::new();
        if let MacroBinding::One(op) = binding {
            props.push(("form".to_string(), Value::Str(param_text(op))));
        }
        let pid = arbor.intern(Some(name), props, Some(0));
        if let MacroBinding::One(op) = binding {
            arbor.set_form(pid, param_form(op));
        }
        for op in forms {
            arbor.mount_argument(op, pid);
        }
    }
    arbor
}

/// A parameter node's `::form`: the argument's canonical text — a
/// quarq argument's content, since the quarq mounts as its content
/// (design paper: Arguments).
fn param_text(op: &Operand) -> String {
    match op {
        Operand::Lit(Value::Quarq(q)) => Form::Pipeline((*q.body).clone()).text(),
        _ => crate::syntax::unparse::operand_text(op),
    }
}

/// The parameter node as the whole argument: its form.
fn param_form(op: &Operand) -> Form {
    match op {
        Operand::Lit(Value::Quarq(q)) => Form::Pipeline((*q.body).clone()),
        _ => Form::Operand(op.clone()),
    }
}

impl QueryArbor {
    /// An argument under its parameter node: the form's reflected
    /// subtree — a quarq as its content, a `pipeline` node with the
    /// commands under it, exactly as a form written in place (design
    /// paper: Arguments; today's `q(…)` node is what a body cannot
    /// walk).
    fn mount_argument(&mut self, op: &Operand, parent: usize) {
        match op {
            Operand::Lit(Value::Quarq(q)) => {
                let commands: Vec<Command> = (*q.body).clone();
                let pipe = self.intern(
                    Some("pipeline"),
                    vec![(
                        "form".to_string(),
                        Value::Str(Form::Pipeline(commands.clone()).text()),
                    )],
                    Some(parent),
                );
                self.set_form(pipe, Form::Pipeline(commands.clone()));
                for command in &commands {
                    self.walk_command(command, pipe);
                }
            }
            _ => self.walk_operand(op, parent),
        }
    }
}

/// The adapter a *data-aware* macro body queries: the expansion
/// arbor's parameters plus the dataset, mounted as a child of the
/// root named `data`. The two id spaces share one `NodeId`, but a
/// data adapter's ids are opaque — the contract permits any `u64`
/// (hash- or pointer-derived), so no tag bit is free to steal
/// without risking a collision with a real key. Data nodes are
/// therefore *interned* into a disjoint high range (`DATA_BASE +
/// index`, above the params arbor's small sequential ids) and
/// translated back to the adapter's real id verbatim, so navigation
/// always lands on the node the adapter returned. The dataset's root
/// node is renamed `data` and reparented under the expansion root.
pub(crate) struct ExpansionAdapter<'a> {
    params: QueryArbor,
    data: &'a dyn ArborAdapter,
    /// Interning table: the synthetic data id `DATA_BASE + i` stands
    /// for the adapter's real `data_ids[i]`. Interior mutability
    /// because ids are minted lazily as nodes surface through `&self`
    /// navigation; interning dedups so a node keeps a stable
    /// synthetic id across calls, which the engine's cycle check
    /// (`NodeId` identity) relies on.
    data_ids: RefCell<Vec<NodeId>>,
}

/// The base of the interned data-id range. Params arbor ids are
/// small sequential vector indices, always far below this, so the
/// two id spaces never overlap.
const DATA_BASE: u64 = 1 << 63;

impl<'a> ExpansionAdapter<'a> {
    pub(crate) fn new(params: QueryArbor, data: &'a dyn ArborAdapter) -> Self {
        ExpansionAdapter {
            params,
            data,
            data_ids: RefCell::new(Vec::new()),
        }
    }

    /// Intern a real data `NodeId` to its synthetic handle, reusing
    /// an existing slot so the same node always maps to the same id.
    fn tag(&self, n: NodeId) -> NodeId {
        let mut table = self.data_ids.borrow_mut();
        let i = match table.iter().position(|&x| x == n) {
            Some(i) => i,
            None => {
                table.push(n);
                table.len() - 1
            }
        };
        NodeId(DATA_BASE + i as u64)
    }

    /// Recover the real data `NodeId` a synthetic handle stands for:
    /// `None` for a node of the expansion arbor, and for a handle
    /// this adapter never minted.
    fn untag(&self, n: NodeId) -> Option<NodeId> {
        // (an id below the range is a node of the expansion arbor:
        // the difference wrapped, and a checked build stopped there)
        let at = n.0.checked_sub(DATA_BASE)?;
        self.data_ids.borrow().get(at as usize).copied()
    }

    /// The data's own ids of `nodes`, where every one is a data
    /// node.
    fn all_data(&self, nodes: &[NodeId]) -> Option<Vec<NodeId>> {
        nodes.iter().map(|n| self.untag(*n)).collect()
    }

    /// A declared scope `/data<rest>` as the data declared it.
    fn data_scope(scope: &str) -> Option<&str> {
        let rest = scope.strip_prefix("/data")?;
        rest.starts_with('/').then_some(rest)
    }

    fn is_data(n: NodeId) -> bool {
        n.0 >= DATA_BASE
    }

    /// The rows of a data node's edges as the data answers them, the
    /// far end and the row that is the edge each under its handle;
    /// none for a node of the expansion arbor.
    fn data_rows(
        &self,
        node: NodeId,
        read: impl Fn(&dyn ArborAdapter, NodeId) -> Vec<(String, NodeId, Option<NodeId>)>,
    ) -> Vec<(String, NodeId, Option<NodeId>)> {
        if !Self::is_data(node) {
            return Vec::new();
        }
        let Some(real) = self.untag(node) else {
            return Vec::new();
        };
        read(self.data, real)
            .into_iter()
            .map(|(label, end, row)| (label, self.tag(end), row.map(|r| self.tag(r))))
            .collect()
    }

    /// The data's own ids of the data nodes among `nodes`.
    fn data_nodes(&self, nodes: &[NodeId]) -> Vec<NodeId> {
        nodes
            .iter()
            .filter(|n| Self::is_data(**n))
            .filter_map(|n| self.untag(*n))
            .collect()
    }
}

impl ArborAdapter for ExpansionAdapter<'_> {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn form_of(&self, node: NodeId) -> Option<Form> {
        if Self::is_data(node) {
            return None;
        }
        self.params.form_at(node)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if Self::is_data(node) {
            let Some(real) = self.untag(node) else {
                return Vec::new();
            };
            return self
                .data
                .children(real)
                .into_iter()
                .map(|n| self.tag(n))
                .collect();
        }
        let mut out = self.params.children(node);
        if node == NodeId(0) {
            out.push(self.tag(self.data.root()));
        }
        out
    }

    fn name(&self, node: NodeId) -> Option<String> {
        if Self::is_data(node) {
            let real = self.untag(node)?;
            if real == self.data.root() {
                return Some("data".to_string());
            }
            return self.data.name(real);
        }
        self.params.name(node)
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        if Self::is_data(node) {
            let real = self.untag(node)?;
            if real == self.data.root() {
                return Some(NodeId(0));
            }
            return self.data.parent(real).map(|n| self.tag(n));
        }
        self.params.parent(node)
    }

    fn traits(&self, node: NodeId) -> Vec<String> {
        if Self::is_data(node) {
            let Some(real) = self.untag(node) else {
                return Vec::new();
            };
            return self.data.traits(real);
        }
        self.params.traits(node)
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if Self::is_data(node) {
            return self.data.property(self.untag(node)?, name);
        }
        self.params.property(node, name)
    }

    fn child_host(&self, node: NodeId) -> NodeId {
        if Self::is_data(node)
            && let Some(real) = self.untag(node)
        {
            return self.tag(self.data.child_host(real));
        }
        node
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        if Self::is_data(node)
            && let Some(real) = self.untag(node)
        {
            return self.data.properties(real);
        }
        Vec::new()
    }
    fn walks_for_references(&self) -> bool {
        self.data.walks_for_references()
    }
    fn siblings_held(&self, parent: NodeId) -> bool {
        Self::is_data(parent)
            && self
                .untag(parent)
                .is_some_and(|real| self.data.siblings_held(real))
    }
    fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
        if !Self::is_data(source) || !Self::is_data(target) {
            return None;
        }
        self.data
            .can_refer_to(self.untag(source)?, self.untag(target)?)
    }
    fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
        if !Self::is_data(source) || !Self::is_data(target) {
            return Vec::new();
        }
        match (self.untag(source), self.untag(target)) {
            (Some(s), Some(t)) => self.data.reference_properties(s, t),
            _ => Vec::new(),
        }
    }
    fn resolves_references(&self) -> bool {
        self.data.resolves_references()
    }
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        self.data
            .tree_identities()
            .into_iter()
            .map(|(i, n)| (i, self.tag(n)))
            .collect()
    }
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        if !Self::is_data(target) {
            return None;
        }
        self.data.reverse_label(self.untag(target)?)
    }
    fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
        Self::is_data(node)
            && self
                .untag(node)
                .is_some_and(|n| self.data.resolve_needs_label(n, property))
    }
    fn property_names(&self, node: NodeId) -> Vec<String> {
        if !Self::is_data(node) {
            return Vec::new();
        }
        self.untag(node)
            .map(|n| self.data.property_names(n))
            .unwrap_or_default()
    }
    fn index_lookup(&self, scope: &str, property: &str, value: &Value) -> Option<Vec<NodeId>> {
        let v = self.data.index_lookup(scope, property, value)?;
        Some(v.into_iter().map(|n| self.tag(n)).collect())
    }
    fn index_referrers(
        &self,
        scope: &str,
        property: &str,
        label: Option<&str>,
        target: NodeId,
    ) -> Option<Vec<NodeId>> {
        if !Self::is_data(target) {
            return None;
        }
        let v = self
            .data
            .index_referrers(scope, property, label, self.untag(target)?)?;
        Some(v.into_iter().map(|n| self.tag(n)).collect())
    }
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        self.data
            .non_tree_nodes()
            .into_iter()
            .map(|n| self.tag(n))
            .collect()
    }

    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        if Self::is_data(node) {
            // Forward to the data adapter's own name test, which the
            // contract lets it override (e.g. git revision syntax
            // landing on a hash-named commit); the default would
            // re-filter and defeat such aliasing.
            let Some(real) = self.untag(node) else {
                return Vec::new();
            };
            return self
                .data
                .children_named(real, name)
                .into_iter()
                .map(|n| self.tag(n))
                .collect();
        }
        // Params side, including the root's mounted `data` child:
        // the default enumerate-and-filter over *this* adapter's
        // children, so the mount stays reachable by name.
        self.children(node)
            .into_iter()
            .filter(|&c| self.name(c).as_deref() == Some(name))
            .collect()
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        if Self::is_data(node) {
            return self.data.default_value(self.untag(node)?);
        }
        self.params.default_value(node)
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        if Self::is_data(node) {
            return self.data.metadata(self.untag(node)?, key);
        }
        self.params.metadata(node, key)
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if Self::is_data(node) {
            let Some(real) = self.untag(node) else {
                return Vec::new();
            };
            return self
                .data
                .links(real)
                .into_iter()
                .map(|(l, n)| (l, self.tag(n)))
                .collect();
        }
        Vec::new()
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if Self::is_data(node) {
            let Some(real) = self.untag(node) else {
                return Vec::new();
            };
            return self
                .data
                .backlinks(real)
                .into_iter()
                .map(|(l, n)| (l, self.tag(n)))
                .collect();
        }
        Vec::new()
    }

    fn backlinks_unsupported(&self, node: NodeId, label: Option<&str>) -> bool {
        Self::is_data(node)
            && self
                .untag(node)
                .is_some_and(|real| self.data.backlinks_unsupported(real, label))
    }

    // What an edge is beyond its two ends: the rows with their
    // identities, whole and by one label, the labels an edge
    // declaration consumed, the weights, the acyclic promise and the
    // hints. Each was the trait's default here, so a walk over the
    // data inside an expansion read no edge row and no weight where
    // the same walk outside reads them.
    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.data_rows(node, |data, real| data.link_rows(real))
    }

    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.data_rows(node, |data, real| data.backlink_rows(real))
    }

    fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.data_rows(node, |data, real| data.edge_rows(real))
    }

    fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.data_rows(node, |data, real| data.link_rows_by(real, label))
    }

    fn backlink_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        self.data_rows(node, |data, real| data.backlink_rows_by(real, label))
    }

    fn link_consumed(&self, source: NodeId, label: &str) -> bool {
        Self::is_data(source)
            && self
                .untag(source)
                .is_some_and(|real| self.data.link_consumed(real, label))
    }

    fn edge_weights(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        row: Option<NodeId>,
        forward: bool,
    ) -> Vec<Value> {
        if !(Self::is_data(source) && Self::is_data(target)) {
            return Vec::new();
        }
        let (Some(source), Some(target)) = (self.untag(source), self.untag(target)) else {
            return Vec::new();
        };
        let row = row
            .filter(|r| Self::is_data(*r))
            .and_then(|r| self.untag(r));
        self.data.edge_weights(source, label, target, row, forward)
    }

    fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
        if !Self::is_data(node) {
            return None;
        }
        self.data.acyclic_link(self.untag(node)?, label)
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: crate::LinkDir) {
        let real = self.data_nodes(nodes);
        if !real.is_empty() {
            self.data.prefetch_links(&real, dir);
        }
    }

    fn prefetch_links_by(&self, nodes: &[NodeId], dir: crate::LinkDir, by: crate::LinkBy<'_>) {
        let real = self.data_nodes(nodes);
        if !real.is_empty() {
            self.data.prefetch_links_by(&real, dir, by);
        }
    }

    fn intrinsic(&self, node: NodeId) -> NodeId {
        if Self::is_data(node)
            && let Some(real) = self.untag(node)
        {
            return self.tag(self.data.intrinsic(real));
        }
        node
    }

    fn surface(&self, node: NodeId) -> Option<crate::Surface> {
        if !Self::is_data(node) {
            return None;
        }
        // the members as a message names them: under the mount
        let mut surface = self.data.surface(self.untag(node)?)?;
        surface.container = format!("/data{}", surface.container);
        Some(surface)
    }

    fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
        // the data's own answer; the reflection's nodes declare
        // nothing
        match self.untag(node).filter(|_| Self::is_data(node)) {
            Some(real) => self.data.judged_by_the_run(real, name),
            None => true,
        }
    }

    /// The expansion's root holds the dataset under `data`, the
    /// macro's name for it, as the root of an arbor of named mounts
    /// holds a source under the reader's name for it (spec: Digests,
    /// "The chain and the nesting"): it holds sources, and is no link
    /// of the chains beneath it, so a digest read in a macro's body
    /// is the one read in the query. A node of the dataset answers
    /// as the dataset does, its root among them, which holds sources
    /// itself where the dataset is an arbor of named mounts; the
    /// reflection's nodes answer for themselves.
    fn children_stand(&self, node: NodeId) -> Option<crate::graph::adapter::ChildrenStand> {
        if node == NodeId(0) {
            return Some(crate::graph::adapter::ChildrenStand::Sources);
        }
        if Self::is_data(node) {
            return self.data.children_stand(self.untag(node)?);
        }
        self.params.children_stand(node)
    }

    fn declared_children(&self, node: NodeId) -> Option<crate::graph::adapter::DeclaredChildren> {
        // the data's own answer (a database's tables under `/data`);
        // the reflection's nodes declare nothing
        if !Self::is_data(node) {
            return None;
        }
        self.data.declared_children(self.untag(node)?)
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        if Self::is_data(node) {
            return self
                .data
                .resolve(self.untag(node)?, property, hint)
                .map(|n| self.tag(n));
        }
        None
    }

    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        // Only crosslinks within the dataset carry edge properties;
        // the params arbor has none. Both endpoints must be data.
        if Self::is_data(source) && Self::is_data(target) {
            return self
                .data
                .link_property(self.untag(source)?, label, self.untag(target)?, name);
        }
        None
    }

    fn quantifier_bound(&self) -> usize {
        self.data.quantifier_bound()
    }

    fn frontier_bound(&self) -> usize {
        self.data.frontier_bound()
    }

    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        self.data.unit_scale(expr)
    }

    fn unit_names(&self) -> Vec<String> {
        self.data.unit_names()
    }

    // The rest of the trait, each method handed to the data for a
    // data node, its answers under their handles. Forty-two of the
    // trait's eighty-eight were the defaults here, so a query in the
    // body of a data-aware macro answered less than the same query
    // outside: no text grafted at a step (`/data/row/payload<json>/k`
    // counted none), no reference followed by the node's own
    // property (`/data/use-->::v` read null), no step handed to the
    // source (the review of 2026-12-17, graph W1). Four stay the
    // defaults, each by its reason: `metadata_catalogue` is a list
    // read through `metadata_keys` alone, which goes to the adapter
    // that holds the node, and `mount_names` is asked of a root of
    // mounts, which this root is not (it holds the macro's
    // parameters beside the data, and the data's own mounts stand
    // below `data`). `elevated` and `elevated_from` say that a node
    // was made from a value and name the origins of that value,
    // which are the data's own nodes and no handles of this arbor:
    // such a node of the data answers here the list its adapter
    // hands (`provenance_list`), the entries of that value, and a
    // key that reads one entry reads the first. The test
    // `every_method_of_the_trait_is_forwarded` holds the list.

    fn answers_to(&self, node: NodeId, name: &str) -> bool {
        match self.untag(node) {
            // the dataset's root is the child `data` here
            Some(real) if real == self.data.root() => name == "data",
            Some(real) => self.data.answers_to(real, name),
            None => !Self::is_data(node) && self.params.answers_to(node, name),
        }
    }

    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        match self.untag(node) {
            Some(real) => self.data.has_trait(real, name),
            None => !Self::is_data(node) && self.params.has_trait(node, name),
        }
    }

    fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
        self.data.not_in_notation(self.untag(node)?, name)
    }

    fn declared_notation(&self, node: NodeId) -> Option<String> {
        self.data.declared_notation(self.untag(node)?)
    }

    fn graft_node(
        &self,
        node: NodeId,
        notation: Option<&str>,
    ) -> Option<std::result::Result<NodeId, crate::GraftRefusal>> {
        let grafted = self.data.graft_node(self.untag(node)?, notation)?;
        Some(grafted.map(|n| self.tag(n)))
    }

    fn graft_property(
        &self,
        node: NodeId,
        name: &str,
        notation: &str,
    ) -> Option<std::result::Result<NodeId, crate::GraftRefusal>> {
        let grafted = self
            .data
            .graft_property(self.untag(node)?, name, notation)?;
        Some(grafted.map(|n| self.tag(n)))
    }

    fn graft_text(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<std::result::Result<NodeId, crate::GraftRefusal>> {
        Some(self.data.graft_text(text, notation)?.map(|n| self.tag(n)))
    }

    fn grafts_on_demand(&self) -> bool {
        self.data.grafts_on_demand()
    }

    fn metadata_keys(&self, node: NodeId) -> Vec<String> {
        match self.untag(node) {
            Some(real) => self.data.metadata_keys(real),
            None if Self::is_data(node) => Vec::new(),
            None => self.params.metadata_keys(node),
        }
    }

    fn aliased_metadata(&self, node: NodeId) -> &'static [&'static str] {
        match self.untag(node) {
            Some(real) => self.data.aliased_metadata(real),
            None if Self::is_data(node) => &[],
            None => self.params.aliased_metadata(node),
        }
    }

    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        hint: Option<&str>,
    ) -> Option<crate::ExternalRef> {
        // (the identifier names a document outside: no id in it)
        self.data.external_ref(self.untag(node)?, property, hint)
    }

    fn resolve_fragment(&self, node: NodeId, fragment: &str) -> Option<NodeId> {
        let found = self.data.resolve_fragment(self.untag(node)?, fragment)?;
        Some(self.tag(found))
    }

    fn ref_property(&self, node: NodeId) -> Option<String> {
        self.data.ref_property(self.untag(node)?)
    }

    fn ref_label(&self, node: NodeId, property: &str) -> Option<String> {
        self.data.ref_label(self.untag(node)?, property)
    }

    fn document_by_ref(&self, id: &str) -> Option<NodeId> {
        self.data.document_by_ref(id).map(|n| self.tag(n))
    }

    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        let found = self
            .data
            .reverse_resolve(self.untag(node)?, property, hint)?;
        Some(found.into_iter().map(|n| self.tag(n)).collect())
    }

    fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
        let found = self.data.descendants_named(self.untag(node)?, name)?;
        Some(
            found
                .into_iter()
                .map(|(n, depth)| (self.tag(n), depth))
                .collect(),
        )
    }

    fn descendants_where(
        &self,
        node: NodeId,
        name: &str,
        property: &str,
        value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        let found = self
            .data
            .descendants_where(self.untag(node)?, name, property, value)?;
        Some(
            found
                .into_iter()
                .map(|(n, depth)| (self.tag(n), depth))
                .collect(),
        )
    }

    fn may_hold_below(&self, node: NodeId, name: Option<&str>, traits: &[&str]) -> bool {
        match self.untag(node) {
            Some(real) => self.data.may_hold_below(real, name, traits),
            // (the expansion's root holds the whole of the data)
            None => true,
        }
    }

    fn select(&self, from: NodeId, plan: &crate::StepPlan<'_>) -> Option<crate::Selection> {
        // (from the expansion's own nodes, the child `data` among
        // their children, the step is taken by the hooks above)
        let Some(real) = self.untag(from) else {
            return crate::graph::adapter::select_by_hooks(self, from, plan);
        };
        let found = self.data.select(real, plan)?;
        Some(crate::Selection {
            nodes: found
                .nodes
                .into_iter()
                .map(|(n, depth)| (self.tag(n), depth))
                .collect(),
            applied: found.applied,
        })
    }

    fn select_plan(&self, scope: &[&str], plan: &crate::StepPlan<'_>) -> Option<Vec<bool>> {
        let (first, rest) = scope.split_first()?;
        (*first == "data")
            .then(|| self.data.select_plan(rest, plan))
            .flatten()
    }

    fn estimate(&self, scope: &[&str], plan: &crate::StepPlan<'_>) -> Option<crate::Estimate> {
        let (first, rest) = scope.split_first()?;
        (*first == "data")
            .then(|| self.data.estimate(rest, plan))
            .flatten()
    }

    fn count(&self, from: NodeId, plan: &crate::StepPlan<'_>) -> Option<usize> {
        self.data.count(self.untag(from)?, plan)
    }

    fn row_columns(&self, node: NodeId) -> Option<Vec<String>> {
        self.data.row_columns(self.untag(node)?)
    }

    fn row_text(&self, node: NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
        match self.untag(node) {
            Some(real) => self.data.row_text(real, f),
            None => false,
        }
    }

    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        let real = self.data_nodes(nodes);
        if !real.is_empty() {
            self.data.prefetch_properties(&real, names);
        }
    }

    fn whole_listings(&self) {
        self.data.whole_listings();
    }

    fn refresh(&self) {
        self.data.refresh();
    }

    fn link_property_names(&self, source: NodeId, label: &str, target: NodeId) -> Vec<String> {
        match (self.untag(source), self.untag(target)) {
            (Some(source), Some(target)) => self.data.link_property_names(source, label, target),
            _ => Vec::new(),
        }
    }

    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        self.untag(node)
            .is_some_and(|real| self.data.property_withheld(real, name))
    }

    fn withheld_properties(&self) -> Vec<String> {
        self.data.withheld_properties()
    }

    fn nodes_withheld(&self) -> bool {
        self.data.nodes_withheld()
    }

    fn graph_bound(&self) -> usize {
        self.data.graph_bound()
    }

    fn graph_declarations(&self) -> Vec<crate::GraphDeclaration> {
        // the scopes as a query here writes them: under the mount
        self.data
            .graph_declarations()
            .into_iter()
            .map(|d| crate::GraphDeclaration {
                scope: format!("/data{}", d.scope),
                step: d.step,
                measures: d.measures,
            })
            .collect()
    }

    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        let real = self.all_data(nodes)?;
        self.data
            .graph_measure(Self::data_scope(scope)?, step, measure, &real)
    }

    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
        values: &[Value],
    ) {
        if let Some(scope) = Self::data_scope(scope)
            && let Some(real) = self.all_data(nodes)
        {
            self.data
                .store_graph_measure(scope, step, measure, &real, values);
        }
    }

    fn provenance(&self, node: NodeId) -> crate::Provenance {
        match self.untag(node) {
            Some(real) => self.data.provenance(real),
            None => crate::Provenance::default(),
        }
    }

    fn provenance_list(&self, node: NodeId) -> crate::ProvenanceList {
        match self.untag(node) {
            Some(real) => self.data.provenance_list(real),
            None => crate::ProvenanceList::default(),
        }
    }

    fn has_node(&self, node: NodeId) -> bool {
        if Self::is_data(node) {
            // a handle minted here, for a node the data still holds
            return self
                .untag(node)
                .is_some_and(|real| self.data.has_node(real));
        }
        self.params.has_node(node)
    }

    fn prose_between(
        &self,
        start: NodeId,
        start_at: Option<i64>,
        end: Option<NodeId>,
        end_at: Option<i64>,
    ) -> Option<String> {
        let from = self.untag(start)?;
        let to = match end {
            Some(end) => Some(self.untag(end)?),
            None => None,
        };
        self.data.prose_between(from, start_at, to, end_at)
    }
}

/// The default projection of each node kind: its most characteristic
/// scalar, so bare `::` reads naturally (`//cmd::` is the command
/// name, `//literal::` the value).
fn default_key(kind: &str) -> Option<&'static str> {
    match kind {
        "cmd" | "agg" | "push" | "expr-push" | "subcontext" | "agg-push" | "attach" => Some("name"),
        "agg-recall" => Some("ref"),
        "literal" | "predicate" => Some("value"),
        "step" => Some("matcher"),
        "compare" | "arith" => Some("op"),
        "chain" => Some("ops"),
        "recall" | "peer-reg" | "splice" => Some("ref"),
        "projection" => Some("key"),
        "quarq" => Some("source"),
        _ => None,
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "text",
        Value::Bytes(_) => "bytes",
        Value::List(_) => "list",
        Value::Record(_) => "record",
        // Temporal and quantital values never appear as source
        // literals (they are constructed), but the names are
        // reserved additively.
        Value::Instant { .. } => "instant",
        Value::Quantity { base, .. } if base == "s" => "duration",
        Value::Period { .. } => "period",
        Value::Quantity { .. } => "quantity",
        Value::Foreign(_) => "library",
        Value::Table(_) => "table",
        Value::Node(_) => "node",
        Value::Projection { .. } => "projector",
        Value::Quarq(_) => "quarq",
    }
}

fn axis_spelling(a: &Axis) -> String {
    match a {
        Axis::Child => "/".to_string(),
        Axis::Descendant(Reach::All) => "//".to_string(),
        Axis::Descendant(Reach::Proximal) => "//?".to_string(),
        Axis::Descendant(Reach::Distal) => "//!".to_string(),
        Axis::Universal => "*//".to_string(),
        Axis::Metadata => "^\\".to_string(),
        Axis::Parent => "\\".to_string(),
        Axis::Ancestor(Reach::All) => "\\\\".to_string(),
        Axis::Ancestor(Reach::Proximal) => "\\\\?".to_string(),
        Axis::Ancestor(Reach::Distal) => "\\\\!".to_string(),
        Axis::NextSibling => ">".to_string(),
        Axis::PrevSibling => "<".to_string(),
        Axis::FollowingSiblings(Reach::All) => ">>".to_string(),
        Axis::FollowingSiblings(Reach::Proximal) => ">>?".to_string(),
        Axis::FollowingSiblings(Reach::Distal) => ">>!".to_string(),
        Axis::PrecedingSiblings(Reach::All) => "<<".to_string(),
        Axis::PrecedingSiblings(Reach::Proximal) => "<<?".to_string(),
        Axis::PrecedingSiblings(Reach::Distal) => "<<!".to_string(),
        Axis::OutLink => "->".to_string(),
        Axis::InLink => "<-".to_string(),
        Axis::BothLink => "--".to_string(),
        Axis::Any => "~".to_string(),
        Axis::AnyDeep(Reach::All) => "~~".to_string(),
        Axis::AnyDeep(Reach::Proximal) => "~~?".to_string(),
        Axis::AnyDeep(Reach::Distal) => "~~!".to_string(),
        Axis::Resolve { .. } => "-->".to_string(),
        Axis::ReverseResolve { .. } => "<--".to_string(),
        Axis::ValueMatch { .. } => "=>".to_string(),
    }
}

fn matcher_text(m: &Matcher) -> String {
    match m {
        Matcher::Name(n) => n.clone(),
        Matcher::Glob(g) => g.glob().glob().to_string(),
        Matcher::Regex(r) => r.as_str().to_string(),
        Matcher::Any => "*".to_string(),
        Matcher::Dot => ".".to_string(),
    }
}

fn matcher_kind(m: &Matcher) -> &'static str {
    match m {
        Matcher::Name(_) => "name",
        Matcher::Glob(_) => "glob",
        Matcher::Regex(_) => "regex",
        Matcher::Any => "any",
        Matcher::Dot => "dot",
    }
}

/// The `?` / `!` reach selector of a path-pattern group, `None` for the
/// keep-all default.
fn reach_selector(r: Reach) -> Option<&'static str> {
    match r {
        Reach::All => None,
        Reach::Proximal => Some("?"),
        Reach::Distal => Some("!"),
    }
}

fn reg_spelling(r: &RegRef) -> String {
    match r {
        RegRef::Top => "$.".to_string(),
        RegRef::Index(n) => format!("$.{n}"),
        RegRef::Back(n) => format!("$.-{n}"),
        RegRef::Named(n) => format!("$.{n}"),
        RegRef::Session(n) => format!("$,{n}"),
        RegRef::SessionRecord => "%,".to_string(),
        RegRef::Whole => "@.".to_string(),
        RegRef::Record => "%.".to_string(),
        RegRef::FullRecord => "%.*".to_string(),
        RegRef::NodeWhole => "@@.".to_string(),
        RegRef::NodeRecord => "%%.".to_string(),
        RegRef::NodeFullRecord => "%%.*".to_string(),
    }
}

impl ArborAdapter for QueryArbor {
    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn form_of(&self, node: NodeId) -> Option<Form> {
        self.form_at(node)
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes
            .get(node.0 as usize)
            .map(|n| n.children.iter().map(|&c| NodeId(c as u64)).collect())
            .unwrap_or_default()
    }

    fn name(&self, node: NodeId) -> Option<String> {
        self.nodes.get(node.0 as usize).and_then(|n| n.name.clone())
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes
            .get(node.0 as usize)
            .and_then(|n| n.parent)
            .map(|p| NodeId(p as u64))
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let n = self.nodes.get(node.0 as usize)?;
        n.props
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }

    /// The names of the node's properties: what
    /// [`property`](Self::property) answers by name. The reflection
    /// keeps a construct's facts off the tree (a step's axis, a
    /// literal's value and type, a group's bounds), and it answered
    /// each when it was asked by name and named none: `| %` on a
    /// literal was the empty record, `:props` named the children,
    /// and UNKNOWN_PROPERTY listed "its properties" without the ones
    /// the same query had just read (the review of 2026-12-17, graph
    /// W2). A construct's parts are its children, nodes of their own
    /// and no property of it: the default would name them here.
    ///
    /// [`properties`](ArborAdapter::properties) stays the default, so
    /// the serializers write a reflected query as they did, by its
    /// nodes and their default values.
    fn property_names(&self, node: NodeId) -> Vec<String> {
        self.nodes
            .get(node.0 as usize)
            .map(|n| n.props.iter().map(|(k, _)| k.clone()).collect())
            .unwrap_or_default()
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        let n = self.nodes.get(node.0 as usize)?;
        let key = default_key(n.name.as_deref()?)?;
        self.property(node, key)
    }

    /// Use→definition jumps on the reflected query. A register use
    /// resolves to the site that binds it, so `::ref-->` (recall) and
    /// `::index-->` (correlation context) navigate from a reference
    /// to its definition — the reflection arbor stops being a pure
    /// tree exactly where the language itself has non-tree edges.
    /// Resolution is static and best-effort: it follows source
    /// order (intern order is pre-order), so `$.N` finds the N-th
    /// push site and `$.`/`$.name` the latest preceding one; the
    /// whole-register views (`@.`, `%.`) have no single site and do
    /// not resolve.
    fn resolve(&self, node: NodeId, property: &str, _hint: Option<&str>) -> Option<NodeId> {
        let idx = node.0 as usize;
        let n = self.nodes.get(idx)?;
        match (n.name.as_deref()?, property) {
            // `$*k` — the k-th operand of the enclosing correlation.
            // `A <=> B` reflects with the left operand as a nested
            // query node (`query{ query{branch A}, branch B }`), and
            // chains nest leftward, so: climb to the correlation's
            // top query, then flatten the left spine — each nested
            // query contributes its operands before its sibling
            // branches.
            ("context", "index") => {
                let k = match self.property(node, "index")? {
                    Value::Int(i) if i >= 0 => i as usize,
                    _ => return None,
                };
                // Every enclosing correlation chain contributes, and
                // the runtime trace passes outer contexts into
                // subcontexts before any inner correlation
                // binds — so collect each chain's top query from the
                // innermost outward, then flatten operands outermost
                // first (a `$*1` inside a subcontext of
                // `A <=> B | .s(…)` means A, not the subcontext's own
                // branches).
                let mut tops: Vec<usize> = Vec::new();
                let mut cur = idx;
                while let Some(p) = self.nodes[cur].parent {
                    if self.nodes[p].name.as_deref() == Some("query") {
                        // Chains nest leftward: climb this chain's
                        // left spine to its top.
                        let mut top = p;
                        while let Some(pp) = self.nodes[top].parent
                            && self.nodes[pp].name.as_deref() == Some("query")
                        {
                            top = pp;
                        }
                        tops.push(top);
                        cur = top;
                    } else {
                        cur = p;
                    }
                }
                // `$$0` — the driver: the innermost chain's own
                // first branch (its joined expressions reflect
                // before its branches).
                if k == 0 {
                    let top = *tops.first()?;
                    return self.nodes[top]
                        .children
                        .iter()
                        .copied()
                        .find(|&c| self.nodes[c].name.as_deref() == Some("branch"))
                        .map(|b| NodeId(b as u64));
                }
                tops.reverse();
                let ops: Vec<usize> = tops
                    .iter()
                    .flat_map(|&t| self.correlation_operands(t))
                    .collect();
                ops.get(k - 1).map(|&b| NodeId(b as u64))
            }
            ("recall", "ref") => {
                let spelling = match self.property(node, "ref")? {
                    Value::Str(s) => s,
                    _ => return None,
                };
                let rest = spelling.strip_prefix("$.")?;
                // The capsa is shared: a subcontext forks the register of
                // the thread it serves, so a recall sees the sites of
                // its own query AND those of every enclosing query
                // that precede the subcontext. Collect the scope chain
                // innermost-first, then the sites outermost-first —
                // slots number over the inherited register before
                // the subcontext's own pushes.
                let mut chain = vec![self.scope_query_of(idx)?];
                while let Some(up) = self.scope_query_of(*chain.last().unwrap()) {
                    if chain.contains(&up) {
                        break;
                    }
                    chain.push(up);
                }
                chain.reverse();
                // Definition sites, in source order: push commands,
                // expression pushes, and named subcontexts (all three
                // bind a regula at runtime). A site buried in a nested
                // subcontext belongs to the inner scope; a site in an
                // enclosing scope counts only when it precedes the
                // recall (the subcontext inherits what was pushed before it
                // ran).
                let inner = *chain.last().unwrap();
                let sites: Vec<usize> = chain
                    .iter()
                    .flat_map(|&sc| {
                        (0..self.nodes.len()).filter(move |&i| {
                            matches!(
                                self.nodes[i].name.as_deref(),
                                Some("push") | Some("expr-push") | Some("subcontext")
                            ) && self.in_scope(i, sc)
                                && (sc == inner || i < idx)
                        })
                    })
                    .collect();
                let found = if rest.is_empty() {
                    // `$.` — the latest site preceding the use.
                    sites.into_iter().rev().find(|&i| i < idx)
                } else if let Ok(k) = rest.parse::<usize>() {
                    // `$.N` — the N-th site (1-based push order).
                    k.checked_sub(1).and_then(|k| sites.get(k).copied())
                } else {
                    // `$.name` — the latest preceding site so named.
                    sites.into_iter().rev().find(|&i| {
                        i < idx
                            && self.nodes[i]
                                .props
                                .iter()
                                .any(|(k, v)| k == "name" && *v == Value::Str(rest.to_string()))
                    })
                };
                found.map(|i| NodeId(i as u64))
            }
            _ => None,
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        if node.0 == 0 {
            return match key {
                // `:::query` — the query text (named `source` before
                // draft 157 reserved the core names on this rung).
                "query" => Some(Value::Str(self.source.clone())),
                // The locked vocabulary version (growth is additive
                // within a version; a break would bump it). Version 5
                // with 0.74 (ruling 2026-11-24): `leaf` left `step`
                // when the leaf anchor was retired.
                "vocabulary" => Some(Value::Int(6)),
                _ => None,
            };
        }
        None
    }
}

// --- Ruling #22 (invited capture) raw material -----------------
//
// Named register pushes and recalls per name, counted by riding
// the reflection walk — coverage tracks the reflection vocabulary,
// so every construct the vocabulary knows contributes. Used by the
// parser's macro-hygiene lint: an uninvited macro-pushed name must
// not be used anywhere else in the parse unit.

fn scratch_arbor() -> QueryArbor {
    let mut arbor = QueryArbor {
        nodes: Vec::new(),
        source: String::new(),
    };
    arbor.intern(None, Vec::new(), None);
    arbor
}

fn node_prop<'a>(n: &'a RNode, key: &str) -> Option<&'a Value> {
    n.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn collect_usage(arbor: &QueryArbor) -> RegUsage {
    let mut u = RegUsage {
        pushes: Default::default(),
        recalls: Default::default(),
    };
    for n in &arbor.nodes {
        match n.name.as_deref() {
            Some("push") | Some("expr-push") => {
                if let Some(Value::Str(s)) = node_prop(n, "name") {
                    *u.pushes.entry(s.clone()).or_insert(0) += 1;
                }
            }
            Some("recall") => {
                if let Some(Value::Str(s)) = node_prop(n, "ref") {
                    if let Some(name) = s.strip_prefix("$.") {
                        if !name.is_empty() {
                            *u.recalls.entry(name.to_string()).or_insert(0) += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    u
}

/// A step of the query that asks for a node by a name its kind no
/// longer bears is told the name it bears now (KIND_RENAMED; the
/// user's ruling of 2026-11-26: "A note for the old name. Where a
/// text reading is asked for a node named `dialogue`, the engine
/// says the drama speech is `speech` since 0.75"). The query of a
/// 0.74 user, `//dialogue @| count`, answered 0 in silence where it
/// had answered 1137.
///
/// Asked once, after the run: what the source's root answers under
/// [`KINDS_RENAMED`](crate::adapter::KINDS_RENAMED), against the
/// literal names of the query's steps, and against the traits its
/// steps filter by, wherever they stand in it. A
/// source that renamed nothing costs one metadata read. The answer
/// of the run is untouched: no node bears the old name, so the step
/// matched nothing. Several sources under one root answer nothing
/// here (the root is none of them), and are not told.
///
/// A step so named that REACHED a node is not told: the name is a
/// right one there, a directory named `verse` under `corpus:shelf`, a
/// `verse` key of a JSON file mounted beside a scripture (`verse`
/// became an old name with `poetry`, and the note was told on both,
/// `--fail-on-warning` failing a query that was right). The query's
/// own path is walked again as far as the step ([`own_steps_reached`]);
/// a step that stands only inside a predicate or a sub-query is told
/// from the query's words, as every step was.
pub(crate) fn kinds_renamed(q: &Query, adapter: &impl ArborAdapter, run: &crate::Run) {
    let Some(Value::Record(renamed)) =
        adapter.metadata(adapter.root(), crate::adapter::KINDS_RENAMED)
    else {
        return;
    };
    let mut a = scratch_arbor();
    a.walk_query(q, 0, None);
    for (was, now) in renamed.iter() {
        // A key in angle brackets is a trait no node of the source
        // wears any more (`<dangling>` in a text reading, the user's
        // ruling of 2026-11-27): a step that filters by it, negated
        // or not, is told as a step that names an old kind is.
        let old_trait = was.strip_prefix('<').and_then(|w| w.strip_suffix('>'));
        let asks = |n: &&RNode| match old_trait {
            Some(t) => {
                n.name.as_deref() == Some("trait")
                    && matches!(
                        node_prop(n, "alts"),
                        Some(Value::List(alts)) if alts.iter().any(
                            |v| matches!(v, Value::Str(s) if s.trim_start_matches('!') == t)
                        )
                    )
            }
            None => {
                n.name.as_deref() == Some("step")
                    && matches!(node_prop(n, "matcher"), Some(Value::Str(m)) if m == was)
            }
        };
        let asked = a.nodes.iter().filter(asks).count();
        // (a trait that a node of the source carries where the query
        // asks for it is a right word there too, as a name that
        // reached a node is: [`own_traits_reached`])
        let reached = match old_trait {
            None => own_steps_reached(q, adapter, run, was, asked),
            Some(t) => own_traits_reached(q, adapter, run, t, asked),
        };
        if asked > 0 && !reached {
            crate::value::ambient::record_warning(
                crate::diagnostic::KIND_RENAMED,
                &match old_trait {
                    Some(_) => format!("//*{was}"),
                    None => format!("//{was}"),
                },
                // (the reading's own sentence: it says of whose nodes
                // it speaks, and another source under the same root
                // may well have a node of that name)
                now.to_string(),
            );
        }
    }
}

/// Whether every step of `q` named `was` stands on the query's own
/// path and reached a node there: the path walked again from where
/// it starts as far as that step, the step by its name alone (its
/// traits and predicates filter what the name reached). `asked` is
/// how many steps of the query bear the name, wherever they stand:
/// with one of them off the path the answer is no. The walk is a
/// run of its own beside the one that ended, and what it raises is
/// dropped.
fn own_steps_reached(
    q: &Query,
    adapter: &impl ArborAdapter,
    run: &crate::Run,
    was: &str,
    asked: usize,
) -> bool {
    // (a correlated query's path reads its correlations: not a walk
    // to take apart)
    if asked == 0 || !q.correlations.is_empty() {
        return false;
    }
    let mut own = 0;
    for branch in &q.branches {
        for (at, elem) in branch.steps.iter().enumerate() {
            let PathElem::Step(step) = elem else { continue };
            if !matches!(&step.matcher, Matcher::Name(name) if name == was) {
                continue;
            }
            own += 1;
            let mut steps = branch.steps[..=at].to_vec();
            if let Some(PathElem::Step(last)) = steps.last_mut() {
                last.traits.clear();
                last.predicates.clear();
            }
            if !path_reaches(q, branch, steps, adapter, run) {
                return false;
            }
        }
    }
    own == asked
}

/// Whether a node of the source carries the trait `was` where the
/// query asks for it: every clause that names the trait stands on
/// a step of the query's own path, and the path walked again as far
/// as that step, the step under the trait alone, reaches a node.
/// The word is a right one there. A source's own nodes may carry a
/// trait of the name that a document grafted under it has left: an
/// object store's `object`, a stored object, beside the keyed
/// container of a JSON file, and a code arbor's `array` beside a
/// JSON list. The note was told all the same, and its sentence, "no
/// node of this source carries the trait", was false: `//*<object>
/// @| count` over a bucket answered 3 under it (lang's finding of
/// 2026-12-24, on the guide of the object stores). A clause that
/// negates the trait is asked the same thing: where no node carries
/// the word, it filters nothing and is told.
fn own_traits_reached(
    q: &Query,
    adapter: &impl ArborAdapter,
    run: &crate::Run,
    was: &str,
    asked: usize,
) -> bool {
    if asked == 0 || !q.correlations.is_empty() {
        return false;
    }
    let mut own = 0;
    for branch in &q.branches {
        for (at, elem) in branch.steps.iter().enumerate() {
            let PathElem::Step(step) = elem else { continue };
            let clauses = step
                .traits
                .iter()
                .filter(|c| c.alts.iter().any(|alt| alt.trim_start_matches('!') == was))
                .count();
            if clauses == 0 {
                continue;
            }
            own += clauses;
            let mut steps = branch.steps[..=at].to_vec();
            if let Some(PathElem::Step(last)) = steps.last_mut() {
                last.traits = vec![crate::syntax::ast::TraitClause {
                    alts: vec![was.to_string()],
                }];
                last.predicates.clear();
            }
            if !path_reaches(q, branch, steps, adapter, run) {
                return false;
            }
        }
    }
    own == asked
}

/// Whether the query's own path, cut to `steps` of `branch`, reaches
/// a node: a run of its own beside the one that ended, with no
/// pipeline, and what it raises dropped.
fn path_reaches(
    q: &Query,
    branch: &Branch,
    steps: Vec<PathElem>,
    adapter: &impl ArborAdapter,
    run: &crate::Run,
) -> bool {
    let mut walk = q.clone();
    walk.pipeline.clear();
    walk.join_at = 0;
    walk.branches = vec![Branch {
        steps,
        projection: None,
        anchor: branch.anchor.clone(),
        fields: Vec::new(),
    }];
    crate::value::ambient::beside_the_finished_run(|| {
        matches!(
            crate::graph::host::eval_with(&walk, adapter, Some(run.clone())),
            QueryResult::Nodes(nodes) if !nodes.is_empty()
        )
    })
}

pub(crate) fn usage_of_query(q: &Query) -> RegUsage {
    let mut a = scratch_arbor();
    a.walk_query(q, 0, None);
    collect_usage(&a)
}

pub(crate) fn usage_of_commands(commands: &[Command]) -> RegUsage {
    let mut a = scratch_arbor();
    for s in commands {
        a.walk_command(s, 0);
    }
    collect_usage(&a)
}

pub(crate) fn usage_of_operand(op: &Operand) -> RegUsage {
    let mut a = scratch_arbor();
    a.walk_operand(op, 0);
    collect_usage(&a)
}

/// The register names an argument can "invite" through the
/// parentheses: named recalls or pushes anywhere in
/// the argument, bare step matchers, and string-literal values —
/// every way a caller can hand a name in. A macro-pushed register
/// with an invited name is deliberate anaphora; one without is the
/// classic capture pitfall, and the lint refuses it.
pub(crate) fn operand_invites(op: &Operand) -> std::collections::BTreeSet<String> {
    let mut a = scratch_arbor();
    a.walk_operand(op, 0);
    let mut names = std::collections::BTreeSet::new();
    for n in &a.nodes {
        match n.name.as_deref() {
            Some("push") | Some("expr-push") | Some("subcontext") => {
                if let Some(Value::Str(s)) = node_prop(n, "name") {
                    names.insert(s.clone());
                }
            }
            Some("recall") => {
                if let Some(Value::Str(s)) = node_prop(n, "ref") {
                    if let Some(x) = s.strip_prefix("$.") {
                        if !x.is_empty() {
                            names.insert(x.to_string());
                        }
                    }
                }
            }
            Some("step") => {
                if let Some(Value::Str(s)) = node_prop(n, "matcher") {
                    names.insert(s.clone());
                }
            }
            Some("literal") => {
                if let Some(Value::Str(s)) = node_prop(n, "value") {
                    names.insert(s.clone());
                }
            }
            _ => {}
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expansion_root_carries_the_vocabulary_version() {
        // a macro body can guard on the version (ruling 2026-11-03)
        let arbor = expansion_arbor(&[]);
        assert_eq!(arbor.metadata(NodeId(0), "vocabulary"), Some(Value::Int(6)));
    }

    /// A reflected node names the properties it answers (the review
    /// of 2026-12-17, graph W2): `| %` and `:props` read them, and
    /// its children are no property of it. It named its children,
    /// and none of what it answered by name.
    #[test]
    fn a_reflected_node_names_its_properties() {
        let arbor = QueryArbor::parse("/a(/b){1;3}[::x = 1]? | @(::name; count(/*))").unwrap();
        let rows = |q: &str| -> Vec<String> {
            match crate::run(q, &arbor).unwrap() {
                crate::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
                crate::QueryResult::Nodes(_) => panic!("{q}: nodes"),
            }
        };
        assert_eq!(rows("//group:props"), ["@(::min; ::max; ::reach; ::form)"]);
        assert_eq!(
            rows("//group | %"),
            [r#"%(min = 1; max = 3; reach = "?"; form = "(/b){1;3}[::x = 1]?")"#]
        );
        // (a literal answers its value as its default projection too,
        // which is the property with the empty name and stands first
        // in the record: the user's ruling of 2026-12-22, AT3)
        assert_eq!(
            rows("//literal | %"),
            [r#"%("" = 1; value = 1; type = "int"; form = "1")"#]
        );
        // every name listed is one the node answers
        for (i, node) in arbor.nodes.iter().enumerate() {
            let id = NodeId(i as u64);
            let names = arbor.property_names(id);
            assert_eq!(names.len(), node.props.len());
            for name in names {
                assert!(arbor.property(id, &name).is_some(), "{name}");
            }
        }
        // the serializers write the nodes and their default values,
        // as they did
        assert_eq!(arbor.properties(NodeId(1)), Vec::new());
    }

    /// The form of a reflected metadata step is the step as it is
    /// written, with both of its characters (the review of
    /// 2026-12-17, graph W5): it read `\note`, the parent step.
    #[test]
    fn a_metadata_steps_form_is_the_step_as_written() {
        for (query, forms) in [
            (
                r"^\note/p[::n = 1]::text",
                vec![(r"^\", r"^\note"), ("/", "/p[::n = 1]")],
            ),
            (
                r"/a | ^\footnote[2]/*",
                vec![("/", "/a"), (r"^\", r"^\footnote[2]"), ("/", "/*")],
            ),
        ] {
            let arbor = QueryArbor::parse(query).unwrap();
            let read: Vec<(String, String)> = arbor
                .nodes
                .iter()
                .filter(|n| n.name.as_deref() == Some("step"))
                .map(|n| {
                    let prop = |key: &str| {
                        let found = n.props.iter().find(|(k, _)| k == key);
                        found.map(|(_, v)| v.to_string()).unwrap_or_default()
                    };
                    (prop("axis"), prop("form"))
                })
                .collect();
            let forms: Vec<(String, String)> = forms
                .into_iter()
                .map(|(a, f)| (a.to_string(), f.to_string()))
                .collect();
            assert_eq!(read, forms, "{query}");
            // and the step's form reads back as the step
            for (_, form) in &read {
                assert!(QueryArbor::parse(form).is_ok(), "{form}");
            }
        }
    }

    #[test]
    fn every_reflected_node_carries_its_form() {
        let arbor = QueryArbor::parse(
            r#"/a/b<x>[::n > 1 && ::m *= "q"] | .k(::k) | ::k @|{.k} %(s = (@_ | sum)) @| top(2; :s)"#,
        )
        .unwrap();
        let missing: Vec<String> = arbor
            .nodes
            .iter()
            .filter(|n| n.name.is_some() && !n.props.iter().any(|(k, _)| k == "form"))
            .map(|n| n.name.clone().unwrap_or_default())
            .collect();
        assert!(missing.is_empty(), "nodes without ::form: {missing:?}");
        // the form is the construct's own canonical text
        let step = arbor
            .nodes
            .iter()
            .find(|n| {
                n.name.as_deref() == Some("step")
                    && n.props
                        .iter()
                        .any(|(k, v)| k == "matcher" && *v == Value::Str("b".into()))
            })
            .unwrap();
        let form = step
            .props
            .iter()
            .find(|(k, _)| k == "form")
            .map(|(_, v)| v.clone());
        assert_eq!(
            form,
            Some(Value::Str(
                // (`*=` canonicalises to the pattern comparison)
                r#"/b<x>[::n > 1 && ::m == *"q"*]"#.into()
            ))
        );
    }

    /// A row's quoted key reflects as its text. (The parser marked
    /// the quoting with a NUL at the head of the name, and the
    /// reflection handed the marked name on.)
    #[test]
    fn a_rows_quoted_key_reflects_as_its_text() {
        let arbor = QueryArbor::parse(r#"= %(a = 1) ++ %("b c" = 2)"#).unwrap();
        let texts: Vec<String> = arbor
            .nodes
            .iter()
            .flat_map(|n| n.props.iter())
            .filter_map(|(_, v)| match v {
                Value::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "b c"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains('\u{0}')), "{texts:?}");
    }

    /// A tiny data adapter whose node ids deliberately set the top
    /// bit — permitted by the `NodeId` contract (opaque, hash- or
    /// pointer-derived). The old bit-63 tag scheme corrupted such
    /// ids: `untag` stripped the bit, so `name`/`children` landed on
    /// a different node than the adapter returned.
    struct HighBitData;

    impl ArborAdapter for HighBitData {
        fn root(&self) -> NodeId {
            NodeId(1 << 63)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            if node == NodeId(1 << 63) {
                vec![NodeId(u64::MAX)]
            } else {
                Vec::new()
            }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            if node == NodeId(u64::MAX) {
                Some("leaf".to_string())
            } else {
                None
            }
        }
        fn property(&self, node: NodeId, name: &str) -> Option<Value> {
            if node == NodeId(u64::MAX) && name == "kind" {
                Some(Value::Str("commit".to_string()))
            } else {
                None
            }
        }
    }

    #[test]
    fn data_ids_with_top_bit_round_trip() {
        let params = expansion_arbor(&[]);
        let data = HighBitData;
        let ad = ExpansionAdapter::new(params, &data);

        // The dataset mounts as a `data` child of the expansion root.
        let root = ad.root();
        let data_node = ad
            .children(root)
            .into_iter()
            .find(|&c| ad.name(c).as_deref() == Some("data"))
            .expect("data mount reachable by name");

        // Its child's real id is u64::MAX (top bit set); name and
        // property must read the *right* underlying node, not one
        // with the top bit stripped.
        let kids = ad.children(data_node);
        assert_eq!(kids.len(), 1);
        let leaf = kids[0];
        assert_eq!(ad.name(leaf).as_deref(), Some("leaf"));
        assert_eq!(
            ad.property(leaf, "kind"),
            Some(Value::Str("commit".to_string()))
        );

        // Synthetic ids are stable: re-surfacing a node yields the
        // same id, which the engine's cycle check relies on.
        assert_eq!(ad.children(data_node), kids);
    }

    /// The expansion adapter forwards the trait by hand: this holds
    /// what it leaves to the trait's defaults, each by its reason
    /// (told at the forwarders). A method added to the trait fails
    /// here until it is forwarded or named.
    #[test]
    fn every_method_of_the_trait_is_forwarded() {
        assert_eq!(
            crate::graph::adapter::methods_left_to_defaults(
                include_str!("reflect.rs"),
                "impl ArborAdapter for ExpansionAdapter<'_> {"
            ),
            [
                "metadata_catalogue",
                "mount_names",
                "elevated",
                "elevated_from"
            ]
        );
    }

    /// A dataset that answers what the trait's defaults would not:
    /// a root (1) over `row` (2) over `cell` (3), and a record of the
    /// scopes and nodes it was asked for.
    #[derive(Default)]
    struct Told {
        asked: RefCell<Vec<String>>,
    }

    impl ArborAdapter for Told {
        fn root(&self) -> NodeId {
            NodeId(1)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            match node.0 {
                1 => vec![NodeId(2)],
                2 => vec![NodeId(3)],
                _ => Vec::new(),
            }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            match node.0 {
                1 => Some("top".to_string()),
                2 => Some("row".to_string()),
                3 => Some("cell".to_string()),
                _ => None,
            }
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            (2..=3).contains(&node.0).then(|| NodeId(node.0 - 1))
        }
        fn property(&self, _node: NodeId, _name: &str) -> Option<Value> {
            None
        }
        fn answers_to(&self, node: NodeId, name: &str) -> bool {
            self.name(node).as_deref() == Some(name) || (node.0 == 2 && name == "line")
        }
        fn has_trait(&self, node: NodeId, name: &str) -> bool {
            node.0 == 3 && name == "chunk"
        }
        fn ref_property(&self, node: NodeId) -> Option<String> {
            (node.0 == 3).then(|| "href".to_string())
        }
        fn resolve_fragment(&self, _node: NodeId, fragment: &str) -> Option<NodeId> {
            (fragment == "top").then_some(NodeId(2))
        }
        fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
            (node.0 == 1 && name == "cell").then(|| vec![(NodeId(3), 2)])
        }
        fn select(&self, from: NodeId, _plan: &crate::StepPlan<'_>) -> Option<crate::Selection> {
            (from.0 == 2).then(|| crate::Selection {
                nodes: vec![(NodeId(3), 1)],
                applied: Vec::new(),
            })
        }
        fn select_plan(&self, scope: &[&str], _plan: &crate::StepPlan<'_>) -> Option<Vec<bool>> {
            self.asked
                .borrow_mut()
                .push(format!("select_plan {}", scope.join("/")));
            Some(vec![true])
        }
        fn graph_declarations(&self) -> Vec<crate::GraphDeclaration> {
            vec![crate::GraphDeclaration {
                scope: "/row/*".to_string(),
                step: "->*".to_string(),
                measures: vec!["rank".to_string()],
            }]
        }
        fn graph_measure(
            &self,
            scope: &str,
            _step: &str,
            _measure: &str,
            nodes: &[NodeId],
        ) -> Option<Vec<Value>> {
            let ids: Vec<String> = nodes.iter().map(|n| n.0.to_string()).collect();
            self.asked
                .borrow_mut()
                .push(format!("graph_measure {scope} {}", ids.join(" ")));
            Some(vec![Value::Int(nodes.len() as i64)])
        }
        fn has_node(&self, node: NodeId) -> bool {
            (1..=3).contains(&node.0)
        }
        fn provenance(&self, node: NodeId) -> crate::Provenance {
            crate::Provenance {
                source: (node.0 == 3).then(|| "shelf".to_string()),
                ..crate::Provenance::default()
            }
        }
        fn metadata_keys(&self, node: NodeId) -> Vec<String> {
            if node.0 == 3 {
                vec!["size".to_string()]
            } else {
                Vec::new()
            }
        }
    }

    /// A data node inside an expansion answers as the data does, the
    /// nodes of an answer under their handles and a scope as the data
    /// declared it (the review of 2026-12-17, graph W1: each of these
    /// was the trait's default here).
    #[test]
    fn a_data_node_answers_as_the_data_does() {
        let data = Told::default();
        let ad = ExpansionAdapter::new(expansion_arbor(&[]), &data);
        let root = ad.root();
        let top = *ad.children(root).last().expect("the data's root");
        let row = ad.children(top)[0];
        let cell = ad.children(row)[0];

        // the dataset's root is the child `data`, by that name alone
        assert!(ad.answers_to(top, "data"));
        assert!(!ad.answers_to(top, "top"));
        // an alias the data declares, a trait it answers
        assert!(ad.answers_to(row, "line"));
        assert!(ad.has_trait(cell, "chunk"));
        assert!(!ad.has_trait(row, "chunk"));
        // a node's own reference property, a fragment's landing
        assert_eq!(ad.ref_property(cell).as_deref(), Some("href"));
        assert_eq!(ad.resolve_fragment(cell, "top"), Some(row));
        // a search and a step handed to the data
        assert_eq!(ad.descendants_named(top, "cell"), Some(vec![(cell, 2)]));
        let plan = crate::StepPlan {
            axis: crate::PlanAxis::Child,
            name: Some("cell"),
            conjuncts: Vec::new(),
            traits: Vec::new(),
            limit: None,
            cap: crate::Cap::default(),
            order: None,
        };
        assert_eq!(
            ad.select(row, &plan).map(|s| s.nodes),
            Some(vec![(cell, 1)])
        );
        // a scope under `data` is the data's own, and no other is
        assert_eq!(ad.select_plan(&["data", "row"], &plan), Some(vec![true]));
        assert_eq!(ad.select_plan(&["row"], &plan), None);
        assert_eq!(ad.graph_declarations()[0].scope, "/data/row/*");
        assert_eq!(
            ad.graph_measure("/data/row/*", "->*", "rank", &[row, cell]),
            Some(vec![Value::Int(2)])
        );
        assert_eq!(ad.graph_measure("/row/*", "->*", "rank", &[row]), None);
        assert_eq!(
            ad.graph_measure("/data/row/*", "->*", "rank", &[row, root]),
            None
        );
        assert_eq!(
            *data.asked.borrow(),
            ["select_plan row", "graph_measure /row/* 2 3"]
        );
        // what a node records of itself
        assert_eq!(ad.provenance(cell).source.as_deref(), Some("shelf"));
        assert_eq!(ad.metadata_keys(cell), ["size"]);
        // a handle this adapter minted, and one it did not
        assert!(ad.has_node(cell));
        assert!(!ad.has_node(NodeId(DATA_BASE + 99)));
        assert!(ad.has_node(root));
        // a node of the expansion arbor is no data node
        assert_eq!(ad.ref_property(root), None);
        assert!(ad.provenance(root).is_empty());
        assert_eq!(ad.select_plan(&[], &plan), None);
    }

    /// Find every node of `kind` in pre-order.
    fn find_all(arbor: &QueryArbor, kind: &str) -> Vec<NodeId> {
        (0..arbor.nodes.len())
            .filter(|&i| arbor.nodes[i].name.as_deref() == Some(kind))
            .map(|i| NodeId(i as u64))
            .collect()
    }

    #[test]
    fn resolve_context_index_to_correlation_operand() {
        let a = QueryArbor::parse(
            "/a/* <=> /b/*[::x = $$0::x] <=> /c/*[::y = $$1::y] | %($$1::n; $$2::m)",
        )
        .unwrap();
        // Operands in $*k order are the joined expressions'
        // branches, in join order: /b/* is $*1, /c/* is $*2. The
        // driver (/a/*) is referenced as `$$`, not numbered.
        let first_matcher = |b: NodeId| {
            let step = a
                .children(b)
                .into_iter()
                .find(|&c| a.name(c).as_deref() == Some("step"))
                .unwrap();
            match a.property(step, "matcher").unwrap() {
                Value::Str(s) => s,
                v => panic!("matcher: {v:?}"),
            }
        };
        for ctx in find_all(&a, "context") {
            let k = match a.property(ctx, "index") {
                Some(Value::Int(i)) => i as usize,
                _ => continue,
            };
            let branch = a.resolve(ctx, "index", None).expect("operand resolves");
            assert_eq!(a.name(branch).as_deref(), Some("branch"));
            // `$$0` is the driver, `$$k` the k-th joined expression.
            assert_eq!(first_matcher(branch), ["a", "b", "c"][k], "$${k}");
        }
    }

    #[test]
    fn resolve_recall_ref_to_definition_site() {
        let a = QueryArbor::parse(
            "/row | .adult(::age) | .fare(::fare) \
             | %(a = $.adult; f = $.fare; one = $.1; top = $.)",
        )
        .unwrap();
        let name_of = |n: NodeId| match a.property(n, "name") {
            Some(Value::Str(s)) => s,
            v => panic!("name: {v:?}"),
        };
        let recalls = find_all(&a, "recall");
        assert_eq!(recalls.len(), 4);
        // $.adult and $.fare jump to their named subcontexts.
        assert_eq!(
            name_of(a.resolve(recalls[0], "ref", None).unwrap()),
            "adult"
        );
        assert_eq!(name_of(a.resolve(recalls[1], "ref", None).unwrap()), "fare");
        // $.1 is the first site in push order; $. the latest
        // preceding one.
        assert_eq!(
            name_of(a.resolve(recalls[2], "ref", None).unwrap()),
            "adult"
        );
        assert_eq!(name_of(a.resolve(recalls[3], "ref", None).unwrap()), "fare");
        // The whole-register views have no single site.
        let b = QueryArbor::parse("/row | .x(::n) | %(all = @.)").unwrap();
        let r = find_all(&b, "recall")[0];
        assert!(b.resolve(r, "ref", None).is_none());
    }
}

/// The parser's expander, over the dataset when the caller has one.
pub(crate) struct Reflector<'a> {
    data: Option<&'a dyn ArborAdapter>,
    /// What the expansions told that the query's run is to tell: a
    /// macro's body runs while the query is parsed, where no answer
    /// stands for a line to stand beside, so a deprecated spelling
    /// in a template expanded untold.
    told: RefCell<Vec<crate::Diagnostic>>,
}

impl<'a> Reflector<'a> {
    pub(crate) fn new(data: Option<&'a dyn ArborAdapter>) -> Reflector<'a> {
        Reflector {
            data,
            told: RefCell::new(Vec::new()),
        }
    }

    /// The lines the expansions left for the run, taken.
    pub(crate) fn take_told(&self) -> Vec<crate::Diagnostic> {
        std::mem::take(&mut self.told.borrow_mut())
    }
}

impl Expander for Reflector<'_> {
    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        match self.data {
            Some(a) => a.unit_scale(expr),
            None => crate::value::quantity::scale_expr(expr),
        }
    }
    fn unit_names(&self) -> Option<Vec<String>> {
        self.data.map(|a| a.unit_names())
    }
    fn usage_of_query(&self, q: &Query) -> RegUsage {
        usage_of_query(q)
    }
    fn usage_of_operand(&self, op: &Operand) -> RegUsage {
        usage_of_operand(op)
    }
    fn usage_of_commands(&self, commands: &[Command]) -> RegUsage {
        usage_of_commands(commands)
    }
    fn operand_invites(&self, op: &Operand) -> std::collections::BTreeSet<String> {
        operand_invites(op)
    }
    fn expand(
        &self,
        name: &str,
        body: &Query,
        bindings: &[(String, MacroBinding)],
        data_aware: bool,
    ) -> crate::Result<Vec<Answer>> {
        let arbor = expansion_arbor(bindings);
        // the same arbor again for the answers' forms: its ids are
        // deterministic, and the body's adapter owns the first
        let forms = expansion_arbor(bindings);
        let run = crate::graph::run::inherited().options();
        let result = if data_aware {
            let Some(data) = self.data else {
                return Err(QuarbError::parse(format!(
                    "macro '&{name}!' is data-aware: its expansion reads \
                     the dataset, so it needs an input (it cannot expand \
                     from query text alone)"
                )));
            };
            let combined = ExpansionAdapter::new(arbor, data);
            gate(body, &run)?;
            crate::graph::host::eval_expansion(body, &combined)
        } else {
            gate(body, &run)?;
            crate::graph::host::eval_expansion(body, &arbor)
        };
        // a deprecated spelling in the body is told with the query's
        // answer (the deprecations alone: a body's other lines are of
        // its expansion arbor, and stay with it)
        for line in crate::value::ambient::take_diagnostics() {
            if line.code == crate::diagnostic::INTERPOLATION_DEPRECATED {
                let mut told = self.told.borrow_mut();
                if !told.iter().any(|d| d.message == line.message) {
                    told.push(line);
                }
            }
        }
        // a refusal inside the body (a template that could not fill,
        // a read that failed) is the expansion's error, not an empty
        // answer
        if let Some(why) = crate::value::ambient::take_refusal() {
            return Err(QuarbError::expansion(format!(
                "in expansion of '&{name}': {why}"
            )));
        }
        match result {
            // a quarq answers its content as structure; any other
            // value its text, parsed as today
            QueryResult::Values(vs) => Ok(vs
                .into_iter()
                .map(|v| match v {
                    Value::Quarq(q) => Answer::Form(q.into_form()),
                    other => Answer::Text(other.to_string()),
                })
                .collect()),
            // a reflected node answers its own construct, grafted as
            // a copy (design paper: a body may answer in structure)
            QueryResult::Nodes(ns) => ns
                .into_iter()
                .map(|n| {
                    let form = if data_aware && ExpansionAdapter::is_data(n) {
                        None
                    } else {
                        forms.form_at(n)
                    };
                    form.map(Answer::Form).ok_or_else(|| {
                        QuarbError::parse(format!(
                            "macro '&{name}' answered a node that is no form (the \
                             expansion root, a rest parameter, or a data node); \
                             answer a form's node, a quarq, or a text"
                        ))
                    })
                })
                .collect(),
        }
    }
}
