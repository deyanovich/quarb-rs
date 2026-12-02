//! Part of the executor: see `pipeline/mod.rs`.

use crate::pipeline::*;
pub use crate::value::ambient::record_refusal;
#[cfg(test)]
pub(crate) use crate::value::ambient::take_refusal;

/// The session memory (spec: Capsa Operations, "Session memory",
/// draft 166): a value store that outlives the query, per session —
/// the quai kernel, the qua REPL, a `.quai` read cell by cell; for a
/// one-shot run the run itself. `| ,name` pushes the topic under the
/// name, `$,name` reads it wherever a register stands, `%,` is the
/// whole memory as a record. The host owns it and hands it to each
/// run.
pub type SessionMemory = std::rc::Rc<std::cell::RefCell<SessionStore>>;

/// How a session prints its results (spec: Session memory, "Session
/// settings", draft 166): `off` as written, `structures` lists,
/// records and tables through `pretty`, `always` every result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrettyMode {
    #[default]
    Off,
    Structures,
    Always,
}

impl PrettyMode {
    pub fn word(self) -> &'static str {
        match self {
            PrettyMode::Off => "off",
            PrettyMode::Structures => "structures",
            PrettyMode::Always => "always",
        }
    }
    pub fn parse(word: &str) -> Option<PrettyMode> {
        match word {
            "off" => Some(PrettyMode::Off),
            "structures" => Some(PrettyMode::Structures),
            "always" => Some(PrettyMode::Always),
            _ => None,
        }
    }
    /// Whether a result of this kind prints through `pretty`.
    pub fn applies(self, v: &Value) -> bool {
        match self {
            PrettyMode::Off => false,
            PrettyMode::Always => true,
            PrettyMode::Structures => {
                matches!(v, Value::List(_) | Value::Record(_) | Value::Table(_))
            }
        }
    }
}

/// The session's store: the pushed values and the settings the
/// `session` command sets (draft 166).
#[derive(Clone, Debug)]
pub struct SessionStore {
    pub memory: std::collections::BTreeMap<String, Value>,
    /// The names whose value holds a node reference, each with the
    /// arbor the reference was read from ([`next_arbor`]) and the
    /// first such node's locator: a node belongs to its arbor, and a
    /// reference outlives it in the memory (the user's ruling of
    /// 2026-12-01: read under another arbor it is refused, "push it
    /// again". It answered, quietly, whatever node bore the same
    /// number in the arbor that stood).
    pub nodes_of: std::collections::BTreeMap<String, (u64, String)>,
    pub pretty: PrettyMode,
    /// `pretty`'s digits after the point for the session.
    pub precision: usize,
    /// The diagnostics level shown (spec: Diagnostics): error,
    /// warning (the opening state) or info — what a host shows,
    /// never what the engine raises.
    pub diagnostics: crate::diagnostic::Severity,
    /// The seed the session's random values are drawn from
    /// (`session(--seed=n)`; spec: Random Values): every run of the
    /// session after it answers as a run with that seed. `None`
    /// (the opening state): each run draws its own.
    pub seed: Option<u64>,
}

impl Default for SessionStore {
    fn default() -> Self {
        SessionStore {
            memory: Default::default(),
            nodes_of: Default::default(),
            pretty: PrettyMode::Off,
            precision: 6,
            diagnostics: crate::diagnostic::Severity::Warning,
            seed: None,
        }
    }
}

impl SessionStore {
    /// File `value` under `name`, the push of `| ,name`. A value that
    /// holds a node reference is marked with the arbor it was read
    /// from, where the host tells arbors apart.
    pub fn file(&mut self, name: &str, value: Value, arbor: Option<u64>) {
        match (arbor, value.first_node()) {
            (Some(arbor), Some(node)) => {
                self.nodes_of
                    .insert(name.to_string(), (arbor, node.locator.to_string()));
            }
            _ => {
                self.nodes_of.remove(name);
            }
        }
        self.memory.insert(name.to_string(), value);
    }

    /// Why a read of `name` under `arbor` is refused, where it is:
    /// its value holds a reference to a node of another arbor.
    pub fn stale(&self, name: &str, arbor: Option<u64>) -> Option<String> {
        let (taken, locator) = self.nodes_of.get(name)?;
        (arbor? != *taken).then(|| {
            format!(
                "',{name}' holds a reference to a node ({locator}) of the sources as they were \
                 read before: the session's sources were mounted or read again since, and a \
                 node belongs to the reading it was taken from; push it again"
            )
        })
    }

    /// The settings as the record `session` alone answers.
    pub fn settings(&self) -> Value {
        let mut fields = vec![
            (
                "pretty".to_string(),
                Value::Str(self.pretty.word().to_string()),
            ),
            ("precision".to_string(), Value::Int(self.precision as i64)),
            (
                "diagnostics".to_string(),
                Value::Str(self.diagnostics.word().to_string()),
            ),
        ];
        // the seed is a setting once it is set: a session that never
        // pinned one answers the record it always answered
        if let Some(seed) = self.seed {
            fields.push(("seed".to_string(), Value::Int(seed as i64)));
        }
        Value::record(fields)
    }
}

/// The names a host keeps beside the session memory (spec: Session
/// memory, the host's names): a notebook's variables, read as
/// `$,name`. The host is asked only where the session memory holds
/// no value under the name, so a pushed name wins; and it is asked
/// when the query reads the name, never before, so the value is the
/// variable's as it stands and nothing of the host's is filed into
/// the memory (`%,` is the session's own).
pub trait HostNames {
    /// The value under `name`. `None`: the host has no such name.
    /// `Some(Err)`: it has one that is no Quarb value (a function, a
    /// module); the sentence is the refusal's.
    fn read(&self, name: &str) -> Option<Result<Value, String>>;
    /// Where the names live, as the sentence of a miss says it:
    /// `the notebook`.
    fn place(&self) -> &str;
}
// (A read is asked once for every thread that reads the name: a host
// whose read costs, a frame converted to a table, keeps what it read
// for the run it was given to.)

/// A number of its own for an arbor a host builds (a session's
/// standing arbor, one read anew for a line, a notebook's document):
/// what a run is given as [`RunOptions::arbor`].
pub fn next_arbor() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A fresh, empty session memory with the opening settings.
pub fn session_memory() -> SessionMemory {
    std::rc::Rc::new(std::cell::RefCell::new(SessionStore::default()))
}

/// What a run is given: the options a front-end decides per run
/// (`qua`'s flags, a session's settings), read by the executor from
/// the run in progress — never from an adapter method or a global.
/// (`quarb::Run` is the graph's, which holds these and the targets,
/// the budget and the plan.)
#[derive(Clone, Default)]
pub struct RunOptions {
    /// The session memory the run reads and files into, if the host
    /// keeps one; without it a session read refuses.
    pub session: Option<SessionMemory>,
    /// The host's own names beside the session memory
    /// ([`HostNames`]): asked where the memory holds no value under
    /// a name. `None`: the memory is all a session read sees.
    pub host_names: Option<std::rc::Rc<dyn HostNames>>,
    /// The invocation instant `now()` denotes, bound by the runner
    /// before evaluation (never a clock read during it); `None` when
    /// the runner bound none, and `now()` is null.
    pub now: Option<(i64, u32)>,
    /// The seed the run's random values are drawn from (`random()`,
    /// `sample`, `shuffle`; spec: Random Values), bound by the runner
    /// (`qua --seed N`): a run with a seed answers the same on
    /// every machine and in every release. `None`: the seed is
    /// drawn from the invocation instant, and the run names it in
    /// an info so that it can be repeated.
    pub seed: Option<u64>,
    /// Whether the `sh(...)` command and backtick commands may run
    /// (`qua --allow-shell`). Off: query text stays inert data.
    pub allow_shell: bool,
    /// The bound on open path quantifiers and iterations
    /// (`qua --quantifier-bound`); `None` leaves the adapter's own
    /// ([`AstAdapter::quantifier_bound`], 32 unless its structures
    /// run deeper).
    pub quantifier_bound: Option<usize>,
    /// The bound on the expansion paths one round of a quantified
    /// walk holds in flight (`qua --frontier-bound`); `None` leaves
    /// the adapter's own ([`AstAdapter::frontier_bound`], 100,000).
    pub frontier_bound: Option<usize>,
    /// The graph bound override; the adapter's own
    /// ([`AstAdapter::graph_bound`]) otherwise.
    pub graph_bound: Option<usize>,
    /// Whether the run raises its debug diagnostics (the level asks
    /// for `debug`): what the evaluation did on the way, round by
    /// round — raised only on request, since a walk inside a
    /// predicate would otherwise file a note per node per round.
    pub debug: bool,
    /// `--reproducible`: hold back the machine-dependent instant
    /// rungs of provenance (a source's mtime, the moment of
    /// reading) so the same source answers the same provenance run
    /// after run.
    pub reproducible: bool,
    /// The collation `sort` uses when the query names no locale
    /// (the tool's output locale).
    pub collation: Option<String>,
    /// The session's sentence bonds (a `.desm` set), for
    /// `sentences` and `sc`.
    pub bonds: Option<std::rc::Rc<dyn crate::value::ambient::SentenceBonds>>,
    /// The topic the expression head's thread opens with: what a
    /// calculator front-end read from its pipe (`qc`'s standard
    /// input, as one text). `None` leaves the head's topic null.
    pub topic: Option<Value>,
    /// The environments the host mounted (`go=exec:~/go/bin`,
    /// `sh=shell:`): the namespaces `ALIAS:name(…)` reaches. The
    /// mount is the opt-in, so this comes from the host only.
    pub environments: Vec<crate::pipeline::env::Environment>,
    /// The command libraries the host linked (`morph:`), reached by
    /// their declared prefix with no mount; the standard library is
    /// the prefix-less one and is not listed.
    pub libraries: Vec<std::sync::Arc<dyn crate::pipeline::library::CommandLibrary>>,
    /// How this host mounts an environment, the words after
    /// "environment 'X' is not mounted; " (`{alias}` stands for the
    /// alias the query wrote). `None`: the command line's way.
    pub environment_pointer: Option<String>,
    /// The arbor the run reads, by its host's number
    /// ([`next_arbor`]); `None` where the host tells none apart.
    pub arbor: Option<u64>,
}

impl RunOptions {
    /// Whether `sh(...)` may run: `--allow-shell`, or a `shell:`
    /// environment mounted (the flag is that mount's older name).
    pub fn shell_allowed(&self) -> bool {
        self.allow_shell
            || self
                .environments
                .iter()
                .any(|e| e.kind == crate::pipeline::env::EnvKind::Shell)
    }

    /// The mounted environment under `alias`.
    pub fn environment(&self, alias: &str) -> Option<&crate::pipeline::env::Environment> {
        self.environments.iter().find(|e| e.alias == alias)
    }

    /// The command library declared under `prefix`: one the host
    /// linked, or the engine's own (`graph:`, spec: The graph
    /// library), which every build carries.
    pub fn library(&self, prefix: &str) -> Option<&dyn crate::pipeline::library::CommandLibrary> {
        self.libraries
            .iter()
            .find(|l| l.prefix() == prefix)
            .map(|l| l.as_ref())
            .or_else(|| (prefix == "graph").then_some(&crate::graph::library::GRAPH as _))
            .or_else(|| (prefix == "syntax").then_some(&crate::syntax::construct::SYNTAX as _))
            .or_else(|| (prefix == "text").then_some(&crate::pipeline::textlib::TEXT as _))
    }
}

/// The state of one run — what used to live in a thread-local
/// each: the first refusal, the enclosing topics of the value
/// threads being navigated, the unresolved external references, the
/// provenance read frames and the command counter, the scope memo,
/// the last link lists, the children memo. One per run, on a stack:
/// a query evaluated from inside another (an adapter that answers
/// through the engine, as the model's tree identities do) gets its
/// own state and gives the outer run's back on return, untouched.
#[derive(Default)]
pub(crate) struct RunState {
    /// What this run was given.
    pub(crate) options: RunOptions,
    /// The topics of the value capsas whose path operands are
    /// being navigated, innermost last: what `$_` answers inside
    /// such a path's predicates, where the predicate scope has no
    /// topic of its own.
    pub(crate) enclosing_topic: Vec<Value>,
    /// The capsa of the thread a body started from, while a
    /// reduction of that body is applied to no thread
    /// ([`with_starting_capsa`]); innermost last.
    pub(crate) starting_capsa: Vec<Vec<Reg>>,
    /// The captures of the threads whose paths are being navigated,
    /// innermost last (ruling 2026-11-10): what `$1`… and `%+`
    /// answer inside such a path's predicates where the predicate
    /// has made none of its own, as `$.name` there reads the
    /// thread's regulae.
    pub(crate) enclosing_captures: Vec<crate::pipeline::Captured>,
    /// The rows in reach, innermost last (ruling 2026-11-05): while a
    /// table projector's expression item or `map`'s body over a table
    /// evaluates, the row it evaluates for, the bare `:name` reading
    /// its cell in that column. `None` is a frame with no row: a
    /// path navigated inside such a body, whose predicates stand on
    /// nodes and read a node's own fields ([`out_of_row_reach`]).
    pub(crate) row_in_reach: Vec<Option<Value>>,
    /// The headers of the tables whose rows stand as the topic's
    /// record, innermost last (ruling 2026-11-11): a row predicate
    /// on a table, a keyed command over one, `--of=` read on its
    /// rows. A field read on such a record that names no column is
    /// refused ([`missing_row_column`]); the flag is whether the
    /// table has a header (else its columns go by ordinal).
    pub(crate) row_headers: Vec<(Vec<String>, bool)>,
    /// The quantifiers at work that no scope carries, innermost last
    /// ([`QFrame`]): a quantified push making a round, a step inside
    /// a quantified group being tried.
    pub(crate) quantifiers: Vec<QFrame>,
    /// The step counts of the threads in whose evaluation others
    /// are being made, innermost last ([`with_steps_base`]): what a
    /// thread made there starts from (`$STEPS`).
    pub(crate) steps_base: Vec<Option<usize>>,
    /// The ordinals of the threads taking an element of a path,
    /// innermost last (`$THREAD` in a step's predicate, ruling
    /// 2026-11-23: "the ordinal of the thread taking the step"):
    /// pushed by the walk for each thread as it takes the element,
    /// `None` where the walk was handed no ordinals, and read once
    /// when the step's predicates build their scope
    /// ([`stepping_ordinal`]).
    pub(crate) step_ordinal: Vec<Numbered>,
    /// Beside each of them, the number of the walk taking a step
    /// inside a group's repetition (`$thread` there), `None` for a
    /// step that stands in no group of its own.
    pub(crate) group_walk: Vec<Numbered>,
    /// The thread at the top of the query (`$THREAD`) for each step
    /// whose predicates are being judged, innermost last. A path read
    /// as an operand inside such a predicate walks with no scope
    /// behind it (a navigation scope is not handed on), and its own
    /// steps read the number here: it read its own first thread, 1
    /// ([`judging_top`]).
    pub(crate) judging_top: Vec<Numbered>,
    // (Each of the three holds its count beside the number,
    // [`Numbered`]: `$NTHREADS`, `$nthreads`; the user's ruling of
    // 2026-12-02, "always pair $NTHREADS with $THREAD". How many
    // threads take the element, how many walks the repetition has,
    // how many threads the judged step's top thread is one of.)
    /// The step counts of the nodes an operand's path reached, where
    /// one is being gathered ([`gather_operand_steps`]): an operand
    /// answers nodes, and its threads are made from them afterwards.
    /// Kept by node: a descent notes every node it reaches, and a
    /// search of a list for each made a long one quadratic.
    pub(crate) operand_steps: Vec<std::collections::HashMap<u64, usize>>,
    /// The prefix the pipeline keeps right after the one branch's
    /// last step (`@| [..n]`, `@| [n]`, `@| first(n)`), computed once
    /// per top-level query (ruling 2026-11-05: a slice right after the
    /// step ends the reading at n): the step hands it to the adapter
    /// in the step plan's `limit`; an adapter that lists its rows
    /// lazily stops there, every other ignores it.
    pub(crate) prefix_limit: Option<usize>,
    /// The regex captures a navigation predicate made at a node
    /// (`/books/*[::title == (/^The (\w+)/)]`), for the thread made
    /// of that node to carry as `$1`… and `%+` (the review's row
    /// 9293, 2026-11-06); cleared when a top-level query starts.
    pub(crate) walk_captures: std::collections::HashMap<crate::NodeId, crate::pipeline::Captured>,
    /// The ordinal of the group a regula fold (`@|{.name}`) is
    /// reducing, 1-based in the fold's order, while the fold's
    /// command runs; `None` outside a fold, where a reducing command
    /// stands for the one group there is. Read through
    /// [`group_ordinal`] when a reducing command builds its seed's
    /// scope, never by `$THREAD` itself, and set aside for the span of
    /// a nested pipeline ([`fresh_group`]), whose own commands
    /// reduce their own context.
    pub(crate) fold_ordinal: Option<usize>,
    /// The number of groups of that fold, which the ordinal runs up
    /// to ([`group_count`]): set and set aside with it.
    pub(crate) fold_count: Option<usize>,
    /// Whether the step in progress is that last one, with no test of
    /// its own that would thin the prefix after the adapter cut it.
    pub(crate) limit_armed: bool,
    /// The unresolved external references of the run: identifiers
    /// (a URL, for html) of documents queries referenced but could
    /// not reach because they are not mounted. The engine performs
    /// no IO — the host may acquire these, remount, and re-run.
    pub(crate) refs: std::collections::BTreeSet<String>,
    /// The read frames: while a command evaluates a value, the
    /// innermost frame collects the origins of every node read.
    /// No frame, no cost — navigation predicates and filters
    /// record nothing.
    pub(crate) reads: Vec<Origins>,
    /// The evaluations whose notes are being recorded
    /// ([`capture_noted`]): the depth of `reads` each records at, and
    /// what its frame has taken so far.
    pub(crate) note_logs: Vec<(usize, Vec<Noted>)>,
    /// The 1-based ordinal of the top-level pipeline command in
    /// progress (0 during navigation and at the branch level);
    /// the second coordinate of an origin.
    pub(crate) command: u32,
    /// The HTML form of the run's drawing (`@| tree`,
    /// `@| histogram`), beside the text it answers: a browser host
    /// renders it where the terminal prints the text. The last
    /// drawing wins.
    pub(crate) drawing_html: Option<String>,
    /// The attached regulae (spec: Attached Regulae): the store
    /// keyed by the layer's node identity, type-erased because the
    /// run knows no attachment type; see `pipeline/attached.rs`.
    pub(crate) attached: Option<Box<dyn std::any::Any>>,
    /// Whether the run records lineage for `@| threads` (spec: The
    /// Pipeline, the thread tree): on when the query holds the
    /// command, off — and free — otherwise.
    pub(crate) trail: bool,
    /// The random draws made so far, counted by the place they were
    /// made at: the top-level pipeline command and the thread's
    /// position. The count is the third number a draw's stream is
    /// derived by ([`random_stream`]).
    pub(crate) random_draws: std::collections::HashMap<(u32, u64), u64>,
    /// The top-level pipeline commands that drew a random value, in
    /// the order they first drew (by their ordinal; zero is the
    /// navigation before the first pipe): a command's place in it,
    /// from one, is the first number its draws are derived by.
    pub(crate) random_places: Vec<u32>,
    /// The seed this run drew, where none was pinned: drawn once,
    /// at the first random value.
    pub(crate) random_seed: Option<u64>,
    /// The position of the thread a reducing random command (`|
    /// sample`, `| shuffle`) is now applied to, set by the pipeline
    /// around the call; `None` where it reduces a whole context.
    pub(crate) random_seat: Option<u64>,
}

thread_local! {
    /// The runs in progress, innermost last.
    static RUNS: std::cell::RefCell<Vec<RunState>> = const { std::cell::RefCell::new(Vec::new()) };
    /// What the last finished run left for its caller: the refusal
    /// `take_refusal` reports and the references `take_refs` lists.
    /// Also the scratch state of anything that records outside a
    /// run (an adapter refusing at open time), which the next run
    /// does not inherit.
    static FINISHED: std::cell::RefCell<RunState> = std::cell::RefCell::new(RunState::default());
}

/// The ordinal of the group the reducing command now running stands
/// for (spec: the fold by a regula; ruling 2026-11-10): the group's
/// place in the fold's order under a fold, 1 where the command
/// reduces the whole context. What `$THREAD` reads in a reducing
/// command, in every position alike: the seed's scope carries it.
pub(crate) fn group_ordinal() -> usize {
    with_run(|s| s.fold_ordinal).unwrap_or(1)
}

/// The number of groups the reducing command now running is run for,
/// the number [`group_ordinal`] runs up to: the fold's partitions
/// under a fold, one where the command reduces the whole context.
/// What `$NTHREADS` reads in a reducing command (the user's ruling of
/// 2026-12-02: the number of values `$THREAD` takes where it stands).
pub(crate) fn group_count() -> usize {
    with_run(|s| s.fold_count).unwrap_or(1)
}

/// A number of the stepping stacks and the count that goes with it:
/// one entry, so that a step taken pushes once for both (a stack of
/// its own for each count made every row's step two pushes more).
pub(crate) type Numbered = (Option<usize>, Option<Count>);

/// How many threads a number counts among, where a count is kept
/// beside the number and is not a context's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Count {
    /// That many.
    Of(usize),
    /// Not at hand: a path resumed after a pipe is walked one thread
    /// at a time, and past its first step the threads of the walks
    /// still to come are not counted.
    AcrossWalks,
    /// Not at hand: the walks of a group's repetition are numbered
    /// as they are taken.
    GroupWalks,
    /// Not at hand: one thread handed out of a context to a run of
    /// its own.
    Handed,
}

/// A [`Count`] or none, in four bytes: what a scope holds of the two
/// counts. A scope is handed by value to every evaluation of every
/// operand, and it is copied in line only up to 256 bytes; the two
/// counts as options of [`Count`] took it to 264 (a step's condition
/// over a million rows then cost 4% more instructions).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeptCount(u32);

impl KeptCount {
    /// No count kept: the context's own, its snapshot's to say.
    pub(crate) const NONE: KeptCount = KeptCount(0);

    pub(crate) fn of(count: Option<Count>) -> KeptCount {
        KeptCount(match count {
            None => 0,
            Some(Count::AcrossWalks) => 1,
            Some(Count::GroupWalks) => 2,
            Some(Count::Handed) => 3,
            // (a context of four thousand million threads is held
            // by no machine: the count is never cut here)
            Some(Count::Of(n)) => u32::try_from(n)
                .ok()
                .and_then(|n| n.checked_add(4))
                .unwrap_or(u32::MAX),
        })
    }

    pub(crate) fn get(self) -> Option<Count> {
        match self.0 {
            0 => None,
            1 => Some(Count::AcrossWalks),
            2 => Some(Count::GroupWalks),
            3 => Some(Count::Handed),
            n => Some(Count::Of((n - 4) as usize)),
        }
    }
}

impl Count {
    /// The count of a context whose command was handed `len` threads,
    /// as a snapshot of them answers it (`Peers::counted`): their own
    /// number, under a map pipe the holder's context, and none for
    /// one thread handed out of a context.
    pub(crate) fn of_context(len: usize) -> Count {
        let counted = if items_of().is_some() {
            items_among()
        } else if handed_one() {
            None
        } else {
            Some(len)
        };
        counted.map_or(Count::Handed, Count::Of)
    }
}

/// A nested pipeline's own ground: the enclosing fold's ordinal is
/// set aside until the guard drops, so a reducing command inside
/// the nested pipeline stands for its own one group.
pub(crate) struct FreshGroup(Option<usize>, Option<usize>, Option<usize>);

pub(crate) fn fresh_group() -> FreshGroup {
    let (ordinal, count) = with_run(|s| (s.fold_ordinal.take(), s.fold_count.take()));
    FreshGroup(ordinal, ITEMS_OF.with(|c| c.take()), count)
}

impl Drop for FreshGroup {
    fn drop(&mut self) {
        let (before, count) = (self.0, self.2);
        with_run(|s| {
            s.fold_ordinal = before;
            s.fold_count = count;
        });
        let items = self.1;
        ITEMS_OF.with(|c| c.set(items));
    }
}

thread_local! {
    /// The ordinal of the thread whose items the command now running
    /// is handed (the map pipe, ruling 2026-11-23: under `$|`
    /// `$THREAD` stays the thread's and the item's number is `$ord`).
    /// Set by `map_pipe_command` over the span of its command, read where
    /// a thread's scope is built, and set aside with the fold's group
    /// for a nested pipeline ([`fresh_group`]), whose threads are
    /// numbered in their own context. A cell of its own: the read
    /// stands on every thread's way.
    static ITEMS_OF: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The ordinal of the thread whose items are being visited, where a
/// map pipe's command is running.
pub(crate) fn items_of() -> Option<usize> {
    ITEMS_OF.with(|c| c.get())
}

/// [`items_of`] over the span of a guard.
pub(crate) struct ItemsOf(Option<usize>);

pub(crate) fn items_of_thread(ordinal: usize) -> ItemsOf {
    ItemsOf(ITEMS_OF.with(|c| c.replace(Some(ordinal))))
}

impl Drop for ItemsOf {
    fn drop(&mut self) {
        let before = self.0;
        ITEMS_OF.with(|c| c.set(before));
    }
}

thread_local! {
    /// How many threads stand before the first thread of the run of
    /// commands in progress, in the context its threads are numbered
    /// in. Zero for a run of commands over a whole context; the
    /// thread's place less one where a context is handed to its
    /// commands one thread at a time (a held quarq applied per
    /// thread), so the one thread there reads its own number and not
    /// 1. Read where a thread's scope is built.
    static ORDINAL_BASE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The base handed to the next run of commands, taken by it as it
    /// begins: a run nested inside (a subcontext) is handed none and
    /// numbers its own threads from one.
    static HANDED_BASE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Whether the run of commands in progress was handed ONE thread
    /// of a context (a held quarq applied thread by thread, a command
    /// a thread computes): the threads it holds are not the context
    /// that thread is numbered in, so a count of the context
    /// (`$NTHREADS`) cannot be read off them. Set with the base, by
    /// [`own_numbers`]; a run nested inside is handed none.
    static HANDED_ONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many threads the context holds whose thread's items a map
    /// pipe's command is handed: what `$NTHREADS` and `$nthreads`
    /// count under `$|`, where `$THREAD` stays the holder's. `None`
    /// where the map pipe itself runs on one handed thread. Read
    /// under [`items_of`] alone, and written with it.
    static ITEMS_AMONG: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Whether the run of commands in progress holds one thread handed
/// out of a context ([`hand_ordinal_base`]).
pub(crate) fn handed_one() -> bool {
    HANDED_ONE.with(|c| c.get())
}

/// The count of the context whose thread holds the items a map
/// pipe's command is visiting; meaningful under [`items_of`].
pub(crate) fn items_among() -> Option<usize> {
    ITEMS_AMONG.with(|c| c.get())
}

/// [`items_among`] over the span of a guard.
pub(crate) struct ItemsAmong(Option<usize>);

pub(crate) fn items_among_of(count: Option<usize>) -> ItemsAmong {
    ItemsAmong(ITEMS_AMONG.with(|c| c.replace(count)))
}

impl Drop for ItemsAmong {
    fn drop(&mut self) {
        let before = self.0;
        ITEMS_AMONG.with(|c| c.set(before));
    }
}

/// The number of threads that stand before this run's first.
pub(crate) fn ordinal_base() -> usize {
    ORDINAL_BASE.with(|c| c.get())
}

/// Hand the next run of commands the place of the one thread it is
/// given: `before` threads stand before it in the context.
pub(crate) fn hand_ordinal_base(before: usize) {
    HANDED_BASE.with(|c| c.set(Some(before)));
}

/// A run of commands numbers its threads from the base it was
/// handed, or from one, until the guard drops.
pub(crate) struct OwnNumbers(usize, bool);

pub(crate) fn own_numbers() -> OwnNumbers {
    let handed = HANDED_BASE.with(|c| c.take());
    OwnNumbers(
        ORDINAL_BASE.with(|c| c.replace(handed.unwrap_or(0))),
        HANDED_ONE.with(|c| c.replace(handed.is_some())),
    )
}

impl Drop for OwnNumbers {
    fn drop(&mut self) {
        let before = self.0;
        ORDINAL_BASE.with(|c| c.set(before));
        let one = self.1;
        HANDED_ONE.with(|c| c.set(one));
    }
}

/// Read or write the run in progress (the innermost), or the
/// finished-run slot when nothing is running.
pub(crate) fn with_run<R>(f: impl FnOnce(&mut RunState) -> R) -> R {
    RUNS.with(|runs| {
        let mut runs = runs.borrow_mut();
        match runs.last_mut() {
            Some(top) => f(top),
            None => FINISHED.with(|fin| f(&mut fin.borrow_mut())),
        }
    })
}

/// A run's lifetime: pushed on entry, popped into the finished
/// slot on exit — by `Drop`, so a panic unwinding through the
/// executor leaves no stale frame under the next run.
pub(crate) struct RunGuard {
    _ambient: crate::value::ambient::AmbientGuard,
    /// What stood beside the enclosing run for its commands: the
    /// holder of a map pipe's items, the ordinal base of the
    /// run of commands in progress, the base handed to the next. Set
    /// aside while this run lasts and put back when it ends: a run
    /// begun inside another (an adapter answering through the engine,
    /// a model's container built where it is first read) numbers its
    /// own threads. It inherited the outer command's cells (the
    /// review of 2026-11-23, pipeline R3).
    beside: (Option<usize>, usize, Option<usize>),
}

/// Begin a run with `options`, or — for a run begun from inside
/// another (an adapter answering through the engine, a macro body
/// at expansion time) — with the enclosing run's.
pub(crate) fn begin_run(options: Option<RunOptions>) -> RunGuard {
    RUNS.with(|runs| {
        let mut runs = runs.borrow_mut();
        let options = options
            .or_else(|| runs.last().map(|r| r.options.clone()))
            .unwrap_or_default();
        // what the run is given, and every tally at its start (the
        // seventeen fields were written out, each new tally one more)
        let ambient = crate::value::ambient::Ambient {
            collation: options.collation.clone(),
            bonds: options.bonds.clone(),
            ..Default::default()
        };
        runs.push(RunState {
            options,
            ..RunState::default()
        });
        RunGuard {
            _ambient: crate::value::ambient::enter(ambient),
            beside: (
                ITEMS_OF.with(|c| c.take()),
                ORDINAL_BASE.with(|c| c.replace(0)),
                HANDED_BASE.with(|c| c.take()),
            ),
        }
    })
}

/// The position random draws are derived by, set until the guard
/// drops: the thread a command is applied to, where the pipeline
/// knows it.
pub(crate) struct RandomSeat(Option<u64>);

pub(crate) fn random_seat(position: u64) -> RandomSeat {
    RandomSeat(with_run(|s| s.random_seat.replace(position)))
}

impl Drop for RandomSeat {
    fn drop(&mut self) {
        let before = self.0;
        with_run(|s| s.random_seat = before);
    }
}

/// The position a random command draws at: the thread's, where the
/// pipeline set it; under a fold the group's ordinal; none where
/// the command reduces a whole context.
pub(crate) fn random_seat_now() -> Option<u64> {
    with_run(|s| s.random_seat.or(s.fold_ordinal.map(|g| g as u64)))
}

/// The stream a random draw is made from (spec: Random Values).
/// The seed is the command's own (`--seed=n`), else the run's, else
/// one drawn from the invocation instant and named in an info. The
/// stream's seed is that seed derived by three numbers in turn: the
/// place of the top-level pipeline command the draw is written in
/// among the commands of the query that draw (from one, in the
/// order they first draw; the navigation before the first pipe is
/// one of them when a predicate there draws), the position of the
/// thread (from one; zero where the draw belongs to no one
/// thread), and the draw's count among the draws made at that
/// place and position (from one). Nothing in it depends on the
/// order threads are evaluated in, and a command that draws nothing
/// takes no place: `/row @| sample(3)` and `/row | ::Name @|
/// sample(3)` pick the same rows.
pub(crate) fn random_stream(
    own: Option<u64>,
    position: Option<u64>,
) -> Result<crate::stdlib::random::Stream, String> {
    use crate::stdlib::random::{Stream, derive};
    // the command's own, the run's, the session's, in that order
    let pinned = own
        .or_else(|| run_option(|o| o.seed))
        .or_else(|| run_option(|o| o.session.as_ref().and_then(|memory| memory.borrow().seed)));
    let seed = match pinned {
        Some(seed) => seed,
        None => {
            // drawn once for the run, from the invocation instant
            // and the count of the runs that drew one before it in
            // this process: a session binds its instant once, and
            // its runs must not all draw the same seed
            static DRAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if let Some(seed) = with_run(|s| s.random_seed) {
                seed
            } else {
                let Some((secs, nanos)) = run_option(|o| o.now) else {
                    return Err(
                        "a random value needs a seed, and this run was given neither a seed \
                         nor the instant one is drawn from"
                            .into(),
                    );
                };
                let nth = DRAWN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                // 63 bits, so that the seed the run names can be
                // written back wherever a seed is written (an
                // integer literal ends at 2^63 - 1)
                let seed = derive(derive(secs as u64, u64::from(nanos)), nth) >> 1;
                with_run(|s| s.random_seed = Some(seed));
                seed
            }
        }
    };
    if pinned.is_none() {
        crate::value::ambient::record_info_once(
            crate::diagnostic::RANDOM_SEED,
            "pipeline",
            format!("the run drew the seed {seed}: --seed={seed} repeats it"),
        );
    }
    let position = position.unwrap_or(0);
    let (place, count) = with_run(|s| {
        let command = s.command;
        // the command's place among the commands that draw, in the
        // order they first draw: a command that draws nothing takes
        // no place, so a projection or a filter written before a
        // sample does not move what the sample picks
        let place = match s.random_places.iter().position(|c| *c == command) {
            Some(at) => at + 1,
            None => {
                s.random_places.push(command);
                s.random_places.len()
            }
        };
        let count = s.random_draws.entry((command, position)).or_insert(0);
        *count += 1;
        (place as u64, *count)
    });
    Ok(Stream::seeded(derive(
        derive(derive(seed, place), position),
        count,
    )))
}

/// Read the options of the run in progress (of the last finished
/// run, between runs — a tool resolving provenance after the run
/// reads the options that run had).
pub(crate) fn run_option<R>(f: impl FnOnce(&RunOptions) -> R) -> R {
    with_run(|s| f(&s.options))
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Some(done) = RUNS.with(|runs| runs.borrow_mut().pop()) {
            FINISHED.with(|fin| *fin.borrow_mut() = done);
        }
        let (items, base, handed) = self.beside;
        ITEMS_OF.with(|c| c.set(items));
        ORDINAL_BASE.with(|c| c.set(base));
        HANDED_BASE.with(|c| c.set(handed));
    }
}

/// Run `f` with `row` — the record of a table's row — in reach of
/// the bare `:name` reads inside it (ruling 2026-11-05: a table
/// projector's expression item, `map`'s body over a table).
pub(crate) fn with_row_in_reach<R>(row: Value, f: impl FnOnce() -> R) -> R {
    with_run(|s| s.row_in_reach.push(Some(row)));
    let out = f();
    with_run(|s| {
        s.row_in_reach.pop();
    });
    out
}

/// Run `f` while the rows of a table stand as the topic's record,
/// each keyed by `columns`: a field read on such a row that names
/// no column is refused, where a plain record's missing field is
/// null.
pub(crate) fn with_table_rows<R>(columns: Vec<String>, headed: bool, f: impl FnOnce() -> R) -> R {
    with_run(|s| s.row_headers.push((columns, headed)));
    let out = f();
    with_run(|s| {
        s.row_headers.pop();
    });
    out
}

/// The refusal a read of `name` on `record` earns, where the record
/// is a row of the table whose rows are being read (its keys are
/// that table's columns, in order) and has no such field; `None`
/// for any other record: its missing field is null.
pub(crate) fn missing_row_column(record: &crate::value::Record, name: &str) -> Option<String> {
    with_run(|s| {
        let (columns, headed) = s.row_headers.last()?;
        (columns.len() == record.len()
            && columns.iter().zip(record.iter()).all(|(c, (k, _))| c == k))
        .then(|| crate::value::no_column(name, columns, *headed))
    })
}

/// Whether `name` is a column of the row being read: the row in
/// reach (a table projector's item, `map`'s body over a table), or
/// `topic` where it is a row of the table whose rows stand as the
/// topic's record (a row predicate, a sort key, a keyed command's
/// key). A property read written there (`::name`) asks the thread's
/// node, not the row.
pub(crate) fn row_column(topic: Option<&Value>, name: &str) -> bool {
    with_run(|s| {
        if let Some(Some(Value::Record(row))) = s.row_in_reach.last()
            && row.get(name).is_some()
        {
            return true;
        }
        match (topic, s.row_headers.last()) {
            (Some(Value::Record(r)), Some((columns, _))) => {
                columns.len() == r.len()
                    && columns.iter().zip(r.iter()).all(|(c, (k, _))| c == k)
                    && r.get(name).is_some()
            }
            _ => false,
        }
    })
}

/// The refusal of a property read on a row (`::name` where the row
/// has a column `name` and the thread's node no such property): the
/// cell was meant, the one-colon read (rulings 2026-11-11, the row
/// predicate, and 2026-11-21, every other row read).
pub(crate) fn property_read_on_a_row(name: &str) -> String {
    format!(
        "'::{name}' reads a property of the thread's node, which has none of that name: the \
         row's column is ':{name}'"
    )
}

/// Run `f` while threads are made in the evaluation of one that has
/// taken `steps` steps (`$STEPS`, ruling 2026-11-21): a navigation
/// from it, a step of that navigation being tried (the count with
/// the step), a subcontext's body. What is made there starts from
/// the count, so it goes on across pipes and into a body.
pub(crate) fn with_steps_base<R>(steps: Option<usize>, f: impl FnOnce() -> R) -> R {
    with_run(|s| s.steps_base.push(steps));
    let out = f();
    with_run(|s| {
        s.steps_base.pop();
    });
    out
}

/// Run `f`, an operand's navigation, and answer beside its result
/// the step count of every node it reached (`$STEPS` in the
/// operand's pipe): the fewest, where two routes reach one node.
pub(crate) fn gather_operand_steps<R>(
    f: impl FnOnce() -> R,
) -> (R, std::collections::HashMap<u64, usize>) {
    with_run(|s| s.operand_steps.push(Default::default()));
    let out = f();
    let counts = with_run(|s| s.operand_steps.pop()).unwrap_or_default();
    (out, counts)
}

/// Note that an operand's path reached the node `node` in `steps`
/// steps, where a count is being gathered.
pub(crate) fn note_operand_steps(node: u64, steps: Option<usize>) {
    let Some(steps) = steps else { return };
    with_run(|s| {
        if let Some(counts) = s.operand_steps.last_mut() {
            counts
                .entry(node)
                .and_modify(|least| *least = (*least).min(steps))
                .or_insert(steps);
        }
    });
}

/// [`with_steps_base`] as a guard, for a place that is no closure: the
/// base stands until the guard is dropped.
pub(crate) struct SteppingBase {
    /// Whether the guard holds the stepping thread's ordinal too.
    ordinal: bool,
}

impl SteppingBase {
    pub(crate) fn new(steps: Option<usize>) -> SteppingBase {
        with_run(|s| s.steps_base.push(steps));
        SteppingBase { ordinal: false }
    }

    /// A thread taking a step: its count with the step, and its
    /// ordinal among the threads taking it (`None` where the walk
    /// was handed none) with their number, for the step's own
    /// predicates.
    pub(crate) fn taking(
        steps: Option<usize>,
        ordinal: Option<usize>,
        among: Option<Count>,
    ) -> SteppingBase {
        with_run(|s| {
            s.steps_base.push(steps);
            s.step_ordinal.push((ordinal, among));
            s.group_walk.push((None, None));
        });
        SteppingBase { ordinal: true }
    }
}

impl Drop for SteppingBase {
    fn drop(&mut self) {
        let ordinal = self.ordinal;
        with_run(|s| {
            s.steps_base.pop();
            if ordinal {
                s.step_ordinal.pop();
                s.group_walk.pop();
            }
        });
    }
}

/// The ordinal of the thread taking the step in progress, for the
/// step's own predicates and a group's guard: `None` outside a walk
/// that numbers its threads.
pub(crate) fn stepping_ordinal() -> Option<usize> {
    with_run(|s| s.step_ordinal.last().and_then(|n| n.0))
}

/// The thread taking the step in progress, and the walk taking it
/// where the step stands inside a group's repetition: the first is
/// the thread's number among the threads of its level, the second
/// the walk's among the walks of the repetition.
pub(crate) fn stepping() -> (Option<usize>, Option<usize>) {
    with_run(|s| {
        (
            s.step_ordinal.last().and_then(|n| n.0),
            s.group_walk.last().and_then(|n| n.0),
        )
    })
}

/// The number of the walk taking a step inside a group's repetition,
/// over the span of a guard.
pub(crate) struct GroupWalk;

pub(crate) fn walking_as(number: Option<usize>) -> GroupWalk {
    with_run(|s| {
        // the walks of a repetition are numbered as they are taken:
        // their count is not at hand when a walk's condition asks
        s.group_walk
            .push((number, number.map(|_| Count::GroupWalks)));
    });
    GroupWalk
}

impl Drop for GroupWalk {
    fn drop(&mut self) {
        with_run(|s| {
            s.group_walk.pop();
        });
    }
}

/// The counts that go with the numbers of [`stepping`] and of the
/// top thread a step's predicates read, for the scope those
/// predicates are judged in: the first is `$NTHREADS`'s where the
/// scope stands under no other (`under` false: under a scope the top
/// thread is that scope's, and so is its count), the second
/// `$nthreads`'s.
pub(crate) fn stepping_counts(under: bool) -> (Option<Count>, Option<Count>) {
    let at = stepping_now(under);
    (at.thread_count, at.group_count)
}

/// What the predicates of the step in progress read of the thread
/// taking it, in one read of the run's state: a step's predicates
/// are judged for every node of every row, and each read of the
/// state is a borrow of its own.
#[derive(Clone, Copy)]
pub(crate) struct SteppingNow {
    /// [`stepping`]'s two numbers.
    pub(crate) taking: Option<usize>,
    pub(crate) walking: Option<usize>,
    /// [`judging_top`].
    pub(crate) judging_top: Option<usize>,
    /// [`stepping_counts`]'s two counts.
    pub(crate) thread_count: Option<Count>,
    pub(crate) group_count: Option<Count>,
}

pub(crate) fn stepping_now(under: bool) -> SteppingNow {
    with_run(|s| {
        let (taking, taking_count) = s.step_ordinal.last().copied().unwrap_or_default();
        let (walking, walk_count) = s.group_walk.last().copied().unwrap_or_default();
        let (judging_top, judging_count) = s.judging_top.last().copied().unwrap_or_default();
        let thread_count = if under {
            None
        } else if judging_top.is_some() {
            judging_count
        } else {
            taking_count
        };
        let group_count = if walking.is_some() {
            walk_count
        } else {
            taking_count
        };
        SteppingNow {
            taking,
            walking,
            judging_top,
            thread_count,
            group_count,
        }
    })
}

/// The stepping thread's ordinal over the span of a guard, with no
/// step count beside it: a thread entering a group, whose steps read
/// it through every repetition; and `None`, to hide the one in force
/// where a test stands on no thread (a trait's declaration, the
/// graph library's edges).
pub(crate) struct SteppingOrdinal {
    /// Whether the guard hides the judged step's top thread too.
    hides: bool,
}

pub(crate) fn stepping_as(ordinal: Option<usize>, among: Option<Count>) -> SteppingOrdinal {
    // where a test stands on no thread, none is at the top either
    let hides = ordinal.is_none();
    with_run(|s| {
        s.step_ordinal.push((ordinal, among));
        s.group_walk.push((None, None));
        if hides {
            s.judging_top.push((None, None));
        }
    });
    SteppingOrdinal { hides }
}

impl Drop for SteppingOrdinal {
    fn drop(&mut self) {
        let hides = self.hides;
        with_run(|s| {
            s.step_ordinal.pop();
            s.group_walk.pop();
            if hides {
                s.judging_top.pop();
            }
        });
    }
}

/// The thread at the top of the query for the step whose predicates
/// are being judged, where one is: what a walk with no scope behind
/// it reads as `$THREAD`.
pub(crate) fn judging_top() -> Option<usize> {
    with_run(|s| s.judging_top.last().and_then(|n| n.0))
}

/// [`judging_top`] over the span of a guard.
pub(crate) struct JudgingFor;

pub(crate) fn judging_for(top: Option<usize>, among: Option<Count>) -> JudgingFor {
    with_run(|s| {
        s.judging_top.push((top, among));
    });
    JudgingFor
}

impl Drop for JudgingFor {
    fn drop(&mut self) {
        with_run(|s| {
            s.judging_top.pop();
        });
    }
}

/// The count a thread made now starts from: the innermost base, 0
/// where none stands (the query's own start).
pub(crate) fn steps_base() -> Option<usize> {
    with_run(|s| s.steps_base.last().copied().unwrap_or(Some(0)))
}

/// A quantifier at work that no scope carries (rulings 2026-11-21:
/// `$iter` and its numbered forms count the quantifiers around a
/// read, a walk or a quantified push alike). A walk's facts ride a
/// scope where a thread or a guard has one; these two have none.
/// `enclosing` is the number of walk levels that were in scope when
/// the frame began: those enclose it, and a walk met in scope
/// beyond that number began inside it.
#[derive(Clone, Debug)]
pub(crate) enum QFrame {
    /// A quantified push (`.v(body){3}`) making its `round`-th
    /// round.
    Push { round: usize, enclosing: usize },
    /// A step inside a quantified group, being tried, its own
    /// predicate in evaluation: the rounds of the nest of groups it
    /// is in, outermost first, and beside each the steps that walk
    /// will have taken with this one.
    Step {
        rounds: Vec<usize>,
        steps: Vec<usize>,
        enclosing: usize,
    },
}

/// Run `f` under a quantifier at work.
pub(crate) fn with_quantifier<R>(frame: QFrame, f: impl FnOnce() -> R) -> R {
    with_run(|s| s.quantifiers.push(frame));
    let out = f();
    with_run(|s| {
        s.quantifiers.pop();
    });
    out
}

/// The quantifiers at work, the innermost first.
pub(crate) fn quantifiers() -> Vec<QFrame> {
    with_run(|s| s.quantifiers.iter().rev().cloned().collect())
}

/// Run `f`, a navigation, with no row in reach: the predicates of a
/// path stand on the path's nodes, and a bare `:name` there is the
/// node's core field whatever row the enclosing body evaluates for.
/// (The row is the run's, not the scope's, so a path nested in
/// `map`'s body over a table read the row's cell in its predicate:
/// `map((^/books/*[:name = "1"] @| count))` counted 0 or refused
/// "no column 'name'" by the table's header.)
pub(crate) fn out_of_row_reach<R>(f: impl FnOnce() -> R) -> R {
    if with_run(|s| s.row_in_reach.last().is_none_or(Option::is_none)) {
        return f();
    }
    with_run(|s| s.row_in_reach.push(None));
    let out = f();
    with_run(|s| {
        s.row_in_reach.pop();
    });
    out
}

/// The bare `:name` read on the row in reach: `None` where no row is
/// in reach; the cell, or the columns the row has where none is
/// called `name` (for the refusal).
pub(crate) fn row_field(name: &str) -> Option<Result<Value, Vec<String>>> {
    with_run(|s| {
        s.row_in_reach
            .last()
            .and_then(Option::as_ref)
            .map(|r| match r {
                Value::Record(f) => f
                    .get(name)
                    .cloned()
                    .ok_or_else(|| f.iter().map(|(k, _)| k.clone()).collect()),
                _ => Err(Vec::new()),
            })
    })
}

/// Run `f`, the navigation of a path that `scope`'s expression
/// holds, with what the path's predicates read of the thread that
/// navigates it: its topic (if any) as `$_` (see `Operand::Topic`)
/// and its captures (if any) as `$1`… and `%+`
/// ([`enclosing_captures`]).
pub(crate) fn with_enclosing_topic<X: Attachment, R>(
    scope: &Scope<'_, X>,
    f: impl FnOnce() -> R,
) -> R {
    let carried = scope.topic.is_some();
    if let Some(t) = scope.topic {
        with_run(|s| s.enclosing_topic.push(t.clone()));
    }
    let out = with_enclosing_captures(scope.captures, scope.named, f);
    if carried {
        with_run(|s| {
            s.enclosing_topic.pop();
        });
    }
    out
}

/// Run `f`, a reduction inside a body that meets no thread, with the
/// capsa of the thread the body started from in reach of
/// [`shared_register`](crate::pipeline::commands::shared_register)
/// (the user's ruling of 2026-11-26: a reduction that meets no
/// thread inside a body keeps the capsa of the thread the body
/// started from). The reduced thread holds what every thread
/// shared, and with no thread there was nothing to take that from:
/// its capsa was empty, and a read after it of a regula the body's
/// thread held was UNBOUND_REGULA by the data, for the one row
/// whose path reached nothing (`(/tags/*[:: = "c"] @| count | $_ *
/// 100 div $.n)`).
pub(crate) fn with_starting_capsa<R>(register: &[Reg], f: impl FnOnce() -> R) -> R {
    with_run(|s| s.starting_capsa.push(register.to_vec()));
    let out = f();
    with_run(|s| {
        s.starting_capsa.pop();
    });
    out
}

/// The capsa a reduction of no thread keeps, where it is applied
/// inside a body ([`with_starting_capsa`]).
pub(crate) fn starting_capsa() -> Option<Vec<Reg>> {
    with_run(|s| s.starting_capsa.last().cloned())
}

/// Run `f`, a navigation a thread makes, with the thread's captures
/// in reach of the predicates on its way, and with a capture map of
/// its own. The captures a step's pattern comparison makes are kept
/// by node for the thread made of the node; that map was one for the
/// run, so a nested predicate read the stale capture of its
/// candidate node (`/books/*[::t == (/^(\w)/)] | (^/books/*[$1 =
/// "O"] @| count)` counted 1 on every thread), and the captures of a
/// path nested in a predicate landed on the outer step's threads.
/// The navigation's map is set aside for the span and put back.
pub(crate) fn with_enclosing_captures<R>(
    captures: &[String],
    named: &[(String, String)],
    f: impl FnOnce() -> R,
) -> R {
    let carried = !captures.is_empty() || !named.is_empty();
    // (an empty map is left where it stands: there is nothing to
    // set aside, and a new one was made and dropped at every read
    // of a relative path)
    let outer_map = with_run(|s| {
        if carried {
            s.enclosing_captures
                .push((captures.to_vec(), named.to_vec()));
        }
        (!s.walk_captures.is_empty()).then(|| std::mem::take(&mut s.walk_captures))
    });
    let out = f();
    with_run(|s| {
        match outer_map {
            Some(map) => s.walk_captures = map,
            None => s.walk_captures.clear(),
        }
        if carried {
            s.enclosing_captures.pop();
        }
    });
    out
}

/// The captures a predicate reads where its scope holds none: those
/// of the thread navigating the path it stands on (ruling
/// 2026-11-10: a nested predicate sees the outer thread's captures,
/// as it sees that thread's regulae).
pub(crate) fn enclosing_captures<R>(f: impl FnOnce(Option<&crate::pipeline::Captured>) -> R) -> R {
    with_run(|s| f(s.enclosing_captures.last()))
}

/// Run `f` under a fresh read frame and return what it read.
pub(crate) fn capture<T>(f: impl FnOnce() -> T) -> (T, Origins) {
    with_run(|s| s.reads.push(Origins::default()));
    let out = f();
    let origins = with_run(|s| s.reads.pop()).unwrap_or_default();
    (out, origins)
}

/// Run `f`, a test a navigation asks of a candidate node, with its
/// reads kept out of the origins of the value the path yields
/// (spec: Provenance of a Value, "the reads a predicate makes are
/// not origins: a condition's test … decide which value is produced,
/// not where it came from"). On the main path no frame is listening
/// and nothing is done. In a path that stands inside a command a
/// frame is, and the test's reads went into it: the title a nested
/// path picked by `[::pages = $_]` answered with the nodes of every
/// candidate the test was asked of, so "Odyssey" came from the
/// Iliad's node too (lang's finding of 2026-11-26). The mark of a
/// withheld property is not an origin and stays: a test over a
/// property the source withheld decides the value by it.
pub(crate) fn tested<T>(f: impl FnOnce() -> T) -> T {
    let listening = with_run(|s| {
        let listening = !s.reads.is_empty();
        if listening {
            s.reads.push(Origins::default());
        }
        listening
    });
    let out = f();
    if listening && with_run(|s| s.reads.pop()).is_some_and(|read| read.omitted) {
        note_omitted();
    }
    out
}

/// Run `f` under a frame that is dropped: a predicate's reads are
/// tests, not origins of the value being computed.
pub(crate) fn discard<T>(f: impl FnOnce() -> T) -> T {
    with_run(|s| s.reads.push(Origins::default()));
    let out = f();
    with_run(|s| s.reads.pop());
    out
}

/// One thing a read frame takes: a coordinate read, origins that an
/// inner frame had only counted, the mark of a withheld property.
/// Every write to a frame is one of these ([`take`]), so that what an
/// evaluation did to its frame can be recorded and done again to
/// another ([`capture_noted`], [`replay`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Noted {
    Read(Origin),
    Uncounted(u32),
    Omitted,
}

/// The innermost frame takes `noted`, if there is a frame; a
/// recording at that frame's depth keeps it.
fn take(s: &mut RunState, noted: Noted) {
    let depth = s.reads.len();
    let Some(top) = s.reads.last_mut() else {
        return;
    };
    match noted {
        Noted::Read(o) => top.insert(o),
        Noted::Uncounted(n) => top.more = top.more.saturating_add(n),
        Noted::Omitted => top.omitted = true,
    }
    if let Some((at, log)) = s.note_logs.last_mut()
        && *at == depth
    {
        log.push(noted);
    }
}

/// [`capture`], with what the frame took, one by one in order: the
/// origins are what an empty frame holds after them, and [`replay`]
/// does them to a frame that holds some already, which answers as if
/// `f` had run there. (A set of origins is bounded, the first eight
/// by name and the rest counted, so adding the captured set in one
/// piece is not the same as taking the notes in turn.)
pub(crate) fn capture_noted<T>(f: impl FnOnce() -> T) -> (T, Origins, Vec<Noted>) {
    with_run(|s| {
        s.reads.push(Origins::default());
        let depth = s.reads.len();
        s.note_logs.push((depth, Vec::new()));
    });
    let out = f();
    let (origins, notes) = with_run(|s| {
        let notes = s.note_logs.pop().map(|(_, n)| n).unwrap_or_default();
        (s.reads.pop().unwrap_or_default(), notes)
    });
    (out, origins, notes)
}

/// The innermost frame takes the notes of a recorded evaluation.
pub(crate) fn replay(notes: &[Noted]) {
    with_run(|s| {
        for n in notes {
            take(s, *n);
        }
    });
}

/// Record a node read into the innermost frame, if any.
pub(crate) fn note(position: Position) {
    with_run(|s| {
        let command = s.command;
        take(s, Noted::Read(Origin { position, command }));
    });
}

/// A value being read came from a property the source withheld
/// (spec: omitted data): the capture carries the mark.
pub(crate) fn note_omitted() {
    with_run(|s| take(s, Noted::Omitted));
}
/// Record a value's origins into the innermost frame, if any: each
/// of its coordinates in turn, then its count of the rest and its
/// mark (what [`Origins::union`] does).
pub(crate) fn note_all(o: &Origins) {
    with_run(|s| {
        if s.reads.is_empty() {
            return;
        }
        for k in &o.known {
            take(s, Noted::Read(*k));
        }
        if o.more > 0 {
            take(s, Noted::Uncounted(o.more));
        }
        if o.omitted {
            take(s, Noted::Omitted);
        }
    });
}

pub(crate) fn command_now() -> u32 {
    with_run(|s| s.command)
}

pub(crate) fn record_ref(id: String) {
    with_run(|s| {
        s.refs.insert(id);
    });
}

/// Record the HTML form of a drawing the run produced.
pub(crate) fn set_drawing_html(html: String) {
    with_run(|s| s.drawing_html = Some(html));
}

/// The HTML form of the last finished run's drawing, taken once.
pub(crate) fn take_drawing_html() -> Option<String> {
    FINISHED.with(|f| f.borrow_mut().drawing_html.take())
}

/// Drain the unresolved external references recorded since the
/// last clear: the identifiers of documents queries referenced
/// but could not reach.
pub(crate) fn take_refs() -> Vec<String> {
    FINISHED.with(|f| {
        std::mem::take(&mut f.borrow_mut().refs)
            .into_iter()
            .collect()
    })
}

/// What a query may reach outside the engine, held before the run.
/// The `sh(...)` command is retired and refused by its successor's
/// name. Every prefix a command carries names a linked library, whose
/// commands are checked against their synopsis here, or a mounted
/// environment: query text stays inert data by default, and a
/// `.quarb` file, a defs file or a macro can never run a program the
/// host did not mount.
pub(crate) fn gate(query: &Query, run: &RunOptions) -> crate::Result<()> {
    if uses_shell_query(query) && !run.shell_allowed() {
        return Err(crate::QuarbError::refused(
            "the sh(cmd) command is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)",
        ));
    }
    // Every prefix a command carries names a linked library or a
    // mounted environment. A library's commands are checked against
    // their synopsis here, before the run, and the library's
    // run-time requirement once; an environment must be mounted,
    // the mount being the opt-in granted from the host's side.
    let mut checked: Vec<String> = Vec::new();
    for (call, agg) in prefixed_calls(query) {
        let (prefix, name) = crate::pipeline::env::split_env(&call.name).expect("prefixed");
        if let Some(lib) = run.library(prefix) {
            if !checked.iter().any(|p| p == prefix) {
                lib.available().map_err(|why| {
                    crate::QuarbError::refused(format!(
                        "library '{prefix}' is not usable here: {why}"
                    ))
                })?;
                checked.push(prefix.to_string());
            }
            crate::pipeline::library::check(lib, name, &call, agg)
                .map_err(crate::QuarbError::refused)?;
        } else if let Some(env) = run.environment(prefix) {
            // a mounted directory of programs has the program before
            // anything runs, as the alias is mounted before anything
            // runs
            env.known(name)?;
        } else {
            // Not a linked library either: the same refusal names
            // the mount, which is the opt-in a user can grant; a
            // library's absence is the build's.
            // How one is mounted is the host's to say: the command
            // line's way where the host gives none (a notebook has
            // its own, a browser's session has no environment).
            let how = match &run.environment_pointer {
                Some(how) => how.replace("{alias}", prefix),
                None => format!(
                    "mount it from the command line ('{prefix}=exec:DIR', '{prefix}=shell:')"
                ),
            };
            return Err(crate::QuarbError::refused(format!(
                "environment '{prefix}' is not mounted; {how}"
            )));
        }
    }
    Ok(())
}

/// Every prefixed command of the query (`lib:name(…)`), with whether
/// it stands after the aggregation pipe.
pub(crate) fn prefixed_calls(q: &Query) -> Vec<(FnCall, bool)> {
    struct Calls(Vec<(FnCall, bool)>);
    impl visit::Visitor for Calls {
        fn command(&mut self, s: &Command) {
            match s {
                Command::Func(c) if crate::pipeline::env::split_env(&c.name).is_some() => {
                    self.0.push((c.clone(), false))
                }
                Command::Agg(c) if crate::pipeline::env::split_env(&c.name).is_some() => {
                    self.0.push((c.clone(), true))
                }
                _ => {}
            }
            visit::walk_command(self, s);
        }
    }
    let mut v = Calls(Vec::new());
    v.query(q);
    v.0
}

/// Whether the query names the shell anywhere a command can stand
/// (`sh(...)` or a backtick command), down to record fields, list
/// items, interpolation holes and macro-expanded bodies.
pub(crate) fn uses_shell_query(q: &Query) -> bool {
    struct Shell(bool);
    impl visit::Visitor for Shell {
        fn command(&mut self, s: &Command) {
            if matches!(s, Command::Func(c) | Command::Agg(c) if c.name == "sh") {
                self.0 = true;
            }
            visit::walk_command(self, s);
        }
    }
    let mut v = Shell(false);
    v.query(q);
    v.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run begun inside another numbers its own threads: the cells
    /// that stand beside a run are set aside while the inner one
    /// lasts and put back when it ends, the base handed and not yet
    /// taken among them.
    #[test]
    fn a_run_begun_inside_another_takes_none_of_its_cells() {
        let _outer = begin_run(None);
        let _items = items_of_thread(3);
        hand_ordinal_base(4);
        let _own = own_numbers();
        hand_ordinal_base(7);
        assert_eq!((items_of(), ordinal_base()), (Some(3), 4));
        {
            let _inner = begin_run(None);
            assert_eq!((items_of(), ordinal_base()), (None, 0));
            // the base handed outside is not the inner run's to take
            let _numbers = own_numbers();
            assert_eq!(ordinal_base(), 0);
        }
        assert_eq!((items_of(), ordinal_base()), (Some(3), 4));
        let _next = own_numbers();
        assert_eq!(ordinal_base(), 7);
    }
}
