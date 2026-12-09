//! The thread layer: the forking machine. A query runs as a list of
//! threads; the machine has three moves, fork (one thread to m),
//! terminate (to zero), and the whole-list map, and every forking
//! and joining construct of the language is one of them, from the
//! steps of the graph to the spread and the map pipe of the
//! values. Both layers above reach the machine directly for forking.
//!
//! A thread carries a topic (the value it works on) and a register
//! (the values pushed on the walk) of its own, and one attachment,
//! the per-thread state a layer above hangs on it: the graph's
//! position, marks, correlation witness and arrived edges; nothing
//! for the calculator. The one contract: on a fork every attached
//! state is copied into each child and never shared afterwards
//! (the fork is the clone), threads never communicate, and the
//! only whole-machine operations are the whole-list maps. The spec
//! calls everything a thread carries at one moment its capsa; the
//! engine has no such type, each layer keeps its own part.
use crate::value::Value;

pub mod prov;
use prov::{Origin, Prov};

/// Where a thread stood, as provenance records it: a number whose
/// meaning the layer above gives (the graph: its node id). The
/// thread and the pipeline carry it and compare it; only the graph
/// reads it as a place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Position(pub u64);

/// What a layer above hangs on every thread: copied on a fork,
/// never shared. A scope borrows the attachment whole; beside it
/// the attachment's view is the little an expression may see that
/// the attachment itself does not say (the graph: whether the scope
/// belongs to a thread standing on its node), and its crossing is
/// the move being evaluated before it is the thread's state (the
/// graph: the edge a step is crossing, for `$-`), as is the witness a
/// correlation search tries. Its key is what a context is indexed by
/// (the graph's node).
pub(crate) trait Attachment: Clone {
    type View: Copy + Default;
    type Crossing;
    /// What a correlation binds and tries: the witness under trial,
    /// read in place of the thread's own while a search evaluates.
    type Witness: ?Sized;
    type Key: std::hash::Hash + Eq + Clone + 'static;
    /// What a walk knows of itself (the graph: its rounds, its
    /// steps, the budget's total — spec: Walk facts).
    type Walk: WalkLevels;
    fn view(&self) -> Self::View;
    fn key(&self) -> Self::Key;
    /// The walk that ended at this attachment, if one did and no
    /// command has read it yet: the last edge crossed and its facts,
    /// in scope for the one command after the walk.
    fn walk_exit(&self) -> Option<(&Self::Crossing, &Self::Walk)> {
        None
    }
    /// The facts of the walk that ended at this attachment, whatever
    /// edge it crossed: the start of a walk that admits no
    /// repetition has them and crossed none.
    fn walk_facts(&self) -> Option<&Self::Walk> {
        None
    }
    /// A command has run: the walk's facts leave the scope.
    fn end_walk(&mut self) {}
    /// The steps the thread has taken since the query began
    /// (`$STEPS`); `None` once it stands for many paths.
    fn steps_taken(&self) -> Option<usize> {
        Some(0)
    }
    /// The thread has left an aggregation: it stands for many paths
    /// and has no count of steps of its own.
    fn lose_path(&mut self) {}
    /// The edge the thread most recently walked, where no walk's
    /// exit stands in scope (the graph: a plain step's arrived-by
    /// edge, read by `$-` in the command after the step).
    fn crossing(&self) -> Option<&Self::Crossing> {
        None
    }
    /// `@| collapse`: fold another thread's attachment into this one
    /// (the graph: the arriving edges united).
    fn gather(&mut self, _other: Self) {}
    /// The identity of the edge this thread arrived by, for
    /// `collapse(-e)`; `None` where none.
    fn crossing_key(&self) -> Option<String> {
        None
    }
    /// A thread standing where this one stands, carrying nothing.
    fn bare(&self) -> Self;
    /// Whether a scope with this view belongs to a thread standing
    /// somewhere (the graph: on a node), as against a navigation
    /// scope with no thread yet.
    fn standing(view: &Self::View) -> bool;
}

/// What a walk says of the quantifiers it is walked under (rulings
/// 2026-11-21: `$iter`, `$iter2`…, `$steps`, `$total`, `@total`).
pub(crate) trait WalkLevels {
    /// The rounds of the nest of groups the walk is in, outermost
    /// first: a group alone has one, a group inside a group two.
    fn rounds(&self) -> &[usize];
    /// The steps the walk at `level` of the nest (an index into the
    /// rounds) has taken: each level counts from its own start.
    fn steps_at(&self, level: usize) -> usize;
    /// The walk's own fact; for the iteration, its innermost round.
    fn fact(&self, fact: crate::syntax::ast::WalkFact) -> crate::Value;
    /// A fact of the walk at `level` of the nest (an index into the
    /// rounds): `None` where the walk keeps no such fact for a level
    /// around its own.
    fn fact_at(&self, level: usize, fact: crate::syntax::ast::WalkFact) -> Option<crate::Value> {
        (level + 1 == self.rounds().len()).then(|| self.fact(fact))
    }
    /// Whether the two are one walk's facts (a scope and a scope
    /// derived from it may each hold a copy).
    fn same(&self, other: &Self) -> bool;
}

impl WalkLevels for () {
    fn rounds(&self) -> &[usize] {
        &[]
    }
    fn steps_at(&self, _: usize) -> usize {
        0
    }
    fn fact(&self, _: crate::syntax::ast::WalkFact) -> crate::Value {
        crate::Value::Null
    }
    fn same(&self, _: &Self) -> bool {
        true
    }
}

/// The calculator's attachment: nothing.
impl Attachment for () {
    type View = ();
    type Crossing = ();
    type Witness = ();
    type Key = ();
    type Walk = ();
    fn view(&self) -> Self::View {}
    fn key(&self) -> Self::Key {}
    fn bare(&self) -> Self {}
    fn standing(_: &()) -> bool {
        false
    }
}

/// One entry in a thread's register: the value, where it was read
/// (`prov`), and where it was pushed (`site`).
#[derive(Clone)]
pub(crate) struct Reg {
    pub(crate) name: Option<String>,
    pub(crate) value: Value,
    pub(crate) prov: Prov,
    /// Where the push happened: what `&$.x!!` returns to (spec:
    /// Quarqs, the held quarq's appliers). The node read goes by the
    /// node a regula is attached to (spec: Attached Regulae), not by
    /// where its push stood.
    pub(crate) site: Origin,
    /// Whether the push stood on a node: false after a reduction and
    /// at the calculator, where the site's position names nothing.
    pub(crate) placed: bool,
}

/// One execution path: its topic, its register, the members of a
/// group it stands for, the captures of its last match, and the
/// attachment of the layer above.
#[derive(Clone)]
pub(crate) struct Thread<X: Attachment> {
    pub(crate) register: Vec<Reg>,
    pub(crate) topic: Option<Value>,
    /// Where the topic's value was read (per field for a record).
    pub(crate) prov: Prov,
    /// The group's member threads, where the thread stands for a
    /// group ([`Members`]). No thread of the pipeline does since
    /// `@| window` was retired in 0.75 (`@| group` on 2026-11-04).
    /// One place still gives a thread members: the seed of a body
    /// fed its context as a whole, where the body's first command
    /// reads each member (`sum(--of=::n)`, a keyed command, an
    /// association; `eval_operand`'s arm on `reads_each_member`).
    /// The commands of the body read them and drop them.
    pub(crate) members: Members<X>,
    /// What the last successful pattern match in a filter command
    /// left ([`Captured`](crate::pipeline::Captured)): its numbered
    /// groups (`$1` … `$9`), its named groups (`%+`) as `(name,
    /// text)`, and the origins of the text they were cut from in a
    /// run that tracks its values' origins. None until a pattern
    /// matches.
    ///
    /// One shared pointer: almost no thread holds a match, the
    /// thread's record is copied at every command, and a thread that
    /// holds one hands it on by a count. (The three were members of
    /// the thread, 56 bytes of it; the third, added for the origins
    /// in 0.78, took the record from 504 bytes to 512 and cost a
    /// scan that asks for none of it half a per cent.)
    pub(crate) captured: Option<std::sync::Arc<crate::pipeline::Captured>>,
    /// The layer above's state for this thread.
    pub(crate) ext: X,
}

/// The member threads of a group, on the thread that stands for it.
/// Read through [`Thread::members_in`] and its kin, which take the
/// scope the thread's command is read in.
#[derive(Clone)]
pub(crate) enum Members<X: Attachment> {
    /// A thread that stands for itself.
    None,
    /// The thread's own members, in hand: a keyed command's, in the
    /// order it left them.
    Own(Vec<Thread<X>>),
    /// The members of the scope the thread's body is read in
    /// (`Scope::members`), read in place. The seed of a body fed its
    /// context as a whole held a copy of every thread of its group
    /// for its first command to read each of: a reducer under
    /// `--of=` reads them where they stand, and the copy is made
    /// only for a command that keeps or reorders them
    /// ([`Thread::take_members`]). (`@|{.::k} %($.k; n =
    /// sum(--of=::x))`, the count by group the pages teach, cost an
    /// eighth more instructions than the reducer written after the
    /// fold, the copy being most of it: lang's timing on 0.75.0.)
    OfScope,
}

impl<X: Attachment> Members<X> {
    /// Members in hand, or none where the list is empty.
    pub(crate) fn own(members: Vec<Thread<X>>) -> Members<X> {
        if members.is_empty() {
            Members::None
        } else {
            Members::Own(members)
        }
    }
}

impl<X: Attachment> Thread<X> {
    /// The one thread a reduction leaves: a register, a topic and its
    /// provenance at an attachment, with no members and no captures.
    pub(crate) fn reduced(
        ext: X,
        register: Vec<Reg>,
        topic: Option<Value>,
        prov: Prov,
    ) -> Thread<X> {
        Thread {
            register,
            topic,
            prov,
            members: Members::None,
            captured: None,
            ext,
        }
    }

    /// A thread carrying nothing but its attachment and a topic.
    pub(crate) fn bare(ext: X, topic: Option<Value>) -> Thread<X> {
        Thread {
            register: Vec::new(),
            topic,
            prov: Prov::default(),
            members: Members::None,
            captured: None,
            ext,
        }
    }
}

impl<X: Attachment + Clone> Thread<X> {
    /// This thread with another topic and provenance: its register,
    /// its captures and its attachment, and no members. (The fields
    /// were written out at each of the places a command answers
    /// several threads for one, and a field added to the thread was
    /// added to each.)
    pub(crate) fn with_topic(&self, topic: Option<Value>, prov: Prov) -> Thread<X> {
        Thread {
            register: self.register.clone(),
            topic,
            prov,
            members: Members::None,
            captured: self.captured.clone(),
            ext: self.ext.clone(),
        }
    }
}
