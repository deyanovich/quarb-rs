//! The ambient of a run, below everything that computes: the
//! refusal channel (a function that cannot answer says why, once,
//! and the run reports it), and the little the value layer needs of
//! the run's options, the collation and the sentence bonds, beside
//! the instant and the bonds the tool pins for the session. The pipeline opens an ambient for every run it
//! begins; the last one closed keeps its refusal until it is taken.
//! Thread-local, as a run is.
use crate::diagnostic::Diagnostic;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Sentence segmentation with the bonds of a `.desm` file applied:
/// the abbreviations a sentence may end in without ending.
pub trait SentenceBonds {
    fn unicode_sentences<'a>(&self, text: &'a str) -> Vec<&'a str>;
    fn as_any(&self) -> &dyn std::any::Any;
}

#[cfg(feature = "desm")]
impl SentenceBonds for syndesmos::Syndesmos {
    fn unicode_sentences<'a>(&self, text: &'a str) -> Vec<&'a str> {
        syndesmos::Syndesmos::unicode_sentences(self, text)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

thread_local! {
    static NOW: Cell<Option<(i64, u32)>> = const { Cell::new(None) };
    static SENTENCE_BONDS: RefCell<Option<Rc<dyn SentenceBonds>>> = const { RefCell::new(None) };
    static AMBIENTS: RefCell<Vec<Ambient>> = const { RefCell::new(Vec::new()) };
    static FINISHED: RefCell<Ambient> = RefCell::new(Ambient::default());
    /// What the sources have told since the outermost run in progress,
    /// or the last one, began: the code and the opening of each
    /// ([`warn_once_from_source`]). A run's diagnostics leave with its
    /// answer, and a host that then reads the source to print that
    /// answer would be told a second time.
    static SOURCES_TOLD: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    /// What sources had to tell when they were mounted, until a run
    /// ends and tells it ([`raise_at_mount`]).
    static AT_MOUNT: RefCell<Vec<Diagnostic>> = const { RefCell::new(Vec::new()) };
}

/// Raise a diagnostic outside a run: what a source has to tell when
/// it is mounted (a sheet of a workbook it could not read). No run
/// is open then to carry it, and one recorded on the last run's
/// record would be dropped by the next. A host takes these with
/// [`take_at_mount`] where it reports a run's diagnostics and tells
/// them in front of the run's own, once: the tools and the session
/// do; a parse or a run a host reports nothing of leaves them be.
pub fn raise_at_mount(d: Diagnostic) {
    AT_MOUNT.with(|m| m.borrow_mut().push(d));
}

/// Take what the mounts raised and no run has told yet.
pub fn take_at_mount() -> Vec<Diagnostic> {
    AT_MOUNT.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

/// Whether a source has told of a node under `code`, while it was
/// mounted or in a run that is under way: a reader that could not
/// read a node's value says so itself ([`warn_once_from_source`]),
/// and the engine asks before it tells of the same read, or asks the
/// node anything more. `site` writes the node's path, and is asked
/// only where something was told under the code at all.
pub(crate) fn source_told_at(code: &str, site: impl FnOnce() -> String) -> bool {
    let told_by = |test: &dyn Fn(&Diagnostic) -> bool| {
        AT_MOUNT.with(|m| m.borrow().iter().any(test))
            || AMBIENTS.with(|s| s.borrow().iter().any(|a| a.diagnostics.iter().any(test)))
    };
    if !told_by(&|d| d.code == code) {
        return false;
    }
    let site = site();
    told_by(&|d| d.code == code && d.site == site)
}

/// Raise a warning from a source whenever it has one to tell, once
/// for one source: `head` opens the message and names the source,
/// `rest` says what happened, and a second warning of the code that
/// opens with `head` is dropped, so a source that fails at every
/// read tells the first. In a run it is the run's, as
/// [`record_warning`] is. Outside one (a host that reads the source
/// to print an answer) it waits with what the mounts raised and is
/// told with the next run reported ([`raise_at_mount`]): one
/// recorded on the last run's record would be dropped by the next.
/// Once for a run whichever side of it the source is read on: before
/// it (what waits is seen by the run), inside it, and after it, where
/// a host reads the source to print the answer.
pub fn warn_once_from_source(code: &str, site: &str, head: &str, rest: &str) {
    let told = |d: &Diagnostic| d.code == code && d.message.starts_with(head);
    // (one that waits is told in front of this run's own)
    if AT_MOUNT.with(|m| m.borrow().iter().any(told)) {
        return;
    }
    let known = SOURCES_TOLD.with(|t| {
        let mut t = t.borrow_mut();
        let known = t.iter().any(|(c, h)| c == code && h == head);
        if !known {
            t.push((code.to_string(), head.to_string()));
        }
        known
    });
    if known {
        return;
    }
    let raised = || Diagnostic::warning(code, site, format!("{head}{rest}"));
    let in_a_run = AMBIENTS.with(|s| match s.borrow_mut().last_mut() {
        Some(top) => {
            if !top.diagnostics.iter().any(told) {
                top.diagnostics.push(raised());
            }
            true
        }
        None => false,
    });
    if !in_a_run {
        AT_MOUNT.with(|m| m.borrow_mut().push(raised()));
    }
}

/// The invocation instant, pinned once by the tool layer (`qua
/// --now`, or the clock read once at startup) and read by adapters
/// that would otherwise consult the wall clock when resolving a
/// relative window (`since=30m`). A pinned run replays: evaluation
/// never reads a clock, and neither does a mount. `None` before the
/// tool sets it — a library embedder that never pins gets the old
/// wall-clock behavior.
pub fn set_invocation_instant(secs: i64, nanos: u32) {
    NOW.with(|c| c.set(Some((secs, nanos))));
}

pub fn invocation_instant() -> Option<(i64, u32)> {
    NOW.with(|c| c.get())
}

/// The pinned instant's seconds, or the clock's now when none is
/// pinned.
pub fn now_secs() -> i64 {
    match invocation_instant() {
        Some((secs, _)) => secs,
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
    }
}

/// The unit resolver of the run in progress: the mounted
/// document's own declared units beside the built-in table, so the
/// one quantity coercion (a typed column, a unital reading, a
/// comparison's criterion text) sees what `convert` sees.
type UnitScale = dyn Fn(&str) -> Option<(f64, String)>;

thread_local! {
    static UNIT_SCALE: RefCell<Option<*const UnitScale>> = const { RefCell::new(None) };
}

/// The place resolver of the run in progress: where a node stands
/// in the document, the ordinals from the root down to it
/// (`graph::place`). The value comparison orders node references by
/// it, and the value layer cannot reach an adapter: the run hands it
/// one resolver, as it hands the unit resolver.
type NodePlace = dyn Fn(u64) -> Option<Rc<[u32]>>;

thread_local! {
    static NODE_PLACE: RefCell<Option<*const NodePlace>> = const { RefCell::new(None) };
}

/// Run `f` with `place` as the place resolver, as
/// [`with_unit_scale`] installs the unit resolver: a scoped
/// thread-local, the pointer present for the duration of `f` alone.
pub(crate) fn with_node_place<R>(
    place: &(dyn Fn(u64) -> Option<Rc<[u32]>> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const NodePlace>);
    impl Drop for Restore {
        fn drop(&mut self) {
            NODE_PLACE.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: as in `with_unit_scale`: the raw pointer outlives
    // neither `place` nor this call, `Restore` puts the previous
    // value back when `f` returns or unwinds, and `node_place` only
    // dereferences the pointer while it is installed.
    let erased: *const NodePlace = unsafe {
        std::mem::transmute::<*const (dyn Fn(u64) -> Option<Rc<[u32]>> + '_), *const NodePlace>(
            place,
        )
    };
    let previous = NODE_PLACE.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// The place of the node `id` names, as the run in progress reads
/// it: `None` where no run installed a resolver (the calculator, a
/// comparison made after the run) and for an id the run's arbor
/// never minted.
pub(crate) fn node_place(id: u64) -> Option<Rc<[u32]>> {
    let ptr = NODE_PLACE.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside `with_node_place`,
    // whose resolver is alive for exactly that span.
    ptr.and_then(|p| unsafe { (*p)(id) })
}

/// The run's answer to "which node stands above these two": the
/// nearest common ancestor, by the adapter's own parents. A set of
/// origins past its bound keeps one node above all the data points
/// of a source (spec: Provenance of a Value, the entry that stands
/// for many), and the thread layer cannot reach an adapter: the run
/// hands it this, as it hands the place resolver.
type Above = dyn Fn(u64, u64) -> Option<u64>;

thread_local! {
    static ABOVE: RefCell<Option<*const Above>> = const { RefCell::new(None) };
}

/// Run `f` with `above` as the common-ancestor resolver, as
/// [`with_node_place`] installs the place resolver: a scoped
/// thread-local, the pointer present for the duration of `f` alone.
pub(crate) fn with_common_ancestor<R>(
    above: &(dyn Fn(u64, u64) -> Option<u64> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const Above>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ABOVE.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: as in `with_unit_scale`: the raw pointer outlives
    // neither `above` nor this call, `Restore` puts the previous
    // value back when `f` returns or unwinds, and `common_ancestor`
    // only dereferences the pointer while it is installed.
    let erased: *const Above = unsafe {
        std::mem::transmute::<*const (dyn Fn(u64, u64) -> Option<u64> + '_), *const Above>(above)
    };
    let previous = ABOVE.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// The nearest node above both `a` and `b`, as the run in progress
/// reads its arbor: `None` where no run installed a resolver, and
/// where the two have no node above both (two trees).
pub(crate) fn common_ancestor(a: u64, b: u64) -> Option<u64> {
    let ptr = ABOVE.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside
    // `with_common_ancestor`, whose resolver is alive for exactly
    // that span.
    ptr.and_then(|p| unsafe { (*p)(a, b) })
}

/// What the run answers of one data point, for a set of origins past
/// its bound that keeps what its data points' paths share (spec:
/// Provenance of a Value, the entry that stands for many; the user's
/// ruling of 2026-12-23 on L127): the point's parent, its name, and,
/// where the second operand asks, its path under its source. `None`
/// for a point of which nothing can be said, a node made from a
/// value. The thread layer cannot reach an adapter: the run hands it
/// this, beside the resolver of the node above two points.
pub(crate) type PointRead = (Option<u64>, Option<String>, Option<String>);
type Point = dyn Fn(u64, bool) -> Option<PointRead>;

thread_local! {
    static POINT: RefCell<Option<*const Point>> = const { RefCell::new(None) };
}

/// Run `f` with `point` as the resolver of a data point, a scoped
/// thread-local as [`with_common_ancestor`]'s is.
pub(crate) fn with_point<R>(
    point: &(dyn Fn(u64, bool) -> Option<PointRead> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const Point>);
    impl Drop for Restore {
        fn drop(&mut self) {
            POINT.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: as in `with_common_ancestor`: the raw pointer outlives
    // neither `point` nor this call, `Restore` puts the previous
    // value back when `f` returns or unwinds, and `point` only
    // dereferences the pointer while it is installed.
    let erased: *const Point = unsafe {
        std::mem::transmute::<*const (dyn Fn(u64, bool) -> Option<PointRead> + '_), *const Point>(
            point,
        )
    };
    let previous = POINT.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// What the run in progress answers of the data point `id`
/// ([`with_point`]): `None` where no run installed a resolver.
pub(crate) fn point(id: u64, full: bool) -> Option<PointRead> {
    let ptr = POINT.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside `with_point`, whose
    // resolver is alive for exactly that span.
    ptr.and_then(|p| unsafe { (*p)(id, full) })
}

/// The origins of the value that a node was made from, where the
/// node is one its adapter made ([`crate::ArborAdapter::elevated`], a
/// node that a model elevates or its container), led on to the data
/// in the sources: what a set of origins past its bound counts in
/// the node's place as the node comes in, so that its count is of
/// data points and of no node of a model's layer (spec: Provenance
/// of a Value; the user's words of 2026-12-23, "Agreed on elevated
/// nodes: resolve to actual sources"). `None` for a node that was
/// read. The thread layer cannot reach an adapter: the run hands it
/// this, beside the resolver of a data point's path.
type Made = dyn Fn(u64) -> Option<crate::thread::prov::Origins>;

thread_local! {
    static MADE: RefCell<Option<*const Made>> = const { RefCell::new(None) };
}

/// Run `f` with `made` as the resolver of a node its adapter made, a
/// scoped thread-local as [`with_point`]'s is.
pub(crate) fn with_made<R>(
    made: &(dyn Fn(u64) -> Option<crate::thread::prov::Origins> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const Made>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MADE.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: as in `with_common_ancestor`: the raw pointer outlives
    // neither `made` nor this call, `Restore` puts the previous
    // value back when `f` returns or unwinds, and `made_from` only
    // dereferences the pointer while it is installed.
    let erased: *const Made = unsafe {
        std::mem::transmute::<
            *const (dyn Fn(u64) -> Option<crate::thread::prov::Origins> + '_),
            *const Made,
        >(made)
    };
    let previous = MADE.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// What the run in progress answers of the node `id`
/// ([`with_made`]): `None` for a node that was read, and where no
/// run installed a resolver.
pub(crate) fn made_from(id: u64) -> Option<crate::thread::prov::Origins> {
    let ptr = MADE.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside `with_made`, whose
    // resolver is alive for exactly that span.
    ptr.and_then(|p| unsafe { (*p)(id) })
}

/// The text of the query of the run in progress before its `n`th
/// top-level command, in canonical form: what returns the data
/// points of an aggregate that stands there (spec: Provenance of a
/// Value, the entry that stands for many). The command loop cannot
/// reach the query: the run hands it this.
type QueryBefore = dyn Fn(usize) -> Option<String>;

thread_local! {
    static QUERY_BEFORE: RefCell<Option<*const QueryBefore>> = const { RefCell::new(None) };
}

/// Run `f` with `before` as the answer to [`query_before`], a scoped
/// thread-local as [`with_node_place`] installs its resolver.
pub(crate) fn with_query_before<R>(
    before: &(dyn Fn(usize) -> Option<String> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const QueryBefore>);
    impl Drop for Restore {
        fn drop(&mut self) {
            QUERY_BEFORE.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: as in `with_unit_scale`: the raw pointer outlives
    // neither `before` nor this call, `Restore` puts the previous
    // value back when `f` returns or unwinds, and `query_before`
    // only dereferences the pointer while it is installed.
    let erased: *const QueryBefore = unsafe {
        std::mem::transmute::<*const (dyn Fn(usize) -> Option<String> + '_), *const QueryBefore>(
            before,
        )
    };
    let previous = QUERY_BEFORE.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// The query of the run in progress before its `n`th top-level
/// command (from zero): `None` where no run installed an answer.
pub(crate) fn query_before(n: usize) -> Option<String> {
    let ptr = QUERY_BEFORE.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside `with_query_before`,
    // whose answer is alive for exactly that span.
    ptr.and_then(|p| unsafe { (*p)(n) })
}

/// Run `f` with `scale` as the unit resolver. A scoped thread-local
/// in the manner of `scoped_tls`: the pointer is installed for the
/// duration of `f` and removed before `scale` can go out of scope,
/// so the lifetime erasure below is never observed.
pub(crate) fn with_unit_scale<R>(
    scale: &(dyn Fn(&str) -> Option<(f64, String)> + '_),
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<*const UnitScale>);
    impl Drop for Restore {
        fn drop(&mut self) {
            UNIT_SCALE.with(|s| *s.borrow_mut() = self.0);
        }
    }
    // SAFETY: the raw pointer outlives neither `scale` nor this
    // call — `Restore` puts the previous value back when `f`
    // returns or unwinds, and `unit_scale` only dereferences the
    // pointer while it is installed.
    let erased: *const UnitScale = unsafe {
        std::mem::transmute::<*const (dyn Fn(&str) -> Option<(f64, String)> + '_), *const UnitScale>(
            scale,
        )
    };
    let previous = UNIT_SCALE.with(|s| s.replace(Some(erased)));
    let _restore = Restore(previous);
    f()
}

/// The run's unit resolver's answer for `expr`: `None` when no run
/// installed one (the built-in table alone applies), `Some(answer)`
/// otherwise, the answer itself `None` for a unit nobody declared.
pub fn unit_scale(expr: &str) -> Option<Option<(f64, String)>> {
    let ptr = UNIT_SCALE.with(|s| *s.borrow());
    // SAFETY: a pointer is present only inside `with_unit_scale`,
    // whose resolver is alive for exactly that span.
    ptr.map(|p| unsafe { (*p)(expr) })
}

/// The session's sentence bonds, set once by the tool layer.
pub fn set_sentence_bonds(bonds: Option<Rc<dyn SentenceBonds>>) {
    SENTENCE_BONDS.with(|b| *b.borrow_mut() = bonds);
}

pub fn sentence_bonds() -> Option<Rc<dyn SentenceBonds>> {
    SENTENCE_BONDS.with(|b| b.borrow().clone())
}

/// What a run holds for the layers below the pipeline.
#[derive(Default)]
pub(crate) struct Ambient {
    pub(crate) collation: Option<String>,
    pub(crate) bonds: Option<Rc<dyn SentenceBonds>>,
    /// The first execution refusal recorded during the run.
    /// Evaluation is single-threaded per query and has no error
    /// channel below the entry points; this carries a refusal
    /// (e.g. a quantifier walk cut off at the bound) out to
    /// [`eval`]'s callers, which convert it to an error. First
    /// write wins.
    ///
    /// The first refusal, as the diagnostic it is (an error).
    pub(crate) refusal: Option<Diagnostic>,
    /// Whether withheld data was met this run: one warning at the
    /// end (spec: omitted data).
    pub(crate) omitted: bool,
    /// How deep the run stands in a predicate or another key
    /// evaluation: a withheld read there refuses.
    pub(crate) keying: u32,
    /// The warnings and infos raised, in raising order.
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// Whether the value in front of a command is a cell of a
    /// structure `map` runs its body on: a numeric command leaves a
    /// cell of a kind it does not take as it is, where a lone value
    /// of that kind answers null (ruling 2026-11-10). It holds for
    /// one run of commands ([`cells_ground`]).
    pub(crate) cells: bool,
    /// The mark `map` leaves for the run of commands it starts next
    /// ([`mark_cells`]), taken by that run.
    pub(crate) cells_next: bool,
    /// The lone values a numeric command could not take, per
    /// command: one warning each when the run ends, counting them.
    pub(crate) untaken: Vec<Untaken>,
    /// The bytes values met where a text is taken, per command: one
    /// warning each when the run ends, counting them (NOT_TEXT).
    pub(crate) no_text: Vec<NoText>,
    /// The values that are no quantity a unit trait on a held value
    /// met, per spelling: one warning each when the run ends.
    pub(crate) unconverted: Vec<Unconverted>,
    /// The values that did not read under a type on a read, per
    /// spelling: one warning each when the run ends.
    pub(crate) uncast: Vec<Uncast>,
    /// The values that write numbers a keyed command compared as
    /// texts, per command: one warning each when the run ends.
    pub(crate) as_texts: Vec<AsTexts>,
    /// The pairs of texts each comparison has read and found no
    /// trap in, by the comparison's place in the query; `u32::MAX`
    /// once it has met one, after which it reads every pair (the
    /// count it tells is exact). A comparison that reads a thousand
    /// to no purpose stops reading.
    pub(crate) fruitless: std::collections::HashMap<usize, u32>,
    /// Where each comparison's line stands in `as_texts`, by the
    /// comparison's place in the query: a comparison that tells of
    /// a pair on every row finds its line without spelling itself
    /// out again.
    pub(crate) texts_at: std::collections::HashMap<usize, usize>,
    /// The places of the query a run has looked at once already, by
    /// address: what is told once for a place is built once
    /// ([`first_look`]).
    pub(crate) looked_at: std::collections::HashSet<usize>,
    /// What the unit texts a comparison's tally has read wrote, by
    /// the text's hash: a column of unit texts repeats a few
    /// spellings, and reading one costs a hundred times a look-up.
    /// It holds up to [`WRITTEN_MEMO`] texts and reads the rest
    /// each time.
    pub(crate) written: std::collections::HashMap<u64, Option<(f64, crate::value::Written)>>,
    /// The pairs of texts a `+` stood between where a joining may
    /// have been meant, per spelling: one warning each.
    pub(crate) texts_added: Vec<TextsAdded>,
    /// The texts a notation was asked to read and does not, per step
    /// or command as written: one warning each when the run ends.
    pub(crate) not_in_notation: Vec<NotInNotation>,
    /// The pairs a comparison met that the rule of dimensions
    /// decided, per comparison as written: one warning each when
    /// the run ends.
    pub(crate) unlike: Vec<UnlikeDimensions>,
    /// Where each comparison's line is in `unlike`, by the
    /// comparison's place in the query: a pair after the first adds
    /// to the count and formats nothing.
    pub(crate) unlike_at: std::collections::HashMap<usize, usize>,
    /// The scalars a read by name met, per name: one warning each
    /// when the run ends.
    pub(crate) no_record: Vec<NotARecord>,
    /// The captures read on threads that hold no match, per capture
    /// as written: one warning each when the run ends.
    pub(crate) unbound: Vec<UnboundCapture>,
    /// The texts read as a pattern that are no regular expression,
    /// and the patterns handed to `captures` that name no group, per
    /// code and spelling: one warning each when the run ends.
    pub(crate) pattern_faults: Vec<PatternFault>,
    /// The arrow steps evaluated where the thread stands on no node,
    /// per step: one warning each when the run ends.
    pub(crate) off_node: Vec<StepOffNode>,
    /// The reads of the thread's node after an expression head and
    /// after a reduction, per read as written and per what it stands
    /// after: one warning each when the run ends.
    pub(crate) read_off: Vec<ReadOffNode>,
    /// The values that name no node and were read for a property,
    /// per read as written: one warning each when the run ends.
    pub(crate) no_node: Vec<NotANodeValue>,
    /// The values a node-id anchor read that are of a kind never an
    /// id, per anchor as written: one warning each when the run
    /// ends.
    pub(crate) no_id: Vec<NotAnId>,
    /// What the legs each budget weighed showed, per budget as
    /// written: a warning when the run ends for one no leg paid.
    pub(crate) budgets: Vec<BudgetWalked>,
    /// The threads standing on a node with nothing projected that
    /// each command reading a value met; warned once per command.
    pub(crate) unprojected: Vec<Unprojected>,
    /// The lists a reducer or an association skipped beside the
    /// values it takes, per command: one warning each when the run
    /// ends, counting them.
    pub(crate) skipped_lists: Vec<SkippedLists>,
    /// The lists a command of the aggregation pipe was handed in one
    /// thread inside a parenthesized pipeline, per command: one
    /// warning each when the run ends, counting the times.
    pub(crate) lone_lists: Vec<LoneList>,
    /// The lone values and nodes a command whose input is a list met
    /// after the plain pipe, per command, and the call forms whose
    /// first operand is a lone literal: one warning each when the
    /// run ends.
    pub(crate) not_lists: Vec<NotAList>,
    /// A call form's lone first operand was just told of: the
    /// command it is piped into is not told of the same value again
    /// ([`call_form_told`], [`take_call_form_told`]).
    pub(crate) call_form_told: bool,
    /// The named regula the value the next list command meets was
    /// read from (`($.c | last)`), for its warning's remedy
    /// ([`lone_from_regula`]).
    pub(crate) lone_from: Option<String>,
    /// The names already put to a declared surface this run, by the
    /// container asked and the name (a label apart from a property):
    /// such a source is asked once per name, and told of once. A
    /// source that declares nothing is not recorded, its containers
    /// being as many as its nodes.
    pub(crate) surfaced: std::collections::HashMap<u64, Vec<(String, bool)>>,
    /// The link steps that walked an edge under the label they name,
    /// each by its place in the query and the way it goes (`->` 1,
    /// `<-` 2): what settles [`Ambient::label_other_way`]. The last
    /// one is kept beside the set, a step being taken from node
    /// after node.
    pub(crate) label_hits: std::collections::HashSet<(usize, u8)>,
    pub(crate) last_label_hit: (usize, u8),
    /// The containers a step asked for the way of its label, by the
    /// container, the step and the way: asked once each.
    pub(crate) label_ways_asked: std::collections::HashSet<(u64, usize, u8)>,
    /// A label a container bears only the other way than a step
    /// asked: told at the run's end, unless the step walked an edge
    /// from another node (a union of two tables, a repetition's last
    /// round). By the step and the way.
    pub(crate) label_other_way: Vec<((usize, u8), Diagnostic)>,
    /// The pattern literals whose quoted text holds a star, each
    /// with whether it held for a value the run compared with it:
    /// told at the run's end where it held for none (STAR_QUOTED).
    pub(crate) star_quoted: Vec<StarQuoted>,
    /// The references each bare wildcard step passed over as
    /// consumed by an edge declaration: told at the run's end where
    /// the step walked no edge in the whole run
    /// ([`Ambient::wild_hits`]).
    pub(crate) wild_passed: Vec<WildPassed>,
    /// The bare wildcard steps that walked an edge, each by its
    /// place in the query; the last one kept beside the set, a step
    /// being taken from node after node.
    pub(crate) wild_hits: std::collections::HashSet<usize>,
    pub(crate) last_wild_hit: usize,
    /// How deep the run stands in a flag predicate (`[::name]`,
    /// `[!::name]`): a name a surface lacks is the answer there, and
    /// a mistake only when nothing asked has it.
    pub(crate) presence: u32,
    /// How deep the run stands in a read whose absence the query
    /// answers for itself: the left of `??`, an interpolation's
    /// defaulted hole ([`with_default`]).
    pub(crate) defaulted: u32,
    /// The names of the regulae a reduction of this run left behind:
    /// held by its threads and not shared by them, so the one thread
    /// after it does not hold them ([`regulae_unshared`]).
    pub(crate) unshared: Vec<String>,
    /// What the run's flag predicates met, by name, in the order
    /// first tested: the verdict falls when the run ends.
    pub(crate) tested: Vec<Tested>,
    /// The field names the run read on records, in the order first
    /// read: a name no record read under it has is told of when the
    /// run ends ([`read_field`]).
    pub(crate) fields: Vec<FieldRead>,
    /// The property names the run read on nodes, in the order first
    /// read: a name that a node of a source that declares nothing
    /// lacked, and no node read under it has, is told of when the
    /// run ends ([`property_missed`]).
    pub(crate) properties: Vec<PropertyRead>,
    /// The names the run read under the triple colon on a record, a
    /// table or a list of records that are no descriptor of the
    /// value, in the order first read: each is told of when the run
    /// ends ([`descriptor_missed`]).
    pub(crate) descriptors: Vec<DescriptorRead>,
    /// The digits a closing `@| pretty` that a tool draws was asked
    /// for, as the run read them ([`note_closing_precision`]).
    pub(crate) closing_precision: Option<usize>,
    /// The columns of the one table a closing `@| csv` or `@| pretty`
    /// that a tool draws read, where the command names none
    /// ([`note_closing_columns`]).
    pub(crate) closing_columns: Option<Vec<String>>,
}

/// One name read under the triple colon on a value that has no such
/// descriptor (the user's ruling of 2026-11-26). On a record or a
/// table the triple colon reads the VALUE's descriptors, so the
/// node's own metadata, `:::size` after `| %(:name)`, answered null
/// in silence; the warning names what the value has and the read
/// that reaches the node, `$$_:::size`.
#[derive(Default)]
pub(crate) struct DescriptorRead {
    name: String,
    /// What it was read on, each kind once, in the order met: "a
    /// record", "a table", "a list of records".
    on: Vec<&'static str>,
}

impl DescriptorRead {
    fn warning(&self) -> Diagnostic {
        let name = &self.name;
        Diagnostic::warning(
            crate::diagnostic::UNKNOWN_DESCRIPTOR,
            format!(":::{name}"),
            format!(
                "'{name}' is no descriptor of {}; {} descriptors: {}; the node's own is \
                 '$$_:::{name}'",
                self.on.join(" or "),
                if self.on.len() == 1 { "its" } else { "their" },
                DESCRIPTORS.join(", ")
            ),
        )
    }
}

/// The descriptors of a record, a table and a list of records (spec:
/// Field Projections): what `:::key` answers on one, `index` and
/// `name` null where the value carries none.
pub(crate) const DESCRIPTORS: [&str; 9] = [
    "fields", "keys", "header", "index", "name", "type", "dim", "nrows", "ncols",
];

/// One field name the run read on records.
#[derive(Default)]
pub(crate) struct FieldRead {
    name: String,
    /// Whether a record read under the name has the field.
    found: bool,
    /// The fields of the first records that lack it, in the order
    /// met: what the warning names.
    there: Vec<String>,
    /// How many records gave their fields to `there`.
    sampled: u8,
}

impl FieldRead {
    /// The records whose fields a warning draws on, and the names it
    /// holds at most: a stream of a million records lacking the field
    /// is a counter after these.
    const SAMPLED: u8 = 32;
    const HELD: usize = 64;

    fn warning(&self) -> Diagnostic {
        let name = &self.name;
        // (a field under the empty name, an element's own text or a
        // node's default projection in its record, is written as the
        // projection lists it, `''`: it stood in the list as nothing)
        let there: Vec<String> = self
            .there
            .iter()
            .map(|field| match field.is_empty() {
                true => "''".to_string(),
                false => field.clone(),
            })
            .collect();
        Diagnostic::warning(
            crate::diagnostic::UNKNOWN_FIELD,
            format!(":{name}"),
            format!(
                "no record read here has the field '{name}'; the fields there: {}",
                crate::graph::steps::surface_names(&there, name)
            ),
        )
    }
}

/// One property name the run read on nodes: the evidence of the run
/// for a source that declares no properties (a JSON document, a
/// YAML one), where no surface can say a name is none of them (the
/// user, 2026-11-25: a mistyped property there is warned of "when no
/// node read in the run has the property"; `/books/*::titel` printed
/// five nulls and nothing else, where a CSV names its columns).
#[derive(Default)]
pub(crate) struct PropertyRead {
    name: String,
    /// Whether a node read under the name has the property, on any
    /// source.
    found: bool,
    /// The nodes of a source that declares nothing that lacked it,
    /// counted while nothing read has it: what the verdict is for (a
    /// declared surface that lacks a name is told of at once, by its
    /// container). A node counts once, however often it is read
    /// (`seen`).
    missed: u64,
    /// The nodes counted in `missed`, by their ids: "the number of
    /// the nodes read" (spec: Names that are not there) is of nodes.
    /// (It was of reads: four books read under a misspelled name in
    /// two fields of a record were "8 nodes", and under
    /// `sum(@@_::pricee)` on each of the four threads, "16 nodes".)
    /// Emptied once a node has the property, the verdict being
    /// settled.
    seen: std::collections::HashSet<u64>,
    /// The properties of the first nodes that lack it, in the order
    /// met: what the warning names.
    there: Vec<String>,
    /// How many nodes gave their properties to `there`.
    sampled: u8,
    /// What the source says of the name where its kind had such a
    /// property once ([`crate::adapter::PROPERTIES_MOVED`]): the
    /// warning's close.
    moved: Option<String>,
}

impl PropertyRead {
    /// As [`FieldRead`]'s: the nodes a warning draws on and the
    /// names it holds at most.
    const SAMPLED: u8 = 32;
    const HELD: usize = 64;

    /// The warning carries its evidence, the count of the nodes
    /// read, as NOT_NUMERIC carries its own.
    ///
    /// The names it lists are the nodes' listings, and the sentence
    /// stops before an empty one (finding 2026-11-25): a reading
    /// that answers a property from the node and lists none (a
    /// reference entry's `::url` on the text level) was told "its
    /// properties: none" of a node three properties had just been
    /// read off.
    fn warning(&self) -> Diagnostic {
        let name = &self.name;
        // (the property with the empty name is the default
        // projection, the bare `::`)
        let mut told = match (self.missed, name.is_empty()) {
            (1, false) => format!("the one node read has no property '{name}'"),
            (n, false) => format!("none of the {n} nodes read has the property '{name}'"),
            (1, true) => "the one node read has no default projection ('::')".to_string(),
            (n, true) => format!("none of the {n} nodes read has a default projection ('::')"),
        };
        if !self.there.is_empty() {
            let there = crate::graph::steps::surface_names(&self.there, name);
            told.push_str(match self.missed {
                1 => "; its properties: ",
                _ => "; their properties: ",
            });
            told.push_str(&there);
        }
        if let Some(moved) = &self.moved {
            told.push_str("; ");
            told.push_str(moved);
        }
        Diagnostic::warning(
            crate::diagnostic::UNKNOWN_PROPERTY,
            format!("::{name}"),
            told,
        )
    }
}

/// One name the run tested for presence.
#[derive(Default)]
pub(crate) struct Tested {
    name: String,
    /// Whether anything asked has the property: a declared surface
    /// that lists it, or a node that read it.
    found: bool,
    /// The declared containers asked, each once.
    asked: Vec<u64>,
    /// The warnings kept for the containers that lack it.
    lacking: Vec<Diagnostic>,
}

impl Ambient {
    fn tested(&mut self, name: &str) -> &mut Tested {
        match self.tested.iter().position(|t| t.name == name) {
            Some(i) => &mut self.tested[i],
            None => {
                self.tested.push(Tested {
                    name: name.to_string(),
                    ..Tested::default()
                });
                self.tested.last_mut().expect("just pushed")
            }
        }
    }
}

/// The bytes values one command met where it takes a text (spec:
/// Bytes, NOT_TEXT): each answered null, or was left out of the
/// text a reducer assembles.
pub(crate) struct NoText {
    /// The command as the warning names it: `upper`, `'++'`,
    /// `'${…}'`, `join`.
    command: String,
    /// The remedy as written after it: the command again where the
    /// decoded text is piped to it.
    remedy: String,
    /// Left out of what `join` assembles; else answered null.
    left_out: bool,
    count: usize,
    /// The first of them, as it prints: `[bin 16_B]`.
    first: String,
}

impl NoText {
    fn warning(&self) -> Diagnostic {
        let NoText {
            command,
            remedy,
            left_out,
            count,
            first,
        } = self;
        let (takes, met) = if *left_out {
            ("reads texts", "was left out")
        } else {
            ("takes a text", "answers null")
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_TEXT,
            "pipeline",
            if *count == 1 {
                format!(
                    "{command} {takes}: 1 value is bytes ({first}) and {met}; decode it first: \
                     '{remedy}'"
                )
            } else {
                let met = if *left_out {
                    "were left out"
                } else {
                    "answer null"
                };
                format!(
                    "{command} {takes}: {count} values are bytes (the first: {first}) and {met}; \
                     decode them first: '{remedy}'"
                )
            },
        )
    }
}

/// The lone values of a kind one numeric command does not take, or
/// the numbers outside what it takes.
pub(crate) struct Untaken {
    command: String,
    /// What the command takes: "a number", "a number or a quantity".
    takes: &'static str,
    /// Numbers of the right kind and outside the command's reach
    /// (`-1 | factorial`), counted apart from the values of another
    /// kind and said in their own words.
    outside: bool,
    /// Values a REDUCER left out as no number (`sum` over 10,
    /// "unknown", 9): the answer is of the rest, and the run says how
    /// many it left (the user's ruling of 2026-11-29 on arithmetic,
    /// "OK for arithmetic where operators or commands implicitly
    /// assume number", and lang's telling of what they leave out).
    left_out: bool,
    count: usize,
    /// The first of them, kind and value, as the warning shows it.
    first: String,
}

impl Untaken {
    fn warning(&self) -> Diagnostic {
        let Untaken {
            command,
            takes,
            outside,
            left_out,
            count,
            first,
        } = self;
        Diagnostic::warning(
            crate::diagnostic::NOT_NUMERIC,
            "pipeline",
            if *left_out && *count == 1 {
                format!(
                    "{command} reads {takes}: 1 value is of another kind ({first}) and was left out"
                )
            } else if *left_out {
                format!(
                    "{command} reads {takes}: {count} values are of another kind (the first: \
                     {first}) and were left out"
                )
            } else if *outside && *count == 1 {
                format!(
                    "{command} takes {takes}: 1 value is outside that ({first}) and answers null"
                )
            } else if *outside {
                format!(
                    "{command} takes {takes}: {count} values are outside that (the first: \
                     {first}) and answer null"
                )
            } else if *count == 1 {
                format!(
                    "{command} takes {takes}: 1 value is of another kind ({first}) and answers \
                     null"
                )
            } else {
                format!(
                    "{command} takes {takes}: {count} values are of another kind (the first: \
                     {first}) and answer null"
                )
            },
        )
    }
}

/// Pairs of texts one `+` stood between where a joining may have
/// been meant (TEXTS_ADDED; the user's rulings of 2026-11-29: "I
/// would add a warning here that for string concatenation ++ should
/// be used", and of its trigger "only in cases where it might be
/// legitimate confusion"): one of the two a text literal the query
/// wrote, or one that writes nothing arithmetic reads. The answer is
/// what it is, the sum of what they write or null.
pub(crate) struct TextsAdded {
    /// The sum as written, the warning's site.
    spelling: String,
    count: usize,
    /// The first pair, as the warning shows them.
    first: (String, String),
}

impl TextsAdded {
    fn warning(&self) -> Diagnostic {
        let TextsAdded {
            spelling,
            count,
            first: (a, b),
        } = self;
        let met = match count {
            1 => format!("'+' stood between two texts ({a} and {b})"),
            _ => format!("'+' stood between two texts {count} times (the first: {a} and {b})"),
        };
        Diagnostic::warning(
            crate::diagnostic::TEXTS_ADDED,
            spelling.clone(),
            format!(
                "{met}: it adds what they write, a number, a span or a quantity, and is null \
                 where one writes none; two texts are joined with '++'"
            ),
        )
    }
}

/// The values that write numbers one command ordered or told apart
/// as the texts they are (NUMBERS_AS_TEXT; the user's rulings of
/// 2026-11-29: "I'm fine with the warning", and of a mixed column "I
/// would add a warning when sorting mixed items with a pointer to
/// the --as= option"). The answer is what it is: `"10"` before
/// `"9"`, a `5` and a `"5"` two values.
pub(crate) struct AsTexts {
    /// The command, or the comparison, as written: the warning's
    /// site.
    command: String,
    /// Whether the command orders; else it tells apart.
    ordered: bool,
    count: usize,
    /// The first pair, as the warning shows them.
    first: (String, String),
    /// What the texts wrote: numbers, quantities, spans.
    wrote: crate::value::Wrote,
    /// For a COMPARISON (the user's ruling of 2026-11-29: "The
    /// warning should state that comparisons are done at text level,
    /// and point to ::cooling<int> or ::cooling<_kW> forms to compare
    /// parsed quantities"): the read on its left as written, where
    /// it is one, for the pointer to show the type on. `None` for a
    /// command.
    compared: Option<Option<String>>,
}

impl AsTexts {
    fn warning(&self) -> Diagnostic {
        use crate::value::Wrote;
        let AsTexts {
            command,
            ordered,
            count,
            first: (a, b),
            wrote,
            compared,
        } = self;
        // what the texts wrote, one and several, and what reads them
        let (one, many) = match wrote {
            Wrote::Quantities => ("a quantity", "quantities"),
            Wrote::Spans => ("a span", "spans"),
            Wrote::Several => (
                "a number, a quantity or a span",
                "numbers, quantities or spans",
            ),
            Wrote::Numbers | Wrote::Nothing => ("a number", "numbers"),
        };
        let of = match wrote {
            Wrote::Quantities => "quantity",
            Wrote::Spans => "span",
            Wrote::Several => "value",
            Wrote::Numbers | Wrote::Nothing => "number",
        };
        if let Some(read) = compared {
            // a comparison: made between the two texts, and the
            // pointer at the type or the unit on the read
            let met = match (ordered, count) {
                (true, 1) => {
                    format!("1 pair of texts that write {many} was ordered as texts ({a} and {b})")
                }
                (true, _) => format!(
                    "{count} pairs of texts that write {many} were ordered as texts (the \
                     first: {a} and {b})"
                ),
                (false, 1) => {
                    format!(
                        "1 pair of texts writes one {of} and was compared as two texts ({a} and {b})"
                    )
                }
                (false, _) => format!(
                    "{count} pairs of texts write one {of} each and were compared as two texts \
                     (the first: {a} and {b})"
                ),
            };
            // one typed side is enough: the text beside it is read
            // as its kind. Where neither side is a read, the query
            // wrote the two texts itself.
            let on = match read {
                Some(read) => format!("on the read, '{read}"),
                None => "on a read, '::x".to_string(),
            };
            let pointer = match wrote {
                Wrote::Quantities => format!(
                    "read them as quantities with the unit {on}<_*>' (a unit that is known \
                     by its name, '<_kW>')"
                ),
                Wrote::Spans => format!("read them as spans with the type {on}<duration>'"),
                Wrote::Several => format!(
                    "read them by their kind with a type or a unit {on}<int>', '<_*>', \
                     '<duration>'"
                ),
                Wrote::Numbers | Wrote::Nothing => {
                    format!("read them as numbers with the type {on}<int>' or '<float>'")
                }
            };
            let pointer = match read {
                Some(_) => pointer,
                None => format!("{pointer}; a value the query writes is written bare"),
            };
            return Diagnostic::warning(
                crate::diagnostic::NUMBERS_AS_TEXT,
                command.clone(),
                format!("{met}: a comparison of two texts is made on the texts; {pointer}"),
            );
        }
        let met = match (ordered, count) {
            (true, 1) => {
                format!("1 text that writes {one} was ordered as a text ({a} beside {b})")
            }
            (true, _) => format!(
                "{count} texts that write {many} were ordered as texts (the first: {a} and {b})"
            ),
            (false, 1) => {
                format!("1 value was told apart from another writing of its {of} ({a} and {b})")
            }
            (false, _) => format!(
                "{count} values were told apart from another writing of their {of} (the \
                 first: {a} and {b})"
            ),
        };
        let pointer = match wrote {
            Wrote::Quantities => {
                "read them as quantities with the unit on the read, '::draw<_*>', or with \
                 '--as=auto'"
            }
            Wrote::Spans => {
                "read them as spans with a type on the read, '::took<duration>', or with \
                 '--as=auto'"
            }
            Wrote::Several => {
                "read them by their kind with a type or a unit on the read, or with '--as=auto'"
            }
            Wrote::Numbers | Wrote::Nothing => {
                "read them as numbers with a type on the read, '::age<int>', or with \
                 '--as=number'"
            }
        };
        Diagnostic::warning(
            crate::diagnostic::NUMBERS_AS_TEXT,
            command.clone(),
            format!(
                "{met}: a text is a text to a command that orders or tells apart; {pointer}; \
                 '--as=text' says that the texts are meant as they are written"
            ),
        )
    }
}

/// The values that did not read under one type on a read
/// (`::age<int>` over "unknown"), or under a model's typed property:
/// each answered null (NOT_OF_TYPE; the user's ruling of 2026-11-29:
/// "OK for null instead of NaN").
pub(crate) struct Uncast {
    /// The read as written, or the model's property: the warning's
    /// site.
    spelling: String,
    /// The type's word, `int`.
    word: String,
    count: usize,
    /// The first of them, as the warning shows it.
    first: String,
}

impl Uncast {
    fn warning(&self) -> Diagnostic {
        let Uncast {
            spelling,
            word,
            count,
            first,
        } = self;
        // (a model's unit property is told under the same code: the
        // word is then the unit's, `_km`)
        let reads = match word.strip_prefix('_') {
            // the open unit: the quantity the value writes
            Some("*") => "a quantity".to_string(),
            Some(unit) => format!("a quantity in {unit}"),
            None => word.clone(),
        };
        let met = match count {
            1 => format!("1 value does not read as {reads} ({first}) and answers null"),
            _ => format!(
                "{count} values do not read as {reads} (the first: {first}) and answer null"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_OF_TYPE,
            spelling.clone(),
            format!("'<{word}>' reads a value as {reads}: {met}"),
        )
    }
}

/// The texts one spelling asked a notation to read that are not
/// written in it (NOT_IN_NOTATION; spec: Grafting): a named step
/// that carries the notation trait alone, which matched nothing
/// there, or `graft`, which answered null.
pub(crate) struct NotInNotation {
    /// The step or the command as written: the warning's site.
    spelling: String,
    /// The notation's name, as the query wrote it.
    notation: String,
    /// Whether a step asked, or the command.
    step: bool,
    /// The leaves a step counted, each once: a step is tested on a
    /// leaf more than once where a plan looks before the walk.
    seen: std::collections::HashSet<u64>,
    count: usize,
    /// The first of them, as the warning shows it.
    first: String,
}

impl NotInNotation {
    fn warning(&self) -> Diagnostic {
        let NotInNotation {
            spelling,
            notation,
            step,
            count,
            first,
            ..
        } = self;
        let met = match count {
            1 => format!("1 text is not written in it ({first})"),
            _ => format!("{count} texts are not written in it (the first: {first})"),
        };
        let (asked, fate) = match (step, count) {
            (true, _) => (format!("'<{notation}>'"), "the step matches nothing there"),
            (false, 1) => (format!("'{spelling}'"), "the command answers null"),
            (false, _) => (format!("'{spelling}'"), "the command answers null for each"),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_IN_NOTATION,
            spelling.clone(),
            format!("{asked} reads a text as {notation}: {met}, and {fate}"),
        )
    }
}

/// A text as a warning shows it: quoted, on one line, cut at forty
/// characters.
fn text_shown(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.trim();
    match line.char_indices().nth(40) {
        Some((cut, _)) => format!("\"{}…\"", &line[..cut]),
        None => format!("\"{line}\""),
    }
}

/// The values that are no quantity one unit trait on a held value
/// met (`$.d<_h>` over a number or a text): the trait only converts
/// there (ruling 2026-11-21), so each answered null.
pub(crate) struct Unconverted {
    /// The operand as written, the warning's site.
    spelling: String,
    unit: String,
    /// The spellings that read such a value, for this operand; none
    /// for a count (`$steps`, `$iter`), which carries no unit at all.
    remedy: Option<String>,
    count: usize,
    /// The first of them, kind and value, as the warning shows it.
    first: String,
}

impl Unconverted {
    fn warning(&self) -> Diagnostic {
        let Unconverted {
            spelling,
            unit,
            remedy,
            count,
            first,
        } = self;
        let met = match count {
            1 => format!("1 value is of another kind ({first}) and answers null"),
            _ => format!("{count} values are of another kind (the first: {first}) and answer null"),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_QUANTITY,
            spelling.clone(),
            match remedy {
                Some(remedy) => {
                    format!("'<_{unit}>' on a held value takes a quantity: {met}; {remedy}")
                }
                None => format!(
                    "'<_{unit}>' on a held value takes a quantity, and a count carries no \
                     unit: {met}"
                ),
            },
        )
    }
}

/// What the legs one budget, as written, weighed over the run
/// (NO_WEIGHT; the user's ruling of 2026-11-28: "Agreed, warning,
/// NO_WEIGHT"). Where none of them carried a weight of the budget's
/// dimension the walk crossed no edge, and the run is told: a slip
/// of a letter (`kg` for `km`), or a model whose `weights(...)`
/// lacks the dimension. Where some carried it and others did not,
/// that is the data's, and nothing is told.
pub(crate) struct BudgetWalked {
    /// The brace as written (`{;10_kg}`).
    brace: String,
    /// The budget's own unit.
    unit: String,
    tried: usize,
    paid: bool,
    /// The units of the weights the legs do carry, in the order met.
    carried: Vec<String>,
}

impl BudgetWalked {
    fn warning(&self) -> Option<Diagnostic> {
        let BudgetWalked {
            brace,
            unit,
            tried,
            paid,
            carried,
        } = self;
        if *paid || *tried == 0 {
            return None;
        }
        let edges = match tried {
            1 => "the 1 edge it tried carries".to_string(),
            _ => format!("none of the {tried} edges it tried carries"),
        };
        let carry = match carried.as_slice() {
            [] => "no weight at all".to_string(),
            [one] => format!("a weight in {one}"),
            [most @ .., last] => format!("weights in {} and {last}", most.join(", ")),
        };
        Some(Diagnostic::warning(
            crate::diagnostic::NO_WEIGHT,
            brace.clone(),
            match tried {
                1 => format!(
                    "the budget is in {unit}, and {edges} no weight of that dimension, so the \
                     walk crossed none; it carries {carry}"
                ),
                _ => format!(
                    "the budget is in {unit}, and {edges} a weight of that dimension, so the \
                     walk crossed none; they carry {carry}"
                ),
            },
        ))
    }
}

/// One walk under the budget written `brace` ended: its legs join
/// the run's tally for the budget (NO_WEIGHT).
pub(crate) fn budget_walked(brace: &str, unit: &str, tried: usize, paid: bool, carried: &[String]) {
    with_ambient(|a| match a.budgets.iter_mut().find(|b| b.brace == brace) {
        Some(b) => {
            b.tried += tried;
            b.paid |= paid;
            for unit in carried {
                if !b.carried.contains(unit) {
                    b.carried.push(unit.clone());
                }
            }
        }
        None => a.budgets.push(BudgetWalked {
            brace: brace.to_string(),
            unit: unit.to_string(),
            tried,
            paid,
            carried: carried.to_vec(),
        }),
    });
}

/// The values one node-id anchor, as written, read that are of a
/// kind never an id (NOT_AN_ID; the user's ruling of 2026-11-28, of
/// the eighth item of his sitting: "Agreed, warning, NOT_AN_ID"). An
/// id is an integer, or a coordinate record's; the anchor stood on
/// no node for these, as it did.
pub(crate) struct NotAnId {
    /// The anchor's expression as written.
    expression: String,
    count: usize,
    /// The first of them, kind and value.
    first: String,
    /// What the first most likely meant, where its kind says.
    meant: Meant,
}

/// What a value that is no id most likely meant.
enum Meant {
    /// A boolean: a negation in a group, doubled.
    Negation,
    Other,
}

impl NotAnId {
    fn warning(&self) -> Diagnostic {
        let NotAnId {
            expression,
            count,
            first,
            meant,
        } = self;
        let met = match count {
            1 => format!(
                "1 value it read is of a kind that is never an id ({first}), which names no \
                 node"
            ),
            _ => format!(
                "{count} values it read are of a kind that is never an id (the first: \
                 {first}), which name no node"
            ),
        };
        let meant = match meant {
            Meant::Negation => {
                "; a negation in a group is written '(!x)', and a group around it takes a \
                 space after its first parenthesis, '( (!x) )'"
            }
            Meant::Other => "",
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_AN_ID,
            format!("((!{expression}))"),
            format!(
                "'((!…))' is the node-id anchor, and {met}. An id is an integer or a \
                 coordinate record{meant}"
            ),
        )
    }
}

/// Values the anchor over `expression` read that are of a kind never
/// an id (NOT_AN_ID): the run warns once for the anchor when it
/// ends, counting them and showing the first.
pub(crate) fn not_an_id(expression: &str, count: usize, first: &crate::value::Value) {
    use crate::value::Value;
    with_ambient(
        |a| match a.no_id.iter_mut().find(|n| n.expression == expression) {
            Some(n) => n.count += count,
            None => a.no_id.push(NotAnId {
                expression: expression.to_string(),
                count,
                first: crate::stdlib::functions::shown(first),
                meant: match first {
                    Value::Bool(_) => Meant::Negation,
                    _ => Meant::Other,
                },
            }),
        },
    );
}

/// The values one read by name met that hold no field (NOT_A_RECORD;
/// the user's ruling of 2026-11-28, of the fourth silent answer of
/// his sitting: "OK."): a number, a text, a boolean, an instant, a
/// period or a quantity, an item of a list among them. Each answers
/// null, as it did. A null asks nothing and is not counted.
pub(crate) struct NotARecord {
    name: String,
    count: usize,
    /// The first of them, kind and value, as the warning shows it.
    first: String,
}

impl NotARecord {
    fn warning(&self) -> Diagnostic {
        let NotARecord { name, count, first } = self;
        let met = match count {
            1 => format!("1 value read for the field is no record ({first}) and answers null"),
            _ => format!(
                "{count} values read for the field are no record (the first: {first}) and \
                 answer null"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_RECORD,
            format!(":{name}"),
            format!(
                "{met}; a record still serialized as text is decoded before the read ('| \
                 decode(json) | :{name}')"
            ),
        )
    }
}

/// The reads of one capture, as written, on threads that hold no
/// match (UNBOUND_CAPTURE; spec: Match Captures; the user's ruling
/// AS146 of 2026-12-07: "ok"). Each reads null, as it did.
pub(crate) struct UnboundCapture {
    /// The capture as written: `$1`, `%+:year`.
    capture: String,
    count: usize,
}

impl UnboundCapture {
    fn warning(&self) -> Diagnostic {
        let UnboundCapture { capture, count } = self;
        // (the capture is named in the text: a run tells a line
        // once by its code and text, and two captures read with no
        // match are two lines)
        let met = match count {
            1 => format!(
                "1 read of '{capture}' met a thread on which no match has bound a group, \
                 and answered null"
            ),
            _ => format!(
                "{count} reads of '{capture}' met threads on which no match has bound a \
                 group, and answered null"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::UNBOUND_CAPTURE,
            capture.clone(),
            format!(
                "{met}; a match binds its groups where it keeps or drops a thread, in a \
                 step's predicate or after a pipe"
            ),
        )
    }
}

/// The patterns read from the data that one spelling met and could
/// not use (NOT_A_PATTERN: a text that is no regular expression;
/// NO_NAMED_GROUP: a pattern handed to `captures` that names no
/// group). The answer is what it was: a comparison false, the
/// command's null or its empty record.
pub(crate) struct PatternFault {
    code: &'static str,
    /// Where it was read: the comparison's operator, or the command.
    site: String,
    count: usize,
    /// The first such text, and for one that did not compile why.
    first: String,
    why: Option<String>,
}

impl PatternFault {
    fn warning(&self) -> Diagnostic {
        let PatternFault {
            code,
            site,
            count,
            first,
            why,
        } = self;
        let first = crate::value::Value::Str(first.clone()).to_quarb();
        let first = match why {
            Some(why) => format!("{first}: {why}"),
            None => first,
        };
        let message = if *code == crate::diagnostic::NOT_A_PATTERN {
            let answered = match site.as_str() {
                "captures" => "the command answered null",
                _ => "the comparison was false",
            };
            match count {
                1 => format!(
                    "1 text read from the data as a pattern is no regular expression (it: \
                     {first}), and {answered} there"
                ),
                _ => format!(
                    "{count} texts read from the data as a pattern are no regular expression \
                     (the first: {first}), and {answered} there"
                ),
            }
        } else {
            match count {
                1 => format!(
                    "1 pattern read from the data names no group (it: {first}), and the \
                     command answered the empty record there; a group is named \
                     '(?<name>…)'"
                ),
                _ => format!(
                    "{count} patterns read from the data name no group (the first: \
                     {first}), and the command answered the empty record there; a group is \
                     named '(?<name>…)'"
                ),
            }
        };
        Diagnostic::warning(*code, site.clone(), message)
    }
}

/// A pattern read from the data that `site` could not use
/// ([`PatternFault`]): tallied for the run's one line under the
/// code and the site.
pub(crate) fn pattern_fault(code: &'static str, site: &str, text: &str, why: Option<String>) {
    with_ambient(|a| {
        match a
            .pattern_faults
            .iter_mut()
            .find(|f| f.code == code && f.site == site)
        {
            Some(f) => f.count += 1,
            None => a.pattern_faults.push(PatternFault {
                code,
                site: site.to_string(),
                count: 1,
                first: text.to_string(),
                why,
            }),
        }
    });
}

/// A read of `capture`, as written, on a thread that holds no match
/// (UNBOUND_CAPTURE): tallied for the run's one line under the
/// capture.
pub(crate) fn unbound_capture(capture: &str) {
    with_ambient(
        |a| match a.unbound.iter_mut().find(|u| u.capture == capture) {
            Some(u) => u.count += 1,
            None => a.unbound.push(UnboundCapture {
                capture: capture.to_string(),
                count: 1,
            }),
        },
    );
}

/// The evaluations of one arrow step where the thread stands on no
/// node (NOT_A_NODE; spec: A value where a step is taken; the user's
/// ruling AS149 of 2026-12-07: "ok"). Each matches nothing, as it
/// did.
pub(crate) struct StepOffNode {
    /// The step as written: `<-knows`, and `-:Age` for the incoming
    /// arrow by its alias.
    step: String,
    /// For the alias, the name the glued minus stands before.
    negated: Option<String>,
    count: usize,
}

impl StepOffNode {
    fn warning(&self) -> Diagnostic {
        let StepOffNode {
            step,
            negated,
            count,
        } = self;
        // (the step is named in the text: a run tells a line once
        // by its code and text, and two steps are two lines)
        let met = match count {
            1 => format!(
                "the arrow step '{step}' was evaluated once where the thread stands on no \
                 node and matched nothing"
            ),
            _ => format!(
                "the arrow step '{step}' was evaluated {count} times where the thread \
                 stands on no node and matched nothing"
            ),
        };
        let way = match negated {
            Some(name) => format!(
                "the glued '-:' is the alias of the incoming arrow, and the negation is \
                 written '-(:{name})'"
            ),
            None => "an arrow steps from a node".to_string(),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_NODE,
            step.clone(),
            format!("{met}; {way}"),
        )
    }
}

/// An arrow step evaluated where the thread stands on no node
/// (NOT_A_NODE): tallied for the run's one line under the step as
/// written; `negated` is the name after the glued minus where the
/// step was written by the alias.
pub(crate) fn step_off_node(step: String, negated: Option<String>) {
    with_ambient(|a| match a.off_node.iter_mut().find(|s| s.step == step) {
        Some(s) => s.count += 1,
        None => a.off_node.push(StepOffNode {
            step,
            negated,
            count: 1,
        }),
    });
}

/// What a thread whose node was read stands after, where it stands
/// on no node (NOT_A_NODE): the line of the read says which.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OffNode {
    /// An expression head, before the query has navigated (spec:
    /// Expression Head): the head reads no data.
    Head,
    /// A reduction (spec: Aggregation pipe): its result is a value
    /// and has no place.
    Reduction,
}

/// The reads of the thread's node, one read as written, where the
/// thread stands on no node: the expression head's, which has not
/// navigated (NOT_A_NODE; spec: Expression Head; the user's ruling of
/// 2026-12-08, IM13: "= means no data is looked at, therefore there
/// is no root to speak of"), and the one a reduction leaves (spec:
/// Aggregation pipe; the user's ruling of 2026-12-23, IM16: "agreed,
/// warn", the item's words "NOT_A_NODE after a reduction too, in the
/// words it has after a head"). Each answers null. Until 0.78 the
/// head's thread was held at the root, and `= 1 | :path` answered
/// `/`. Until 0.80 a read after a reduction answered null with no
/// word, and a reader of `t = null` after `@| count | %(t = ::title)`
/// could not tell a node with no title from a read that had no node
/// to read.
pub(crate) struct ReadOffNode {
    /// The read as written: `::title`, `:path`, `:::kind`.
    read: String,
    /// What the thread stands after.
    after: OffNode,
    count: usize,
}

impl ReadOffNode {
    fn warning(&self) -> Diagnostic {
        let ReadOffNode { read, after, count } = self;
        let stood = match after {
            OffNode::Head => "an expression head",
            OffNode::Reduction => "a reduction",
        };
        // (the read is named in the text: a run tells a line once
        // by its code and text, and two reads are two lines)
        let met = match count {
            1 => format!(
                "'{read}' was read once after {stood}, where the thread stands on no node, \
                 and answered null"
            ),
            _ => format!(
                "'{read}' was read {count} times after {stood}, where the thread stands on \
                 no node, and answered null"
            ),
        };
        let way = match after {
            OffNode::Head => format!(
                "the head reads no data, and a query that reads the root opens at it ('^ | \
                 {read}')"
            ),
            // (the root's read stands in parentheses: after a value
            // a path is no command, `| ^::title`, and a
            // parenthesized one is a value wherever it stands)
            OffNode::Reduction => format!(
                "a reduction's result is a value and has no place, and a query that reads \
                 a node after it names the node ('(^{read})' reads the root)"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_NODE,
            read.clone(),
            format!("{met}; {way}"),
        )
    }
}

/// A read of the thread's node, as written, where the thread stands
/// on no node, after an expression head or after a reduction
/// (NOT_A_NODE): tallied for the run's one line under the read and
/// what it stands after.
pub(crate) fn read_off_node(read: String, after: OffNode) {
    with_ambient(|a| {
        match a
            .read_off
            .iter_mut()
            .find(|r| r.read == read && r.after == after)
        {
            Some(r) => r.count += 1,
            None => a.read_off.push(ReadOffNode {
                read,
                after,
                count: 1,
            }),
        }
    });
}

/// The values one property read met that name no node (NOT_A_NODE;
/// spec: A value where a step is taken; the user's ruling of
/// 2026-12-08, IM15: `$.n::title` where the regula holds a number
/// answered null without a word). Each answers null, as it did; the
/// sibling of [`NotARecord`], which the one-colon read tells.
pub(crate) struct NotANodeValue {
    /// The read as written: `::title`.
    read: String,
    count: usize,
    /// The first of them, kind and value, as the warning shows it.
    first: String,
}

impl NotANodeValue {
    fn warning(&self) -> Diagnostic {
        let NotANodeValue { read, count, first } = self;
        let met = match count {
            1 => format!("1 value read for '{read}' is no node ({first}) and answers null"),
            _ => format!(
                "{count} values read for '{read}' are no node (the first: {first}) and \
                 answer null"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_NODE,
            read.clone(),
            // (lang's words of 2026-12-18: "files" is no word of a
            // message since the ruling of 2026-11-10, and `| $$_`
            // after a bare pipe pushes nothing, it makes the node
            // the topic. The review of 2026-12-17, evaluation T1.)
            format!(
                "{met}; a property is read on a node, and a push holds a node where the \
                 node itself is pushed ('| .m($$_)', or a push body that ends '| $$_')"
            ),
        )
    }
}

/// A read of `projection` through a value that names no node
/// (NOT_A_NODE): tallied for the run's one line under the read as
/// written. A null asks nothing.
pub(crate) fn property_of_no_node(
    projection: &crate::syntax::ast::Projection,
    v: &crate::value::Value,
) {
    if matches!(v, crate::value::Value::Null) {
        return;
    }
    let read = crate::syntax::unparse::projection(projection);
    with_ambient(|a| match a.no_node.iter_mut().find(|r| r.read == read) {
        Some(r) => r.count += 1,
        None => a.no_node.push(NotANodeValue {
            read,
            count: 1,
            first: crate::stdlib::functions::shown(v),
        }),
    });
}

/// A read by `name` of a value that is no record (NOT_A_RECORD): a
/// scalar is tallied for the run's one line under the name; a null
/// and any other kind ask nothing.
pub(crate) fn field_of_no_record(name: &str, v: &crate::value::Value) {
    use crate::value::Value;
    if !matches!(
        v,
        Value::Int(_)
            | Value::Float(_)
            | Value::Str(_)
            | Value::Bool(_)
            | Value::Instant { .. }
            | Value::Period { .. }
            | Value::Quantity { .. }
    ) {
        return;
    }
    with_ambient(|a| match a.no_record.iter_mut().find(|r| r.name == name) {
        Some(r) => r.count += 1,
        None => a.no_record.push(NotARecord {
            name: name.to_string(),
            count: 1,
            first: crate::stdlib::functions::shown(v),
        }),
    });
}

/// The pairs one comparison, as written, met that the rule of
/// dimensions decided whatever the magnitudes (UNLIKE_DIMENSIONS; the
/// user's ruling of 2026-11-28, to keep the answer and end its
/// silence): a quantity against a quantity of another dimension, or
/// against a bare number. No such pair is equal or ordered.
pub(crate) struct UnlikeDimensions {
    /// The comparison as written, the warning's site; or the
    /// `correlate` command with its key.
    spelling: String,
    /// Whether these are a command's keys that found no label of
    /// their dimension, where they are no comparison's pairs.
    keys: bool,
    /// Whether these are the cells a scalar's operation over a
    /// structure left as they were (ruling 2026-11-29): the first
    /// is then the cell and the scalar.
    carried: bool,
    count: usize,
    /// The first pair: its two values as they print, and what each
    /// is of, as the arithmetic refusal names it.
    first: [String; 4],
}

impl UnlikeDimensions {
    fn warning(&self) -> Diagnostic {
        let UnlikeDimensions {
            spelling,
            keys,
            carried,
            count,
            first: [a, b, of_a, of_b],
        } = self;
        if *carried {
            let met = match count {
                1 => format!(
                    "1 cell is of another dimension than the scalar and was left as it is ({a} \
                     beside {b}"
                ),
                _ => format!(
                    "{count} cells are of another dimension than the scalar and were left as \
                     they are (the first: {a} beside {b}"
                ),
            };
            return Diagnostic::warning(
                crate::diagnostic::UNLIKE_DIMENSIONS,
                spelling.clone(),
                format!("{met}, {of_a} and {of_b}); a sum or a difference meets one dimension"),
            );
        }
        if *keys {
            let met = match count {
                1 => format!("1 key found no label of its dimension ({a} beside {b}"),
                _ => format!(
                    "{count} keys found no label of their dimension (the first: {a} beside {b}"
                ),
            };
            return Diagnostic::warning(
                crate::diagnostic::UNLIKE_DIMENSIONS,
                spelling.clone(),
                format!("{met}, {of_a} and {of_b}); no such pair is equal"),
            );
        }
        let met = match count {
            1 => format!("1 pair compared quantities of unlike dimensions ({a} against {b}"),
            _ => format!(
                "{count} pairs compared quantities of unlike dimensions (the first: {a} \
                 against {b}"
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::UNLIKE_DIMENSIONS,
            spelling.clone(),
            format!("{met}, {of_a} and {of_b}); no such pair is equal or ordered"),
        )
    }
}

/// The references one bare wildcard step passed over (spec: Model
/// Files, Edge rows: a bare wildcard skips the references an edge
/// declaration consumed, and a label named still walks them). Where
/// the step walked no edge at all nothing said why,
/// `/flights/*->*` under `edge /flights/*: ::origin -- ::dest`
/// (REFERENCES_SKIPPED; the user's ruling of 2026-11-29, relayed by
/// lang: "Queue it for 0.76").
pub(crate) struct WildPassed {
    /// The step, by its place in the query.
    step: usize,
    /// The step as the query writes it, and its arrow.
    written: String,
    arrow: &'static str,
    /// How many references, over every node the step was taken from.
    count: usize,
    /// Their labels, in the order met.
    labels: Vec<String>,
    /// The container of the rows that hold them, the first met.
    container: String,
}

impl WildPassed {
    fn warning(&self) -> Diagnostic {
        let WildPassed {
            written,
            arrow,
            count,
            labels,
            container,
            ..
        } = self;
        let named: Vec<String> = labels.iter().map(|l| format!("'{arrow}{l}'")).collect();
        let named = match named.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                format!("{} or {last}", rest.join(", "))
            }
            _ => named.concat(),
        };
        // (the sentence is lang's, in the spec's words: "an edge
        // declaration consumes the references it is built on … only
        // the bare wildcard skips it")
        let (references, skips) = match count {
            1 => ("1 reference".to_string(), "is consumed … skips it"),
            n => (format!("{n} references"), "are consumed … skips them"),
        };
        let skips = skips.replace('…', "by an edge declaration, and the bare wildcard");
        Diagnostic::warning(
            crate::diagnostic::REFERENCES_SKIPPED,
            written,
            format!(
                "the wildcard '{arrow}*' walked no edge: {references} from {container} \
                 {skips}; name the reference, {named}"
            ),
        )
    }
}

/// A pattern literal whose quoted text holds a star (`== "Hom*"`),
/// as the run met it: the star is a star of the text there, and the
/// spelling is taken from a shell or from SQL more often than it is
/// meant. Where the pattern held for no value compared with it, the
/// run's end says so and names the spelling with the star outside
/// the quotes (the user's ruling of 2026-12-22, L102: "warning if
/// nothing is matched"). Where it held for a value the star is
/// data, and nothing is said.
pub(crate) struct StarQuoted {
    /// The pattern's parts, `None` a star of the pattern.
    parts: Vec<Option<String>>,
    /// The pattern as the query writes it.
    written: String,
    /// Whether it held for a value.
    matched: bool,
}

impl StarQuoted {
    /// The pattern with every star outside the quotes, where that
    /// spells a pattern (a literal that is stars alone spells none).
    fn respelt(&self) -> Option<String> {
        let mut out: Vec<Option<&str>> = Vec::new();
        for part in &self.parts {
            match part {
                None => out.push(None),
                Some(text) => {
                    for (i, piece) in text.split('*').enumerate() {
                        if i > 0 {
                            out.push(None);
                        }
                        if !piece.is_empty() {
                            out.push(Some(piece));
                        }
                    }
                }
            }
        }
        // stars never touch in a pattern
        out.dedup_by(|a, b| a.is_none() && b.is_none());
        out.iter().any(Option::is_some).then(|| {
            out.iter()
                .map(|p| match p {
                    None => "*".to_string(),
                    Some(t) => crate::value::quarb_string(t),
                })
                .collect()
        })
    }

    fn warning(&self) -> Diagnostic {
        let outside = match self.respelt() {
            Some(pattern) => {
                format!("; the star that matches any text stands outside them, '{pattern}'")
            }
            None => String::new(),
        };
        Diagnostic::warning(
            crate::diagnostic::STAR_QUOTED,
            &self.written,
            format!(
                "the pattern '{}' held for no value it was compared with: a star inside the \
                 quotes is a star of the text{outside}",
                self.written
            ),
        )
    }
}

/// A pattern literal with a star inside its quotes was compared with
/// a value, and whether it held ([`StarQuoted`]).
pub(crate) fn star_quoted(segs: &[crate::syntax::ast::PatSeg], matched: bool) {
    use crate::syntax::ast::PatSeg;
    with_ambient(|a| {
        let same = |s: &StarQuoted| {
            s.parts.len() == segs.len()
                && s.parts.iter().zip(segs).all(|(p, seg)| match (p, seg) {
                    (None, PatSeg::Star) => true,
                    (Some(t), PatSeg::Lit(l)) => t == l,
                    _ => false,
                })
        };
        match a.star_quoted.iter_mut().find(|s| same(s)) {
            Some(s) => s.matched |= matched,
            None => a.star_quoted.push(StarQuoted {
                parts: segs
                    .iter()
                    .map(|seg| match seg {
                        PatSeg::Star => None,
                        PatSeg::Lit(l) => Some(l.clone()),
                    })
                    .collect(),
                written: segs
                    .iter()
                    .map(|seg| match seg {
                        PatSeg::Star => "*".to_string(),
                        PatSeg::Lit(l) => crate::value::quarb_string(l),
                    })
                    .collect(),
                matched,
            }),
        }
    });
}

/// A bare wildcard step walked an edge: the step by its place. One
/// comparison where the step is taken from node after node.
pub(crate) fn wildcard_hit(step: usize) {
    with_ambient(|a| {
        if a.last_wild_hit != step {
            a.last_wild_hit = step;
            a.wild_hits.insert(step);
        }
    });
}

/// A bare wildcard step walked no edge from a node and passed over
/// the references labelled `labels`, consumed by an edge
/// declaration: kept for the run's end ([`Ambient::wild_passed`]).
pub(crate) fn wildcard_passed(
    step: usize,
    arrow: &'static str,
    labels: &[String],
    written: impl FnOnce() -> String,
    container: impl FnOnce() -> String,
) {
    with_ambient(|a| {
        let at = match a.wild_passed.iter().position(|w| w.step == step) {
            Some(at) => at,
            None => {
                a.wild_passed.push(WildPassed {
                    step,
                    written: written(),
                    arrow,
                    count: 0,
                    labels: Vec::new(),
                    container: container(),
                });
                a.wild_passed.len() - 1
            }
        };
        let w = &mut a.wild_passed[at];
        w.count += labels.len();
        for l in labels {
            if !w.labels.contains(l) {
                w.labels.push(l.clone());
            }
        }
    });
}

/// The lists one reducer or association skipped beside the values
/// it takes (LISTS_SKIPPED, ruling 2026-11-22): `@(1; 2)`, `3` and `4`
/// after `@| sum` answer 7, the list being no number.
pub(crate) struct SkippedLists {
    command: String,
    /// What they were skipped beside: "the numbers", "the values it
    /// compares", "the pairs".
    beside: &'static str,
    /// Whether the command pairs reads thread by thread (an
    /// association): the lists are then reads, not values.
    paired: bool,
    count: usize,
    /// The first of them, as the warning shows it.
    first: String,
}

impl SkippedLists {
    fn warning(&self) -> Diagnostic {
        let SkippedLists {
            command,
            beside,
            paired,
            count,
            first,
        } = self;
        Diagnostic::warning(
            crate::diagnostic::LISTS_SKIPPED,
            "pipeline",
            match (*paired, *count) {
                (true, 1) => format!(
                    "{command}: 1 thread reads a list ({first}) and was skipped beside {beside}"
                ),
                (true, _) => format!(
                    "{command}: {count} threads read a list (the first: {first}) and were \
                     skipped beside {beside}"
                ),
                (false, 1) => format!(
                    "{command}: 1 value is a list ({first}) and was skipped beside {beside}; \
                     open it first: '| ... @| {command}' where threads hold lists, \
                     '| flatten | {command}' inside one list"
                ),
                (false, _) => format!(
                    "{command}: {count} values are lists (the first: {first}) and were skipped \
                     beside {beside}; open them first: '| ... @| {command}' where threads hold \
                     them, '| flatten | {command}' inside one list"
                ),
            },
        )
    }
}

/// Lists the command `command` skipped beside the values it takes:
/// the answer is that of the rest, and the run warns once for the
/// command when it ends, counting them and showing the first.
pub(crate) fn record_skipped_lists(
    command: &str,
    beside: &'static str,
    paired: bool,
    count: usize,
    first: impl FnOnce() -> String,
) {
    with_ambient(
        |a| match a.skipped_lists.iter_mut().find(|s| s.command == command) {
            Some(s) => s.count += count,
            None => a.skipped_lists.push(SkippedLists {
                command: command.to_string(),
                beside,
                paired,
                count,
                first: first(),
            }),
        },
    );
}

/// A list one command of the aggregation pipe was handed in one
/// thread, inside a parenthesized pipeline (LONE_LIST, ruling
/// 2026-11-22): `(v @| count)` over `@(12; 30; 8)` is 1, the thread
/// counted, where until 0.73 the list was opened and the answer was
/// 3.
pub(crate) struct LoneList {
    /// The command as `--expand` prints it, its pipe before it:
    /// `@| count`, `@| [1..2]`.
    command: String,
    /// What it is: a command, a bracket that selects threads, or a
    /// command with no plain-pipe form.
    read: LoneRead,
    /// How many times it was handed such a thread.
    count: usize,
    /// The first list's length and its opening, as the warning
    /// shows them.
    items: usize,
    first: String,
}

/// What was handed a lone list (LONE_LIST): the warning names the
/// forms that read the list, and a command of a library that rides
/// the aggregation pipe alone has no plain-pipe form to name. (The
/// warning recommended `| sp:spearmanr`, which the engine refuses.
/// The articles' review of 2026-11-26, A31.)
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoneRead {
    /// A command: `| f` reads the list.
    Command,
    /// A bracket: the bracket on the value reads the list.
    Selection,
    /// A command with no plain-pipe form: the spread alone.
    SpreadOnly,
}

impl LoneList {
    fn warning(&self) -> Diagnostic {
        let LoneList {
            command,
            read,
            count,
            items,
            first,
        } = self;
        let shown = match *items > LONE_LIST_SHOWN {
            true => format!("{first}, {items} items"),
            false => first.clone(),
        };
        let bare = command.strip_prefix("@| ").unwrap_or(command);
        let met = match *count {
            1 => format!("one thread holding a list ({shown})"),
            _ => format!("one thread holding a list {count} times (the first: {shown})"),
        };
        Diagnostic::warning(
            crate::diagnostic::LONE_LIST,
            "pipeline",
            match *read {
                LoneRead::Command => format!(
                    "'{command}' inside parentheses was handed {met} and read the thread, not \
                     the list's items; '| {bare}' reads the list, '| ... {command}' opens it \
                     into threads first"
                ),
                LoneRead::SpreadOnly => format!(
                    "'{command}' inside parentheses was handed {met} and read the thread, not \
                     the list's items; '| ... {command}' opens it into threads first"
                ),
                LoneRead::Selection => format!(
                    "'{command}' inside parentheses was handed {met} and selected among the \
                     threads, not the list's items; the bracket on the value reads the list \
                     ('v{bare}'), '| ... {command}' opens it into threads first"
                ),
            },
        )
    }
}

/// How many items of a lone list its warning shows.
const LONE_LIST_SHOWN: usize = 3;

/// What a command whose input is a list met in place of one
/// (NOT_A_LIST, the user's ruling of 2026-11-26): after the plain
/// pipe, lone values or nodes, each read as a list of one (`= 5 |
/// count` is 1, `/books/* | sort` sorts nothing); or, in the call
/// form, a lone literal as its first operand, which the form takes
/// for the input (`join("+")` is `("+" | join)`).
pub(crate) struct NotAList {
    /// The command as written: `count`, `join("+")`.
    command: String,
    /// The call form's spelling with the input first, where the
    /// warning is the call form's: `join($_; "+")`.
    input_first: Option<String>,
    /// The named regula the lone values were read from, where they
    /// were: `c` of `($.c | last)`.
    regula: Option<String>,
    count: usize,
    /// The first of them: a value as written, a node's path.
    first: String,
}

impl NotAList {
    /// The call form's slip in one clause, for the refusal a run
    /// ended with: the refusal names what the command lacked, and
    /// the clause says where its operand went.
    fn slip(&self) -> Option<String> {
        self.input_first.as_ref().map(|spelled| {
            format!(
                "'{}' takes its first operand for its input: the input stands first, '{spelled}'",
                self.command
            )
        })
    }

    fn warning(&self) -> Diagnostic {
        let NotAList {
            command,
            input_first,
            regula,
            count,
            first,
        } = self;
        let message = match (input_first, regula) {
            (Some(spelled), _) => format!(
                "'{command}' takes its first operand for its input, and {first} is no list: it \
                 was read as a list of one; the input stands first, '{spelled}'"
            ),
            // The value was read from a regula: a push of one result
            // holds the value itself and of several a list, so the
            // command meets a list or not by the data's count. The
            // cure is the list view where it is pushed, `@| @`, and
            // neither of the two below (lang's finding of
            // 2026-11-28).
            // (One value is read as a list of one, and is "it": the
            // sentence said "read each" of one value too. The review
            // of 2026-12-17, values B12, its wording.)
            // (And the count is said as times, lang's wording of
            // 2026-12-21: the tally is kept by the command as it is
            // written, so `= 5 | %(a = sum; b = sum)` was handed one
            // value twice, where "2 lone values" said two values.)
            (None, Some(name)) => {
                let handed = match count {
                    1 => format!("a lone value ({first}) and read it"),
                    _ => format!("a lone value {count} times (the first: {first}) and read each"),
                };
                format!(
                    "'{command}' takes a list: read from '$.{name}' it was handed {handed} \
                     as a list of one; a push of one result holds the value itself, and the \
                     list view where it is pushed makes it a list whatever the count, \
                     '.{name}(… @| @)'"
                )
            }
            (None, None) => {
                let handed = match count {
                    1 => format!("a lone value ({first}) and read it"),
                    _ => format!("a lone value {count} times (the first: {first}) and read each"),
                };
                format!(
                    "'{command}' takes a list: after the plain pipe it was handed {handed} \
                     as a list of one; the threads together are read after the aggregation \
                     pipe, '@| {command}', and a list is handed to it as the topic, '::tags | \
                     {command}'"
                )
            }
        };
        Diagnostic::warning(crate::diagnostic::NOT_A_LIST, "pipeline", message)
    }
}

/// A command whose input is a list met `first` in place of one: the
/// run warns once for the command when it ends, counting the times.
/// `input_first` is the call form's spelling with the input first,
/// where the lone value is the call form's first operand; `regula`
/// the named regula the value was read from, where it was.
pub(crate) fn record_not_a_list(
    command: impl FnOnce() -> String,
    input_first: Option<String>,
    regula: Option<String>,
    first: impl FnOnce() -> String,
) {
    let command = command();
    with_ambient(|a| {
        match a
            .not_lists
            .iter_mut()
            .find(|l| l.command == command && l.input_first == input_first && l.regula == regula)
        {
            Some(l) => l.count += 1,
            None => a.not_lists.push(NotAList {
                command,
                input_first,
                regula,
                count: 1,
                first: first(),
            }),
        }
    });
}

/// The value the next list command meets was read from the regula
/// `name` (`($.c | last)`, `last($.c)`): where it is a lone value,
/// the command's warning names the list view at the push.
pub(crate) fn lone_from_regula(name: &str) {
    with_ambient(|a| a.lone_from = Some(name.to_string()));
}

/// The regula the value the next list command meets was read from,
/// if it was read from one; asked once.
pub(crate) fn take_lone_from() -> Option<String> {
    with_ambient(|a| a.lone_from.take())
}

/// A call form's lone first operand was told of
/// ([`record_not_a_list`] with its spelling): the command the form
/// pipes it into meets that value next and says nothing more of it.
pub(crate) fn call_form_told() {
    with_ambient(|a| a.call_form_told = true);
}

/// Whether the value the next list command meets was told of by its
/// call form; asked once.
pub(crate) fn take_call_form_told() -> bool {
    with_ambient(|a| std::mem::take(&mut a.call_form_told))
}

/// The command `command` (as `--expand` prints it) was handed one
/// thread holding `list` inside a parenthesized pipeline: the run
/// warns once for the command when it ends, counting the times and
/// showing the first list's opening.
pub(crate) fn record_lone_list(
    command: impl FnOnce() -> String,
    read: LoneRead,
    list: &[crate::value::Value],
) {
    let command = command();
    with_ambient(
        |a| match a.lone_lists.iter_mut().find(|l| l.command == command) {
            Some(l) => l.count += 1,
            None => {
                let mut first: Vec<String> = list
                    .iter()
                    .take(LONE_LIST_SHOWN)
                    .map(|v| {
                        // an item of any size is shown by its opening
                        let s = v.to_quarb();
                        match s.char_indices().nth(40) {
                            Some((cut, _)) => format!("{}…", &s[..cut]),
                            None => s,
                        }
                    })
                    .collect();
                if list.len() > LONE_LIST_SHOWN {
                    first.push("…".to_string());
                }
                a.lone_lists.push(LoneList {
                    command,
                    read,
                    count: 1,
                    items: list.len(),
                    first: format!("@({})", first.join("; ")),
                });
            }
        },
    );
}

/// The threads one command met standing on a node with nothing
/// projected, where it reads a value (NOT_A_VALUE, ruling
/// 2026-11-21: "warn"): `//title | cc` answers null for every title,
/// since a thread that never projected holds no topic.
pub(crate) struct Unprojected {
    /// What the warning is counted by: the command's name, or the
    /// command's text where it is an expression.
    key: String,
    /// The command as written: `cc`, `+ 2`, `> 10`, `sum`.
    command: String,
    /// The pipe the command stands after, `|` or `@|`.
    pipe: &'static str,
    /// What became of them.
    answer: Unread,
    count: usize,
    /// The first node's path.
    first: String,
    /// The remedy that comes before the general one, where the
    /// command's first written operand is an expression: the piped
    /// read.
    piped: Option<String>,
}

/// What a command answers a thread it could read no value from.
#[derive(Clone, Copy)]
pub(crate) enum Unread {
    /// The command answers null.
    Null,
    /// A comparison answers false.
    False,
    /// A command that spreads its answer answers no thread.
    Nothing,
    /// A reduction reads it as null among the rest.
    ReadNull,
}

impl Unread {
    fn told(self, one: bool) -> &'static str {
        match (self, one) {
            (Unread::Null, true) => "answers null",
            (Unread::Null, false) => "answer null",
            (Unread::False, true) => "answers false",
            (Unread::False, false) => "answer false",
            (Unread::Nothing, true) => "answers nothing",
            (Unread::Nothing, false) => "answer nothing",
            (Unread::ReadNull, true) => "is read as null",
            (Unread::ReadNull, false) => "are read as null",
        }
    }
}

impl Unprojected {
    fn warning(&self) -> Diagnostic {
        let Unprojected {
            command,
            pipe,
            answer,
            count,
            first,
            piped,
            ..
        } = self;
        let piped = piped
            .as_deref()
            .map(|p| format!("{p}; else "))
            .unwrap_or_default();
        let met = match count {
            1 => format!(
                "1 thread stands on a node with nothing projected ({first}) and {}",
                answer.told(true)
            ),
            _ => format!(
                "{count} threads stand on a node with nothing projected (the first: {first}) \
                 and {}",
                answer.told(false)
            ),
        };
        Diagnostic::warning(
            crate::diagnostic::NOT_A_VALUE,
            "pipeline",
            format!(
                "'{command}' reads a value: {met}; {piped}project the value first: ':: {pipe} \
                 {command}'"
            ),
        )
    }
}

/// Open an ambient for a run; it closes when the guard drops, and
/// its refusal then waits in the finished slot.
pub(crate) fn enter(a: Ambient) -> AmbientGuard {
    AMBIENTS.with(|s| {
        let mut s = s.borrow_mut();
        // (an outermost run: what the sources told belongs to the
        // run before it)
        if s.is_empty() {
            SOURCES_TOLD.with(|t| {
                let mut t = t.borrow_mut();
                if !t.is_empty() {
                    t.clear();
                }
            });
        }
        s.push(a);
    });
    AmbientGuard
}

pub(crate) struct AmbientGuard;

impl Drop for AmbientGuard {
    fn drop(&mut self) {
        if let Some(mut done) = AMBIENTS.with(|s| s.borrow_mut().pop()) {
            // the one warning for every omission of the run, unless the
            // run already refused for the same reason
            if done.omitted {
                omitted_warning(&mut done);
            }
            // one warning per numeric command for the lone values it
            // could not take: one line for the stream, not one per
            // thread
            let untaken: Vec<Diagnostic> = done.untaken.iter().map(Untaken::warning).collect();
            done.diagnostics.extend(untaken);
            // and one per command for the bytes it met where it
            // takes a text
            let no_text: Vec<Diagnostic> = done.no_text.iter().map(NoText::warning).collect();
            done.diagnostics.extend(no_text);
            // and one per unit trait on a held value for what it
            // did not convert
            let unconverted: Vec<Diagnostic> =
                done.unconverted.iter().map(Unconverted::warning).collect();
            done.diagnostics.extend(unconverted);
            // and one per type on a read for what did not read
            let uncast: Vec<Diagnostic> = done.uncast.iter().map(Uncast::warning).collect();
            done.diagnostics.extend(uncast);
            // and one per sum of two texts that may have meant to
            // join them
            let texts_added: Vec<Diagnostic> =
                done.texts_added.iter().map(TextsAdded::warning).collect();
            done.diagnostics.extend(texts_added);
            // and one per step or `graft` for the texts its notation
            // does not read
            let unread: Vec<Diagnostic> = done
                .not_in_notation
                .iter()
                .map(NotInNotation::warning)
                .collect();
            done.diagnostics.extend(unread);
            // and one per keyed command for the numbers it took as
            // texts
            let as_texts: Vec<Diagnostic> = done.as_texts.iter().map(AsTexts::warning).collect();
            done.diagnostics.extend(as_texts);
            // and one per comparison for the pairs the rule of
            // dimensions decided
            let unlike: Vec<Diagnostic> =
                done.unlike.iter().map(UnlikeDimensions::warning).collect();
            done.diagnostics.extend(unlike);
            // and one per name for the scalars read for a field
            let no_record: Vec<Diagnostic> =
                done.no_record.iter().map(NotARecord::warning).collect();
            done.diagnostics.extend(no_record);
            // and one per capture read where no match is held
            let unbound: Vec<Diagnostic> =
                done.unbound.iter().map(UnboundCapture::warning).collect();
            done.diagnostics.extend(unbound);
            // and one per spelling for the patterns read from the
            // data that are none, or name no group
            let faults: Vec<Diagnostic> = done
                .pattern_faults
                .iter()
                .map(PatternFault::warning)
                .collect();
            done.diagnostics.extend(faults);
            // and one per arrow step evaluated on no node
            let off_node: Vec<Diagnostic> =
                done.off_node.iter().map(StepOffNode::warning).collect();
            done.diagnostics.extend(off_node);
            // and one per read of the thread's node after a head
            let read_off: Vec<Diagnostic> =
                done.read_off.iter().map(ReadOffNode::warning).collect();
            done.diagnostics.extend(read_off);
            // and one per property read on values that name no node
            let no_node: Vec<Diagnostic> =
                done.no_node.iter().map(NotANodeValue::warning).collect();
            done.diagnostics.extend(no_node);
            // and one per anchor for the values that are no id
            let no_id: Vec<Diagnostic> = done.no_id.iter().map(NotAnId::warning).collect();
            done.diagnostics.extend(no_id);
            // and one per budget none of whose legs carried a weight
            // of its dimension
            let no_weight: Vec<Diagnostic> = done
                .budgets
                .iter()
                .filter_map(BudgetWalked::warning)
                .collect();
            done.diagnostics.extend(no_weight);
            let unprojected: Vec<Diagnostic> =
                done.unprojected.iter().map(Unprojected::warning).collect();
            done.diagnostics.extend(unprojected);
            let skipped: Vec<Diagnostic> = done
                .skipped_lists
                .iter()
                .map(SkippedLists::warning)
                .collect();
            done.diagnostics.extend(skipped);
            // a label that goes the other way than a step asked,
            // where that step walked no edge in the whole run
            for (step, line) in std::mem::take(&mut done.label_other_way) {
                if !done.label_hits.contains(&step)
                    && !done
                        .diagnostics
                        .iter()
                        .any(|d| d.code == line.code && d.message == line.message)
                {
                    done.diagnostics.push(line);
                }
            }
            // and one per pattern literal with a star inside its
            // quotes that held for no value compared with it
            let mut starred: Vec<Diagnostic> = Vec::new();
            for s in done.star_quoted.iter().filter(|s| !s.matched) {
                // (one message a pattern, however often it is written)
                let held_elsewhere = done
                    .star_quoted
                    .iter()
                    .any(|o| o.matched && o.written == s.written);
                let line = s.warning();
                if !held_elsewhere && !starred.iter().any(|d| d.message == line.message) {
                    starred.push(line);
                }
            }
            done.diagnostics.extend(starred);
            // a bare wildcard step that passed references over and
            // walked no edge in the whole run
            let passed: Vec<Diagnostic> = done
                .wild_passed
                .iter()
                .filter(|w| !done.wild_hits.contains(&w.step))
                .map(WildPassed::warning)
                .collect();
            done.diagnostics.extend(passed);
            // the verdict of the flag predicates: a name nothing
            // asked has is told of, container by container; one that
            // something has was the question the test put
            for t in std::mem::take(&mut done.tested) {
                if t.found {
                    continue;
                }
                for d in t.lacking {
                    if !done
                        .diagnostics
                        .iter()
                        .any(|k| k.code == d.code && k.message == d.message)
                    {
                        done.diagnostics.push(d);
                    }
                }
            }
            // the lone lists: a run that refused has its error to
            // tell, and where the command itself refused the list
            // (`sum`) that error names both spellings
            if done.refusal.is_none() {
                let lone: Vec<Diagnostic> = done.lone_lists.iter().map(LoneList::warning).collect();
                done.diagnostics.extend(lone);
            }
            // the lone values a list command met, where the run
            // answered. Where it refused, a call form's slip goes
            // with the refusal: the command was refused for what it
            // was left with (`percentile(50)`: "percentile takes a
            // number from 0 to 100"), and the clause says where its
            // operand went.
            match done.refusal.as_mut() {
                None => {
                    let not_lists: Vec<Diagnostic> =
                        done.not_lists.iter().map(NotAList::warning).collect();
                    done.diagnostics.extend(not_lists);
                }
                Some(refusal) => {
                    if let Some(slip) = done.not_lists.iter().find_map(NotAList::slip) {
                        refusal.message.push_str("; ");
                        refusal.message.push_str(&slip);
                    }
                }
            }
            // the verdict of the field reads: a name no record read
            // under it has, one warning each, after the answers; a
            // run that refused has its error to tell
            let fields = std::mem::take(&mut done.fields);
            if done.refusal.is_none() {
                let unknown: Vec<Diagnostic> = fields
                    .iter()
                    .filter(|f| !f.found)
                    .map(FieldRead::warning)
                    .collect();
                done.diagnostics.extend(unknown);
            }
            // the verdict of the property reads on sources that
            // declare nothing: a name no node read under it has, one
            // warning each; a run that refused has its error to tell
            let properties = std::mem::take(&mut done.properties);
            if done.refusal.is_none() {
                let unknown: Vec<Diagnostic> = properties
                    .iter()
                    .filter(|p| p.missed > 0 && !p.found)
                    .map(PropertyRead::warning)
                    .collect();
                done.diagnostics.extend(unknown);
            }
            // the names read under the triple colon that are no
            // descriptor of the value they were read on, one warning
            // each; a run that refused has its error to tell
            let descriptors = std::mem::take(&mut done.descriptors);
            if done.refusal.is_none() {
                let unknown: Vec<Diagnostic> =
                    descriptors.iter().map(DescriptorRead::warning).collect();
                done.diagnostics.extend(unknown);
            }
            FINISHED.with(|f| *f.borrow_mut() = done);
        }
    }
}

fn with_ambient<R>(f: impl FnOnce(&mut Ambient) -> R) -> R {
    AMBIENTS.with(|s| {
        let mut s = s.borrow_mut();
        match s.last_mut() {
            Some(top) => f(top),
            None => FINISHED.with(|fin| f(&mut fin.borrow_mut())),
        }
    })
}

/// Read the current ambient.
pub(crate) fn ambient<R>(f: impl FnOnce(&Ambient) -> R) -> R {
    with_ambient(|a| f(a))
}

/// Record a refusal from inside an evaluation — the engine's own
/// bounds and an adapter's failed fetch alike (a fetch that fails
/// mid-query must surface as an error, never as an empty answer):
/// the entry points turn the first one into [`QuarbError::refused`]
/// and treat the result as void. Outside an evaluation it is
/// cleared by the next one.
pub fn record_refusal(msg: String) {
    record_refusal_coded(crate::diagnostic::REFUSED, "query", msg);
}

/// [`record_refusal`] under the code of the rule that declines the
/// query (`QUANTIFIER_BOUND`, `FRONTIER_BOUND`) and the site that
/// raised it (`round 17`). The first refusal of a run is the one
/// reported.
pub fn record_refusal_coded(code: &str, site: impl Into<String>, msg: String) {
    with_ambient(|a| {
        if a.refusal.is_none() {
            a.refusal = Some(Diagnostic::error(code, site, msg));
        }
    });
}

/// Push the omission warning once, unless the run refused as OMITTED.
fn omitted_warning(a: &mut Ambient) {
    let refused = a
        .refusal
        .as_ref()
        .is_some_and(|r| r.code == crate::diagnostic::OMITTED);
    let warned = a.diagnostics.iter().any(|d| {
        d.code == crate::diagnostic::OMITTED && d.severity == crate::diagnostic::Severity::Warning
    });
    if !refused && !warned {
        a.diagnostics.push(Diagnostic::warning(
            crate::diagnostic::OMITTED,
            "source",
            crate::diagnostic::OMITTED_TEXT,
        ));
    }
}
/// A withheld property was read (spec: omitted data): the run warns
/// once at its end; inside a key evaluation it refuses now.
pub fn record_omitted() {
    with_ambient(|a| a.omitted = true);
    if with_ambient(|a| a.keying) > 0 {
        refuse_omitted();
    }
}
/// The source dropped whole nodes for the caller (spec: omitted
/// data): the warning, once, after the run.
pub fn record_omitted_nodes() {
    with_ambient(|a| {
        a.omitted = true;
        omitted_warning(a);
    });
}
/// Run `f` as a key evaluation: a predicate, a sort key, a group or
/// top key, where a withheld read refuses rather than reads absent.
pub fn with_keying<R>(f: impl FnOnce() -> R) -> R {
    with_ambient(|a| a.keying += 1);
    let out = f();
    with_ambient(|a| a.keying = a.keying.saturating_sub(1));
    out
}
/// Run `f` as a flag predicate: a predicate that is a property
/// alone asks whether it is there, so a declared surface that lacks
/// the name is not told of at once. The warning is kept, and raised
/// when the run ends only if nothing the test asked has the name
/// (ruling 2026-11-11): `//*[::name]` over a database tells the
/// tables that have the column from those that lack it in silence,
/// and `/employees/*[::manger_id]` is still a misspelling.
pub(crate) fn with_presence<R>(f: impl FnOnce() -> R) -> R {
    with_ambient(|a| a.presence += 1);
    let out = f();
    with_ambient(|a| a.presence = a.presence.saturating_sub(1));
    out
}
/// Run `f` as a read whose absence the query answers for itself
/// (ruling 2026-11-25): the left of `a ?? b`, the hole of
/// `${a:-b}`. On a source that declares nothing a node that lacks
/// a property read there is no evidence of a slip, an optional key
/// being one that every node read may lack: `::mentor ?? "none"`
/// over members none of whom has a mentor is quiet (it warned, and
/// under `--fail-on-warning` had no quiet spelling). A declared
/// surface still tells of a name it lacks, and a flag predicate,
/// `[::name]`, is evidence as any other read is.
pub(crate) fn with_default<R>(f: impl FnOnce() -> R) -> R {
    with_ambient(|a| a.defaulted += 1);
    let out = f();
    with_ambient(|a| a.defaulted = a.defaulted.saturating_sub(1));
    out
}
/// Whether the run stands in a read the query gives a default for.
pub(crate) fn under_default() -> bool {
    with_ambient(|a| a.defaulted > 0)
}
/// A reduction left regulae behind: its threads held them under
/// `names` and did not share them (a name with one value on every
/// thread goes on, spec: the aggregation pipe), so the one thread
/// after it does not hold them. Kept for the reason a read of one
/// gives ([`regula_unshared`]); bounded, a run names few regulae.
pub(crate) fn regulae_unshared(names: impl Iterator<Item = String>) {
    with_ambient(|a| {
        for n in names {
            if a.unshared.len() >= 64 {
                break;
            }
            if !a.unshared.contains(&n) {
                a.unshared.push(n);
            }
        }
    });
}
/// Whether a reduction of this run left a regula under `name` behind.
pub(crate) fn regula_unshared(name: &str) -> bool {
    with_ambient(|a| a.unshared.iter().any(|n| n == name))
}
/// Whether the run stands in a flag predicate.
pub(crate) fn in_presence() -> bool {
    with_ambient(|a| a.presence > 0)
}
/// Whether a flag predicate already put `name` to the declared
/// surface of `container`.
pub(crate) fn presence_asked(container: u64, name: &str) -> bool {
    with_ambient(|a| {
        a.tested
            .iter()
            .any(|t| t.name == name && t.asked.contains(&container))
    })
}
/// A flag predicate put `name` to the declared surface of
/// `container`: it has the property, or the warning that it lacks
/// it is kept for the verdict.
pub(crate) fn presence_ask(container: u64, name: &str, lacking: Option<Diagnostic>) {
    with_ambient(|a| {
        let t = a.tested(name);
        t.asked.push(container);
        match lacking {
            Some(d) => t.lacking.push(d),
            None => t.found = true,
        }
    });
}
/// A flag predicate read `name` on a node: something has it.
pub(crate) fn presence_found(name: &str) {
    with_ambient(|a| {
        // the common case first: the name already found
        match a.tested.iter_mut().find(|t| t.name == name) {
            Some(t) => t.found = true,
            None => a.tested(name).found = true,
        }
    });
}
/// A node read under `name` has the property: whatever lacks it in
/// this run, the name is no mistake ([`PropertyRead`]).
pub(crate) fn property_found(name: &str) {
    with_ambient(|a| {
        // the common case first: the name already found, which
        // has nothing left to do (it made a new set of the nodes
        // seen and dropped the old one on every read that found a
        // value: the release candidate's timings, 2026-11-30)
        match a.properties.iter_mut().find(|p| p.name == name) {
            Some(p) if p.found => {}
            Some(p) => {
                p.found = true;
                p.seen = Default::default();
            }
            None => a.properties.push(PropertyRead {
                name: name.to_string(),
                found: true,
                ..PropertyRead::default()
            }),
        }
    });
}
/// Whether the run has yet to meet a node that has `name`: asked
/// where a node of a source that declares nothing reads it absent,
/// before the node is looked at more closely.
pub(crate) fn property_undecided(name: &str) -> bool {
    with_ambient(|a| !a.properties.iter().any(|p| p.name == name && p.found))
}
/// The node `node` of a source that declares nothing lacks `name`
/// ([`PropertyRead`]): counted the first time it is read so, and
/// not again. Whether the warning still wants the names this node
/// does have: the first few nodes give theirs ([`property_sample`];
/// asked apart, since listing them is the adapter's and may raise a
/// diagnostic of its own).
pub(crate) fn property_missed(name: &str, node: u64) -> bool {
    with_ambient(|a| {
        let i = match a.properties.iter().position(|p| p.name == name) {
            Some(i) => i,
            None => {
                a.properties.push(PropertyRead {
                    name: name.to_string(),
                    ..PropertyRead::default()
                });
                a.properties.len() - 1
            }
        };
        let p = &mut a.properties[i];
        if p.found || !p.seen.insert(node) {
            return false;
        }
        p.missed += 1;
        let wanted = p.sampled < PropertyRead::SAMPLED;
        if wanted {
            p.sampled += 1;
        }
        wanted
    })
}
/// What the source of a node that lacks `name` says of the name,
/// where its kind had the property in an earlier release: the
/// warning's close, the first such sentence kept.
pub(crate) fn property_moved(name: &str, sentence: String) {
    with_ambient(|a| {
        if let Some(p) = a.properties.iter_mut().find(|p| p.name == name) {
            p.moved.get_or_insert(sentence);
        }
    });
}
/// The properties of a node that lacks `name`, for the warning.
pub(crate) fn property_sample(name: &str, there: Vec<String>) {
    with_ambient(|a| {
        let Some(p) = a.properties.iter_mut().find(|p| p.name == name) else {
            return;
        };
        for k in there {
            if p.there.len() >= PropertyRead::HELD {
                break;
            }
            if !p.there.contains(&k) {
                p.there.push(k);
            }
        }
    });
}
/// Tally a triple-colon read of `name` on a value of `kind` ("a
/// record", "a table", "a list of records") that has no such
/// descriptor: the answer is null, and the run tells of the name once
/// when it ends ([`DescriptorRead`]). Quiet where the query answers
/// for the absence itself, `:::size ?? 0`, as a property read under
/// a default is.
pub(crate) fn descriptor_missed(name: &str, kind: &'static str) {
    if under_default() {
        return;
    }
    with_ambient(|a| {
        let i = match a.descriptors.iter().position(|d| d.name == name) {
            Some(i) => i,
            None => {
                a.descriptors.push(DescriptorRead {
                    name: name.to_string(),
                    ..DescriptorRead::default()
                });
                a.descriptors.len() - 1
            }
        };
        let d = &mut a.descriptors[i];
        if !d.on.contains(&kind) {
            d.on.push(kind);
        }
    });
}
/// The field of `record` under `name`, for a read the query wrote
/// (`:name` on a record, `$.r:name`, `r["name"]`): the answer is the
/// field or nothing, as ever, and the read is tallied. A name that no
/// record read under it has is a warning when the run ends, naming
/// the fields the records have (UNKNOWN_FIELD, ruling 2026-11-11: a
/// record's missing field is null, and no longer in silence); where
/// one record has it the others' nulls are the data's.
pub(crate) fn read_field<'a>(
    record: &'a crate::value::Record,
    name: &str,
) -> Option<&'a crate::value::Value> {
    let read = record.get(name);
    field_read(record, name, read.is_some());
    read
}
/// Tally one read of `name` on `record` for the run's verdict
/// ([`read_field`]): `found` is whether the record has the field (a
/// label lookup finds a key as a value, `r[[k]]`).
pub(crate) fn field_read(record: &crate::value::Record, name: &str, found: bool) {
    with_ambient(|a| {
        let i = match a.fields.iter().position(|f| f.name == name) {
            Some(i) => i,
            None => {
                a.fields.push(FieldRead {
                    name: name.to_string(),
                    ..FieldRead::default()
                });
                a.fields.len() - 1
            }
        };
        let f = &mut a.fields[i];
        if found {
            f.found = true;
        } else if !f.found && f.sampled < FieldRead::SAMPLED {
            f.sampled += 1;
            for (k, _) in record {
                if f.there.len() >= FieldRead::HELD {
                    break;
                }
                if !f.there.iter().any(|t| t == k) {
                    f.there.push(k.clone());
                }
            }
        }
    });
}
/// The refusal a key over omitted values raises.
pub fn refuse_omitted() {
    record_refusal_coded(
        crate::diagnostic::OMITTED,
        "source",
        crate::diagnostic::OMITTED_TEXT.to_string(),
    );
}
/// Raise a warning or an info beside the answer (spec:
/// Diagnostics): kept in raising order and handed back with the
/// run's outcome. An error goes through [`record_refusal_coded`].
pub fn record_diagnostic(d: Diagnostic) {
    with_ambient(|a| a.diagnostics.push(d));
}

/// Mark the run of commands started next as standing on a cell of a
/// structure (`map`'s body on a cell of a table, an item of a list,
/// a field of a record) or, with `false`, on a lone value (its body
/// on a scalar topic).
pub(crate) fn mark_cells(cells: bool) {
    with_ambient(|a| a.cells_next = cells);
}

/// A nested pipeline's own ground: its commands stand on a cell
/// where `map` marked the run ([`mark_cells`]), on lone values
/// otherwise, whatever the enclosing run stands on, until the guard
/// drops. So the mark reaches the commands of `map`'s body and no
/// further: a path piped inside the body
/// (`map((^/books/* | ::title | sqrt @| first))`) runs its commands
/// on threads, each a lone value.
pub(crate) struct CellsGround(bool);

pub(crate) fn cells_ground() -> CellsGround {
    CellsGround(with_ambient(|a| {
        let here = std::mem::take(&mut a.cells_next);
        std::mem::replace(&mut a.cells, here)
    }))
}

impl Drop for CellsGround {
    fn drop(&mut self) {
        let before = self.0;
        with_ambient(|a| a.cells = before);
    }
}

/// Whether the value in front of a command is a cell
/// ([`cells_ground`]).
pub(crate) fn in_cells() -> bool {
    with_ambient(|a| a.cells)
}

/// A lone value the numeric command `command` could not take: the
/// answer is null, and the run warns once for the command when it
/// ends, counting them and showing the first.
/// A bytes value met where `command` takes a text (spec: Bytes,
/// NOT_TEXT): the answer is null, or the value is left out of what
/// a reducer assembles (`left_out`), and the run warns once for the
/// command when it ends, counting them and naming the remedy,
/// `decode`. `piped` is the command as it stands after the decoding
/// in the remedy (`upper`), empty where nothing is piped (`++`).
pub(crate) fn record_no_text(command: &str, piped: &str, left_out: bool, bytes: &crate::Value) {
    with_ambient(|a| {
        match a
            .no_text
            .iter_mut()
            .find(|n| n.command == command && n.left_out == left_out)
        {
            Some(n) => n.count += 1,
            None => a.no_text.push(NoText {
                command: command.to_string(),
                remedy: if piped.is_empty() {
                    "| decode(utf-8)".to_string()
                } else {
                    format!("| decode(utf-8) | {piped}")
                },
                left_out,
                count: 1,
                first: bytes.to_string(),
            }),
        }
    });
}

pub(crate) fn record_untaken(command: &str, takes: &'static str, first: impl FnOnce() -> String) {
    record_not_taken(command, takes, false, false, first);
}

/// A value the reducer `command` left out as no number: the answer
/// is of the rest, and the run warns once for the command when it
/// ends, counting them and showing the first.
pub(crate) fn record_left_out(command: &str, takes: &'static str, first: impl FnOnce() -> String) {
    record_not_taken(command, takes, false, true, first);
}

/// A number the numeric command `command` takes the kind of and not
/// the value (a negative under `factorial`): the answer is null,
/// and the run warns once for the command, in the words of a value
/// outside what it takes, counting them and showing the first.
pub(crate) fn record_outside(command: &str, takes: &'static str, first: impl FnOnce() -> String) {
    record_not_taken(command, takes, true, false, first);
}

fn record_not_taken(
    command: &str,
    takes: &'static str,
    outside: bool,
    left_out: bool,
    first: impl FnOnce() -> String,
) {
    with_ambient(|a| {
        match a
            .untaken
            .iter_mut()
            .find(|u| u.command == command && u.outside == outside && u.left_out == left_out)
        {
            Some(u) => u.count += 1,
            None => a.untaken.push(Untaken {
                command: command.to_string(),
                takes,
                outside,
                left_out,
                count: 1,
                first: first(),
            }),
        }
    });
}

/// Pairs the comparison written `spelling` met that the rule of
/// dimensions decided (UNLIKE_DIMENSIONS): the answer is what it
/// was, and the run warns once for the spelling when it ends,
/// counting them and showing the first.
/// Whether the comparison at `site` has its line already: its first
/// pair is in hand, and the pairs after it are only counted.
pub(crate) fn unlike_told_at(site: usize) -> bool {
    site != 0 && with_ambient(|a| a.unlike_at.contains_key(&site))
}

/// [`record_unlike`] for the comparison at `site`: the line is
/// written once, and every later telling adds its count. (The
/// comparison was printed back and looked up by its text for every
/// pair, and the pair's two values with it: a column of 300k pairs
/// told took half as long again as one that told nothing.)
pub(crate) fn record_unlike_at(
    site: usize,
    written: impl FnOnce() -> String,
    count: usize,
    first: Option<[String; 4]>,
) {
    let known = with_ambient(|a| match a.unlike_at.get(&site) {
        Some(&at) if site != 0 => {
            a.unlike[at].count += count;
            true
        }
        _ => false,
    });
    if known {
        return;
    }
    let Some(first) = first else {
        return;
    };
    let written = written();
    record_unlike(&written, count, first);
    if site != 0 {
        with_ambient(|a| {
            if let Some(at) = a
                .unlike
                .iter()
                .position(|u| !u.keys && !u.carried && u.spelling == written)
            {
                a.unlike_at.insert(site, at);
            }
        });
    }
}

pub(crate) fn record_unlike(spelling: &str, count: usize, first: [String; 4]) {
    with_ambient(|a| {
        match a
            .unlike
            .iter_mut()
            .find(|u| !u.keys && !u.carried && u.spelling == spelling)
        {
            Some(u) => u.count += count,
            None => a.unlike.push(UnlikeDimensions {
                spelling: spelling.to_string(),
                keys: false,
                carried: false,
                count,
                first,
            }),
        }
    });
}

/// Cells that one scalar's operation over a structure left as they
/// were for their dimension (UNLIKE_DIMENSIONS; the user's ruling of
/// 2026-11-29: "Just make sure that warnings are issued whenever
/// there is such a carry-over"): the answer holds them unchanged, and
/// the run warns once for the operation as written.
pub(crate) fn record_carried(spelling: &str, count: usize, first: [String; 4]) {
    with_ambient(|a| {
        match a
            .unlike
            .iter_mut()
            .find(|u| u.carried && u.spelling == spelling)
        {
            Some(u) => u.count += count,
            None => a.unlike.push(UnlikeDimensions {
                spelling: spelling.to_string(),
                keys: false,
                carried: true,
                count,
                first,
            }),
        }
    });
}

/// Keys of the `correlate` command written `command` that matched
/// nothing because no label is of their dimension
/// (UNLIKE_DIMENSIONS): the answer is what it was, and the run warns
/// once for the command when it ends, counting them and showing the
/// first beside a label.
pub(crate) fn record_unlike_keys(command: &str, count: usize, first: [String; 4]) {
    with_ambient(|a| {
        match a
            .unlike
            .iter_mut()
            .find(|u| u.keys && u.spelling == command)
        {
            Some(u) => u.count += count,
            None => a.unlike.push(UnlikeDimensions {
                spelling: command.to_string(),
                keys: true,
                carried: false,
                count,
                first,
            }),
        }
    });
}

/// Two texts the sum written `spelling` stood between where a
/// joining may have been meant (TEXTS_ADDED): the run warns once for
/// the spelling when it ends, counting them and showing the first.
pub(crate) fn record_texts_added(
    spelling: impl FnOnce() -> String,
    first: impl FnOnce() -> (String, String),
) {
    with_ambient(|a| {
        let spelling = spelling();
        match a.texts_added.iter_mut().find(|t| t.spelling == spelling) {
            Some(t) => t.count += 1,
            None => a.texts_added.push(TextsAdded {
                spelling,
                count: 1,
                first: first(),
            }),
        }
    });
}

/// Texts that write numbers the command written `command` compared
/// as texts (NUMBERS_AS_TEXT): `count` of them, the first pair shown.
/// The run warns once for the command when it ends.
///
/// `compared` is set for a COMPARISON, which tells of pairs: the read
/// on its left as written, where it is one.
///
/// (Below: the count of the pairs a comparison at `site` read to no
/// purpose in this run, and the two notes that keep it.)
///
/// `None` once the comparison has met a trap: it reads every pair
/// from then on and keeps no count of the others.
/// Whether this is the run's first look at `site`, a place of the
/// query by its address: a telling made once for a place asks
/// before it builds its words, so a row costs it one lookup.
pub(crate) fn first_look(site: usize) -> bool {
    with_ambient(|a| a.looked_at.insert(site))
}

pub(crate) fn fruitless_looks(site: usize) -> Option<u32> {
    with_ambient(|a| match a.fruitless.get(&site) {
        Some(&u32::MAX) => None,
        Some(&n) => Some(n),
        None => Some(0),
    })
}

/// How many unit texts the tally remembers the reading of.
const WRITTEN_MEMO: usize = 8192;

/// What a text of a known shape writes ([`crate::value::written_as`]),
/// remembered for a unit text or a span: the tally of a comparison
/// reads the same few spellings on row after row.
pub(crate) fn written_remembered(
    s: &str,
    shape: crate::value::Shape,
) -> Option<(f64, crate::value::Written)> {
    use std::hash::{Hash, Hasher};
    if matches!(shape, crate::value::Shape::Number | crate::value::Shape::No) {
        return crate::value::written_as(s, shape);
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    let key = hasher.finish();
    if let Some(known) = with_ambient(|a| a.written.get(&key).cloned()) {
        return known;
    }
    let read = crate::value::written_as(s, shape);
    with_ambient(|a| {
        if a.written.len() < WRITTEN_MEMO {
            a.written.insert(key, read.clone());
        }
    });
    read
}

/// The pairs one comparison at `site` judged as texts
/// ([`record_as_texts`]), found by its place where it has told
/// before: the comparison is spelled out once, for its first pair,
/// and not on every row after it.
pub(crate) fn record_texts_compared(
    site: usize,
    written: impl FnOnce() -> String,
    ordered: bool,
    count: usize,
    first: (String, String),
    wrote: crate::value::Wrote,
    read: impl FnOnce() -> Option<String>,
) {
    let known = with_ambient(|a| match a.texts_at.get(&site) {
        Some(&at) if site != 0 => {
            let t = &mut a.as_texts[at];
            t.count += count;
            t.wrote = t.wrote.and(wrote);
            true
        }
        _ => false,
    });
    if known {
        return;
    }
    let written = written();
    record_as_texts(&written, ordered, count, first, wrote, Some(read()));
    if site != 0 {
        with_ambient(|a| {
            if let Some(at) = a.as_texts.iter().position(|t| t.command == written) {
                a.texts_at.insert(site, at);
            }
        });
    }
}

/// A pair read at `site` held no trap.
pub(crate) fn looked_fruitlessly(site: usize) {
    with_ambient(|a| {
        let n = a.fruitless.entry(site).or_insert(0);
        if *n != u32::MAX {
            *n += 1;
        }
    });
}

/// A pair read at `site` was the trap: every pair is read from here
/// on, so that the count told is the count.
pub(crate) fn looked_fruitfully(site: usize) {
    with_ambient(|a| {
        a.fruitless.insert(site, u32::MAX);
    });
}

/// The values that write numbers one command ordered or told apart
/// as texts, or the pairs one comparison did (NUMBERS_AS_TEXT).
pub(crate) fn record_as_texts(
    command: &str,
    ordered: bool,
    count: usize,
    first: (String, String),
    wrote: crate::value::Wrote,
    compared: Option<Option<String>>,
) {
    with_ambient(
        |a| match a.as_texts.iter_mut().find(|t| t.command == command) {
            Some(t) => {
                t.count += count;
                t.wrote = t.wrote.and(wrote);
            }
            None => a.as_texts.push(AsTexts {
                command: command.to_string(),
                ordered,
                count,
                first,
                wrote,
                compared,
            }),
        },
    );
}

/// A value that did not read under the type `word` on the read (or
/// the model's property) written `spelling` (NOT_OF_TYPE): the
/// answer is null, and the run warns once for the spelling when it
/// ends, counting them and showing the first.
pub fn record_uncast(spelling: &str, word: &str, first: impl FnOnce() -> String) {
    with_ambient(
        |a| match a.uncast.iter_mut().find(|u| u.spelling == spelling) {
            Some(u) => u.count += 1,
            None => a.uncast.push(Uncast {
                spelling: spelling.to_string(),
                word: word.to_string(),
                count: 1,
                first: first(),
            }),
        },
    );
}

/// A text that is not written in the notation `notation`, asked of
/// it by the step or the command written `spelling`
/// (NOT_IN_NOTATION): the step matches nothing there and the command
/// answers null, and the run warns once for the spelling when it
/// ends, counting such texts and showing the first. A step names
/// the leaf, `at`, so that one leaf is counted once.
pub(crate) fn record_not_in_notation(spelling: &str, notation: &str, at: Option<u64>, text: &str) {
    with_ambient(|a| {
        match a
            .not_in_notation
            .iter_mut()
            .find(|u| u.spelling == spelling)
        {
            Some(u) => {
                if at.is_none_or(|n| u.seen.insert(n)) {
                    u.count += 1;
                }
            }
            None => a.not_in_notation.push(NotInNotation {
                spelling: spelling.to_string(),
                notation: notation.to_string(),
                step: at.is_some(),
                seen: at.into_iter().collect(),
                count: 1,
                first: text_shown(text),
            }),
        }
    });
}

/// A value that is no quantity under the unit trait on a held value
/// written `spelling` (NOT_A_QUANTITY): the answer is null, and the
/// run warns once for the spelling when it ends, counting them,
/// showing the first and naming the `remedy`.
pub(crate) fn record_unconverted(
    spelling: &str,
    unit: &str,
    remedy: impl FnOnce() -> Option<String>,
    first: impl FnOnce() -> String,
) {
    with_ambient(
        |a| match a.unconverted.iter_mut().find(|u| u.spelling == spelling) {
            Some(u) => u.count += 1,
            None => a.unconverted.push(Unconverted {
                spelling: spelling.to_string(),
                unit: unit.to_string(),
                remedy: remedy(),
                count: 1,
                first: first(),
            }),
        },
    );
}

/// A thread standing on a node with nothing projected that the command
/// `command` read a value from: it answered `answer`, and the run warns
/// once for the command, counting such threads and naming the first.
pub(crate) fn record_unprojected(
    key: &str,
    pipe: &'static str,
    answer: Unread,
    command: impl FnOnce() -> String,
    first: impl FnOnce() -> String,
) {
    record_unprojected_with(key, pipe, answer, command, first, || None);
}

/// [`record_unprojected`] with the remedy of a call whose first
/// written operand is an expression (`piped`, the piped read in
/// words), which the warning puts before the general one.
pub(crate) fn record_unprojected_with(
    key: &str,
    pipe: &'static str,
    answer: Unread,
    command: impl FnOnce() -> String,
    first: impl FnOnce() -> String,
    piped: impl FnOnce() -> Option<String>,
) {
    with_ambient(|a| {
        match a
            .unprojected
            .iter_mut()
            .find(|u| u.key == key && u.pipe == pipe)
        {
            Some(u) => u.count += 1,
            None => a.unprojected.push(Unprojected {
                key: key.to_string(),
                command: command(),
                pipe,
                answer,
                count: 1,
                first: first(),
                piped: piped(),
            }),
        }
    });
}

/// The warning [`record_unprojected`] holds for `key`, told by the
/// call as written where it was recorded with the call's operands
/// already read: `written` answers the call's text and the piped
/// read's words. Nothing where no such warning is recorded, or the
/// one recorded has its piped read.
pub(crate) fn amend_unprojected(
    key: &str,
    pipe: &'static str,
    written: impl FnOnce() -> (String, String),
) {
    with_ambient(|a| {
        if let Some(u) = a
            .unprojected
            .iter_mut()
            .find(|u| u.key == key && u.pipe == pipe && u.piped.is_none())
        {
            let (command, piped) = written();
            u.command = command;
            u.piped = Some(piped);
        }
    });
}

/// Whether `name` was already put to the declared surface of
/// `container` this run (`label` tells a label from a property). A
/// lookup and no more: every null read of a property passes here,
/// on any source, and one that declares nothing is never recorded.
pub(crate) fn surface_asked(container: u64, name: &str, label: bool) -> bool {
    with_ambient(|a| {
        a.surfaced
            .get(&container)
            .is_some_and(|seen| seen.iter().any(|(n, l)| n == name && *l == label))
    })
}

/// Record that `name` was put to the declared surface of
/// `container`: such a source is asked once per name, its containers
/// being few.
pub(crate) fn surface_ask(container: u64, name: &str, label: bool) {
    with_ambient(|a| {
        a.surfaced
            .entry(container)
            .or_default()
            .push((name.to_string(), label));
    });
}

/// A link step walked an edge under the label it names: the step
/// by its place and its way. One comparison where the step is taken
/// from node after node.
pub(crate) fn label_hit(step: usize, way: u8) {
    with_ambient(|a| {
        if a.last_label_hit != (step, way) {
            a.last_label_hit = (step, way);
            a.label_hits.insert((step, way));
        }
    });
}

/// Whether `step` already asked `container` which way its label
/// goes; and the record that it did.
pub(crate) fn label_way_asked(container: u64, step: usize, way: u8) -> bool {
    with_ambient(|a| a.label_ways_asked.contains(&(container, step, way)))
}

pub(crate) fn label_way_ask(container: u64, step: usize, way: u8) {
    with_ambient(|a| {
        a.label_ways_asked.insert((container, step, way));
    });
}

/// A label a container bears only the other way than `step` asked:
/// kept for the run's end ([`Ambient::label_other_way`]).
pub(crate) fn label_other_way(step: usize, way: u8, line: Diagnostic) {
    with_ambient(|a| {
        if !a
            .label_other_way
            .iter()
            .any(|(k, d)| *k == (step, way) && d.message == line.message)
        {
            a.label_other_way.push(((step, way), line));
        }
    });
}

/// Raise a warning beside the answer from an adapter, once per run
/// for one text: what a read could not answer the way it was asked,
/// where the run goes on (a refusal ends it: [`record_refusal`]).
pub fn record_warning(code: &str, site: &str, message: String) {
    record_warning_once(code, site, message);
}

/// Raise an info beside the answer from an adapter, once per run for
/// one text: what a read cost and how it could cost less, where the
/// answer is what was asked for (a warning is for an answer that is
/// not: [`record_warning`]).
pub fn record_info(code: &str, site: &str, message: String) {
    record_info_once(code, site, message);
}

/// Raise a warning beside the answer, once per run for one text.
pub(crate) fn record_warning_once(code: &str, site: &str, message: String) {
    with_ambient(|a| {
        if !a
            .diagnostics
            .iter()
            .any(|d| d.code == code && d.message == message)
        {
            a.diagnostics.push(Diagnostic::warning(code, site, message));
        }
    });
}

/// Raise an info beside the answer, once per run for one text: a
/// command that runs on every thread tells what it did once.
pub(crate) fn record_info_once(code: &str, site: &str, message: String) {
    with_ambient(|a| {
        if !a
            .diagnostics
            .iter()
            .any(|d| d.code == code && d.message == message)
        {
            a.diagnostics.push(Diagnostic::info(code, site, message));
        }
    });
}

/// Drop the diagnostics raised so far in the run that `drop` names:
/// a warning on dirt a later command cleaned (`| # | clean`) is no
/// longer a warning the answer should carry.
pub fn retract_diagnostics(drop: impl Fn(&Diagnostic) -> bool) {
    with_ambient(|a| a.diagnostics.retain(|d| !drop(d)));
}

/// Raise a debug diagnostic when the run asks for them
/// (`RunOptions::debug`); the message is built only then. Behind
/// the `debug-diagnostics` feature: a build without it raises none,
/// whatever the level.
#[cfg(feature = "debug-diagnostics")]
pub fn record_debug(code: &str, site: impl Into<String>, message: impl FnOnce() -> String) {
    if crate::pipeline::run_option(|o| o.debug) {
        record_diagnostic(Diagnostic::new(
            crate::diagnostic::Severity::Debug,
            code,
            site,
            message(),
        ));
    }
}

/// The debug diagnostics are not built in (the `debug-diagnostics`
/// feature is off): nothing is raised.
#[cfg(not(feature = "debug-diagnostics"))]
pub fn record_debug(_code: &str, _site: impl Into<String>, _message: impl FnOnce() -> String) {}

/// The digits of a closing `@| pretty` a tool draws, read where the
/// command ran: an option written as an expression has its value
/// only there.
pub(crate) fn note_closing_precision(digits: usize) {
    with_ambient(|a| a.closing_precision = Some(digits));
}

/// Take what [`note_closing_precision`] left in the last run.
pub(crate) fn take_closing_precision() -> Option<usize> {
    FINISHED.with(|f| f.borrow_mut().closing_precision.take())
}

/// The columns of the one table a closing `@| csv` or `@| pretty`
/// read, for the tool that draws it: the rows it hands back are the
/// table's, and a table with no rows has its header nowhere else.
pub(crate) fn note_closing_columns(columns: Vec<String>) {
    with_ambient(|a| a.closing_columns = Some(columns));
}

/// Take what [`note_closing_columns`] left in the last run.
pub(crate) fn take_closing_columns() -> Option<Vec<String>> {
    FINISHED.with(|f| f.borrow_mut().closing_columns.take())
}

/// Run `f`, a walk beside the run that has just ended (the probe
/// of a note about it), and keep the ended run's record as it was:
/// what `f` raises, warns of or refuses is its own and is dropped.
pub(crate) fn beside_the_finished_run<R>(f: impl FnOnce() -> R) -> R {
    let kept = FINISHED.with(|fin| std::mem::take(&mut *fin.borrow_mut()));
    let result = f();
    FINISHED.with(|fin| *fin.borrow_mut() = kept);
    result
}

/// Take the warnings and infos the last run raised.
pub fn take_diagnostics() -> Vec<Diagnostic> {
    FINISHED.with(|f| std::mem::take(&mut f.borrow_mut().diagnostics))
}

/// Take the refusal recorded during the last run as the diagnostic
/// it is: code, site and message.
pub fn take_refusal_diagnostic() -> Option<Diagnostic> {
    FINISHED.with(|f| f.borrow_mut().refusal.take())
}

/// A read made inside an evaluation: its value, or, where the read
/// failed, a refusal recorded under `what` and the type's default,
/// so a failed read never answers as an empty one. The default is
/// no answer of the source's: a caller that keeps what it is handed
/// (a cache, a node it makes) asks [`fetched_opt`] and returns
/// before it keeps.
///
/// In an evaluation that already stands refused the read is not
/// made: the answer is void whatever it would read, and a caller
/// that keeps no failed read would make it again for every node
/// that asks. (`read` was a result already in hand. A listing that
/// kept failing was fetched whole again for every reference that
/// looked for a node in it: 10,000 references into a kind of k
/// pages were 10,000 × k requests, in a run whose answer was void.
/// The cloud review of 2026-12-18.)
pub fn fetched<T: Default, E: std::fmt::Display>(
    read: impl FnOnce() -> Result<T, E>,
    what: impl FnOnce() -> String,
) -> T {
    fetched_opt(read, what).unwrap_or_default()
}

/// [`fetched`] for a read answered as an `Option`: `None` after
/// the refusal is recorded, and `None` with no read made in an
/// evaluation that stands refused. A caller that keeps what it is
/// handed returns on `None` before it keeps.
pub fn fetched_opt<T, E: std::fmt::Display>(
    read: impl FnOnce() -> Result<T, E>,
    what: impl FnOnce() -> String,
) -> Option<T> {
    if refused_under_way() {
        return None;
    }
    match read() {
        Ok(v) => Some(v),
        Err(e) => {
            record_refusal(format!("{}: {e}", what()));
            None
        }
    }
}

/// Whether the evaluation under way stands refused. Outside an
/// evaluation none is under way: a refusal that waits in the
/// finished slot is the last run's, and a read a host asks for
/// between two runs is made.
fn refused_under_way() -> bool {
    AMBIENTS.with(|s| s.borrow().last().is_some_and(|a| a.refusal.is_some()))
}

/// Whether a refusal stands recorded in this evaluation: a walk
/// that meets one mid-expansion (a cycle under the acyclic promise,
/// a negative weight under a budget) ends with nothing rather than
/// walking on with the paths it has left.
pub(crate) fn refusal_pending() -> bool {
    with_ambient(|a| a.refusal.is_some())
}

/// Take the refusal recorded during the last [`eval`] /
/// [`eval_traced`], if any. The caller that observes it must treat
/// the accompanying result as void.
pub fn take_refusal() -> Option<String> {
    take_refusal_diagnostic().map(|d| d.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read is made until the evaluation stands refused, and none
    /// after: not the one that failed, and no other. Outside an
    /// evaluation a read is made whatever the last run left.
    #[test]
    fn no_read_is_made_in_an_evaluation_that_stands_refused() {
        let reads = std::cell::Cell::new(0);
        let failing = || -> std::result::Result<Vec<u8>, String> {
            reads.set(reads.get() + 1);
            Err("timed out".to_string())
        };
        let healthy = || -> std::result::Result<Vec<u8>, String> {
            reads.set(reads.get() + 1);
            Ok(vec![1])
        };
        let what = || "listing the kinds".to_string();
        {
            let _run = enter(Ambient::default());
            assert_eq!(fetched_opt(healthy, what), Some(vec![1]));
            assert_eq!(fetched_opt(failing, what), None);
            assert_eq!(reads.get(), 2);
            assert_eq!(fetched_opt(failing, what), None);
            assert_eq!(fetched_opt(healthy, what), None);
            assert_eq!(fetched(healthy, what), Vec::<u8>::new());
            assert_eq!(reads.get(), 2);
        }
        // (the refusal waits, untaken)
        assert_eq!(fetched_opt(healthy, what), Some(vec![1]));
        assert_eq!(reads.get(), 3);
        assert_eq!(
            take_refusal().as_deref(),
            Some("listing the kinds: timed out")
        );
    }

    #[test]
    fn a_wildcard_s_skipped_references_are_counted_in_the_sentence() {
        let passed = |count: usize, labels: &[&str]| WildPassed {
            step: 1,
            written: "<-*".to_string(),
            arrow: "<-",
            count,
            labels: labels.iter().map(|l| l.to_string()).collect(),
            container: "/flights".to_string(),
        };
        let one = passed(1, &["origin"]).warning();
        assert_eq!(one.code, crate::diagnostic::REFERENCES_SKIPPED);
        assert_eq!(
            one.message,
            "the wildcard '<-*' walked no edge: 1 reference from /flights is consumed by an edge \
             declaration, and the bare wildcard skips it; name the reference, '<-origin'"
        );
        assert_eq!(
            passed(7, &["dest", "origin", "via"]).warning().message,
            "the wildcard '<-*' walked no edge: 7 references from /flights are consumed by an \
             edge declaration, and the bare wildcard skips them; name the reference, '<-dest', \
             '<-origin' or '<-via'"
        );
    }
}
