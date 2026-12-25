//! A run's options as the tool sets them, and the graph's state for
//! one run: the declared references' targets, the memo of scopes
//! and links, the children cache. The pipeline keeps its own run
//! state below; entering a run here enters the pipeline's too.
use super::*;
use crate::graph::plan::Budget;
use crate::pipeline::{RunGuard, RunOptions, begin_run};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// What a run is given: the pinned instant, the shell gate, the
/// quantifier and frontier bounds, reproducibility, the declared references'
/// targets, the collation, the sentence bonds, the budget, the plan
/// switch, the head's topic, the environments and the libraries.
#[derive(Clone, Default)]
pub struct Run {
    /// The session memory (`| ,name`, `$,name`, `%,`), the host's.
    pub session: Option<crate::pipeline::SessionMemory>,
    /// The host's names beside the session memory
    /// ([`crate::pipeline::HostNames`]): a notebook's variables,
    /// read as `$,name` where the memory holds none.
    pub host_names: Option<Rc<dyn crate::pipeline::HostNames>>,
    pub now: Option<(i64, u32)>,
    /// The seed of the run's random values (`qua --seed N`); `None`
    /// draws one from the invocation instant.
    pub seed: Option<u64>,
    pub allow_shell: bool,
    pub quantifier_bound: Option<usize>,
    pub frontier_bound: Option<usize>,
    /// Override the graph bound (spec: The graph library): the most
    /// cost units a library command computes over.
    pub graph_bound: Option<usize>,
    /// Raise the debug diagnostics (`--diagnostics=debug`).
    pub debug: bool,
    pub reproducible: bool,
    /// When the file of an apex mount was last modified
    /// ([`crate::source_modified`]), where the run's one source is a
    /// file and has no name: the source rung of the instant for its
    /// nodes, as a named mount supplies it for its own. The host
    /// that opened the source says it. Until 0.78 a file at the apex
    /// answered the moment of reading where the same file under a
    /// name answered its modification time.
    pub apex_modified: Option<(i64, u32)>,
    /// The name of the run's one source where it is mounted alone
    /// (the user's ruling of 2026-12-23: "Provenance must be
    /// agnostic to how a source was mounted. For apex mounts, it
    /// still needs to record the mount string, and I would use the
    /// same mount name for the provenance string"): the name the
    /// source would take beside others with none written, and for a
    /// source that has no such name the first seven digits of the
    /// SHA-256 of its mount string, `stdin` for standard input
    /// ([`crate::target::source_name`]). The host that opened the
    /// source says it. An entry made for a reader, the `:source` of
    /// a node, the provenance string and a layer's entry answer it
    /// where no layer named the node's source. `None` under named
    /// mounts, and from a host that says none: the source is then
    /// null and a string's path stands alone, as until 0.80.
    pub apex_source: Option<String>,
    /// The digests that an entry made for a reader bears
    /// ([`crate::EntryDigests`]): none by default.
    pub entry_digests: crate::EntryDigests,
    /// The bound of the origins a value keeps by name (`--origins`;
    /// spec: Provenance of a Value, the third layer): a number,
    /// `usize::MAX` for every origin, `None` for the default, eight.
    /// Past it a value keeps the count of its data points for each
    /// source.
    pub origins: Option<usize>,
    /// Whether the run tracks where its values were read (the user's
    /// ruling of 2026-12-05, D18: tracking only when asked). A host
    /// that will read provenance from the run's values says
    /// `Some(true)` before the run starts. `None` leaves it to the
    /// run's door and its query (`graph::track`): the traced door
    /// tracks, and the plain door tracks where the query itself
    /// needs origins.
    pub track: Option<bool>,
    /// Mounted-document roots by external-reference identifier
    /// (fragment-stripped), consulted when a property references
    /// another document (`::href-->`).
    pub ref_targets: HashMap<String, NodeId>,
    pub collation: Option<String>,
    pub bonds: Option<Rc<dyn crate::value::ambient::SentenceBonds>>,
    /// A bound the static plan is held to before the run
    /// ([`crate::graph::plan::Budget`]): a query whose estimate exceeds it
    /// is refused without running.
    pub budget: Option<Budget>,
    /// Report the static plan in the [`crate::Outcome`] (always
    /// reported when a budget is set).
    pub plan: bool,
    pub topic: Option<Value>,
    pub environments: Vec<crate::pipeline::env::Environment>,
    pub libraries: Vec<std::sync::Arc<dyn crate::pipeline::library::CommandLibrary>>,
    /// How this host mounts an environment, for the refusal of one
    /// that is not mounted (`{alias}` stands for the alias written):
    /// a notebook's way, a browser's "none". `None`: the command
    /// line's.
    pub environment_pointer: Option<String>,
    /// The arbor the run reads, by the number its host gave it
    /// ([`crate::next_arbor`]): a session's standing arbor, one read
    /// anew for a line, the arbor after a mount. A node reference
    /// filed in the session memory belongs to the arbor it was read
    /// from, and a read of it under another is refused. `None`: the
    /// host tells no arbors apart (one arbor for the life of its
    /// memory).
    pub arbor: Option<u64>,
}

impl Run {
    /// The session's pins and nothing else.
    pub fn ambient() -> Run {
        Run {
            now: crate::value::ambient::invocation_instant(),
            bonds: crate::value::ambient::sentence_bonds(),
            ..Run::default()
        }
    }

    /// A run's options from the pipeline's share of them
    /// ([`Run::options`]): the declared references' targets, the
    /// budget and the plan switch are the graph's own and are not
    /// among them.
    fn of(options: RunOptions) -> Run {
        Run {
            session: options.session,
            host_names: options.host_names,
            now: options.now,
            seed: options.seed,
            allow_shell: options.allow_shell,
            quantifier_bound: options.quantifier_bound,
            frontier_bound: options.frontier_bound,
            graph_bound: options.graph_bound,
            debug: options.debug,
            reproducible: options.reproducible,
            apex_modified: options.apex_modified,
            apex_source: options.apex_source,
            entry_digests: options.entry_digests,
            origins: options.origins,
            track: options.track,
            collation: options.collation,
            bonds: options.bonds,
            topic: options.topic,
            environments: options.environments,
            libraries: options.libraries,
            environment_pointer: options.environment_pointer,
            arbor: options.arbor,
            ..Run::default()
        }
    }

    /// The pipeline's share of the options.
    pub fn options(&self) -> RunOptions {
        RunOptions {
            session: self.session.clone(),
            host_names: self.host_names.clone(),
            now: self.now,
            seed: self.seed,
            allow_shell: self.allow_shell,
            quantifier_bound: self.quantifier_bound,
            frontier_bound: self.frontier_bound,
            graph_bound: self.graph_bound,
            debug: self.debug,
            reproducible: self.reproducible,
            apex_modified: self.apex_modified,
            apex_source: self.apex_source.clone(),
            entry_digests: self.entry_digests,
            origins: self.origins,
            track: self.track,
            collation: self.collation.clone(),
            bonds: self.bonds.clone(),
            topic: self.topic.clone(),
            environments: self.environments.clone(),
            libraries: self.libraries.clone(),
            environment_pointer: self.environment_pointer.clone(),
            arbor: self.arbor,
        }
    }
}

/// The graph's state of one run.
#[derive(Default)]
pub(crate) struct GraphRun {
    pub(crate) run: Run,
    pub(crate) scopes: HashMap<(usize, String), Rc<ScopeMemo>>,
    pub(crate) last_out: LastLinks,
    pub(crate) last_in: LastLinks,
    pub(crate) children: HashMap<NodeId, Rc<Vec<NodeId>>>,
    /// What the run has learnt of the names that repeat among a
    /// parent's children, by adapter (its address, as the scope
    /// memos are keyed): the paths of a file's rows list the file
    /// once.
    pub(crate) ordinals: HashMap<usize, Rc<SiblingOrdinals>>,
    /// The digests that the run has taken (spec: Digests), by
    /// adapter (its address) and node: the node digest, the ancestry
    /// digest and the subtree digest, each taken once in a run. A
    /// provenance carries the ancestry digest of every node it
    /// names, and the chain of each begins at its source's root:
    /// without this the root's record was hashed once a node.
    pub(crate) digests: Digests,
}

/// The digests taken of the nodes of one reading, by adapter (its
/// address) and node: the node digest, the ancestry digest and the
/// subtree digest.
type Digests = HashMap<(usize, NodeId), [Option<[u8; 32]>; 3]>;

/// A digest the run has taken of `node` under the adapter at `at`:
/// `which` is 0 for the node digest, 1 for the ancestry digest, 2
/// for the subtree digest. None outside a run and where it has not
/// been taken.
pub(crate) fn run_digest(at: usize, node: NodeId, which: usize) -> Option<[u8; 32]> {
    let held = |digests: &Digests| digests.get(&(at, node)).and_then(|d| d[which]);
    RUNS.with(|r| match r.borrow().last() {
        Some(g) => held(&g.digests),
        None => AFTER.with(|a| a.borrow().as_ref().and_then(held)),
    })
}

/// Keep a digest for the run ([`run_digest`]), or, with no run in
/// progress, for the reading that a host makes of an ended run's
/// results ([`after_a_run`]); nothing is kept outside the two.
pub(crate) fn keep_run_digest(at: usize, node: NodeId, which: usize, digest: [u8; 32]) {
    let keep = |digests: &mut Digests| {
        digests.entry((at, node)).or_default()[which] = Some(digest);
    };
    RUNS.with(|r| match r.borrow_mut().last_mut() {
        Some(g) => keep(&mut g.digests),
        None => AFTER.with(|a| {
            if let Some(digests) = a.borrow_mut().as_mut() {
                keep(digests);
            }
        }),
    });
}

thread_local! {
    /// The digests of one reading of an ended run's results
    /// ([`after_a_run`]), while that reading lasts.
    static AFTER: RefCell<Option<Digests>> = const { RefCell::new(None) };
}

/// One reading that a host makes of a run's results once the run has
/// ended: its provenance layer, the digests of an export's lines,
/// the subtree digests of its sources. The run's own memo went with
/// the run, and a host resolves provenance after it (as
/// [`crate::pipeline::run_option`] says of the run's options); the
/// digests taken while `f` runs are taken once each, as in a run,
/// and are dropped when `f` returns. Without this the root's record
/// was hashed once for each entry of a layer.
///
/// Inside a run, and inside another such reading, `f` runs under the
/// memo that stands.
pub(crate) fn after_a_run<R>(f: impl FnOnce() -> R) -> R {
    /// Ends the reading, on a panic too.
    struct Ended;
    impl Drop for Ended {
        fn drop(&mut self) {
            AFTER.with(|a| *a.borrow_mut() = None);
        }
    }
    if in_a_run() || AFTER.with(|a| a.borrow().is_some()) {
        return f();
    }
    AFTER.with(|a| *a.borrow_mut() = Some(Digests::new()));
    let _ended = Ended;
    f()
}

/// The run's sibling ordinals for the adapter at `at`; none outside
/// a run.
pub(crate) fn run_ordinals(at: usize) -> Option<Rc<SiblingOrdinals>> {
    RUNS.with(|r| {
        r.borrow_mut()
            .last_mut()
            .map(|g| g.ordinals.entry(at).or_default().clone())
    })
}

thread_local! {
    static RUNS: RefCell<Vec<GraphRun>> = const { RefCell::new(Vec::new()) };
}

/// A run in progress; dropping it ends the run, the pipeline's with
/// it.
pub(crate) struct GraphGuard {
    _pipeline: RunGuard,
}

impl Drop for GraphGuard {
    fn drop(&mut self) {
        RUNS.with(|r| r.borrow_mut().pop());
    }
}

/// Enter a run: with the options given, else the enclosing run's,
/// else the ambient.
pub(crate) fn enter(run: Option<Run>) -> GraphGuard {
    let run = run.unwrap_or_else(inherited);
    let pipeline = begin_run(Some(run.options()));
    RUNS.with(|r| {
        r.borrow_mut().push(GraphRun {
            run,
            ..GraphRun::default()
        })
    });
    GraphGuard {
        _pipeline: pipeline,
    }
}

/// Whether a run is in progress on this thread.
pub(crate) fn in_a_run() -> bool {
    RUNS.with(|r| !r.borrow().is_empty())
}

/// The run in progress, or the ambient.
pub fn inherited() -> Run {
    RUNS.with(|r| r.borrow().last().map(|g| g.run.clone()))
        .unwrap_or_else(Run::ambient)
}

/// Run `f`, a run of an adapter's own that a read of provenance asks
/// for (a model's constructor run again for the origins of its
/// values), handing it the options to run under: those of the run in
/// progress, of which it is a part, and between two runs those of
/// the run that ended last, whose results a host is then reading
/// (with the session's pins where that run had none). Between two
/// runs the ended run's record is kept as it was
/// ([`crate::pipeline::beside_the_finished_run`]), its lines with it:
/// what `f` tells is its own and is dropped.
pub(crate) fn beside<R>(f: impl FnOnce(&Run) -> R) -> R {
    if in_a_run() {
        return f(&inherited());
    }
    let pins = Run::ambient();
    let mut run = Run::of(crate::pipeline::run_option(|o| o.clone()));
    run.now = run.now.or(pins.now);
    run.bonds = run.bonds.or(pins.bonds);
    // (the door that `f` runs through says what it tracks)
    run.track = None;
    crate::pipeline::beside_the_finished_run(|| {
        crate::value::ambient::beside_the_finished_run(|| f(&run))
    })
}

pub(crate) fn with_graph_run<R>(f: impl FnOnce(&mut GraphRun) -> R) -> R {
    RUNS.with(|r| {
        let mut r = r.borrow_mut();
        match r.last_mut() {
            Some(top) => f(top),
            None => f(&mut GraphRun::default()),
        }
    })
}

/// The node a declared reference's identity resolves to.
pub(crate) fn ref_target(id: &str) -> Option<NodeId> {
    with_graph_run(|g| g.run.ref_targets.get(id).copied())
}
