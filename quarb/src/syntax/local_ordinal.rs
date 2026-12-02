//! The two ordinals that belong to a construct (rulings 2026-11-23):
//! `$thread`, the ordinal among the threads that parentheses have in
//! flight, and `$ord`, the ordinal within a condition in brackets or
//! a map pipe.
//!
//! `$THREAD` is a global: the ordinal of the thread at the top of
//! the query, read wherever a thread stands. The two words in lower
//! case belong to what stands around them, as `$iter` belongs to its
//! quantifier, and with nothing around them the query is refused when
//! it is parsed. The check runs on the query the parser returns, the
//! definitions expanded.
//!
//! `$thread` reads the nearest parentheses a thread runs for itself:
//! a group in a path (its alternatives; the guard written after it
//! stands outside), a subcontext (a parenthesized pipeline, a push's
//! body, a path read as an operand). A subcontext's own threads are
//! numbered from one for each thread that entered, one on its first
//! step; inside a group the walks of one repetition, under a count
//! and under a cost budget alike (ruling 2026-11-23: "drop the
//! special case"). The number is the exact walk's, one walk per
//! history: a group whose body reads the word is walked in no
//! shorter form ([`group_reads_thread`]).
//!
//! `$ord` reads the nearest condition in brackets that is asked
//! inside one thread, or map pipe: at a step it numbers the
//! nodes the step reached from one origin and the predicates to its
//! left kept, on a value its items, under `$|` the items. A bracket
//! after `@|` or `|` chooses among threads, whose ordinal is
//! `$THREAD`: `$ord` reads past it to a construct around it, and
//! with none it is refused. An ordinal computed inside a construct
//! reads that construct's (`/a/*[::tags[$ord] = "x"]`,
//! `v $| @_[$ord - 1]`).
//!
//! A number made of an ordinal word other than the bracket's own
//! picks by the bracket's own ordinal, as a literal number does
//! (ruling 2026-11-23: "This feature does something, I don't see a
//! compelling reason to ban it"; no warning). The bracket's own
//! ordinal is `$ord` at a step and in a map pipe's bracket,
//! `$THREAD` after a pipe at the top of the query, `$thread` after a
//! pipe inside parentheses. So `[$THREAD]` at a step is
//! `[$ord = $THREAD]`, the k-th node of the k-th thread, and
//! `[$THREAD mod 2]` the first node of each odd thread; inside
//! parentheses `@| [$THREAD]` is `[$thread = $THREAD]`. [`number`]
//! reads the form. The number is a computed ordinal, as a register
//! in brackets is (`[$.n]`): a negative one counts from the end. A
//! step's bracket is made one when it is parsed; a bracket after a
//! pipe is read where it is asked (`filter_command`), which knows
//! what stands around it.
//!
//! The bracket's own word is not such a number. Alone, the comparison
//! would hold for everything, and the form is refused (ruling
//! 2026-11-23: "refuse if tautology"): `[$ord]` at a step and in a
//! map pipe's bracket, `@| [$THREAD]` at the top of the query,
//! `@| [$thread]` inside parentheses. In arithmetic alone it is
//! refused too, as any arithmetic that reads what the brackets are
//! judging is (ruling 2026-11-24: "Refuse any arithmetic that reads
//! the candidate (unless turned into boolean condition with an
//! equation)"): `[$ord mod 2]` was read for truth and kept the odd
//! ones, where arithmetic alone in brackets is a number; the test is
//! written `[$ord mod 2 = 1]`.
//!
//! [`reads`] answers for one condition whether it reads `$ord` at
//! its own level: such a condition selects as a number in its place
//! would. At a step it counts what the predicates to its left kept,
//! and it is refused where a number is (a group, a trait's step
//! body, after a join condition).

use super::ast::visit::{self, Visitor};
use super::ast::{
    Command, Group, IndexSpec, Operand, PathElem, PredExpr, Predicate, PushBody, Query,
};

/// The specs of a value's brackets, a list's items each.
fn each_spec<'a>(spec: &'a IndexSpec, f: &mut dyn FnMut(&'a IndexSpec)) {
    match spec {
        // (three or more written coordinates are a list of specs too)
        IndexSpec::List(items) | IndexSpec::Coords(items) => {
            for s in items {
                each_spec(s, f);
            }
        }
        other => f(other),
    }
}

/// The specs of one pair of brackets on a value.
fn specs<'a>(rows: &'a IndexSpec, cols: &'a Option<IndexSpec>) -> Vec<&'a IndexSpec> {
    let mut out: Vec<&IndexSpec> = Vec::new();
    each_spec(rows, &mut |s| out.push(s));
    if let Some(cols) = cols {
        each_spec(cols, &mut |s| out.push(s));
    }
    out
}

/// What a refused read lacked.
#[derive(Clone)]
enum Lack {
    /// `$thread` with no parentheses around it.
    Parentheses,
    /// `$nthreads` with no parentheses around it.
    CountParentheses,
    /// `$nthreads` in a repeated group of a path, which numbers its
    /// walks and has no count of them.
    CountInGroup,
    /// `$ord` with no construct around it.
    Construct,
    /// `$ord` in a bracket that chooses threads, with no construct
    /// around that: inside parentheses or at the top of the query.
    Threads { inside: bool },
    /// An ordinal word alone in the brackets whose own ordinal it
    /// is; whether the brackets choose threads (they stand after a
    /// pipe, where the number is written after the aggregation pipe).
    Alone(&'static str, bool),
    /// Arithmetic alone in brackets that reads what the brackets are
    /// judging, as it was written.
    Arithmetic(String),
}

/// Arithmetic alone in brackets that reads what the brackets are
/// judging (ruling 2026-11-24: "Refuse any arithmetic that reads the
/// candidate (unless turned into boolean condition with an
/// equation)"), as written; `own` is the brackets' own ordinal word.
/// Arithmetic alone in brackets is a number, and a number selects:
/// one that reads nothing of the candidate is an ordinal (`[$.k +
/// 1]`, `[$THREAD + 1]` at a step). One that reads the candidate,
/// its own ordinal (`[$ord mod 2]`, `[$ord - 1]`), a property or the
/// item (`[::n + 0]`, `[$_ * 2]`), is neither an ordinal nor a test:
/// it was read for truth, `[$ord mod 2]` keeping the odd ones, and is
/// refused when the query is parsed.
fn judged_arithmetic(e: &PredExpr, own: &'static str) -> Option<String> {
    // (a minus before a read is arithmetic as `+` between two is)
    let PredExpr::Truthy(op @ (Operand::Arith { .. } | Operand::Neg(_) | Operand::Desc(_))) = e
    else {
        return None;
    };
    if crate::syntax::parser::node_free(op) {
        return None;
    }
    // a number made of ordinal words picks by the brackets' own
    // ordinal, unless it reads that one
    if let Some(words) = number(op) {
        let reads_own = match own {
            "$THREAD" => words.thread,
            "$thread" => words.group,
            _ => words.local,
        };
        if !reads_own {
            return None;
        }
    }
    Some(crate::syntax::unparse::operand_text(op))
}

/// The word, where the condition is an ordinal word alone.
fn alone(e: &PredExpr) -> Option<&'static str> {
    match e {
        PredExpr::Truthy(Operand::ThreadOrdinal) => Some("$THREAD"),
        PredExpr::Truthy(Operand::GroupOrdinal) => Some("$thread"),
        PredExpr::Truthy(Operand::LocalOrdinal) => Some("$ord"),
        _ => None,
    }
}

struct Check {
    /// How many parentheses stand around the read.
    parentheses: usize,
    /// Whether the nearest of them are a group's of a path: its walks
    /// are numbered as they are taken (`$thread`), and their count
    /// is not at hand while they are (`$nthreads`).
    in_group: bool,
    /// How many constructs `$ord` reads stand around the read.
    constructs: usize,
    /// How many brackets that choose threads stand around it.
    filters: usize,
    /// Whether the command about to be visited is a map
    /// pipe's own: its bracket is asked of the items.
    of_items: bool,
    refused: Option<Lack>,
    /// The refusal of a range in a bracket after a pipe one of whose
    /// bounds is the bracket's own ordinal, in its own words.
    range_refused: Option<String>,
}

impl Check {
    /// A range in a bracket after a pipe is read once, before its
    /// threads: a bound that is the bracket's own ordinal (`@|
    /// [1..($THREAD)]` at the top of the query, `$thread` inside
    /// parentheses, `$ord` under a map pipe) has no thread to
    /// read it for. Refused here, when the query is parsed, as a
    /// step's is; the run refused it where it was asked.
    fn range_of_own(&mut self, e: &PredExpr, own: &'static str) {
        if let PredExpr::Truthy(op @ Operand::Range { .. }) = e
            && number(op).is_some_and(|w| match own {
                "$THREAD" => w.thread,
                "$thread" => w.group,
                _ => w.local,
            })
        {
            self.range_refused.get_or_insert_with(|| {
                crate::syntax::parser::range_reads_a_candidate(op, Some(own))
                    .to_string()
                    .trim_start_matches("parse error: ")
                    .to_string()
            });
        }
    }

    fn inside(&mut self, f: impl FnOnce(&mut Check)) {
        self.within(false, f)
    }

    /// Inside parentheses: a subcontext's, or a group's of a path.
    fn within(&mut self, group: bool, f: impl FnOnce(&mut Check)) {
        let around = std::mem::replace(&mut self.in_group, group);
        self.parentheses += 1;
        f(self);
        self.parentheses -= 1;
        self.in_group = around;
    }

    fn counted(&mut self, f: impl FnOnce(&mut Check)) {
        self.constructs += 1;
        f(self);
        self.constructs -= 1;
    }

    fn refuse(&mut self, lack: Lack) {
        self.refused.get_or_insert(lack);
    }
}

impl Visitor for Check {
    fn operand(&mut self, o: &Operand) {
        match o {
            Operand::GroupOrdinal if self.parentheses == 0 => self.refuse(Lack::Parentheses),
            Operand::GroupCount if self.parentheses == 0 => self.refuse(Lack::CountParentheses),
            Operand::GroupCount if self.in_group => self.refuse(Lack::CountInGroup),
            Operand::LocalOrdinal if self.constructs == 0 => self.refuse(match self.filters {
                0 => Lack::Construct,
                _ => Lack::Threads {
                    inside: self.parentheses > 0,
                },
            }),
            // a path read as an operand is run by the thread it is
            // read on: a subcontext, with or without parentheses
            // written around it
            Operand::Rel { steps, .. } if !steps.is_empty() => {
                self.inside(|v| visit::walk_operand(v, o))
            }
            Operand::Piped { .. } => self.inside(|v| visit::walk_operand(v, o)),
            // (by hand: a condition in the brackets counts its own items)
            Operand::Index { base, rows, cols } => {
                self.operand(base);
                for spec in specs(rows, cols) {
                    match spec {
                        // an ordinal is computed by what stands
                        // around the brackets
                        IndexSpec::Expr(e) => self.operand(e),
                        // a condition is asked of the items
                        IndexSpec::Cond(e) => {
                            if let Some(written) = judged_arithmetic(e, "$ord") {
                                self.refuse(Lack::Arithmetic(written));
                            }
                            self.counted(|v| v.pred(e))
                        }
                        _ => {}
                    }
                }
            }
            _ => visit::walk_operand(self, o),
        }
    }

    fn elem(&mut self, e: &PathElem) {
        match e {
            // the alternatives stand inside the group's parentheses,
            // the guard written after them outside
            PathElem::Group(g) => {
                self.within(true, |v| {
                    for alt in &g.alts {
                        for e in alt {
                            v.elem(e);
                        }
                    }
                });
                for p in &g.predicates {
                    self.predicate(p);
                }
            }
            PathElem::Push {
                body: PushBody::Query(q),
                ..
            } => self.inside(|v| v.query(q)),
            _ => visit::walk_elem(self, e),
        }
    }

    fn predicate(&mut self, p: &Predicate) {
        match p {
            // a step's condition is asked of its nodes: `$ord` is
            // their own ordinal
            Predicate::Expr(e) => {
                if let Some(word @ "$ord") = alone(e) {
                    self.refuse(Lack::Alone(word, false));
                }
                if let Some(written) = judged_arithmetic(e, "$ord") {
                    self.refuse(Lack::Arithmetic(written));
                }
                self.counted(|v| visit::walk_predicate(v, p))
            }
            _ => visit::walk_predicate(self, p),
        }
    }

    fn command(&mut self, c: &Command) {
        let of_items = std::mem::take(&mut self.of_items);
        match c {
            // a map pipe's command is asked of the items
            Command::MapPipe(inner) => self.counted(|v| {
                v.of_items = true;
                v.command(inner);
                v.of_items = false;
            }),
            // the map pipe's own bracket is asked of the items:
            // `$ord` is their own ordinal
            Command::Filter(e) | Command::Select(Predicate::Expr(e)) if of_items => {
                if let Some(word @ "$ord") = alone(e) {
                    self.refuse(Lack::Alone(word, false));
                }
                if let Some(written) = judged_arithmetic(e, "$ord") {
                    self.refuse(Lack::Arithmetic(written));
                }
                self.range_of_own(e, "$ord");
                self.pred(e);
            }
            // a bracket after a pipe chooses among threads (the walk
            // hands a selecting condition to `pred`, not `predicate`):
            // their own ordinal is `$THREAD` at the top of the query
            // and `$thread` inside parentheses. (`$ord` is never this
            // bracket's own: alone it is a number to pick a thread
            // by where a construct around the bracket has one,
            // `[$thread = $ord]`, and refused below where none has.)
            Command::Filter(e) | Command::Select(Predicate::Expr(e)) => {
                match (alone(e), self.parentheses == 0) {
                    (Some(word @ "$THREAD"), true) | (Some(word @ "$thread"), false) => {
                        self.refuse(Lack::Alone(word, true))
                    }
                    _ => {}
                }
                let own = match self.parentheses {
                    0 => "$THREAD",
                    _ => "$thread",
                };
                if let Some(written) = judged_arithmetic(e, own) {
                    self.refuse(Lack::Arithmetic(written));
                }
                self.range_of_own(e, own);
                self.filters += 1;
                self.pred(e);
                self.filters -= 1;
            }
            Command::Subcontext { body, .. } => self.inside(|v| v.query(body)),
            _ => visit::walk_command(self, c),
        }
    }
}

/// Refuse a `$thread` that no parentheses enclose, and a `$ord` that
/// no condition asked inside one thread and no map pipe
/// encloses.
pub(crate) fn check(q: &Query) -> Result<(), String> {
    let mut v = Check {
        parentheses: 0,
        in_group: false,
        constructs: 0,
        filters: 0,
        of_items: false,
        refused: None,
        range_refused: None,
    };
    v.query(q);
    let Some(lack) = v.refused else {
        return match v.range_refused {
            Some(why) => Err(why),
            None => Ok(()),
        };
    };
    Err(match lack {
        Lack::Parentheses => "'$thread' reads a group or a subcontext around it, and none \
                              encloses it here; the query's thread is '$THREAD'"
            .to_string(),
        Lack::CountParentheses => "'$nthreads' counts the threads of a subcontext around it, \
                                   and none encloses it here; the query's context is counted \
                                   by '$NTHREADS'"
            .to_string(),
        Lack::CountInGroup => "'$nthreads' counts the threads a subcontext has in flight; in \
                               a repeated group of a path '$thread' numbers the walks of a \
                               repetition as they are taken, and their count is not at hand \
                               until the repetition is whole"
            .to_string(),
        Lack::Construct => "'$ord' reads a bracket's condition or a map pipe around it, \
                            and none encloses it here; the thread's ordinal is '$THREAD'"
            .to_string(),
        Lack::Threads { inside } => format!(
            "'$ord' numbers the items or nodes inside one thread, and this bracket chooses \
             threads: their ordinal is '{}'",
            match inside {
                true => "$thread",
                false => "$THREAD",
            }
        ),
        // (after a plain pipe a number in brackets is refused: the
        // number that picks a thread is written `@| [2]`, and the
        // advice named the refused form)
        // (arithmetic that opens with a negation: `!` takes the atom
        // after it, where it took the whole expression)
        Lack::Arithmetic(written) if written.starts_with('!') => format!(
            "'[{written}]' is arithmetic on a negation, '!' taking what stands right after \
             it alone: the arithmetic negated is written '[!({})]'",
            &written[1..]
        ),
        Lack::Arithmetic(written) => format!(
            "'[{written}]' is arithmetic on what the brackets are judging, neither an ordinal \
             nor a test: compare it, '[{written} = 1]'"
        ),
        Lack::Alone(word, threads) => format!(
            "'[{word}]' compares the bracket's own ordinal with itself and holds for \
             everything: compare it, '[{word} = 2]', or write the number, '{}'",
            match threads {
                true => "@| [2]",
                false => "[2]",
            }
        ),
    })
}

/// The ordinal words a number reads.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Words {
    /// `$THREAD`
    pub(crate) thread: bool,
    /// `$thread`
    pub(crate) group: bool,
    /// `$ord`
    pub(crate) local: bool,
}

impl Words {
    fn any(self) -> bool {
        self.thread || self.group || self.local
    }

    /// Whether the number picks in a bracket whose own ordinal is
    /// `own`: it reads an ordinal word, and not the bracket's own.
    pub(crate) fn pick_by(self, own: &Operand) -> bool {
        let reads_own = match own {
            Operand::ThreadOrdinal => self.thread,
            Operand::GroupOrdinal => self.group,
            Operand::LocalOrdinal => self.local,
            _ => true,
        };
        self.any() && !reads_own
    }
}

/// The ordinal words of a number made of them: the three words,
/// number literals and registers, arithmetic and negation of those,
/// a range whose bounds are such, at least one word among them. `None` for anything else, a read of
/// the node or the topic above all: that is a condition.
pub(crate) fn number(op: &Operand) -> Option<Words> {
    fn read(op: &Operand, words: &mut Words) -> bool {
        match op {
            Operand::ThreadOrdinal => words.thread = true,
            Operand::GroupOrdinal => words.group = true,
            Operand::LocalOrdinal => words.local = true,
            // (a count of the context is a number of what stands
            // around, as a register is: `[$NTHREADS - $THREAD]`)
            Operand::Lit(crate::value::Value::Int(_) | crate::value::Value::Float(_))
            | Operand::Recall(_)
            | Operand::ThreadCount
            | Operand::GroupCount => {}
            Operand::Arith { left, right, .. } => return read(left, words) && read(right, words),
            Operand::Neg(inner) => return read(inner, words),
            // a range of them (`[1..($THREAD)]`, ruling 2026-11-24:
            // an ordinal word works as a bound)
            Operand::Range { from, to, step } => {
                return [from, to, step]
                    .into_iter()
                    .flatten()
                    .all(|bound| read(bound, words));
            }
            _ => return false,
        }
        true
    }
    let mut words = Words::default();
    (read(op, &mut words) && words.any()).then_some(words)
}

/// Whether an expression alone in brackets is a number that picks
/// there, the brackets' own ordinal being `own`: a number made of an
/// ordinal word other than `own` (the header's rule). The parser
/// asks it for a step's brackets, the run for brackets after a pipe.
pub(crate) fn picks_by(op: &Operand, own: &Operand) -> bool {
    number(op).is_some_and(|words| words.pick_by(own))
}

/// The reads of `$thread` that are one group's: in its alternatives
/// and outside every parentheses nested in them, as [`Check`] frames
/// them.
struct OfGroup(bool);

impl Visitor for OfGroup {
    fn operand(&mut self, o: &Operand) {
        match o {
            Operand::GroupOrdinal => self.0 = true,
            // a subcontext numbers its own threads
            Operand::Rel { steps, .. } if !steps.is_empty() => {}
            Operand::Piped { .. } => {}
            Operand::Index { base, rows, cols } => {
                self.operand(base);
                for spec in specs(rows, cols) {
                    match spec {
                        IndexSpec::Expr(e) => self.operand(e),
                        IndexSpec::Cond(e) => self.pred(e),
                        _ => {}
                    }
                }
            }
            _ => visit::walk_operand(self, o),
        }
    }

    fn elem(&mut self, e: &PathElem) {
        match e {
            // a group nested in this one numbers its own walks; its
            // guard stands outside it, in this one
            PathElem::Group(g) => {
                for p in &g.predicates {
                    self.predicate(p);
                }
            }
            PathElem::Push {
                body: PushBody::Query(_),
                ..
            } => {}
            _ => visit::walk_elem(self, e),
        }
    }

    fn command(&mut self, c: &Command) {
        if !matches!(c, Command::Subcontext { .. }) {
            visit::walk_command(self, c);
        }
    }
}

/// Whether the group's body reads the group's own `$thread`: a step's
/// condition or a push in its alternatives. The word numbers the
/// walks of the exact walk, one per history, so such a group is
/// walked in no shorter form: no set walk (one arrival per node), no
/// merge under the acyclic promise, no search by total. Each of the
/// three has fewer walks in flight than the exact walk and would
/// number those (0.74.0-dev: `(->*[$iter < 3 || $thread = 2])+[P]?`
/// answered nothing where `{1;3}` answers, and an acyclic promise
/// changed an answer).
pub(crate) fn group_reads_thread(g: &Group) -> bool {
    let mut v = OfGroup(false);
    for alt in &g.alts {
        for e in alt {
            v.elem(e);
        }
    }
    v.0
}

/// The reads of `$ord` at one condition's own level: a nearer
/// construct keeps its own.
struct Own(bool);

impl Visitor for Own {
    fn operand(&mut self, o: &Operand) {
        match o {
            Operand::LocalOrdinal => self.0 = true,
            Operand::Index { base, rows, cols } => {
                self.operand(base);
                for spec in specs(rows, cols) {
                    if let IndexSpec::Expr(e) = spec {
                        self.operand(e);
                    }
                }
            }
            _ => visit::walk_operand(self, o),
        }
    }

    fn predicate(&mut self, p: &Predicate) {
        // a step's condition inside this one counts its own nodes
        if !matches!(p, Predicate::Expr(_)) {
            visit::walk_predicate(self, p);
        }
    }

    fn command(&mut self, c: &Command) {
        // a map pipe inside this condition numbers its own
        // items; a bracket that chooses threads is read past
        if !matches!(c, Command::MapPipe(_)) {
            visit::walk_command(self, c);
        }
    }
}

/// Whether the condition reads `$ord` at its own level.
pub(crate) fn reads(e: &PredExpr) -> bool {
    let mut v = Own(false);
    v.pred(e);
    v.0
}

/// Any of the three ordinals, anywhere inside.
struct Any(bool);

impl Visitor for Any {
    fn operand(&mut self, o: &Operand) {
        match o {
            // (the counts with them: they read the context, which no
            // such walk has)
            Operand::ThreadOrdinal
            | Operand::GroupOrdinal
            | Operand::LocalOrdinal
            | Operand::ThreadCount
            | Operand::GroupCount => self.0 = true,
            Operand::Index { base, rows, cols } => {
                self.operand(base);
                for spec in specs(rows, cols) {
                    match spec {
                        IndexSpec::Expr(e) => self.operand(e),
                        IndexSpec::Cond(e) => self.pred(e),
                        _ => {}
                    }
                }
            }
            _ => visit::walk_operand(self, o),
        }
    }
}

/// Whether the condition reads `$THREAD`, `$thread` or `$ord`
/// anywhere inside it: a walk that tests its nodes one at a time,
/// in no list and for no thread in particular, does not take such a
/// step.
pub(crate) fn reads_an_ordinal(e: &PredExpr) -> bool {
    let mut v = Any(false);
    v.pred(e);
    v.0
}
