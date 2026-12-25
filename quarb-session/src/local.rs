//! The in-process executor: materialize and query a [`Doc`] here.
//!
//! Serves both native (the full adapter fleet) and wasm (the
//! text-format subset) — the two differ only in which `Doc` variants
//! compile. A native executor may also carry its source spec, so a
//! `&N!` live reading can re-open the source and see current data.

use crate::doc::Doc;
use crate::{Cell, Executor};
use quarb::QueryResult;
use quarb::Value;

pub struct LocalExecutor {
    doc: Doc,
    /// The reference targets: external-reference identifier
    /// (fragment-stripped URL, for html) → mounted root, fed to
    /// the engine before each run so `::href-->` can land on a
    /// sibling source. See [`Doc::url_roots`].
    url_roots: std::collections::HashMap<String, quarb::NodeId>,
    /// The unresolved external references of the last run —
    /// documents queried but not mounted. The host may acquire
    /// them, remount, and re-run; the executor only reports.
    refs: std::cell::RefCell<Vec<String>>,
    /// The diagnostics the last run raised (spec: Diagnostics).
    diagnostics: std::cell::RefCell<Vec<quarb::Diagnostic>>,
    /// The HTML a drawing the last run closed in left beside its
    /// text (`@| tree`, `@| histogram`), for the rich form.
    drawing: std::cell::RefCell<Option<String>>,
    /// The provenance layer of the last run, one for each of its
    /// cells, where the session asked for it (`session(--prov)`).
    layers: std::cell::RefCell<Option<Vec<quarb::Layer>>>,
    /// The invocation instant `now()` denotes, bound once per session.
    now: (i64, u32),
    allow_shell: bool,
    /// The environments the host mounted (`go=exec:DIR`,
    /// `sh=shell:`), the namespaces `ALIAS:name(…)` reaches.
    environments: Vec<quarb::Environment>,
    /// The command libraries the host linked, and the Python
    /// modules it mounted as environments, bound as libraries under
    /// their aliases.
    libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    /// A `--model` file enriching the source with derived structure
    /// (wasm-safe — the playground uses it too).
    model: Option<quarb_model::Model>,
    /// The session memory (`| ,name`, `$,name`, `%,`): one per
    /// executor, outliving every query it runs.
    session: quarb::SessionMemory,
    /// The standing arbor's number ([`quarb::next_arbor`]): a node
    /// reference filed in the memory belongs to the arbor it was
    /// read from, and the memory outlives this executor where a host
    /// builds another over other sources (a mount, a re-read).
    arbor: u64,
    /// The source spec, kept so a `&N!` reading can re-materialize.
    /// `None` when the source can't be re-opened (wasm pasted text,
    /// which never drifts anyway).
    #[cfg(feature = "native")]
    respec: Option<(Vec<crate::MountSpec>, crate::Options)>,
    /// The name a provenance gives the session's one source where it
    /// is mounted alone, as the host that opened it says
    /// ([`LocalExecutor::with_apex_source`]; `quarb::Run::apex_source`).
    apex_name: Option<String>,
    /// Whether the session holds its lines to a budget
    /// ([`Executor::set_budgeted`]): a line is then priced by the
    /// engine's plan of it, and no statement goes ahead of that plan.
    #[cfg(feature = "native")]
    budgeted: std::cell::Cell<bool>,
}

impl LocalExecutor {
    /// The executor sharing a session memory with another (a remount
    /// keeps what the session pushed).
    pub fn with_session(mut self, session: quarb::SessionMemory) -> Self {
        self.session = session;
        self
    }

    /// The session memory this executor runs with.
    pub fn session(&self) -> quarb::SessionMemory {
        self.session.clone()
    }

    /// The executor whose one source, mounted alone, a provenance
    /// names `name` (spec: Data Provenance, "An apex mount has no name
    /// in a path, and a provenance names it all the same";
    /// `quarb::target::source_name` makes the name of a target). A
    /// host says it where it opened one source under no name. With
    /// none said, an executor that can read its source again names
    /// it from the mount it holds.
    pub fn with_apex_source(mut self, name: Option<String>) -> Self {
        self.apex_name = name;
        self
    }

    /// An executor over a fixed materialized `Doc` (no live re-read).
    pub fn new(doc: Doc, now: (i64, u32), allow_shell: bool) -> Self {
        Self {
            doc,
            url_roots: Default::default(),
            refs: Default::default(),
            diagnostics: Default::default(),
            drawing: Default::default(),
            layers: Default::default(),
            now,
            allow_shell,
            environments: Vec::new(),
            libraries: Vec::new(),
            #[cfg(feature = "native")]
            respec: None,
            apex_name: None,
            #[cfg(feature = "native")]
            budgeted: Default::default(),
            model: None,
            session: quarb::session_memory(),
            arbor: quarb::next_arbor(),
        }
    }

    /// The environments mounted for the session; a `shell:` one
    /// opens the shell gate as `--allow-shell` does.
    pub fn with_environments(mut self, environments: Vec<quarb::Environment>) -> Self {
        if environments.iter().any(|e| e.kind == quarb::EnvKind::Shell) {
            self.allow_shell = true;
        }
        self.environments = environments;
        self
    }

    /// The command libraries the session's queries reach by prefix:
    /// the linked ones and the Python modules mounted as
    /// environments.
    pub fn with_libraries(
        mut self,
        libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    ) -> Self {
        self.libraries = libraries;
        self
    }

    /// Register the reference targets (identifier → mounted root)
    /// the arrow may land on. See [`Doc::url_roots`].
    pub fn with_url_roots(mut self, map: std::collections::HashMap<String, quarb::NodeId>) -> Self {
        self.url_roots = map;
        self
    }

    /// Attach a `--model` file: the session runs every query against
    /// the enriched view.
    pub fn with_model(mut self, model: Option<quarb_model::Model>) -> Self {
        self.model = model;
        self
    }

    /// Hold the session's model against its sources, as every run
    /// under it does first: a host that takes a model in the middle
    /// of a session (a notebook's model cell) asks where it takes it.
    pub fn check_model(&self) -> anyhow::Result<()> {
        match &self.model {
            Some(model) => self.doc.check_model(model),
            None => Ok(()),
        }
    }

    /// A native executor that can re-materialize its source for a
    /// `&N!` live reading.
    #[cfg(feature = "native")]
    pub fn with_respec(
        doc: Doc,
        now: (i64, u32),
        allow_shell: bool,
        specs: Vec<crate::MountSpec>,
        opts: crate::Options,
    ) -> Self {
        Self {
            doc,
            url_roots: Default::default(),
            refs: Default::default(),
            diagnostics: Default::default(),
            drawing: Default::default(),
            layers: Default::default(),
            now,
            allow_shell,
            environments: Vec::new(),
            libraries: Vec::new(),
            respec: Some((specs, opts)),
            apex_name: None,
            budgeted: Default::default(),
            model: None,
            session: quarb::session_memory(),
            arbor: quarb::next_arbor(),
        }
    }
}

/// Run one query against a `Doc`, rendering its result to [`Cell`]s
/// and reporting the unresolved references.
type Ran = (
    Vec<Cell>,
    Vec<String>,
    Vec<quarb::Diagnostic>,
    Option<String>,
);

fn run_doc(doc: &Doc, query: &str, run: &quarb::Run) -> anyhow::Result<Ran> {
    let out = doc.run(query, run).map_err(anyhow::Error::new)?;
    let cells = match out.result {
        QueryResult::Nodes(nodes) => nodes
            .into_iter()
            .map(|n| Cell::Node(doc.render(n)))
            .collect(),
        QueryResult::Values(values) => values.into_iter().map(Cell::Value).collect(),
    };
    Ok((cells, out.refs, out.diagnostics, out.html))
}

/// [`run_doc`], against a model-enriched view.
fn run_doc_modeled(
    doc: &Doc,
    query: &str,
    run: &quarb::Run,
    model: &quarb_model::Model,
) -> anyhow::Result<Ran> {
    let out = doc
        .run_modeled(query, run, model)
        .map_err(anyhow::Error::new)?;
    let cells = match out.result {
        QueryResult::Nodes(nodes) => nodes
            .into_iter()
            .map(|n| Cell::Node(doc.render_modeled(n, model)))
            .collect(),
        QueryResult::Values(values) => values.into_iter().map(Cell::Value).collect(),
    };
    Ok((cells, out.refs, out.diagnostics, out.html))
}

/// How an environment is mounted, said by a session that runs in a
/// browser: it is not.
const BROWSER_ENVIRONMENTS: &str = "a browser's session mounts no environment: run the query \
     with qua or quai, where '{alias}=exec:DIR' or '{alias}=shell:' mounts one";

impl LocalExecutor {
    /// The options every query of this session runs under: the
    /// session's instant and shell gate, the registered reference
    /// targets, the ambient bonds.
    fn run_opts(&self) -> quarb::Run {
        self.run_opts_over(self.arbor)
    }

    /// [`run_opts`](Self::run_opts) for a run over the arbor of this
    /// number: the standing one's, or that of one read anew.
    fn run_opts_over(&self, arbor: u64) -> quarb::Run {
        quarb::Run {
            arbor: Some(arbor),
            now: Some(self.now),
            allow_shell: self.allow_shell,
            environments: self.environments.clone(),
            libraries: self.libraries.clone(),
            ref_targets: self.url_roots.clone(),
            session: Some(self.session.clone()),
            // (a file at the apex answers its modification time as
            // its nodes' instant, as one under a name does through
            // the mount: read at each run, as the mount reads it)
            #[cfg(feature = "native")]
            apex_modified: self.apex_modified(),
            apex_source: self.apex_source(),
            debug: self.session.borrow().diagnostics == quarb::Severity::Debug,
            // a browser's session has no command line and mounts
            // no environment
            environment_pointer: cfg!(target_arch = "wasm32")
                .then(|| BROWSER_ENVIRONMENTS.to_string()),
            ..quarb::Run::ambient()
        }
    }
}

/// A run's diagnostics behind what the mounts raised and no run has
/// told yet (a sheet a workbook could not read): told with the first
/// line the session reports, once. `account` is what was told of the
/// line before the engine ran (the planner's account of a statement
/// sent to the source), which stands between the two, as the
/// reference tool reports it.
fn told_with(
    account: Vec<quarb::Diagnostic>,
    diagnostics: Vec<quarb::Diagnostic>,
) -> Vec<quarb::Diagnostic> {
    let mut told = quarb::take_at_mount();
    told.extend(account);
    told.extend(diagnostics);
    told
}

impl LocalExecutor {
    /// When the file of the apex mount was last modified: the
    /// session's one source, where it has no name and is a file.
    #[cfg(feature = "native")]
    fn apex_modified(&self) -> Option<(i64, u32)> {
        match self.respec.as_ref()?.0.as_slice() {
            [one] if one.name.is_none() => quarb::source_modified(&one.path.display().to_string()),
            _ => None,
        }
    }

    /// The name a provenance gives the session's one source mounted
    /// alone: the one the host said, else that of the one mount the
    /// session can read again, where it has no name.
    fn apex_source(&self) -> Option<String> {
        if self.apex_name.is_some() {
            return self.apex_name.clone();
        }
        #[cfg(feature = "native")]
        if let Some(([one], _)) = self.respec.as_ref().map(|(specs, o)| (specs.as_slice(), o))
            && one.name.is_none()
        {
            return Some(quarb::target::source_name(&one.path.display().to_string()));
        }
        None
    }

    /// Whether a run of `query` is asked for the place in its layer,
    /// the source, the path and the identifier of each entry: the
    /// session's setting as the line starts (`session(--prov)`),
    /// unless the line is headed by the statement that says
    /// otherwise.
    fn place_asked(&self, query: &str) -> bool {
        quarb::layer_asked(query, self.session.borrow().prov)
    }

    /// The digests a run of `query` is asked for with each entry:
    /// the session's settings as the line starts, with what a
    /// statement at the line's head says of each.
    fn digests_asked(&self, query: &str) -> quarb::EntryDigests {
        quarb::digests_asked(query, self.session.borrow().digests)
    }

    /// Whether a run of `query` is asked for the provenance layer:
    /// for the place, or for a digest, which is one layer whatever
    /// was asked (spec: The Provenance Layer).
    fn layer_asked(&self, query: &str) -> bool {
        self.place_asked(query) || self.digests_asked(query).any()
    }

    /// What keeps a line from sending a statement to its source, as
    /// the reference tool names it for a one-shot run
    /// (`OPTION_NOT_PUSHED`): a model, whose view the statement
    /// would not see; a budget, which prices the engine's plan; the
    /// provenance layer, under which the query is not pushed whole
    /// (its rows would have no node behind them) and a filter of the
    /// store may still go ahead.
    #[cfg(feature = "native")]
    fn pushdown_off(&self, query: &str) -> Option<&'static str> {
        if self.model.is_some() {
            Some("--model")
        } else if self.budgeted.get() {
            Some("--budget")
        } else if self.layer_asked(query) {
            Some("--prov")
        } else {
            None
        }
    }

    /// One line run over `doc`, the standing one or one read anew.
    ///
    /// Over a relational source mounted alone the line goes through
    /// the ladder a one-shot run of it climbs
    /// (`quarb_open::ladder::Statements`; `SQL-OPTIMIZATION.md`,
    /// section 7, item 6; the user's ruling of 2026-12-21 on IM104,
    /// "(a)": a session sends statements as one-shot `qua` does, and
    /// the rows it holds stay as they were read). Where that run
    /// would answer by a whole plan, the line's answer is the
    /// statement's, and nothing of the source is read into the
    /// session. Where it would send the line's leading conditions
    /// ahead of a scan, the engine runs over the source with them
    /// sent ahead. Anything else is the engine's over what the
    /// session holds and reads, as every line was. The planner's
    /// account stands in front of what the run tells.
    ///
    /// Where the run met the database and what the session holds of
    /// it parted, the line is told so behind its other diagnostics
    /// ("if an inconsistency is detected, a warning should be issued
    /// suggesting to remount the db as the catalog might be stale").
    /// A line that the engine refused has no diagnostics beside its
    /// error, so the words follow the refusal's own.
    fn run_on(&self, doc: &Doc, query: &str, arbor: u64) -> anyhow::Result<Vec<Cell>> {
        #[cfg(feature = "native")]
        if let Some(door) = doc.statements() {
            use quarb_open::ladder::{Opts, Stood, take_account};
            let opts = Opts {
                off: self.pushdown_off(query),
                // (the door knows its own mount's grafts)
                grafts_json2: false,
                debug: self.session.borrow().diagnostics == quarb::Severity::Debug,
            };
            let stood = door.ask(query, &opts);
            let mut account = take_account();
            if let Stood::Answered { values, told_after } = stood {
                account.extend(told_after);
                account.extend(door.done());
                *self.layers.borrow_mut() = None;
                *self.refs.borrow_mut() = Vec::new();
                *self.diagnostics.borrow_mut() = told_with(account, Vec::new());
                *self.drawing.borrow_mut() = None;
                return Ok(values.into_iter().map(Cell::Value).collect());
            }
            // (what the planner's account warned of, for a line the
            // engine then refuses)
            let warned = account
                .iter()
                .find(|d| d.code == quarb_open::ladder::SOURCE_CHANGED)
                .cloned();
            let ran = self.run_engine(doc, query, arbor, account);
            let met = door.done();
            return match ran {
                Ok(cells) => {
                    self.diagnostics.borrow_mut().extend(met);
                    Ok(cells)
                }
                Err(e) => Err(refused_beside(e, met.first().or(warned.as_ref()))),
            };
        }
        self.run_engine(doc, query, arbor, Vec::new())
    }

    /// [`run_on`](Self::run_on), the engine's part: through the
    /// model where the session has one, and what the run left (its
    /// unresolved references, its diagnostics, its drawing) kept as
    /// the line's own. `account` is what was told of the line before
    /// the engine ran, in front of the run's own.
    fn run_engine(
        &self,
        doc: &Doc,
        query: &str,
        arbor: u64,
        account: Vec<quarb::Diagnostic>,
    ) -> anyhow::Result<Vec<Cell>> {
        // (the digests an entry of a provenance bears are the run's
        // to say, in a layer and in a query's own read of one)
        let run = quarb::Run {
            entry_digests: self.digests_asked(query),
            ..self.run_opts_over(arbor)
        };
        *self.layers.borrow_mut() = None;
        // The provenance layer, where the session asks for it as the
        // line starts or the line is headed by the statement that
        // does (spec: The Provenance Layer): the traced run, whose
        // answer is the plain run's, with each result's layer kept
        // beside the cells for the host to show.
        if self.layer_asked(query) {
            let ran = doc
                .run_layered(query, &run, self.model.as_ref(), self.place_asked(query))
                .map_err(anyhow::Error::new)?;
            *self.refs.borrow_mut() = ran.refs;
            *self.diagnostics.borrow_mut() = told_with(account, ran.diagnostics);
            *self.drawing.borrow_mut() = None;
            *self.layers.borrow_mut() = Some(ran.layers);
            return Ok(ran.cells);
        }
        let (cells, refs, diagnostics, drawing) = if let Some(model) = &self.model {
            run_doc_modeled(doc, query, &run, model)?
        } else {
            run_doc(doc, query, &run)?
        };
        *self.refs.borrow_mut() = refs;
        *self.diagnostics.borrow_mut() = told_with(account, diagnostics);
        *self.drawing.borrow_mut() = drawing;
        Ok(cells)
    }
}

/// A line's refusal beside what its run met of a database that has
/// moved under the session ([`quarb_open::ladder::SOURCE_CHANGED`]):
/// the engine's error with the warning's words after its own, where
/// there is one. A refused line shows no diagnostic but its error,
/// and a read that the database refused because the session's
/// catalog is stale is the case the warning is for.
#[cfg(feature = "native")]
fn refused_beside(e: anyhow::Error, met: Option<&quarb::Diagnostic>) -> anyhow::Error {
    let Some(warning) = met else {
        return e;
    };
    match e.downcast::<quarb::QuarbError>() {
        Ok(refusal) => {
            // (a refusal's line has no tail, so the lead's advice is
            // said in words)
            let after = format!(
                "{}; {}: {}",
                refusal.hint().unwrap_or(""),
                warning.message,
                quarb_open::ladder::REMOUNT_SAID
            );
            refusal.with_hint(after).into()
        }
        Err(e) => e,
    }
}

impl Executor for LocalExecutor {
    fn session_memory(&self) -> Option<quarb::SessionMemory> {
        Some(self.session.clone())
    }
    fn origins_at_stake(&self) -> bool {
        self.session.borrow().holds_origins_of(self.arbor)
    }
    #[cfg(feature = "native")]
    fn set_budgeted(&self, budgeted: bool) {
        self.budgeted.set(budgeted);
    }
    fn run(&self, query: &str) -> anyhow::Result<Vec<Cell>> {
        self.run_on(&self.doc, query, self.arbor)
    }

    fn drawing_html(&self) -> Option<String> {
        self.drawing.borrow().clone()
    }

    fn layers(&self) -> Option<Vec<quarb::Layer>> {
        self.layers.borrow().clone()
    }

    fn run_rich(&self, query: &str) -> anyhow::Result<(Vec<Cell>, Option<String>)> {
        let mode = self.session.borrow().pretty;
        // Under the provenance layer the lines are the form: each
        // result with where it was read under it, which a grid
        // has no place for.
        if self.layer_asked(query) {
            return Ok((self.run(query)?, None));
        }
        // a `@| pretty` closing: the record stream's grid, as before
        if quarb::closes_with_table(query) {
            let (cells, grid) = self.run_table(query)?;
            let html = quarb::rich::html_of(&[], grid.as_deref(), None, mode);
            return Ok((cells, html));
        }
        let cells = self.run(query)?;
        let values: Vec<Value> = cells
            .iter()
            .filter_map(|c| match c {
                Cell::Value(v) => Some(v.clone()),
                Cell::Node(_) => None,
            })
            .collect();
        let drawing = self.drawing.borrow().clone();
        let html = quarb::rich::html_of(&values, None, drawing.as_deref(), mode);
        Ok((cells, html))
    }

    fn refs(&self) -> Vec<String> {
        self.refs.borrow().clone()
    }

    fn diagnostics(&self) -> Vec<quarb::Diagnostic> {
        self.diagnostics.borrow().clone()
    }

    fn run_fresh(&self, query: &str) -> anyhow::Result<Vec<Cell>> {
        #[cfg(feature = "native")]
        if let Some((specs, opts)) = &self.respec {
            let fresh = match specs.as_slice() {
                [one] if one.name.is_none() => Doc::open_spec(one, opts)?,
                many => Doc::mount_specs(many, opts)?,
            };
            // The live reading runs as any line does. It never went
            // through the model, so `&N!` of a line that reads a
            // model's role answered 0; and it kept the cells alone,
            // so the diagnostics shown after it were the line
            // before's.
            // (an arbor of its own: a node reference the session
            // filed from the standing one is none of this one's)
            return self.run_on(&fresh, query, quarb::next_arbor());
        }
        self.run(query)
    }

    fn complete(&self, text: &str, cursor: usize) -> Vec<quarb::complete::Candidate> {
        quarb::complete::complete_with(text, cursor, self.doc.base_dyn())
    }

    fn run_table(&self, query: &str) -> anyhow::Result<(Vec<Cell>, Option<String>)> {
        // (and under the provenance layer the run hands its results
        // with their layer: the closing command's one text has one
        // list, spec: The Provenance Layer)
        if self.model.is_some() || self.layer_asked(query) {
            return Ok((self.run(query)?, None));
        }
        *self.layers.borrow_mut() = None;
        let run = self.run_opts();
        let out = self
            .doc
            .run_rendering(query, &run)
            .map_err(anyhow::Error::new)?;
        *self.refs.borrow_mut() = out.refs;
        *self.diagnostics.borrow_mut() = told_with(Vec::new(), out.diagnostics);
        let Some(closing) = out.closing.filter(|c| !c.csv) else {
            // Not a table after all (a csv, or no closing command):
            // the rows as the run would have printed them.
            let cells = match out.result {
                QueryResult::Nodes(nodes) => nodes
                    .into_iter()
                    .map(|n| Cell::Node(self.doc.render(n)))
                    .collect(),
                QueryResult::Values(values) => values.into_iter().map(Cell::Value).collect(),
            };
            return Ok((cells, None));
        };
        let rows = self.doc.table_rows(out.result, &closing.columns);
        // The two grids under the command's options, as the tool
        // draws its closing table (the backlog's WI139): the digits,
        // the grid's own locale and its grouping. The session prints
        // under no locale of its own. (The plain grid was drawn, and
        // no option read.)
        let (text, html) = closing.drawn(&rows, None);
        Ok((vec![Cell::Value(Value::Str(text))], Some(html)))
    }

    fn plan(
        &self,
        query: &str,
        budget: Option<&quarb::plan::Budget>,
    ) -> anyhow::Result<quarb::plan::Plan> {
        // Under a model the plan is the modelled view's, the one the
        // line runs over. (It was refused, "planning over a --model
        // session is not supported yet", so `quai --budget … --model
        // …` refused every line, where `qua --budget … --model …`
        // answers. The review of 2026-12-17, frontends B14.)
        if let Some(model) = &self.model {
            return Ok(self
                .doc
                .plan_modeled(query, &self.run_opts(), budget, model)?);
        }
        Ok(self.doc.plan(query, &self.run_opts(), budget)?)
    }

    fn export(&self, query: &str, kind: &str) -> anyhow::Result<String> {
        if self.model.is_some() {
            anyhow::bail!("rendered export over a --model session is not supported yet");
        }
        self.doc.export(query, &self.run_opts(), kind)
    }
}
