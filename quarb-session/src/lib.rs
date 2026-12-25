//! The backend-agnostic interactive Quarb session.
//!
//! The session logic — the `&N` / `&N!` / `&N=` fragment history, its
//! resolution, and rendering coordination — is pure and depends on
//! two pluggable seams:
//!
//! - an [`Executor`]: where the arbor materializes and queries run.
//!   [`LocalExecutor`] runs in-process (the native full fleet, or the
//!   wasm text-format subset); a daemon executor (native, elsewhere)
//!   proxies to a resident process.
//! - a [`Store`]: where the session's durable state persists — a file
//!   store on native, a browser store (localStorage) on wasm, or
//!   [`MemStore`] for none.
//!
//! Results cross those seams as [`Cell`]s — node results already
//! rendered to their locator string, value results keeping their
//! type — because a raw `NodeId` is meaningless across a socket or
//! the JS boundary.

pub mod doc;
mod local;
mod session;
mod source;
mod store;

pub use doc::{Doc, Layered, Options};

/// One mount source: a path, optionally under an explicit mount name
/// (the `NAME=TARGET` spelling); unnamed sources mount under their
/// file stem.
#[derive(Clone, Debug)]
pub struct MountSpec {
    pub name: Option<String>,
    pub path: std::path::PathBuf,
}

impl MountSpec {
    /// A mount a statement names (`mount NAME=target`): the name as
    /// the statement gives it. A mount name is an identifier, which
    /// admits a dot (`library.json`); the command line's `NAME=TARGET`
    /// reading ([`MountSpec::parse`]) is narrower and must not read a
    /// statement's name back.
    pub fn stated(name: &str, target: &str) -> MountSpec {
        MountSpec {
            name: Some(name.to_string()),
            path: std::path::PathBuf::from(target),
        }
    }

    /// A mount string's name and target (the user's rulings of
    /// 2026-12-01): `NAME=TARGET` where what stands before the first
    /// `=` is a name a bare path step spells, else the whole as the
    /// target. Read by the text alone, as `qua` reads it
    /// (`quarb_open::split_alias`): this reader took a narrower set
    /// of names than qua's and, unlike it, never asked whether the
    /// text named a file.
    pub fn parse(arg: &str) -> MountSpec {
        if let Some((name, target)) = arg.split_once('=')
            && !target.is_empty()
            && quarb::bare_step_spells(name)
        {
            return MountSpec {
                name: Some(name.to_string()),
                path: std::path::PathBuf::from(target),
            };
        }
        MountSpec {
            name: None,
            path: std::path::PathBuf::from(arg),
        }
    }

    /// The mount as it is written, `NAME=TARGET` or the target
    /// alone: what a source that does not open is named by.
    pub fn written(&self) -> String {
        match &self.name {
            Some(name) => format!("{name}={}", self.path.display()),
            None => self.path.display().to_string(),
        }
    }
}
pub use local::LocalExecutor;
/// The rules of mounting in a live session, the engine's own: one
/// writing for the terminal's session, the browser's and the
/// notebook's.
pub use quarb::mounting;
pub use session::{Read, Reader, Session, embedded_ref, history_head, retired_suffix};

/// What this build of the session reads, by the features it was
/// built with: the words a host's `version` says. (The browser's
/// session wrote the sentence by hand, where a change of its
/// features would not move it.)
pub fn readers() -> Vec<&'static str> {
    let mut readers = vec!["the text formats"];
    if cfg!(feature = "sqlite") {
        readers.push("SQLite");
    }
    if cfg!(feature = "xlsx") {
        readers.push("workbooks");
    }
    if cfg!(feature = "archives") {
        readers.push("archives");
    }
    if cfg!(feature = "docx") {
        readers.push("docx");
    }
    if cfg!(feature = "odt") {
        readers.push("odt");
    }
    readers
}
pub use source::Source;
#[cfg(feature = "native")]
pub use store::FileStore;
pub use store::{MemStore, SessionState, Store};

use quarb::Value;

/// One result row, rendered so it can cross a process or JS boundary:
/// a node as its locator string, a value keeping its type.
#[derive(Clone, Debug)]
pub enum Cell {
    Node(String),
    Value(Value),
}

impl Cell {
    /// The line as printed in a terminal.
    pub fn display(&self) -> String {
        match self {
            Cell::Node(s) => s.clone(),
            // The Quarb form for a record or list, bare scalars
            // — what qua prints.
            Cell::Value(v) => v.display_form(),
        }
    }

    /// The line under a session's settings: a value the setting
    /// covers prints through `pretty` (`session(--pretty=…)`, draft
    /// 166), the rest as `display`.
    pub fn display_in(&self, session: Option<&quarb::SessionMemory>) -> String {
        if let (Cell::Value(v), Some(memory)) = (self, session) {
            let (mode, precision) = {
                let s = memory.borrow();
                (s.pretty, s.precision)
            };
            if mode.applies(v) {
                return quarb::pretty_value(v, precision);
            }
        }
        self.display()
    }
}

/// A line's results as a session prints them, one text for each
/// cell: the cell as `show` prints it and, where the session asked
/// for the provenance layer (`session(--prov)`; spec: The Provenance
/// Layer), under it a line for each list of the cell's layer, as the
/// reference tool prints them under `--prov`
/// ([`quarb::Layer::printed`]). `layers` is the run's
/// ([`Executor::layers`]), one for each cell in their order.
pub fn printed_with(
    cells: &[Cell],
    layers: Option<&[quarb::Layer]>,
    show: impl Fn(&Cell) -> String,
) -> Vec<String> {
    let layers = layers.filter(|layers| layers.len() == cells.len());
    cells
        .iter()
        .enumerate()
        .map(|(i, cell)| {
            let mut text = show(cell);
            for line in layers.map(|l| l[i].printed()).unwrap_or_default() {
                text.push('\n');
                text.push_str(&line);
            }
            text
        })
        .collect()
}

/// The materialization + query substrate. Implementations run a query
/// against a standing arbor and return rendered [`Cell`]s.
///
/// `query` is the whole text to run — the session prepends its fragment
/// table (`def &N: …;`) so history resolves inline, which also lets it
/// cross a process boundary (the daemon) as plain text.
pub trait Executor {
    fn run(&self, query: &str) -> anyhow::Result<Vec<Cell>>;

    /// The session memory the executor runs with, when it keeps one
    /// (the local executor does; a daemon's lives in the daemon).
    fn session_memory(&self) -> Option<quarb::SessionMemory> {
        None
    }

    /// Whether the memory holds a value filed with origins of the
    /// reading this executor stands over: such a value answers none
    /// once a host replaces the executor, and the host says so
    /// (spec: Diagnostics, SOURCES_REMOUNTED).
    fn origins_at_stake(&self) -> bool {
        false
    }

    /// Whether the session holds its lines to a budget: told by the
    /// session where one is set or lifted, and where an executor
    /// takes another's place. An executor that sends a line's
    /// statement to its source ahead of the engine sends none under a
    /// budget, which prices the engine's plan of the line. Nothing
    /// by default.
    fn set_budgeted(&self, _budgeted: bool) {}

    /// The unresolved external references the last `run` recorded:
    /// identifiers (URLs, for html) of documents queries referenced
    /// (`::href-->`) but could not reach. The engine performs no IO
    /// — the host may acquire these, remount, and re-run the line.
    /// Empty by default.
    fn refs(&self) -> Vec<String> {
        Vec::new()
    }

    /// The provenance layer of the last `run`, one for each of its
    /// cells in their order, where the session asked for it
    /// (`session(--prov)`; spec: The Provenance Layer). `None` where
    /// it did not, and by default: a host shows it under each result
    /// ([`layer_lines`]).
    fn layers(&self) -> Option<Vec<quarb::Layer>> {
        None
    }

    /// The warnings and infos the last `run` raised beside its
    /// answer (spec: Diagnostics), in raising order; empty by
    /// default. An error is the `Err` itself.
    fn diagnostics(&self) -> Vec<quarb::Diagnostic> {
        Vec::new()
    }

    /// Run against a *freshly re-materialized* source — the `&N!`
    /// live reading. The default re-runs against the standing arbor
    /// (an immutable source never drifts); executors that can re-open
    /// the source override it so a live reading sees current data,
    /// diverging from the frozen `&N=`.
    fn run_fresh(&self, query: &str) -> anyhow::Result<Vec<Cell>> {
        self.run(query)
    }

    /// Run a query and render its results as exportable markup
    /// (`md`, `html`, `txt`) — structural through the text-level
    /// vocabulary for node results, projection lines otherwise.
    /// Unsupported by default.
    fn export(&self, _query: &str, _kind: &str) -> anyhow::Result<String> {
        anyhow::bail!("this session's executor does not support rendered export")
    }

    /// A query whose closing command is `@| pretty`, run with that
    /// command taken off: the table's text as one cell, and the
    /// HTML grid ([`quarb::table_html`]) the browser hosts render
    /// — the rule being that such a result is the grid everywhere a
    /// page can draw one. The default runs the query as it stands
    /// and renders no grid (a daemon prints text).
    fn run_table(&self, query: &str) -> anyhow::Result<(Vec<Cell>, Option<String>)> {
        Ok((self.run(query)?, None))
    }

    /// Run a query and hand back its rich form beside the cells
    /// (the rendering rule, 2026-11-09; [`quarb::rich`]): under the
    /// session's `--pretty` setting a table value is its grid, a
    /// record stream closed by `@| pretty` the grid, a drawing its
    /// HTML, and under `always` a bare record or a list of scalars a
    /// grid too; `None` keeps the text. The default knows no setting
    /// and renders nothing (a daemon prints text); the local executor
    /// overrides it.
    fn run_rich(&self, query: &str) -> anyhow::Result<(Vec<Cell>, Option<String>)> {
        Ok((self.run(query)?, None))
    }

    /// The HTML a drawing the last `run` closed in left beside its
    /// text (`@| tree`, `@| histogram`); `None` by default.
    fn drawing_html(&self) -> Option<String> {
        None
    }

    /// The static plan of a query, priced by the standing arbor —
    /// each step's estimate from the opened adapters (a parsed
    /// arbor counts its nodes, a store asks its statistics); under
    /// a budget the estimators stop counting at its cap. Unsupported
    /// by default: a daemon runs the query where it stands.
    fn plan(
        &self,
        _query: &str,
        _budget: Option<&quarb::plan::Budget>,
    ) -> anyhow::Result<quarb::plan::Plan> {
        anyhow::bail!("this session's executor does not plan")
    }

    /// Tab-completion candidates at a byte cursor. The default
    /// answers the syntax tier (the stdlib registry needs no
    /// adapter), so even a daemon-backed session completes
    /// command names; executors with a live arbor override this
    /// with the data tier — real children, real annotations.
    fn complete(&self, text: &str, cursor: usize) -> Vec<quarb::complete::Candidate> {
        quarb::complete::complete(text, cursor)
    }
}

#[cfg(feature = "native")]
mod daemon;
#[cfg(feature = "native")]
pub use daemon::DaemonExecutor;

#[cfg(test)]
mod mount_spec_tests {
    use super::MountSpec;

    #[test]
    fn name_target_splits() {
        let spec = MountSpec::parse("t=data/titanic.csv");
        assert_eq!(spec.name.as_deref(), Some("t"));
        assert_eq!(spec.path.to_str(), Some("data/titanic.csv"));
        let spec = MountSpec::parse("births-2=x.json");
        assert_eq!(spec.name.as_deref(), Some("births-2"));
    }

    #[test]
    fn a_stated_mount_keeps_its_name() {
        // a name is what a bare path step spells: it may hold a
        // dot, in a statement and in a mount string alike (the
        // command line's reading took a dot for path text)
        let spec = MountSpec::stated("library.json", "data/library.json.gz");
        assert_eq!(spec.name.as_deref(), Some("library.json"));
        assert_eq!(spec.path.to_str(), Some("data/library.json.gz"));
        assert_eq!(
            MountSpec::parse("library.json=x.json").name.as_deref(),
            Some("library.json")
        );
    }

    #[test]
    fn bare_paths_stay_bare() {
        for arg in [
            "titanic.csv",
            "git:.",
            // a left side that isn't a plain mount name is path text
            "a/b=c.json",
            "=x.json",
            "name=",
        ] {
            let spec = MountSpec::parse(arg);
            assert!(spec.name.is_none(), "{arg} should !split");
            assert_eq!(spec.path.to_str(), Some(arg));
        }
    }
}
