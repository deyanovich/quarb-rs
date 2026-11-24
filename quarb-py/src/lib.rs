//! Python bindings for the Quarb engine via PyO3 / maturin.
//!
//! The Rust extension module `quarb._quarb`. The user-facing API is
//! the `quarb` module (dist: quarb); `python/quarb/__init__.py`
//! re-exports from this module. See the project README for usage.
//!
//! Two layers:
//!
//! - The pythonic layer: [`loads`] / [`load`] parse once into a
//!   [`Document`], whose `values` / `value` / `records` / `nodes`
//!   return *typed* results — ints, floats, `datetime`,
//!   `timedelta`, [`Quantity`], dicts for records — via
//!   [`value_to_py`].
//! - The string-faithful layer: [`run`] / [`run_file`] mirror the
//!   qua CLI exactly (result lines as strings; node results render
//!   through the adapter's pointer/locator).
//!
//! Errors surface as Python `ValueError` with the engine's message
//! — no envelopes. The shell command stays gated: the run never
//! opens it, so `sh()` / backticks fail with the engine's normal
//! gate error. The native target has a clock, so the
//! invocation instant for `now()` is `SystemTime::now()` at call
//! time.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use pyo3::IntoPyObjectExt;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use quarb::AstAdapter;
use quarb::{NodeId, QueryResult, Value};
use quarb_pyvalue::{Quantity, value_to_py};

/// The invocation instant for `now()`, as (seconds, subsecond
/// nanoseconds) since the Unix epoch.
fn now_parts() -> (i64, u32) {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        // A pre-epoch system clock; practically unreachable.
        Err(e) => (-(e.duration().as_secs() as i64), 0),
    }
}

/// A parsed input: one variant per adapter family. JSON-model
/// formats (json/yaml/toml) render node results as pointers, the
/// rest as locators — the same rendering the qua CLI uses.
enum Doc {
    Json(quarb_json::JsonAdapter),
    Csv(quarb_csv::CsvAdapter),
    Xml(quarb_xml::XmlAdapter),
    Html(quarb_html::HtmlAdapter),
    Text(quarb_text::TextModel),
    Mount(quarb_mount::MountAdapter),
    Remote(Dyn),
}

/// A name-path locator built from the adapter trait alone
/// (`parent`/`name`) — used for the mount adapter, whose per-source
/// render functions the CLI threads through but Python doesn't keep.
fn generic_locator<A: AstAdapter>(a: &A, node: NodeId) -> String {
    let mut parts = Vec::new();
    let mut cur = Some(node);
    while let Some(n) = cur {
        if let Some(nm) = a.name(n) {
            parts.push(nm);
        }
        cur = a.parent(n);
    }
    parts.reverse();
    format!("/{}", parts.join("/"))
}

impl Doc {
    fn parse(input: &str, format: &str) -> Result<Doc, String> {
        match format {
            "json" => quarb_json::JsonAdapter::parse(input)
                .map(Doc::Json)
                .map_err(|e| format!("parsing JSON: {e}")),
            // The property reading: containers are nodes, scalars
            // are properties.
            "json2" => quarb_json::JsonAdapter::parse_as(input, quarb_json::Reading::Property)
                .map(Doc::Json)
                .map_err(|e| format!("parsing JSON: {e}")),
            "jsonl" | "ndjson" => quarb_json::JsonAdapter::parse_lines(input)
                .map(Doc::Json)
                .map_err(|e| format!("parsing JSONL: {e}")),
            "yaml" => quarb_yaml::parse(input)
                .map(Doc::Json)
                .map_err(|e| format!("parsing YAML: {e}")),
            "toml" => quarb_toml::parse(input)
                .map(Doc::Json)
                .map_err(|e| format!("parsing TOML: {e}")),
            // The property reading of YAML and of TOML, under their
            // own names (ruling 2026-11-12).
            "yaml2" => quarb_yaml::parse_as(input, quarb_json::Reading::Property)
                .map(Doc::Json)
                .map_err(|e| format!("parsing YAML: {e}")),
            "toml2" => quarb_toml::parse_as(input, quarb_json::Reading::Property)
                .map(Doc::Json)
                .map_err(|e| format!("parsing TOML: {e}")),
            "csv" | "tsv" => {
                let delim = if format == "tsv" { b'\t' } else { b',' };
                quarb_csv::CsvAdapter::parse_with_delimiter(input, delim)
                    .map(Doc::Csv)
                    .map_err(|e| format!("parsing CSV: {e}"))
            }
            "xml" => quarb_xml::XmlAdapter::parse(input)
                .map(Doc::Xml)
                .map_err(|e| format!("parsing XML: {e}")),
            "html" => Ok(Doc::Html(quarb_html::HtmlAdapter::parse(input))),
            "markdown" => Ok(Doc::Html(quarb_markdown::parse(input))),
            // The text level: the shared section/paragraph
            // vocabulary, produced per source format ("text" is
            // plain text — blank-line paragraphs).
            "text-html" => Ok(Doc::Text(quarb_text_html::parse(input))),
            "text-markdown" => Ok(Doc::Text(quarb_text_markdown::parse(input))),
            "text" => Ok(Doc::Text(quarb_text::TextModel::parse_plain(input))),
            // A treebank: as a document, and as a corpus with its
            // own tokens.
            "conllu" => quarb_text::TextModel::parse_conllu_text(input)
                .map(Doc::Text)
                .map_err(|e| format!("reading CoNLL-U: {e}")),
            "corpus-conllu" => quarb_text::TextModel::parse_conllu_corpus(input)
                .map(Doc::Text)
                .map_err(|e| format!("reading CoNLL-U: {e}")),
            // The corpus reading: the same three, tokenized.
            "corpus-html" | "corpus-markdown" | "corpus" => {
                let mut model = match format {
                    "corpus-html" => quarb_text_html::parse(input),
                    "corpus-markdown" => quarb_text_markdown::parse(input),
                    _ => quarb_text::TextModel::parse_plain(input),
                };
                model.tokenize();
                Ok(Doc::Text(model))
            }
            // The code level: identifiers as names; the format
            // name carries the language.
            "code-rust" => quarb_code::CodeModel::parse(input, "rs")
                .map(Doc::boxed_code)
                .map_err(|e| format!("parsing Rust at the code level: {e}")),
            "code-python" => quarb_code::CodeModel::parse(input, "py")
                .map(Doc::boxed_code)
                .map_err(|e| format!("parsing Python at the code level: {e}")),
            "code-javascript" => quarb_code::CodeModel::parse(input, "js")
                .map(Doc::boxed_code)
                .map_err(|e| format!("parsing JavaScript at the code level: {e}")),
            "code-c" => quarb_code::CodeModel::parse(input, "c")
                .map(Doc::boxed_code)
                .map_err(|e| format!("parsing C at the code level: {e}")),
            other => Err(format!("unknown format: {other}")),
        }
    }

    fn execute(&self, query: &str, session: &quarb::SessionMemory) -> Result<QueryResult, String> {
        self.execute_html(query, session).map(|(r, _)| r)
    }

    /// Run `query`, keeping the HTML form a closing drawing
    /// (`@| tree`, `@| histogram`) leaves beside its text.
    fn execute_html(
        &self,
        query: &str,
        session: &quarb::SessionMemory,
    ) -> Result<(QueryResult, Option<String>), String> {
        let (secs, nanos) = now_parts();
        let run = quarb::Run {
            now: Some((secs, nanos)),
            session: Some(session.clone()),
            ..Default::default()
        };
        macro_rules! go {
            ($a:expr) => {{
                quarb::Query::parse_with(query, &quarb::Defs::default(), $a, &run)
                    .and_then(|q| q.run($a, &run))
                    .map(|o| {
                        set_last_diagnostics(&o.diagnostics);
                        (o.result, o.html)
                    })
                    .map_err(|e| e.to_string())
            }};
        }
        match self {
            Doc::Json(a) => go!(a),
            Doc::Csv(a) => go!(a),
            Doc::Xml(a) => go!(a),
            Doc::Html(a) => go!(a),
            Doc::Text(a) => go!(a),
            Doc::Mount(a) => go!(a),
            Doc::Remote(a) => go!(a),
        }
    }

    /// Run `query` with its closing `@| pretty` taken off: the rows
    /// (a koine `table` node as its rows' records), the text table,
    /// and the HTML grid.
    fn table(
        &self,
        query: &str,
        session: &quarb::SessionMemory,
    ) -> Result<(Vec<Value>, String, String), String> {
        let (secs, nanos) = now_parts();
        let run = quarb::Run {
            now: Some((secs, nanos)),
            session: Some(session.clone()),
            ..Default::default()
        };
        macro_rules! go {
            ($a:expr) => {{
                let out = quarb::Query::parse_with(query, &quarb::Defs::default(), $a, &run)
                    .and_then(|q| q.without_closing().run($a, &run))
                    .map_err(|e| e.to_string())?;
                set_last_diagnostics(&out.diagnostics);
                let closing = out
                    .closing
                    .filter(|c| !c.csv)
                    .ok_or_else(|| "the query does not close in @| pretty".to_string())?;
                let rows: Vec<Value> =
                    quarb::table_rows_of($a, out.result, &closing.columns, &|n| self.render(n));
                let columns = (!closing.columns.is_empty()).then_some(closing.columns.as_slice());
                let text = quarb::tabulate_with(&rows, columns, false, b',');
                let html = quarb::table_html_plain(&rows, columns);
                Ok((rows, text, html))
            }};
        }
        match self {
            Doc::Json(a) => go!(a),
            Doc::Csv(a) => go!(a),
            Doc::Xml(a) => go!(a),
            Doc::Html(a) => go!(a),
            Doc::Text(a) => go!(a),
            Doc::Mount(a) => go!(a),
            Doc::Remote(a) => go!(a),
        }
    }

    /// The static plan of `query`: every step priced by the
    /// adapter's own estimate, under the budget's cap when given.
    fn plan(
        &self,
        query: &str,
        budget: Option<&quarb::plan::Budget>,
    ) -> Result<quarb::plan::Plan, String> {
        let (secs, nanos) = now_parts();
        let run = quarb::Run {
            now: Some((secs, nanos)),
            ..Default::default()
        };
        macro_rules! go {
            ($a:expr) => {{
                quarb::Query::parse_with(query, &quarb::Defs::default(), $a, &run)
                    .map(|q| match budget {
                        Some(b) => q.plan_within($a, b),
                        None => q.plan($a),
                    })
                    .map_err(|e| e.to_string())
            }};
        }
        match self {
            Doc::Json(a) => go!(a),
            Doc::Csv(a) => go!(a),
            Doc::Xml(a) => go!(a),
            Doc::Html(a) => go!(a),
            Doc::Text(a) => go!(a),
            Doc::Mount(a) => go!(a),
            Doc::Remote(a) => go!(a),
        }
    }

    fn render(&self, node: NodeId) -> String {
        match self {
            Doc::Json(a) => a.pointer(node),
            Doc::Csv(a) => a.locator(node),
            Doc::Xml(a) => a.locator(node),
            Doc::Html(a) => a.locator(node),
            Doc::Text(a) => a.locator(node),
            Doc::Mount(a) => generic_locator(a, node),
            Doc::Remote(a) => generic_locator(a, node),
        }
    }
}

/// A boxed adapter behind the one trait — the remote targets'
/// uniform carrier, a local type so `Doc` can name it; every
/// method forwards.
struct Dyn(Box<dyn AstAdapter>);

impl Doc {
    /// The code level rides the boxed door (no typed variant).
    fn boxed_code(m: quarb_code::CodeModel) -> Doc {
        Doc::Remote(Dyn(Box::new(quarb_mount::Shared(std::rc::Rc::new(m)))))
    }
}

impl AstAdapter for Dyn {
    quarb::forward_ast_adapter!(0);
}

/// Open one source as a boxed adapter — the building block for a
/// multi-source [`mount`], through quarb-open like [`open`].
fn open_boxed(path: &str, graft: bool, no_graft: bool) -> Result<Box<dyn AstAdapter>, String> {
    let opts = quarb_open::OpenOpts {
        graft,
        no_graft,
        ..Default::default()
    };
    quarb_open::open_target(path, &opts)
        .map(|m| m.adapter)
        .map_err(|e| format!("{e:#}"))
}

/// Mount several sources under one root — the multi-source
/// document, so a single query can correlate across them (a YAML
/// fleet `<=>` a SQLite CMDB). Each source is addressed by its file
/// stem: `mount(["fleet.yaml", "cmdb.db"])` answers `/fleet/...`
/// and `/cmdb/...`. A single path just [`open`]s (keeping its typed
/// rendering). `graft` grafts parseable leaves under directory
/// mounts; `no_graft` holds every boundary opaque. (`descend`, the
/// pre-0.24 spelling of `graft`, is refused with the pointer.)
#[pyfunction]
#[pyo3(signature = (paths, graft=false, no_graft=false, descend=false))]
fn mount(paths: Vec<String>, graft: bool, no_graft: bool, descend: bool) -> PyResult<Document> {
    if descend {
        return Err(PyValueError::new_err(
            "descend= is retired: write graft=True",
        ));
    }
    if paths.is_empty() {
        return Err(PyValueError::new_err("mount needs at least one path"));
    }
    if paths.len() == 1 {
        return open(&paths[0], graft, no_graft, false);
    }
    let mut mounts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for path in &paths {
        let stem = Path::new(path.strip_prefix("git:").unwrap_or(path))
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(path)
            .to_string();
        if !seen.insert(stem.clone()) {
            return Err(PyValueError::new_err(format!(
                "input {path:?} mounts as {stem:?}, colliding with an earlier \
                 input of the same stem — give each a distinct basename"
            )));
        }
        let adapter = open_boxed(path, graft, no_graft).map_err(PyValueError::new_err)?;
        mounts.push(quarb_mount::Mount {
            name: stem,
            target: Some(path.clone()),
            adapter,
        });
    }
    Ok(Document {
        doc: Doc::Mount(
            quarb_mount::MountAdapter::try_new(mounts)
                .map_err(|e| PyValueError::new_err(format!("mount: {e}")))?,
        ),
        fmt: "mount".into(),
        session: notebook_session(),
    })
}

/// Infer the format name from a file extension.
fn format_of(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("json") => Some("json"),
        Some("jsonl" | "ndjson") => Some("jsonl"),
        Some("yaml" | "yml") => Some("yaml"),
        Some("toml") => Some("toml"),
        Some("csv") => Some("csv"),
        Some("tsv") => Some("tsv"),
        Some("xml") => Some("xml"),
        Some("html" | "htm") => Some("html"),
        Some("md" | "markdown") => Some("markdown"),
        Some("txt") => Some("text"),
        _ => None,
    }
}

thread_local! {
    /// The diagnostics of the last run on this thread (spec:
    /// Diagnostics), as (severity, code, site, message) — read by
    /// `Document.diagnostics()` right after a run; the kernel is
    /// single-threaded.
    static LAST_DIAGNOSTICS: std::cell::RefCell<Vec<(String, String, String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn set_last_diagnostics(ds: &[quarb::Diagnostic]) {
    LAST_DIAGNOSTICS.with(|l| {
        *l.borrow_mut() = ds
            .iter()
            .map(|d| {
                (
                    d.severity.word().to_string(),
                    d.code.clone(),
                    d.site.clone(),
                    d.message.clone(),
                )
            })
            .collect();
    });
}

/// A parsed document: parse once with [`loads`] / [`load`], query
/// many times. Query errors raise `ValueError`.
///
/// `unsendable`: the HTML adapter's DOM is not thread-safe, so a
/// Document is bound to the thread that created it.
#[pyclass(frozen, unsendable, module = "quarb")]
struct Document {
    doc: Doc,
    fmt: String,
    /// The session memory the document's queries run with: the pushed
    /// values and the settings `session(--pretty=…)` sets. A notebook
    /// opens at `structures` (the rendering rule, 2026-11-09): a table
    /// value and a drawing render rich by default.
    session: quarb::SessionMemory,
}

/// A notebook's opening session memory: `--pretty=structures`.
fn notebook_session() -> quarb::SessionMemory {
    let memory = quarb::session_memory();
    memory.borrow_mut().pretty = quarb::PrettyMode::Structures;
    memory
}

impl Document {
    fn run_query(&self, query: &str, budget: Option<&str>) -> PyResult<QueryResult> {
        if let Some(spec) = budget {
            let b = quarb::plan::Budget::parse(spec).map_err(PyValueError::new_err)?;
            let plan = self
                .doc
                .plan(query, Some(&b))
                .map_err(PyValueError::new_err)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(PyValueError::new_err(
                    quarb::QuarbError::refused(why).to_string(),
                ));
            }
        }
        self.doc
            .execute(query, &self.session)
            .map_err(PyValueError::new_err)
    }
}

#[pymethods]
impl Document {
    /// Run `query` under the rendering rule (2026-11-09): the values
    /// as `values` gives them, the text form (the table's text under
    /// `@| pretty`, else None), and the rich HTML form the session's
    /// `--pretty` setting draws — a table value as its grid, a record
    /// stream closed by `@| pretty` as the grid, a drawing as its
    /// HTML, under `always` a bare record or a list of scalars too;
    /// None where the text is the only form. Dress it with
    /// `quarb.rich_css()`.
    #[pyo3(signature = (query, budget=None))]
    fn run_rich(
        &self,
        py: Python<'_>,
        query: &str,
        budget: Option<&str>,
    ) -> PyResult<(Vec<Py<PyAny>>, Option<String>, Option<String>)> {
        if let Some(spec) = budget {
            let b = quarb::plan::Budget::parse(spec).map_err(PyValueError::new_err)?;
            let plan = self
                .doc
                .plan(query, Some(&b))
                .map_err(PyValueError::new_err)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(PyValueError::new_err(
                    quarb::QuarbError::refused(why).to_string(),
                ));
            }
        }
        let mode = self.session.borrow().pretty;
        if quarb::closes_with_table(query) {
            let (rows, text, grid) = self
                .doc
                .table(query, &self.session)
                .map_err(PyValueError::new_err)?;
            let values = rows
                .iter()
                .map(|v| value_to_py(py, v))
                .collect::<PyResult<Vec<_>>>()?;
            let html = quarb::rich::html_of(&[], Some(&grid), None, mode);
            return Ok((values, Some(text), html));
        }
        let (result, drawing) = self
            .doc
            .execute_html(query, &self.session)
            .map_err(PyValueError::new_err)?;
        let (values, plain): (Vec<Py<PyAny>>, Vec<Value>) = match result {
            QueryResult::Values(vs) => (
                vs.iter()
                    .map(|v| value_to_py(py, v))
                    .collect::<PyResult<Vec<_>>>()?,
                vs,
            ),
            QueryResult::Nodes(ns) => (
                ns.iter()
                    .map(|n| self.doc.render(*n).into_py_any(py))
                    .collect::<PyResult<Vec<_>>>()?,
                Vec::new(),
            ),
        };
        let html = quarb::rich::html_of(&plain, None, drawing.as_deref(), mode);
        Ok((values, None, html))
    }

    /// The session's `--pretty` setting as its word (`off`,
    /// `structures`, `always`); `session(--pretty=…)` sets it from a
    /// query, `set_pretty` from the host.
    fn pretty(&self) -> String {
        self.session.borrow().pretty.word().to_string()
    }

    fn set_pretty(&self, word: &str) -> PyResult<()> {
        let mode = quarb::PrettyMode::parse(word).ok_or_else(|| {
            PyValueError::new_err(format!(
                "set_pretty({word:?}): the setting is off, structures or always"
            ))
        })?;
        self.session.borrow_mut().pretty = mode;
        Ok(())
    }

    /// The format this document was parsed as.
    #[getter]
    fn format(&self) -> &str {
        &self.fmt
    }

    /// The diagnostics the last run raised beside its answer, as
    /// `(severity, code, site, message)` tuples in raising order.
    fn diagnostics(&self) -> Vec<(String, String, String, String)> {
        LAST_DIAGNOSTICS.with(|l| l.borrow().clone())
    }

    /// Execute `query` and return its values, typed: ints, floats,
    /// strings, None, datetimes, timedeltas, Quantity, dicts for
    /// records, lists. A node result renders as pointer/locator
    /// strings. `budget` ("nodes=1M,bytes=2GiB,strict") prices the
    /// query first and raises `ValueError` when its plan passes the
    /// bound, before anything is read.
    #[pyo3(signature = (query, budget=None))]
    fn values(
        &self,
        py: Python<'_>,
        query: &str,
        budget: Option<&str>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        match self.run_query(query, budget)? {
            QueryResult::Values(vs) => vs.iter().map(|v| value_to_py(py, v)).collect(),
            QueryResult::Nodes(ns) => ns
                .into_iter()
                .map(|n| self.doc.render(n).into_py_any(py))
                .collect(),
        }
    }

    /// Execute `query` closing in a drawing (`@| tree`,
    /// `@| histogram`): the values as `values` gives them (the
    /// drawing's text) and the HTML form the browser hosts render,
    /// None when the query closes in no drawing. Dress the HTML with
    /// `quarb.TABLE_CSS`.
    #[pyo3(signature = (query, budget=None))]
    fn values_html(
        &self,
        py: Python<'_>,
        query: &str,
        budget: Option<&str>,
    ) -> PyResult<(Vec<Py<PyAny>>, Option<String>)> {
        if let Some(spec) = budget {
            let b = quarb::plan::Budget::parse(spec).map_err(PyValueError::new_err)?;
            let plan = self
                .doc
                .plan(query, Some(&b))
                .map_err(PyValueError::new_err)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(PyValueError::new_err(
                    quarb::QuarbError::refused(why).to_string(),
                ));
            }
        }
        let (result, html) = self
            .doc
            .execute_html(query, &self.session)
            .map_err(PyValueError::new_err)?;
        let values = match result {
            QueryResult::Values(vs) => vs
                .iter()
                .map(|v| value_to_py(py, v))
                .collect::<PyResult<Vec<_>>>()?,
            QueryResult::Nodes(ns) => ns
                .into_iter()
                .map(|n| self.doc.render(n).into_py_any(py))
                .collect::<PyResult<Vec<_>>>()?,
        };
        Ok((values, html))
    }

    /// Execute `query` expecting at most one value: the typed
    /// value, or None when the result is empty. More than one
    /// value raises `ValueError` — use `values` for streams.
    #[pyo3(signature = (query, budget=None))]
    fn value(&self, py: Python<'_>, query: &str, budget: Option<&str>) -> PyResult<Py<PyAny>> {
        let mut vs = self.values(py, query, budget)?;
        match vs.len() {
            0 => Ok(py.None()),
            1 => Ok(vs.pop().unwrap()),
            n => Err(PyValueError::new_err(format!(
                "query returned {n} values; use values() for streams"
            ))),
        }
    }

    /// Execute `query` expecting record results: a list of dicts.
    /// A non-record value raises `TypeError`.
    #[pyo3(signature = (query, budget=None))]
    fn records(
        &self,
        py: Python<'_>,
        query: &str,
        budget: Option<&str>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        match self.run_query(query, budget)? {
            QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    Value::Record(_) => value_to_py(py, v),
                    other => Err(PyTypeError::new_err(format!(
                        "records() expects record results (a query ending in %(…)); got {other}"
                    ))),
                })
                .collect(),
            QueryResult::Nodes(_) => Err(PyTypeError::new_err(
                "records() expects record results; the query returned nodes",
            )),
        }
    }

    /// Execute `query` and return the result lines as strings, as
    /// the `qua` CLI renders them: the string-faithful layer
    /// ([`run`], [`run_file`]) over a document already opened, so
    /// `quarb.open(path).lines(query)` reads whatever `open` opens.
    fn lines(&self, query: &str) -> PyResult<Vec<String>> {
        render_lines(&self.doc, query, &self.session)
    }

    /// Execute `query` expecting a node result: the matched nodes'
    /// pointers/locators. A value result raises `TypeError`.
    #[pyo3(signature = (query, budget=None))]
    fn nodes(&self, query: &str, budget: Option<&str>) -> PyResult<Vec<String>> {
        match self.run_query(query, budget)? {
            QueryResult::Nodes(ns) => Ok(ns.into_iter().map(|n| self.doc.render(n)).collect()),
            QueryResult::Values(_) => Err(PyTypeError::new_err(
                "nodes() expects a node result; the query projected values (use values())",
            )),
        }
    }

    /// Run a query whose closing command is `@| pretty` and return
    /// `(rows, text, html)`: the rows as typed values (records as
    /// dicts; a document's own table as its rows' records), the
    /// text table as `qua` prints it, and the HTML grid every
    /// browser host renders (dress it with `quarb.TABLE_CSS`).
    /// Raises `ValueError` when the query does not close in
    /// `@| pretty`, or when `budget` refuses it.
    #[pyo3(signature = (query, budget=None))]
    fn table(
        &self,
        py: Python<'_>,
        query: &str,
        budget: Option<&str>,
    ) -> PyResult<(Vec<Py<PyAny>>, String, String)> {
        if let Some(spec) = budget {
            let b = quarb::plan::Budget::parse(spec).map_err(PyValueError::new_err)?;
            let plan = self
                .doc
                .plan(query, Some(&b))
                .map_err(PyValueError::new_err)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(PyValueError::new_err(
                    quarb::QuarbError::refused(why).to_string(),
                ));
            }
        }
        let (rows, text, html) = self
            .doc
            .table(query, &self.session)
            .map_err(PyValueError::new_err)?;
        let rows = rows
            .iter()
            .map(|v| value_to_py(py, v))
            .collect::<PyResult<Vec<_>>>()?;
        Ok((rows, text, html))
    }

    /// Price `query` before it runs: its static plan as the
    /// `quarb/plan` kaiv payload — per step the nodes and bytes it
    /// may reach as ranges (`nodes-min`, `nodes-max`, …), from the
    /// document's own estimate. With `budget`, the estimators stop
    /// counting at the budget's cap, as `values(..., budget=)` does
    /// before refusing.
    #[pyo3(signature = (query, budget=None))]
    fn plan(&self, query: &str, budget: Option<&str>) -> PyResult<String> {
        let b = budget
            .map(quarb::plan::Budget::parse)
            .transpose()
            .map_err(PyValueError::new_err)?;
        let plan = self
            .doc
            .plan(query, b.as_ref())
            .map_err(PyValueError::new_err)?;
        Ok(plan.to_kaiv(query))
    }

    fn __repr__(&self) -> String {
        format!("<quarb.Document format='{}'>", self.fmt)
    }
}

/// Parse `text` as `format` into a [`Document`]
/// (json | yaml | toml | csv | tsv | xml | html | markdown).
#[pyfunction]
fn loads(text: &str, format: &str) -> PyResult<Document> {
    Ok(Document {
        doc: Doc::parse(text, format).map_err(PyValueError::new_err)?,
        fmt: format.to_string(),
        session: notebook_session(),
    })
}

/// Read and parse the file at `path` into a [`Document`]. The
/// format is inferred from the extension unless given explicitly.
#[pyfunction]
#[pyo3(signature = (path, format=None))]
fn load(path: PathBuf, format: Option<&str>) -> PyResult<Document> {
    let format = match format {
        Some(f) => f.to_string(),
        None => format_of(&path)
            .ok_or_else(|| {
                PyValueError::new_err(format!(
                    "cannot infer format from extension: {}",
                    path.display()
                ))
            })?
            .to_string(),
    };
    let text = std::fs::read_to_string(&path)?;
    Ok(Document {
        doc: Doc::parse(&text, &format).map_err(PyValueError::new_err)?,
        fmt: format,
        session: notebook_session(),
    })
}

/// Open `path` with the adapter its kind calls for — the full
/// local fleet, mirroring the qua CLI's dispatch:
///
/// - a directory mounts as a filesystem tree (`graft=True`
///   grafts parseable leaves — JSON, CSV, code, … — as subtrees;
///   `descend=True`, the pre-0.24 spelling, is refused with the
///   pointer);
/// - `no_graft=True` disables grafting entirely: archive members
///   stay opaque entries (the tar -t view);
/// - `.db` / `.sqlite` / `.sqlite3` opens SQLite;
/// - `.kaiv` / `.daiv` / `.raiv` mounts typed kaiv (units, instants,
///   durations — sibling `.faiv` unit libraries resolve relative to
///   the document);
/// - `.zip` / `.tar` / `.tgz` / `.tar.gz` mounts the archive, its
///   parseable entries grafted;
/// - `.xlsx` opens the workbook; source-code extensions (`.rs`,
///   `.py`, `.js`, `.c`, …) parse to a syntax arbor;
/// - a repository path given as `git:PATH` (or a `.git` directory)
///   mounts the commit graph;
/// - anything else falls back to text parsing by extension, as
///   [`load`] does.
#[pyfunction]
#[pyo3(signature = (path, graft=false, no_graft=false, descend=false))]
fn open(path: &str, graft: bool, no_graft: bool, descend: bool) -> PyResult<Document> {
    if descend {
        return Err(PyValueError::new_err(
            "descend= is retired: write graft=True",
        ));
    }
    let opts = quarb_open::OpenOpts {
        graft,
        no_graft,
        ..Default::default()
    };
    let m = quarb_open::open_target(path, &opts)
        .map_err(|e| PyValueError::new_err(format!("{e:#}")))?;
    Ok(Document {
        doc: Doc::Remote(Dyn(m.adapter)),
        fmt: m.family.to_string(),
        session: notebook_session(),
    })
}

/// Colorize a Quarb query with ANSI escapes — the terminal
/// syntax highlighter, the same token model as the JupyterLab
/// extension. Honors nothing about the terminal itself (no TTY or
/// NO_COLOR checks); the caller decides whether to emit it.
#[pyfunction]
fn highlight(query: &str) -> String {
    quarb::highlight::highlight_ansi(query)
}

/// Translate a jq filter, an XPath 1.0 expression, or a SQL SELECT
/// into Quarb query text (`lang` = "jq" | "xpath" | "sql") — the
/// same bridges as the CLI's --jq/--xpath/--sql.
///
/// `lenient=True` is the CLI's `--lenient` (0.71): a construct with
/// no exact Quarb counterpart is translated to the nearest one, and
/// each place the answer can differ is told as a Python warning
/// (`LENIENT_TRANSLATION (jq): sort_by: a null key sorts last, where
/// jq sorts it first`). Without it such a construct is refused, in
/// the one line the command line prints for it, with the code word
/// that `quarb.man` explains. SQL has no lenient form: the flag is
/// taken and changes nothing there.
#[pyfunction]
#[pyo3(signature = (source, lang, lenient=false))]
fn translate(py: Python<'_>, source: &str, lang: &str, lenient: bool) -> PyResult<String> {
    // a worded refusal as its one line, any other error as it reads
    fn refusal<E: std::fmt::Display>(
        bridge: &str,
        worded: Option<(&'static str, &str, bool)>,
        lenient: bool,
        e: &E,
    ) -> String {
        match worded {
            Some((code, reason, takes)) => {
                quarb::diagnostic::translator_refusal(bridge, code, reason, takes, lenient)
            }
            None => e.to_string(),
        }
    }
    let (q, warnings) = match lang {
        "jq" => if lenient {
            quarb_jq::translate_lenient(source)
        } else {
            quarb_jq::translate(source)
        }
        .map(|t| (t.query, t.warnings))
        .map_err(|e| refusal("jq", e.not_translated(), lenient, &e)),
        "xpath" => if lenient {
            quarb_xpath::translate_lenient(source)
        } else {
            quarb_xpath::translate(source)
        }
        .map(|t| (t.query, t.warnings))
        .map_err(|e| refusal("xpath", e.not_translated(), lenient, &e)),
        "sql" => quarb_sql::translate(source)
            .map(|t| (t.query, Vec::new()))
            .map_err(|e| refusal("sql", e.not_translated(), lenient, &e)),
        other => Err(format!(
            "unknown source language: {other} (jq | xpath | sql)"
        )),
    }
    .map_err(PyValueError::new_err)?;
    if !warnings.is_empty() {
        let warn = py.import("warnings")?;
        for w in warnings {
            warn.call_method1("warn", (format!("LENIENT_TRANSLATION ({lang}): {w}"),))?;
        }
    }
    Ok(q)
}

/// Validate `text` as a definitions file — `def`/`macro` statements
/// only, `#` line comments allowed — raising ValueError on the first
/// malformed statement. The session layer uses this to accept a
/// defs-only cell into its cross-cell fragment table.
#[pyfunction]
fn parse_defs(text: &str) -> PyResult<()> {
    quarb::parse_defs(text)
        .map(|_| ())
        .map_err(|e| PyValueError::new_err(e.to_string()))
}

/// The previous-line forms of the interactive hosts (`&_`, `&-N`
/// and their rounded twins `(=_)`, `(=-N)`; ruling 2026-11-11)
/// resolved against the session's labels, oldest first: the line
/// with each form rewritten to the label it names, None when the
/// line holds none, ValueError when a form reaches before the
/// first labelled line.
#[pyfunction]
fn resolve_previous_line(line: &str, labels: Vec<usize>) -> PyResult<Option<String>> {
    quarb::resolve_previous_line_with(line, labels.len(), |back| {
        labels.len().checked_sub(back).map(|i| labels[i])
    })
    .map_err(PyValueError::new_err)
}

/// Whether `text` is definitions and nothing else: False when a
/// query follows its `def`/`macro` statements (the query path reads
/// such text whole), ValueError when a definition is malformed.
/// The command inventory's text (`qua man`): every command, one
/// pipe's, or one command's page; `--ru` for the Russian line.
#[pyfunction]
#[pyo3(signature = (*args))]
fn man(args: Vec<String>) -> PyResult<String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    quarb::man::man(&args).map_err(pyo3::exceptions::PyValueError::new_err)
}

#[pyfunction]
fn defs_only(text: &str) -> PyResult<bool> {
    quarb::defs_only(text).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Execute `query` against `input` parsed as `format` and return
/// the result lines as strings — the qua CLI's exact rendering.
/// The low-level layer; prefer [`loads`] + [`Document`] for typed
/// results.
#[pyfunction]
fn run(query: &str, input: &str, format: &str) -> PyResult<Vec<String>> {
    let doc = Doc::parse(input, format).map_err(PyValueError::new_err)?;
    render_lines(&doc, query, &notebook_session())
}

/// Execute `query` against the file at `path`, inferring the
/// format from the extension; result lines as strings, as with
/// [`run`].
#[pyfunction]
fn run_file(query: &str, path: PathBuf) -> PyResult<Vec<String>> {
    let format = format_of(&path).ok_or_else(|| {
        PyValueError::new_err(format!(
            "cannot infer format from extension: {}",
            path.display()
        ))
    })?;
    let input = std::fs::read_to_string(&path)?;
    let doc = Doc::parse(&input, format).map_err(PyValueError::new_err)?;
    render_lines(&doc, query, &notebook_session())
}

fn render_lines(doc: &Doc, query: &str, session: &quarb::SessionMemory) -> PyResult<Vec<String>> {
    match doc.execute(query, session).map_err(PyValueError::new_err)? {
        QueryResult::Nodes(ns) => Ok(ns.into_iter().map(|n| doc.render(n)).collect()),
        QueryResult::Values(vs) => Ok(vs.into_iter().map(|v| v.display_form()).collect()),
    }
}

/// The stylesheet of every rich form (the grid, the drawings, the
/// diagnostics block): `quarb::rich::css`.
#[pyfunction]
fn rich_css() -> &'static str {
    quarb::rich::css()
}

/// The diagnostics block under an answer, from the engine's one
/// renderer: `(severity, code, site, message)` tuples as
/// `Document.diagnostics` gives them, shown down to `level`
/// (`warning` by default).
#[pyfunction]
#[pyo3(signature = (diagnostics, level="warning"))]
fn diagnostics_html(diagnostics: Vec<(String, String, String, String)>, level: &str) -> String {
    let level = match level {
        "error" => quarb::Severity::Error,
        "info" => quarb::Severity::Info,
        "debug" => quarb::Severity::Debug,
        _ => quarb::Severity::Warning,
    };
    let ds: Vec<quarb::Diagnostic> = diagnostics
        .into_iter()
        .filter_map(|(sev, code, site, message)| {
            let severity = match sev.as_str() {
                "error" => quarb::Severity::Error,
                "warning" => quarb::Severity::Warning,
                "info" => quarb::Severity::Info,
                "debug" => quarb::Severity::Debug,
                _ => return None,
            };
            Some(quarb::Diagnostic::new(severity, code, site, message))
        })
        .collect();
    quarb::rich::diagnostics_html(&ds, level)
}

/// Whether `query` closes in `@| pretty` — the rule under which a
/// result renders as the HTML grid in every browser host, and the
/// notebook's rich display switches on the same condition.
#[pyfunction]
fn closes_with_table(query: &str) -> bool {
    quarb::closes_with_table(query)
}

/// Whether `query` closes in a drawing — `@| tree` or
/// `@| histogram` — whose HTML form `Document.values_html` returns
/// beside the text.
#[pyfunction]
fn closes_with_drawing(query: &str) -> bool {
    quarb::closes_with_drawing(query)
}

/// Take `| copy` off the end of a query (spec: The clipboard): the
/// query without it and the rendering's name, or None.
#[pyfunction]
fn take_copy(query: &str) -> Option<(String, String)> {
    quarb::take_copy(query).map(|(rest, rendering)| (rest, rendering.to_string()))
}

#[pymodule]
fn _quarb(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // The manual is a cell of a notebook here (`man CODE`, as
    // `%docs CODE` is): a diagnostic's tail names it so.
    quarb::diagnostic::set_manual_door("man");
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add("TABLE_CSS", quarb::TABLE_CSS)?;
    m.add_function(wrap_pyfunction!(rich_css, m)?)?;
    m.add_function(wrap_pyfunction!(diagnostics_html, m)?)?;
    m.add_function(wrap_pyfunction!(closes_with_table, m)?)?;
    m.add_function(wrap_pyfunction!(take_copy, m)?)?;
    m.add_function(wrap_pyfunction!(closes_with_drawing, m)?)?;
    m.add_class::<Document>()?;
    m.add_class::<Quantity>()?;
    m.add_function(wrap_pyfunction!(loads, m)?)?;
    m.add_function(wrap_pyfunction!(load, m)?)?;
    m.add_function(wrap_pyfunction!(open, m)?)?;
    m.add_function(wrap_pyfunction!(mount, m)?)?;
    m.add_function(wrap_pyfunction!(translate, m)?)?;
    m.add_function(wrap_pyfunction!(parse_defs, m)?)?;
    m.add_function(wrap_pyfunction!(resolve_previous_line, m)?)?;
    m.add_function(wrap_pyfunction!(defs_only, m)?)?;
    m.add_function(wrap_pyfunction!(man, m)?)?;
    m.add_function(wrap_pyfunction!(highlight, m)?)?;
    m.add_function(wrap_pyfunction!(run, m)?)?;
    m.add_function(wrap_pyfunction!(run_file, m)?)?;
    Ok(())
}
