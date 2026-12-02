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

/// The run in progress, or the ambient.
pub fn inherited() -> Run {
    RUNS.with(|r| r.borrow().last().map(|g| g.run.clone()))
        .unwrap_or_else(Run::ambient)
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
