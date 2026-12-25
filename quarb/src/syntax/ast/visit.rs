//! One walk over the syntax tree: a [`Visitor`] sees every query,
//! command, path element, predicate expression and operand, and the
//! `walk_*` functions descend into the children — so a question
//! about a query ("does it name the shell?", "which context index
//! does it reach?") is a visitor with one or two methods, and the
//! descent is written once.
//!
//! A visitor that stops at a boundary (a nested query that opens a
//! context of its own) overrides the method for that node and does
//! not call the walk.

use super::{
    Anchor, Arg, Branch, Command, FnCall, IndexSpec, InterpSeg, Operand, PathElem, PredExpr,
    Predicate, PushBody, Query,
};

/// Sees each node of the tree; every method descends by default.
pub trait Visitor {
    fn query(&mut self, q: &Query) {
        walk_query(self, q);
    }
    fn branch(&mut self, b: &Branch) {
        walk_branch(self, b);
    }
    fn command(&mut self, s: &Command) {
        walk_command(self, s);
    }
    fn elem(&mut self, e: &PathElem) {
        walk_elem(self, e);
    }
    fn predicate(&mut self, p: &Predicate) {
        walk_predicate(self, p);
    }
    fn pred(&mut self, e: &PredExpr) {
        walk_pred(self, e);
    }
    fn operand(&mut self, o: &Operand) {
        walk_operand(self, o);
    }
    fn call(&mut self, c: &FnCall) {
        walk_call(self, c);
    }
    fn anchor(&mut self, a: &Anchor) {
        walk_anchor(self, a);
    }
    /// One spec of a value's brackets, `v[…]`, the rows' or the
    /// columns': an expression or a condition read where the value
    /// is indexed.
    fn index(&mut self, s: &IndexSpec) {
        walk_index(self, s);
    }
}

pub fn walk_query<V: Visitor + ?Sized>(v: &mut V, q: &Query) {
    for c in &q.correlations {
        v.query(c);
    }
    for b in &q.branches {
        v.branch(b);
    }
    for s in &q.pipeline {
        v.command(s);
    }
}

pub fn walk_branch<V: Visitor + ?Sized>(v: &mut V, b: &Branch) {
    v.anchor(&b.anchor);
    for e in &b.steps {
        v.elem(e);
    }
    // what the branch reads after its projection (`::tags[1]`,
    // `::head:year`), kept on the branch where a union's branches
    // differ: commands, as the same reads are over a pipe. No walk
    // took them, so a read written there passed every check of the
    // parse (the review of 2026-11-23).
    for c in &b.fields {
        v.command(c);
    }
}

/// The specs of a value's brackets: a list of them each, an
/// expression as an operand, a condition as one. No walk took them,
/// so a read written in a value's brackets was seen by no check but
/// the ordinals' own (the review of 2026-11-23).
pub fn walk_index<V: Visitor + ?Sized>(v: &mut V, s: &IndexSpec) {
    match s {
        IndexSpec::List(items) | IndexSpec::Coords(items) => {
            for i in items {
                v.index(i);
            }
        }
        IndexSpec::Expr(e) => v.operand(e),
        IndexSpec::Cond(e) => v.pred(e),
        IndexSpec::At(_) | IndexSpec::Range(..) | IndexSpec::Name(_) | IndexSpec::Unit(_) => {}
    }
}

pub fn walk_anchor<V: Visitor + ?Sized>(v: &mut V, a: &Anchor) {
    if let Anchor::Id(op) = a {
        v.operand(op);
    }
}

pub fn walk_call<V: Visitor + ?Sized>(v: &mut V, c: &FnCall) {
    for a in &c.args {
        match a {
            Arg::Expr(e) => v.operand(e),
            Arg::Hole(h) => v.operand(&h.expr),
            Arg::Opt { value: Some(e), .. } => v.operand(e),
            Arg::Pairs { keys, values } => {
                v.operand(keys);
                v.operand(values);
            }
            Arg::Lit(_)
            | Arg::Key(_)
            | Arg::Range(_, _)
            | Arg::Named { .. }
            | Arg::Opt { value: None, .. } => {}
        }
    }
}

pub fn walk_command<V: Visitor + ?Sized>(v: &mut V, s: &Command) {
    match s {
        Command::SessionPush(_) => {}
        Command::Hole { hole, .. } => v.operand(&hole.expr),
        Command::Func(call)
        | Command::Agg(call)
        | Command::RecordWith(call)
        | Command::RecordPush { call, .. } => v.call(call),
        Command::Subcontext { body, .. } => v.query(body),
        Command::Expr(e)
        | Command::AggExpr(e)
        | Command::ExprPush { expr: e, .. }
        | Command::AggPush {
            body: e,
            window: None,
            ..
        } => v.operand(e),
        // a windowed push: its condition is read with its body
        Command::AggPush {
            body: e,
            window: Some(w),
            ..
        } => {
            if let Some(cond) = &w.cond {
                v.pred(cond);
            }
            v.operand(e)
        }
        Command::AggRecord { call, .. } => v.call(call),
        Command::Select(p) => v.predicate(p),
        Command::Filter(e) => v.pred(e),
        Command::Nav(b) => v.branch(b),
        Command::MapPipe(inner)
        | Command::Repeat { command: inner, .. }
        | Command::Attach { command: inner, .. }
        | Command::Fold { command: inner, .. }
        | Command::RowFold { command: inner, .. } => v.command(inner),
        Command::Push(_)
        | Command::Recall(_)
        | Command::Splice(_)
        | Command::SpliceAs { .. }
        | Command::Param { .. }
        | Command::AggRecall(_)
        | Command::Spread { .. }
        | Command::FieldsPush => {}
    }
}

pub fn walk_elem<V: Visitor + ?Sized>(v: &mut V, e: &PathElem) {
    match e {
        PathElem::Hole(h) => v.operand(&h.expr),
        PathElem::Param(_) | PathElem::Mark(_) => {}
        PathElem::Step(st) => {
            for p in &st.predicates {
                v.predicate(p);
            }
        }
        PathElem::Group(g) => {
            for alt in &g.alts {
                for e in alt {
                    v.elem(e);
                }
            }
            for p in &g.predicates {
                v.predicate(p);
            }
        }
        PathElem::Push { body, .. } => match body {
            PushBody::Query(q) => v.query(q),
            PushBody::Expr(e) => v.operand(e),
        },
    }
}

pub fn walk_predicate<V: Visitor + ?Sized>(v: &mut V, p: &Predicate) {
    match p {
        Predicate::Expr(e) => v.pred(e),
        Predicate::Computed(o) => v.operand(o),
        Predicate::Positions(_)
        | Predicate::Index(_)
        | Predicate::Range(..)
        | Predicate::RangeForm(_, _) => {}
    }
}

pub fn walk_pred<V: Visitor + ?Sized>(v: &mut V, e: &PredExpr) {
    // as deep as a flat `a || b || …` is long (see `eval_operand`)
    stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || walk_pred_in(v, e))
}

fn walk_pred_in<V: Visitor + ?Sized>(v: &mut V, e: &PredExpr) {
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => {
            v.pred(a);
            v.pred(b);
        }
        PredExpr::Not(a) => v.pred(a),
        PredExpr::Compare(l, _, r, _) => {
            v.operand(l);
            v.operand(r);
        }
        PredExpr::Chain(operands, _, _) => operands.iter().for_each(|o| v.operand(o)),
        PredExpr::Truthy(o) => v.operand(o),
    }
}

pub fn walk_operand<V: Visitor + ?Sized>(v: &mut V, o: &Operand) {
    // as deep as a flat chain is long: the stack grows where it runs
    // short (see `eval_operand`)
    stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || walk_operand_in(v, o))
}

fn walk_operand_in<V: Visitor + ?Sized>(v: &mut V, o: &Operand) {
    match o {
        Operand::Apply { base, .. } => v.operand(base),
        Operand::Rel { steps, anchor, .. } => {
            v.anchor(anchor);
            for e in steps {
                v.elem(e);
            }
        }
        Operand::Ctx { steps, .. } => {
            for e in steps {
                v.elem(e);
            }
        }
        Operand::Arith { left, right, .. } | Operand::Concat { left, right, .. } => {
            v.operand(left);
            v.operand(right);
        }
        Operand::Row(items) => {
            for (_, i) in items {
                v.operand(i);
            }
        }
        Operand::Through { base, .. } => v.operand(base),
        Operand::Projected { base, shape } => {
            v.operand(base);
            match shape {
                crate::syntax::ast::ProjShape::Value(x)
                | crate::syntax::ast::ProjShape::Key { key: x, .. } => v.operand(x),
                crate::syntax::ast::ProjShape::Columns {
                    items,
                    index,
                    casts,
                    autoindex: _,
                } => {
                    for (_, item) in items {
                        v.operand(item);
                    }
                    if let Some(i) = index {
                        v.operand(i);
                    }
                    for c in casts {
                        v.operand(c);
                    }
                }
            }
        }
        Operand::Neg(inner)
        | Operand::Not(inner, _)
        | Operand::Doubled { inner, .. }
        | Operand::Desc(inner)
        | Operand::Spread(inner)
        | Operand::Gathered(inner)
        | Operand::Deref(inner)
        | Operand::Invoking(inner)
        | Operand::Position(inner)
        | Operand::Driver(inner) => v.operand(inner),
        Operand::Typed { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. }
        | Operand::InType { inner, .. } => v.operand(inner),
        Operand::LabelIndex { base, labels } => {
            v.operand(base);
            for l in labels {
                v.operand(l);
            }
        }
        Operand::Group(e) => v.pred(e),
        Operand::Field { base, .. } | Operand::ValueMeta { base, .. } => v.operand(base),
        Operand::Index { base, rows, cols } => {
            v.operand(base);
            v.index(rows);
            if let Some(cols) = cols {
                v.index(cols);
            }
        }
        Operand::Coalesce { left, right } => {
            v.operand(left);
            v.operand(right);
        }
        Operand::PeerReg { at, .. } => {
            if let Some(at) = at {
                v.operand(at)
            }
        }
        Operand::List(items) => {
            for i in items {
                v.operand(i);
            }
        }
        Operand::Table { rows, .. } => {
            for row in rows {
                match row {
                    crate::syntax::ast::TableRow::List(items) => {
                        for i in items {
                            v.operand(i);
                        }
                    }
                    crate::syntax::ast::TableRow::Record(items) => {
                        for (_, i) in items {
                            v.operand(i);
                        }
                    }
                }
            }
        }
        Operand::RecordArray { rows, .. } => {
            for row in rows {
                for (_, i) in row {
                    v.operand(i);
                }
            }
        }
        Operand::Range { from, to, step } => {
            for bound in [from, to, step].into_iter().flatten() {
                v.operand(bound);
            }
        }
        Operand::Piped { expr, commands }
        | Operand::RelRead {
            rel: expr,
            reads: commands,
        } => {
            v.operand(expr);
            for s in commands {
                v.command(s);
            }
        }
        Operand::Cond { cond, then, other } => {
            v.pred(cond);
            v.operand(then);
            v.operand(other);
        }
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => {
            v.operand(scrutinee);
            for (t, _, r) in arms {
                v.operand(t);
                v.operand(r);
            }
            v.operand(other);
        }
        Operand::Interp(segs) => {
            for seg in segs {
                match seg {
                    InterpSeg::Text(_) => {}
                    InterpSeg::Expr(e) | InterpSeg::Strict(e, _) => v.operand(e),
                    InterpSeg::Default(e, f) => {
                        v.operand(e);
                        v.operand(f);
                    }
                }
            }
        }
        Operand::Hole(h) => v.operand(&h.expr),
        Operand::Pattern(_)
        | Operand::Lit(_)
        | Operand::Recall(_)
        | Operand::Topic
        | Operand::Cursor
        | Operand::Seed
        | Operand::MinusItem { .. }
        | Operand::WindowedRead { .. }
        | Operand::NamedCaptures
        | Operand::ThreadOrdinal
        | Operand::GroupOrdinal
        | Operand::ThreadCount
        | Operand::GroupCount
        | Operand::LocalOrdinal
        | Operand::WalkFact { .. }
        | Operand::StepsTaken
        | Operand::Param(_)
        | Operand::Capture(_)
        | Operand::Edge { .. }
        | Operand::Topics
        | Operand::Positions { .. }
        | Operand::Matrix { .. }
        | Operand::CtxTable
        | Operand::Now
        | Operand::Edges { .. } => {}
    }
}
