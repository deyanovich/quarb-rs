//! Executor: evaluate a [`Query`] against an [`ArborAdapter`].
//!
//! Navigation maps a node context step by step. Once a projection
//! runs, the context becomes a list of *threads* — each a node with a
//! register (breadcrumbs) and a current topic — that the pipeline
//! commands transform, aggregate, push, and recall.

pub(crate) use crate::stdlib;
pub(crate) use crate::syntax::ast::visit::{self, Visitor as _};
pub(crate) use crate::syntax::ast::{
    Anchor, Arg, Axis, Branch, CmpOp, Command, FnCall, Group, InterpSeg, Matcher, Operand,
    PathElem, PredExpr, Predicate, Projection, PushBody, Query, Reach, RefProp, RegRef, Step,
};
pub(crate) use crate::thread::{Attachment, Position, Reg, Thread};
pub(crate) use crate::value::{SortKey, Table, Value};
pub(crate) use std::cmp::Ordering;
pub(crate) use std::collections::{HashMap, HashSet};

mod attached;
mod commands;
mod context;
pub mod env;
mod environ;
#[cfg(feature = "kaiv")]
pub mod kaiv_out;
pub mod library;
mod machine;
pub(crate) mod operand;
mod register;
mod run;
mod template;
pub(crate) mod textlib;
pub(crate) mod window;

// The arith helpers are reached by path outside the tests.
#[cfg(test)]
pub(crate) use crate::stdlib::arith::*;
pub(crate) use crate::stdlib::compare::*;
pub(crate) use crate::stdlib::text::*;
pub use crate::thread::prov::*;
pub(crate) use attached::*;
pub(crate) use commands::*;
pub(crate) use context::*;
pub(crate) use environ::*;
pub(crate) use machine::*;
pub(crate) use operand::*;
pub(crate) use register::*;
pub use run::*;

/// A command's input context as its expressions see it (`@_`,
/// `#_`): the snapshot. (An index of who stands where served the
/// location read, retired for the node read of spec: Attached
/// Regulae, which goes by the node's identity.)
///
/// What a read of the whole context answers is the snapshot's, built
/// at the first read and shared by the command's threads: the list of
/// `@_`, the list of `@@_`, the table of `#.` and its kin, a column of
/// such a table. Each read built its own (the threads walked, every
/// topic cloned, a list allocated, and one item taken out of it), so
/// a read of one item on every thread cost the square of the context:
/// `| (@_[$THREAD])` over 16,000 threads took 9 s where `| ($_)`
/// takes 0.04, and `#.:x[$THREAD]` 54 s, the table of the whole
/// context built for each. A list and a table are reference-counted,
/// so a read of a kept one is a pointer.
pub(crate) struct Peers<X: Attachment> {
    pub(crate) caps: Vec<Thread<X>>,
    /// The lists of `@_` and `@@_` ([`Whole`]), each with the origins
    /// a read of it notes into an empty frame.
    wholes: [std::cell::OnceCell<(Value, Origins)>; 2],
    /// What a read of each list notes, one by one: recorded when a
    /// read first needs them (its frame holds an origin already).
    whole_notes: [std::cell::OnceCell<Vec<Noted>>; 2],
    /// The context's tables, by [`matrix_slot`].
    tables: [std::cell::OnceCell<Value>; 4],
    /// The columns read of those tables, by slot and name.
    columns: std::cell::RefCell<Vec<(usize, String, Value)>>,
    /// The reductions of the whole context that read nothing of the
    /// thread ([`Peers::reduction`]), by their text, each with the
    /// origins its evaluation notes into an empty frame.
    reductions: std::cell::RefCell<Vec<Reduction>>,
    /// What the threads are of the context a count is asked of
    /// ([`Peers::counted`]).
    of: PeersOf,
    /// Where the command runs on some of these threads and not on
    /// all of them, the places of those it runs on, counted from one
    /// and in their order ([`Peers::among`]): the command numbers the
    /// threads it is handed, and a thread's number is its place here.
    places: Option<Vec<usize>>,
}

/// What a snapshot's threads are, for the counts `$NTHREADS` and
/// `$nthreads`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PeersOf {
    /// The context itself: a command's whole input, a fold's
    /// partition, a window.
    Context,
    /// The items of one thread's list under a map pipe: the context
    /// is that thread's.
    Items,
    /// One thread handed out of a context to a run of its own.
    Handed,
}

/// A kept reduction: its text, its value, the origins its evaluation
/// notes into an empty frame, and the notes one by one.
type Reduction = (String, Vec<Value>, Origins, std::rc::Rc<[Noted]>);

/// A list a read of the whole context answers.
#[derive(Clone, Copy)]
pub(crate) enum Whole {
    /// `@_`: the threads' topics.
    Topics = 0,
    /// `@@_`: the threads' nodes.
    Positions = 1,
}

/// Where a context table is kept: `#.`, `#.*`, `##.`, `##.*`.
pub(crate) fn matrix_slot(node: bool, full: bool) -> usize {
    usize::from(node) * 2 + usize::from(full)
}

impl<X: Attachment> Peers<X> {
    fn new(caps: Vec<Thread<X>>) -> Peers<X> {
        Peers {
            caps,
            wholes: Default::default(),
            whole_notes: Default::default(),
            tables: Default::default(),
            columns: Default::default(),
            reductions: Default::default(),
            of: PeersOf::Context,
            places: None,
        }
    }

    /// The snapshot of a command's input, which knows what its
    /// threads are: a list's items where a map pipe runs the command
    /// over them, one handed thread where a run was given one of a
    /// context, the context otherwise.
    fn snapshot(caps: Vec<Thread<X>>) -> Peers<X> {
        let of = if crate::pipeline::run::items_of().is_some() {
            PeersOf::Items
        } else if crate::pipeline::run::handed_one() {
            PeersOf::Handed
        } else {
            PeersOf::Context
        };
        Peers {
            of,
            ..Peers::new(caps)
        }
    }

    /// The snapshot of a context for a command that runs on some of
    /// its threads, those at `places` (counted from one, in their
    /// order): a command after the plain pipe whose threads with a
    /// null topic pass as they are (`commands::apply_command_inner`).
    /// The context is all of them, to `@_` and to the counts, and a
    /// thread the command numbers reads its place among them
    /// ([`Peers::place`]). (The command was run on the others as a
    /// context of their own: `$THREAD` read 1 on the first thread
    /// that held no null, and `@_` listed no null; the review of
    /// 2026-12-17, commands B1.)
    pub(crate) fn among(caps: Vec<Thread<X>>, places: Vec<usize>) -> Peers<X> {
        Peers {
            places: Some(places),
            ..Peers::snapshot(caps)
        }
    }

    /// The place in the context of the thread a command numbers
    /// `ordinal` among those it runs on: the number itself where it
    /// runs on all of them.
    pub(crate) fn place(&self, ordinal: usize) -> usize {
        self.places
            .as_ref()
            .and_then(|places| places.get(ordinal.wrapping_sub(1)).copied())
            .unwrap_or(ordinal)
    }

    /// How many threads the context holds that these peers belong
    /// to (`$NTHREADS`, `$nthreads`): their own number where they are
    /// the context; under a map pipe the holder's context, the items
    /// being one thread's; `None` where one thread was handed out of
    /// a context whose count did not come with it.
    pub(crate) fn counted(&self) -> Option<usize> {
        match self.of {
            PeersOf::Context => Some(self.caps.len()),
            PeersOf::Items => crate::pipeline::run::items_among(),
            PeersOf::Handed => None,
        }
    }

    /// As many reductions as one snapshot keeps: a command writes a
    /// few, and a text that differs from thread to thread (a quarq's
    /// template filled anew) is not to pile up.
    const KEPT_REDUCTIONS: usize = 32;

    /// A reduction of the whole context that reads nothing of the
    /// thread, `sum(@_)`, `(@_ | count)`, `mean(@@_::price)`: one
    /// value for the command, where it was evaluated on every thread,
    /// the square of the context for a share of the total
    /// (`$_ * 100 div sum(@_)`: 13 s over 16,000 threads). `eval`
    /// evaluates it; `key` is its text.
    ///
    /// It is ONE evaluation for the command, and tells what one
    /// evaluation tells: `sum` over a context that holds a list says
    /// "1 value is a list", as `@| sum` says it, where it said the
    /// number of the threads (spec, Counting and reducing: "once for
    /// the command when the run ends, with the count of the lists";
    /// lang's reading of 2026-11-26, as for the nodes of
    /// UNKNOWN_PROPERTY).
    ///
    /// Its origins are what that evaluation noted: kept as an empty
    /// frame holds them, which a read whose frame is empty takes
    /// whole, and note by note ([`capture_noted`]), which a read
    /// whose frame holds an origin already replays; either way the
    /// frame is as if the reduction had been evaluated there.
    pub(crate) fn reduction(&self, key: &str, eval: impl Fn() -> Vec<Value>) -> Vec<Value> {
        let listening = with_run(|s| s.reads.last().map(Origins::is_empty));
        let kept = self
            .reductions
            .borrow()
            .iter()
            .find(|r| r.0 == key)
            .map(|r| (r.1.clone(), r.2.clone(), r.3.clone()));
        let (values, origins, notes) = match kept {
            Some(kept) => kept,
            None => {
                let (values, origins, notes) = capture_noted(&eval);
                let notes: std::rc::Rc<[Noted]> = notes.into();
                if self.reductions.borrow().len() < Self::KEPT_REDUCTIONS {
                    self.reductions.borrow_mut().push((
                        key.to_string(),
                        values.clone(),
                        origins.clone(),
                        notes.clone(),
                    ));
                }
                (values, origins, notes)
            }
        };
        match listening {
            // no frame is listening
            None => {}
            Some(true) => note_all(&origins),
            Some(false) => replay(&notes),
        }
        values
    }

    /// The list of `@_` or `@@_`: built by `build` at the first read,
    /// kept for the rest. `build` notes what a read of the list reads
    /// (every peer's origins, in the peers' order), and a read notes
    /// the same whether it built the list or found it kept: the
    /// origins `build` noted into an empty frame are kept beside the
    /// list, and a read whose own frame is empty takes them whole,
    /// which is the same set in the same order with the same count
    /// past the eighth. A read whose frame already holds an origin
    /// takes the notes one by one, peer by peer as it always did
    /// (added in one piece, the count past the eighth could differ):
    /// they are recorded the first time such a read comes
    /// ([`capture_noted`]) and replayed from then on.
    pub(crate) fn whole(&self, which: Whole, build: impl Fn() -> Value) -> Value {
        let (list, origins) = self.wholes[which as usize].get_or_init(|| capture(&build));
        match with_run(|s| s.reads.last().map(Origins::is_empty)) {
            // no frame is listening
            None => {}
            Some(true) => note_all(origins),
            Some(false) => {
                replay(self.whole_notes[which as usize].get_or_init(|| capture_noted(&build).2))
            }
        }
        list.clone()
    }

    /// The context's table in `slot`, where one is kept.
    pub(crate) fn table(&self, slot: usize) -> Option<Value> {
        self.tables[slot].get().cloned()
    }

    /// Keep the context's table in `slot`.
    pub(crate) fn keep_table(&self, slot: usize, table: &Value) {
        let _ = self.tables[slot].set(table.clone());
    }

    /// The column `name` of the table in `slot`, where one is kept.
    pub(crate) fn column(&self, slot: usize, name: &str) -> Option<Value> {
        self.columns
            .borrow()
            .iter()
            .find(|(s, n, _)| *s == slot && n == name)
            .map(|(_, _, v)| v.clone())
    }

    /// Keep the column `name` of the table in `slot`.
    pub(crate) fn keep_column(&self, slot: usize, name: &str, column: &Value) {
        self.columns
            .borrow_mut()
            .push((slot, name.to_string(), column.clone()));
    }
}

impl<X: Attachment> Thread<X> {
    /// The members this thread stands for, as a command read in
    /// `outer` meets them: its own, or the scope's read in place
    /// ([`crate::thread::Members`]); none for a thread that stands
    /// for itself.
    pub(crate) fn members_in<'a>(&'a self, outer: Option<&'a Scope<'a, X>>) -> &'a [Thread<X>] {
        match &self.members {
            crate::thread::Members::None => &[],
            crate::thread::Members::Own(own) => own,
            crate::thread::Members::OfScope => outer.map_or(&[], |o| o.members),
        }
    }

    /// Whether the thread stands for a group, read in `outer`.
    pub(crate) fn has_members(&self, outer: Option<&Scope<'_, X>>) -> bool {
        match &self.members {
            crate::thread::Members::None => false,
            crate::thread::Members::Own(own) => !own.is_empty(),
            crate::thread::Members::OfScope => outer.is_some_and(|o| !o.members.is_empty()),
        }
    }

    /// Whether the members are the scope's, read in place.
    pub(crate) fn members_of_scope(&self) -> bool {
        matches!(self.members, crate::thread::Members::OfScope)
    }

    /// The members in hand, the thread left with none: its own, or a
    /// copy of the scope's for a command that keeps or reorders them.
    pub(crate) fn take_members(&mut self, outer: Option<&Scope<'_, X>>) -> Vec<Thread<X>>
    where
        X: Clone,
    {
        match std::mem::replace(&mut self.members, crate::thread::Members::None) {
            crate::thread::Members::None => Vec::new(),
            crate::thread::Members::Own(own) => own,
            crate::thread::Members::OfScope => outer.map_or_else(Vec::new, |o| o.members.to_vec()),
        }
    }

    /// The scope a pipeline command evaluates this thread's
    /// expressions in: its topic, register, members, captures and
    /// the attachment's view, at `ordinal` (1-based) in the
    /// command's input, with the command's snapshot and the
    /// invoking scope.
    pub(crate) fn scope_at<'a>(
        &'a self,
        ordinal: usize,
        peers: Option<&'a Peers<X>>,
        outer: Option<&'a Scope<'a, X>>,
    ) -> Scope<'a, X> {
        self.scope_numbered(Some(ordinal), peers, outer)
    }

    /// The thread's scope with no number of its own: for what a
    /// command reads once for its whole context, against its first
    /// thread (a computed ordinal, an option, a size), and for a
    /// read that takes no number (an anchor, a projector held in the
    /// register). `$THREAD` read in it is the enclosing scope's.
    /// (One constructor took the number as an option, and a `None`
    /// written where the thread's number was in reach read `$THREAD`
    /// as null, in eight places.)
    pub(crate) fn scope_unnumbered<'a>(
        &'a self,
        peers: Option<&'a Peers<X>>,
        outer: Option<&'a Scope<'a, X>>,
    ) -> Scope<'a, X> {
        self.scope_numbered(None, peers, outer)
    }

    fn scope_numbered<'a>(
        &'a self,
        ordinal: Option<usize>,
        peers: Option<&'a Peers<X>>,
        outer: Option<&'a Scope<'a, X>>,
    ) -> Scope<'a, X> {
        // an item of a map pipe (ruling 2026-11-23): the
        // number its command counts is the item's, `$ord`, and
        // `$THREAD` stays the ordinal of the thread that holds the list
        // (a run of commands handed one thread of a context counts
        // from that thread's place: `run::ordinal_base`)
        // (and a command that runs on some threads of its context
        // numbers those: the thread's place is its number,
        // `Peers::place`)
        let ordinal = ordinal.map(|o| peers.map_or(o, |p| p.place(o)));
        let (ordinal, ord) = match crate::pipeline::run::items_of() {
            Some(thread) => (Some(thread), ordinal),
            None => (
                ordinal.map(|o| o + crate::pipeline::run::ordinal_base()),
                None,
            ),
        };
        Scope {
            whole: false,
            prov: Some(&self.prov),
            register: &self.register,
            members: self.members_in(outer),
            topic: self.topic.as_ref(),
            group_ordinal: ordinal,
            // inside a subcontext the thread at the top is the one
            // the subcontext runs for, or the one that one runs for
            thread_ordinal: match outer {
                Some(by) => by.thread_ordinal,
                None => ordinal,
            },
            // the count of the thread's context is its snapshot's
            thread_count: KeptCount::NONE,
            group_count: KeptCount::NONE,
            local_ordinal: ord,
            seat: ord.or(ordinal),
            captured: self.captured.as_ref(),
            ext: &self.ext,
            view: self.ext.view(),
            // the walk that ended here, for the one command after
            // it; else the edge the thread most recently walked, a
            // plain step's (spec: Arrived-by Edge)
            crossing: self
                .ext
                .walk_exit()
                .map(|(e, _)| e)
                .or_else(|| self.ext.crossing()),
            walk: self.ext.walk_facts(),
            witness: None,
            peers,
            outer,
            driver: None,
        }
    }
}

/// The thread scope a value expression may reach: the register (for
/// `$.name` recalls) and the topic (`$_`). Empty where no thread
/// exists yet (navigation predicates).
pub(crate) struct Scope<'a, X: Attachment> {
    pub(crate) register: &'a [Reg],
    pub(crate) topic: Option<&'a Value>,
    /// The topic's provenance, where the scope belongs to a thread.
    pub(crate) prov: Option<&'a Prov>,
    /// The thread's number among the threads of its own level, when
    /// known: at the top of the query its ordinal in the context;
    /// inside parentheses, a group or a subcontext, its number among
    /// the threads they have in flight, which `$thread` reads.
    pub(crate) group_ordinal: Option<usize>,
    /// `$THREAD`: the ordinal of the thread at the top of the query
    /// that this evaluation serves (ruling 2026-11-23). At the top it
    /// is `group_ordinal`; a scope made inside parentheses takes it
    /// from the scope of the thread that entered.
    pub(crate) thread_ordinal: Option<usize>,
    /// The count that goes with `thread_ordinal` (`$NTHREADS`) and
    /// with `group_ordinal` (`$nthreads`), where it is not the count
    /// of the scope's own context (the user's ruling of 2026-12-02:
    /// `$NTHREADS` is the number of values `$THREAD` takes where it
    /// stands): the threads taking a step, in the step's condition;
    /// the groups of a fold and the partitions of a push, in what is
    /// computed for one; the whole context, in a window's body.
    /// None kept: the context's own count, its snapshot's
    /// ([`Peers::counted`]). `thread_count` is read on the outermost
    /// scope, as `thread_ordinal` is that scope's number. Four bytes
    /// each ([`KeptCount`]): the scope stays within what is copied
    /// in line.
    pub(crate) thread_count: KeptCount,
    pub(crate) group_count: KeptCount,
    /// The ordinal within the construct this scope judges for
    /// (`$ord`, ruling 2026-11-23): a condition in brackets, or a
    /// map pipe's command. `None` where it judges for neither;
    /// the read then goes outward ([`Scope::nearest_local_ordinal`]).
    pub(crate) local_ordinal: Option<usize>,
    /// The thread's place in the list its command was handed: its
    /// ordinal, or under a map pipe the item's number. It
    /// seats a random draw (spec: Random Values), so a draw keeps
    /// its seat whatever `$THREAD` reads.
    pub(crate) seat: Option<usize>,
    /// What the last matching filter left ([`Captured`]): the regex
    /// captures (`$1` …), the named groups (`%+`) and the origins of
    /// the text they were cut from; read through
    /// [`captures`](Self::captures), [`named`](Self::named) and
    /// [`captured_from`](Self::captured_from). One borrow of the
    /// thread's shared pointer, since a scope is copied at every
    /// call of the evaluator.
    pub(crate) captured: Option<&'a std::sync::Arc<Captured>>,
    /// A group's members: the rows the thread stands
    /// for. A relative operand from a group reads every member's
    /// node, as `:field` reads every member's record; empty on an
    /// ordinary thread.
    pub(crate) members: &'a [Thread<X>],
    /// The scope of a body fed its context as a whole (after `@|`,
    /// an aggregate push's body): `members` are the context's
    /// threads, the partition's under a selector, borrowed, and the
    /// seed thread itself holds none. In it a bare projection is the
    /// list of the members' properties, as `@@_::prop` is; a path
    /// with steps starts from every member's node; and a reducer's
    /// `--of=` or a key is read on each member (ruling 2026-11-20).
    /// A window's thread holds its members itself and is not this.
    pub(crate) whole: bool,
    /// The command's input context (`@_`), where one exists — the
    /// snapshot rule: a command is the transition, so "the context"
    /// during its evaluation is what it received.
    pub(crate) peers: Option<&'a Peers<X>>,
    /// The invoking thread's scope, one query body out (`$$__`);
    /// `None` at the top level.
    pub(crate) outer: Option<&'a Scope<'a, X>>,
    /// The driver's scope inside a join condition (`$$0`); `None`
    /// everywhere else.
    pub(crate) driver: Option<&'a Scope<'a, X>>,
    /// The attachment the scope stands in: the thread's own, or the
    /// walk's state where no thread exists yet.
    pub(crate) ext: &'a X,
    /// The attachment's view: what the scope says of it beyond the
    /// attachment itself.
    pub(crate) view: X::View,
    /// The move being evaluated, before it is the thread's state (the
    /// graph: the edge a step is crossing).
    pub(crate) crossing: Option<&'a X::Crossing>,
    /// The walk in scope, where one is (a group's guard or push, the
    /// one command after a group): its facts for `$iter`, `$steps`,
    /// `$total`, `@total`.
    pub(crate) walk: Option<&'a X::Walk>,
    /// The witness under trial, where a correlation search evaluates
    /// a candidate binding; `None` reads the thread's own.
    pub(crate) witness: Option<&'a X::Witness>,
}

// Copy by hand: a derive would demand `X: Copy`, and the scope holds
// only borrows and the attachment's copyable view.
impl<'a, X: Attachment> Clone for Scope<'a, X> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'a, X: Attachment> Copy for Scope<'a, X> {}

impl<'a, X: Attachment> Scope<'a, X> {
    /// Regex captures from the last matching filter (`$1` …); empty
    /// where none matched.
    pub(crate) fn captures(&self) -> &'a [String] {
        match self.captured {
            Some(c) => &c.0,
            None => &[],
        }
    }

    /// The named groups of the last matching filter (`%+`).
    pub(crate) fn named(&self) -> &'a [(String, String)] {
        match self.captured {
            Some(c) => &c.1,
            None => &[],
        }
    }

    /// The origins of the text those groups were cut from
    /// ([`CapturedFrom`]).
    pub(crate) fn captured_from(&self) -> Option<&'a std::sync::Arc<crate::thread::prov::Origins>> {
        self.captured.and_then(|c| c.2.as_ref())
    }

    /// The walks in scope, the nearest first: this scope's, then
    /// those of the scopes around it. A scope derived from another
    /// may hold a copy of its walk; the copy is one walk.
    pub(crate) fn walks(self) -> Vec<&'a X::Walk> {
        use crate::thread::WalkLevels;
        let mut out: Vec<&'a X::Walk> = Vec::new();
        let mut take = |w: Option<&'a X::Walk>| {
            if let Some(w) = w
                && !out.last().is_some_and(|last| last.same(w))
            {
                out.push(w);
            }
        };
        take(self.walk);
        let mut around = self.outer;
        while let Some(scope) = around {
            take(scope.walk);
            around = scope.outer;
        }
        out
    }

    /// The number of quantified groups whose walks are in scope: a
    /// walk under a nest of two groups counts two.
    pub(crate) fn walk_levels(self) -> usize {
        use crate::thread::WalkLevels;
        self.walks().iter().map(|w| w.rounds().len()).sum()
    }

    /// Whether the read stands in a body fed its context as a whole:
    /// this scope is one, or a scope it is written in (a pipeline
    /// inside the body).
    pub(crate) fn in_whole_body(&self) -> bool {
        let mut at = Some(self);
        while let Some(s) = at {
            if s.whole {
                return true;
            }
            at = s.outer;
        }
        false
    }

    /// This scope as the one a body fed `members` as a whole is read
    /// in ([`Scope::whole`]).
    pub(crate) fn whole_of(mut self, members: &'a [Thread<X>]) -> Scope<'a, X> {
        self.members = members;
        self.whole = true;
        self
    }

    /// `$ord`: the ordinal within the nearest construct around the
    /// read, this scope's or an enclosing one's (a nested pipeline's
    /// thread stands under the scope it is written in).
    pub(crate) fn nearest_local_ordinal(&self) -> Option<usize> {
        let mut at = Some(self);
        while let Some(s) = at {
            if s.local_ordinal.is_some() {
                return s.local_ordinal;
            }
            at = s.outer;
        }
        None
    }

    /// The context a context accessor reads here (`@_`, `@@_`, `#_`,
    /// `#.` and its kin; spec: Context Accessors, the snapshot rule).
    /// On a thread's scope it is the input of the thread's command.
    /// A predicate's scope has no thread of its own and no context:
    /// there the accessors read as the topic reads there (the user's
    /// ruling of 2026-11-26, "It should mirror $_ behavior"), the
    /// context of the command the path stands in, the peers of the
    /// thread whose topic `$_` is in the predicate; on the main path
    /// no command stands around it, and they read null, as `$_`
    /// does. (They read null in every predicate, so
    /// `(^/books/*[::pages = @_[$THREAD]]::title)` in a record's
    /// field was refused, "null has no index".)
    pub(crate) fn context(&self) -> Option<&'a Peers<X>> {
        let mut at = self;
        loop {
            if at.peers.is_some() {
                return at.peers;
            }
            // a thread's scope (it has the topic's provenance) has
            // its command's context or none
            if at.prov.is_some() {
                return None;
            }
            at = at.outer?;
        }
    }

    /// The scope at the top of the query that this one stands under:
    /// the one whose thread `$THREAD` numbers.
    pub(crate) fn outermost(&self) -> &Scope<'a, X> {
        let mut at = self;
        while let Some(outer) = at.outer {
            at = outer;
        }
        at
    }

    /// This scope with its number counted among `count`: the scope of
    /// what is computed once for a part of a context, whose number is
    /// the part's and not a thread's place in the scope's own context
    /// (a group of a fold among the groups, a partition of a push
    /// among the partitions, a window's thread among the whole
    /// context). `$nthreads` reads it here, and `$NTHREADS` where the
    /// scope is the top one. Under a map pipe the number is the
    /// holder's and the count its context's, the snapshot's to say.
    pub(crate) fn among(mut self, count: Count) -> Scope<'a, X> {
        if crate::pipeline::run::items_of().is_some() {
            return self;
        }
        self.group_count = KeptCount::of(Some(count));
        if self.outer.is_none() {
            self.thread_count = self.group_count;
        }
        self
    }

    /// The scope of a reducing command's seed: the group's ordinal
    /// its number, the number of groups its count.
    pub(crate) fn of_group(self) -> Scope<'a, X> {
        self.among(Count::Of(crate::pipeline::run::group_count()))
    }

    /// The empty scope at an attachment: no thread exists yet.
    pub(crate) fn at(ext: &'a X) -> Scope<'a, X> {
        Scope {
            whole: false,
            prov: None,
            register: &[],
            members: &[],
            topic: None,
            group_ordinal: None,
            thread_ordinal: None,
            thread_count: KeptCount::NONE,
            group_count: KeptCount::NONE,
            local_ordinal: None,
            seat: None,
            captured: None,
            peers: None,
            outer: None,
            driver: None,
            ext,
            view: Default::default(),
            crossing: None,
            walk: None,
            witness: None,
        }
    }
}

/// The most rounds a ceiling the query writes may ask for. A written
/// ceiling stands whatever the quantifier bound (the user's ruling of
/// 2026-11-28: "a ceiling the query writes stands"): `{m;n}` and
/// `{n}`, on a walk and on a quantified push, run to what is written,
/// and the bound guards the open forms alone (`+`, `*`, `{m;}`),
/// where the author gave no limit. Past this many rounds the ceiling
/// is refused up front and the refusal names the switch, the one way
/// past: an exact loop runs every one of its rounds whatever the
/// data, and a walk copies its path each time it grows it. (A
/// ceiling above the bound was refused up front, 33 as 100,000: a
/// notebook cell, a playground link and the extension carry the
/// query alone and cannot raise the bound.)
pub(crate) const WRITTEN_CEILING: usize = 100_000;

/// Whether a written ceiling of `n` rounds stands under the
/// quantifier bound `n_max`: within the bound, or within
/// [`WRITTEN_CEILING`].
pub(crate) fn ceiling_stands(n: usize, n_max: usize) -> bool {
    n <= n_max.max(WRITTEN_CEILING)
}

/// The ceiling an open quantifier's refusal recommends, written
/// over the quantifier's own floor: `{1;n}`, `{;n}` where the floor
/// is zero. The ceiling is named before the switch (the same
/// ruling): it is the remedy a query can carry with it.
pub(crate) fn ceiling_form(min: usize) -> String {
    match min {
        0 => "{;n}".to_string(),
        m => format!("{{{m};n}}"),
    }
}

/// What the pipeline asks of the layer above it: the graph (or the
/// calculator, which has no graph and refuses what names one). Every
/// method takes a thread's attachment where the graph would take a
/// node, so the pipeline never names one. The method names avoid
/// the adapter's own, since an adapter is a host and both traits may
/// be in scope.
pub(crate) trait Host {
    type Ext: Attachment;
    /// The correlation trace a run carries; opaque here.
    type Trace: Default;
    /// The attachment of a thread standing at the root.
    fn root_ext(&self) -> Self::Ext;
    /// The attachment of a thread with no position (spec:
    /// Aggregating Pipe): what a reduction leaves.
    fn unplaced_ext(&self) -> Self::Ext;
    /// The position of a neighbour that is not there (a windowed
    /// push's body at the context's edge): unplaced, and read as
    /// nothing.
    fn absent_ext(&self) -> Self::Ext;
    /// Whether the thread stands somewhere: false after a reduction
    /// and at the calculator.
    fn placed(&self, ext: &Self::Ext) -> bool;
    /// Whether the thread is the expression head's and has not
    /// navigated: it stands on no node, by the head and by no
    /// reduction (spec: Expression Head).
    fn at_head(&self, ext: &Self::Ext) -> bool;
    /// What a thread that stands on no node stands after, for a read
    /// of its node, which is null and told (NOT_A_NODE): an
    /// expression head or a reduction. `None` for a thread that
    /// stands on a node, and for a neighbour that is not there,
    /// whose reads are null with no word.
    fn off_node(&self, ext: &Self::Ext) -> Option<crate::value::ambient::OffNode>;
    /// A unit's scale, for quantities.
    fn scale_of(&self, expr: &str) -> Option<(f64, String)>;
    fn property_of(&self, ext: &Self::Ext, name: &str) -> Option<Value>;
    fn properties_of(&self, ext: &Self::Ext) -> Vec<(String, Value)>;
    /// The node's property names (`:props`), in the adapter's order.
    fn property_names_of(&self, ext: &Self::Ext) -> Vec<String>;
    /// The properties a command will read on every thread: a remote
    /// host may fetch them for the whole frontier first.
    fn prefetch(&self, threads: &[Thread<Self::Ext>], names: &[&str]);
    /// Provenance at the thread's position, for this command.
    fn prov_at(&self, ext: &Self::Ext) -> Prov;
    fn origin_at(&self, ext: &Self::Ext) -> Origin;
    /// The quantifier bound N_max of the open-ended quantifiers.
    fn quantifier_bound(&self) -> usize;
    /// A reference to the thread's position, for `.name` in node
    /// context (`.name($$_)`) and the `$$_` operand; `None` where no
    /// arbor stands under the thread (the calculator).
    fn node_ref(&self, ext: &Self::Ext) -> Option<Value>;
    /// The key of the node `ext` stands for (identity is intrinsic,
    /// ruling 2026-11-06): a model's role node keys as its source, so
    /// `collapse` and `unique` see one node; the attachment's own key
    /// everywhere else.
    fn intrinsic_key(&self, ext: &Self::Ext) -> <Self::Ext as crate::thread::Attachment>::Key {
        ext.key()
    }
    /// The construct the thread's node stands for, where the arbor
    /// is a reflected query (design paper: the quasiquote): what a
    /// template expansion reaching the node grafts.
    fn node_form(&self, ext: &Self::Ext) -> Option<crate::syntax::expand::Form>;
    /// The prose of a text between two positions (`text:span`): the
    /// threads' nodes, each with the place the edge that reached it
    /// carried; no `end` where the start alone is given. Null where
    /// the source reads no text there.
    fn prose_between(&self, start: &Self::Ext, end: Option<&Self::Ext>) -> Option<String>;
    /// Whether a correlation witness admitted the thread.
    fn witnessed(&self, ext: &Self::Ext) -> bool;
    /// The thread's position as a scalar (its name, text or value).
    fn node_scalar(&self, ext: &Self::Ext) -> Value;
    fn project(&self, ext: &Self::Ext, proj: &Projection) -> Value;
    /// The provenance metadata of an origin set (`:provenance` on a
    /// value), by key.
    fn origins_meta(&self, o: &Origins, key: &str) -> Option<Value>;
    /// A relative path operand at the thread: the values its nodes
    /// yield (the projection, else existence), one per node.
    fn rel(
        &self,
        ext: &Self::Ext,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> Vec<Value>;
    /// A relative path operand judged for existence alone — a bare
    /// path predicate, `[(->flight)+[::code = "PPT"]]`: whether any
    /// node it reaches yields a truthy value (its projection, else
    /// the node). What is read is nodes alone, so the graph expands
    /// a walk by node where that is exact (spec: Expansion paths).
    fn rel_exists(
        &self,
        ext: &Self::Ext,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> bool {
        self.rel(ext, steps, anchor, projection, trace, scope)
            .iter()
            .any(Value::is_truthy)
    }
    /// The same path as the rows of a piped operand: one thread per
    /// node reached, standing there with the scope's state, its topic
    /// the projection, its provenance the node.
    fn rel_threads(
        &self,
        ext: &Self::Ext,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> Vec<(Self::Ext, Option<Value>, Prov)>;
    /// [`Host::rel_threads`] with the captures the path's last step
    /// made at each node, where a pattern comparison among its
    /// predicates made any: the thread made of the node reads them
    /// as `$1`… and `%+`, in an operand's pipe as after a step of the
    /// query's own path (spec: the pattern comparison). A host with
    /// no walk has none.
    fn rel_threads_captured(
        &self,
        ext: &Self::Ext,
        steps: &[PathElem],
        anchor: &Anchor,
        projection: Option<&Projection>,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> Vec<(Self::Ext, Option<Value>, Prov, Option<Captured>)> {
        self.rel_threads(ext, steps, anchor, projection, trace, scope)
            .into_iter()
            .map(|(x, topic, prov)| (x, topic, prov, None))
            .collect()
    }
    /// A context reach (`$*k…`): the witness's node, or the served
    /// one, navigated and projected.
    fn ctx(
        &self,
        ext: &Self::Ext,
        index: Option<usize>,
        steps: &[PathElem],
        projection: Option<&Projection>,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> Vec<Value>;
    /// The arrived-by edges (`@-`) and the one being crossed (`$-`).
    fn edges(&self, scope: Scope<'_, Self::Ext>, projection: Option<&Projection>) -> Vec<Value>;
    fn edge(&self, scope: Scope<'_, Self::Ext>, projection: Option<&Projection>) -> Vec<Value>;
    /// The command's input context as values: every peer's topic
    /// (`@_`, `projection` None), or its position projected
    /// (`@@_::prop`).
    fn capsae(&self, scope: Scope<'_, Self::Ext>, projection: Option<&Projection>) -> Vec<Value>;
    /// The context's positions (`@@_`): every peer's node as a
    /// reference, or projected over (`@@_::prop`).
    fn positions(&self, scope: Scope<'_, Self::Ext>, projection: Option<&Projection>)
    -> Vec<Value>;
    /// Note what one peer gives a read of the context: the origins of
    /// its topic (`@_`) or its node (`@@_`). The whole list notes
    /// this of every peer, and its item at an ordinal of that peer
    /// alone.
    fn note_peer(&self, peer: &Thread<Self::Ext>, which: Whole);
    /// The keys (positions) an operand names, for a peer read.
    fn operand_keys(
        &self,
        ext: &Self::Ext,
        at: &Operand,
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> Vec<<Self::Ext as Attachment>::Key>;
    /// The scope's state standing where `at` stands: a thread made
    /// in a piped operand carries the scope's marks, witness and
    /// arrivals at the given position.
    fn restate(&self, scope: &Scope<'_, Self::Ext>, at: &Self::Ext) -> Self::Ext;
    /// `graft(NOTATION)`: the text parsed as the notation (or as it
    /// declares itself), the attachment standing on the parsed
    /// document's root. `None` where the host has no arbor or no
    /// composing layer; `Some(Err)` a text that is not written in
    /// the notation, or the refusal's text.
    fn graft(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<Self::Ext, crate::GraftRefusal>>;
    /// `graft` on a thread that stands on a node with no value in
    /// hand: the node's own text, read where it lies. The attachment
    /// to stand on afterwards, the node itself where the leaf
    /// grafted in place. `None` where nothing reads the node so,
    /// and the node's value is the text to graft.
    fn graft_at(
        &self,
        ext: &Self::Ext,
        notation: Option<&str>,
    ) -> Option<Result<Self::Ext, crate::GraftRefusal>>;
    fn exists_binding(
        &self,
        ext: &Self::Ext,
        conds: &[&PredExpr],
        trace: &Self::Trace,
        scope: Scope<'_, Self::Ext>,
    ) -> bool;
    fn subcontext_traced(
        &self,
        body: &Query,
        ext: &Self::Ext,
        trace: &Self::Trace,
        outer: Option<&Scope<'_, Self::Ext>>,
    ) -> (Value, Prov);
    /// A navigation command: every thread forks to the nodes the
    /// branch reaches from its anchor, and the results are merged
    /// once (two paths to one position with one register are one
    /// thread).
    fn navigate(
        &self,
        branch: &Branch,
        threads: Vec<Thread<Self::Ext>>,
        trace: &Self::Trace,
        outer: Option<&Scope<'_, Self::Ext>>,
        peers: Option<&Peers<Self::Ext>>,
    ) -> Vec<Thread<Self::Ext>>;
    fn node_to_json(&self, ext: &Self::Ext) -> Value;
    fn node_to_json_text(&self, ext: &Self::Ext) -> String;
    fn node_to_xml(&self, ext: &Self::Ext) -> String;
    /// Whether the thread stands on a node `| #` reads as a document's
    /// table: a tabula node, or a `thead`/`tbody`/`tfoot` under one.
    fn is_table_node(&self, ext: &Self::Ext) -> bool;
    /// A tabula node (or a `thead`/`tbody`/`tfoot`) read as a table
    /// under the constructor's reading options.
    fn node_table(
        &self,
        ext: &Self::Ext,
        opts: &crate::graph::tabula::ReadOptions,
    ) -> Result<Table, String>;
    /// Whether the thread stands in a mount opened under the
    /// scientific reading (`?sci`): `clean` reads there as
    /// `clean(--sci)` does.
    fn scientific(&self, _ext: &Self::Ext) -> bool {
        false
    }
    /// The columns of the rows beside `ext`'s node where its source
    /// hands rows of one shape (a CSV mount's): a table built from
    /// them keeps that order.
    fn row_shape(&self, _ext: &Self::Ext) -> Option<Vec<String>> {
        None
    }
    /// The thread's subtree rendered through the document
    /// vocabulary named (`markdown`, `html`, `atrep`, `conllu`).
    fn render_node(&self, ext: &Self::Ext, kind: &str) -> String;
    /// Values rendered through the same vocabulary.
    fn render_values(&self, values: &[Value], kind: &str) -> String;
    /// `@| tree`: the context's nodes drawn as a tree (spec: The
    /// tree); `column` evaluates a column expression at a node. Err
    /// where the host has no nodes to draw.
    fn render_tree(
        &self,
        starts: &[Self::Ext],
        spec: &crate::graph::tree::TreeSpec,
        column: &dyn Fn(&Self::Ext, &Operand) -> Value,
    ) -> Result<String, String>;
    /// `@| threads`: the context's thread tree as text (spec: The
    /// Pipeline, the thread tree). Err where the host keeps no
    /// lineage.
    fn render_threads(
        &self,
        threads: &[Thread<Self::Ext>],
        spec: &crate::graph::threads::ThreadsSpec,
    ) -> Result<String, String> {
        let _ = (threads, spec);
        Err("threads draws the lineage of a run over an arbor; this host keeps none".into())
    }
    /// Lineage for `@| threads`, recorded only when the run asks: the
    /// top-level step `command` just ran, from `inputs` to `outputs`.
    fn note_step(
        &self,
        command: &Command,
        inputs: &[Self::Ext],
        outputs: &mut [Thread<Self::Ext>],
    ) {
        let _ = (command, inputs, outputs);
    }
    /// `@| edges` / `@| nodes`: the context's graph as a table (spec:
    /// The graph as a table). Err where the host has no nodes.
    fn graph_table(
        &self,
        starts: &[Self::Ext],
        what: &crate::graph::edges::GraphTable,
        trace: &Self::Trace,
    ) -> Result<Table, String>;
    /// `@| graph:pagerank` — the graph library (spec: The graph
    /// library): one value per start, in the order given, over the
    /// induced subgraph of the starts. Err where the host has no
    /// nodes.
    fn graph_values(
        &self,
        starts: &[Self::Ext],
        what: &crate::graph::edges::GraphTable,
        seeds: &[<Self::Ext as Attachment>::Key],
        trace: &Self::Trace,
    ) -> Result<Vec<Value>, String>;
    /// Standing at a node with nothing else: the thread a value's
    /// node reference names (spec: reading through a reference).
    fn ext_at(&self, node: crate::NodeId) -> Self::Ext;
    /// `@| graph:modularity`: one value for the context over the
    /// partition `part`, a part index per start.
    fn graph_reduce(
        &self,
        starts: &[Self::Ext],
        what: &crate::graph::edges::GraphTable,
        part: &[usize],
        trace: &Self::Trace,
    ) -> Result<Value, String>;
    /// The induced subgraph's size, nodes and edges, before a library
    /// command computes (spec: The graph library, the cost).
    fn graph_size(
        &self,
        starts: &[Self::Ext],
        what: &crate::graph::edges::GraphTable,
        trace: &Self::Trace,
    ) -> (usize, usize);
    /// The adapter's graph bound (spec: Other bounds).
    fn graph_bound(&self) -> usize;
    /// The graphs the source declares (spec: Graph Declarations).
    fn graph_declarations(&self) -> Vec<crate::graph::edges::GraphDeclaration>;
    /// A declared measure's values for the context, `None` where the
    /// source declines.
    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        starts: &[Self::Ext],
    ) -> Option<Vec<Value>>;
    /// The engine's computed values of a declared measure, offered
    /// to the source to keep.
    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        starts: &[Self::Ext],
        values: &[Value],
    );
    /// A value as an XML element named `tag`.
    fn value_to_xml(&self, v: &Value, tag: &str) -> String;
}

/// Split provenance-bearing fields into the record's fields and
/// its provenance.
pub(crate) fn split_fields(fields: Vec<(String, Value, Prov)>) -> (Vec<(String, Value)>, Prov) {
    let mut vs = Vec::with_capacity(fields.len());
    let mut ps = Vec::with_capacity(fields.len());
    for (k, v, p) in fields {
        vs.push((k.clone(), v));
        ps.push((k, p));
    }
    (vs, Prov::record(ps))
}

/// Apply an ordinal predicate to a list of candidates: the
/// candidates its ordinals name, in the order the brackets write
/// them and as often as they write them ([`places`]). A predicate
/// that is no ordinal predicate passes the list on: every caller routes a
/// condition to its own evaluation before it reaches here.
pub(crate) fn positional<T: Clone>(items: Vec<T>, pred: &Predicate) -> Vec<T> {
    match places(pred, items.len()) {
        Some(places) => take_places(items, &places),
        None => items,
    }
}

/// The places a bracket of ordinals names among `len` candidates,
/// 0-based, in the order written and as often as written (rulings
/// 2026-11-24: "The selector should respect the order of ordinals:
/// $_[3;1] should return @($_[3]; $_[1]). Same for ranges"; "[1; 1]
/// should return a list of two"). An ordinal that names nothing
/// (zero, one past either end) contributes nothing ("no nulls").
/// `None` for a predicate that is no ordinal predicate: a condition, a
/// bracket not yet computed.
pub(crate) fn places(pred: &Predicate, len: usize) -> Option<Vec<usize>> {
    fn into(pred: &Predicate, len: usize, out: &mut Vec<usize>) -> bool {
        match pred {
            Predicate::Index(n) => out.extend(resolve_pos(*n, len)),
            Predicate::Range(from, to, stride) => {
                out.extend(range_places(*from, *to, *stride, len));
            }
            Predicate::Positions(parts) => return parts.iter().all(|p| into(p, len, out)),
            Predicate::Expr(_) | Predicate::Computed(_) | Predicate::RangeForm(..) => {
                return false;
            }
        }
        true
    }
    let mut out = Vec::new();
    into(pred, len, &mut out).then_some(out)
}

/// The places a range of ordinals names among `len` candidates.
///
/// Closed, the range is the numbers it lists (ruling 2026-11-24: "A
/// range is the numbers it lists, also across zero"): from the first
/// bound toward the second, by the stride where one is written, each
/// looked up as one ordinal. So `3..1` is the third, the second, the
/// first; `2..-2` the second, the first, nothing for the zero, the
/// last and the one before it. A stride that points away from the
/// second bound lists nothing, as the range value's does. Only the
/// numbers from `-len` to `len` name a candidate, and the walk
/// starts at the first of the range's numbers among them: a range
/// far longer than the list costs the list, never the range.
///
/// With one end omitted the range names a side and not a number
/// (the same day: "yes to open forms"): from an ordinal to the end
/// (`2..`, `-3..`), or from the start to one (`..3`, `..-2`), in the
/// candidates' order.
pub(crate) fn range_places(
    from: Option<i64>,
    to: Option<i64>,
    stride: Option<i64>,
    len: usize,
) -> Vec<usize> {
    let l = len as i128;
    let (Some(a), Some(b)) = (from, to) else {
        let start = match from {
            None | Some(0) => 0,
            Some(v) if v > 0 => (v as i128 - 1).min(l) as usize,
            Some(v) => (l + v as i128).max(0) as usize,
        };
        // the place after the last one named
        let end = match to {
            None => len,
            Some(0) => 0,
            Some(v) if v > 0 => (v as i128).min(l) as usize,
            Some(v) => (l + v as i128 + 1).max(0) as usize,
        };
        return (start..end).collect();
    };
    let (a, b) = (a as i128, b as i128);
    let s = match stride {
        Some(s) => s as i128,
        None if b < a => -1,
        None => 1,
    };
    if s == 0 || (s > 0 && b < a) || (s < 0 && b > a) {
        return Vec::new();
    }
    // the first of the range's numbers that can name a candidate,
    // and the last
    let (first, last) = if s > 0 {
        let skipped = if a < -l { (-l - a + s - 1) / s } else { 0 };
        (a + skipped * s, b.min(l))
    } else {
        let skipped = if a > l { (a - l - s - 1) / -s } else { 0 };
        (a + skipped * s, b.max(-l))
    };
    let mut out = Vec::new();
    let mut k = first;
    while if s > 0 { k <= last } else { k >= last } {
        out.extend(resolve_pos(k as i64, len));
        k += s;
    }
    out
}

/// The candidates at `places`, in that order. Where the places rise
/// (one ordinal, a side, a rising range or list) the candidates are
/// moved; a place named twice, or named out of the candidates'
/// order, takes copies.
pub(crate) fn take_places<T: Clone>(items: Vec<T>, places: &[usize]) -> Vec<T> {
    if places.windows(2).all(|w| w[0] < w[1]) {
        let mut wanted = places.iter().copied().peekable();
        return items
            .into_iter()
            .enumerate()
            .filter_map(|(i, item)| wanted.next_if_eq(&i).map(|_| item))
            .collect();
    }
    places.iter().map(|&i| items[i].clone()).collect()
}

/// What a computed bracket picks (spec: Ordinal Predicates): the
/// predicate where its expression spells ordinals, `None` where it
/// holds any other value, which is then taken for its truth; an
/// error for a range one of whose bounds is no whole number.
///
/// A range is read by its bounds, each with `read` (rulings
/// 2026-11-24: a computed bound stands in parentheses, in the closed
/// and the open forms, `[1..($.n)]`, `[..($.n)]`, `[($.n)..]`; and
/// "the stride in brackets is a gap, this should be implemented
/// correctly"). It is the range predicate of those numbers, never
/// the list of them, so a long range costs the candidates. Any
/// other expression is read whole ([`positions_of`]).
pub(crate) fn computed_pick(
    op: &Operand,
    read: &dyn Fn(&Operand) -> Value,
) -> Result<Option<Predicate>, String> {
    let Operand::Range { from, to, step } = op else {
        return Ok(positions_of(&read(op)));
    };
    let bound = |b: &Option<Box<Operand>>, what: &str| -> Result<Option<i64>, String> {
        b.as_deref()
            .map(|e| range_bound(&read(e), what))
            .transpose()
    };
    let (from, to, stride) = (
        bound(from, "start")?,
        bound(to, "end")?,
        bound(step, "stride")?,
    );
    if stride == Some(0) {
        return Err("a range's stride is not zero".into());
    }
    Ok(Some(Predicate::Range(from, to, stride)))
}

/// A bound of a range as the integer it is: an integer, a text that
/// reads as one, or a whole float (ruling 2026-11-24: "a whole float
/// end counts as its integer; an end with a fraction is refused").
/// The one reading, for a range in brackets and for the range value.
pub(crate) fn range_bound(v: &Value, what: &str) -> Result<i64, String> {
    match v.numeric_reading() {
        Some(Value::Int(n)) => Ok(n),
        Some(Value::Float(f)) if f.is_finite() && f.fract() == 0.0 => Ok(f as i64),
        Some(Value::Float(f)) => Err(format!(
            "a range's {what} is a whole number, and {f} is not"
        )),
        _ => Err(format!(
            "a range's {what} is an integer, not {}",
            crate::stdlib::kind_of(v)
        )),
    }
}

/// The ordinal predicate a computed bracket's value spells (spec:
/// Ordinal Predicates): a number the ordinal, a list of numbers the
/// ordinal list; `None` for any other value, which is then taken
/// for its truthiness.
///
/// A number picks where the bracket's ordinal EQUALS it (ruling
/// 2026-11-24: "the [$ord = 2.0] expansion should take care of this
/// question"; `[n]` is sugar for `[$ord = n]`, for every number). A
/// whole float is the ordinal its integer is, `2.0` the second and
/// `-1.0` the last; a float with a fraction equals no ordinal and
/// picks nothing, as the ordinal 0 does. (A float was "any other
/// value", so `[4 div 2]`, `[2.0]` and a register holding either
/// were truth tests that kept everything.)
///
/// A list is each of its numbers by that rule (the same day: "the
/// list should work just like a range … `[@(1;2;3.0)]` should work
/// the same way as" its numbers one by one): `[@(1; 3.0)]` picks the
/// first and the third. A list that holds anything but numbers is no
/// ordinal list.
pub(crate) fn positions_of(v: &Value) -> Option<Predicate> {
    match v {
        Value::List(items) => items
            .iter()
            .map(|it| position_of_number(it).map(Predicate::Index))
            .collect::<Option<Vec<_>>>()
            .map(Predicate::Positions),
        number => position_of_number(number).map(Predicate::Index),
    }
}

/// The ordinal a number names: an integer itself, a whole float its
/// integer; no ordinal equals a fraction, a NaN or an infinity, and
/// the ordinal 0 picks nothing. `None` for a value that is no
/// number. The one rule, read where a bracket's value is computed
/// and where an ordinal list is written (`[1; 3.0]`).
pub(crate) fn position_of_number(v: &Value) -> Option<i64> {
    match v {
        Value::Int(n) => Some(*n),
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 => Some(*f as i64),
        Value::Float(_) => Some(0),
        _ => None,
    }
}

/// The origins of the text a match's groups were cut from, in a run
/// that tracks its values' origins: a capture is a piece of that
/// text and keeps what the text was read from (spec: Provenance of a
/// Value, "what is computed from a value that has origins keeps
/// them"; lang's finding P1 of 2026-12-07: `$1` answered no origin).
/// None in a run that tracks none, and for a subject with no origin.
pub(crate) type CapturedFrom = Option<std::sync::Arc<crate::thread::prov::Origins>>;

/// The groups of a match: the numbered, the named, and the origins
/// of the text they were cut from.
pub(crate) type Captured = (Vec<String>, Vec<(String, String)>, CapturedFrom);

/// Resolve an ordinal, possibly negative, against a list of
/// `len` items. `None` when out of range (including 0).
pub(crate) fn resolve_pos(i: i64, len: usize) -> Option<usize> {
    if i > 0 && i as usize <= len {
        Some(i as usize - 1)
    } else if i < 0 && len as i64 + i >= 0 {
        Some((len as i64 + i) as usize)
    } else {
        None
    }
}
