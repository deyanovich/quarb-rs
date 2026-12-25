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
use quarb::ArborAdapter;
use quarb::{NodeId, QueryResult, Value};
use quarb_pyvalue::{Quantity, answer_to_py, value_to_py};

/// A refusal as Python raises it, a `ValueError`. Every refusal of
/// this module is raised here, and its words pass through the mask
/// here ([`quarb::target::masked`]): the engine's error is masked
/// where it is made, and what an opener says of a target it could
/// not open, and the words of an adapter's driver, are not. (Each
/// line raised its own `ValueError`, and a target refused by an
/// opener reached a notebook's cell as written, its password with
/// it.)
fn value_error(message: impl Into<String>) -> PyErr {
    let message = message.into();
    PyValueError::new_err(match quarb::target::masked(&message) {
        std::borrow::Cow::Owned(masked) => masked,
        std::borrow::Cow::Borrowed(_) => message,
    })
}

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
    /// The mounted sources, each with its own locator renderer, so a
    /// mounted node renders as `/NAME` and the source's own locator
    /// (`/shelf/shelf/scroll[2]`), as the command line renders it.
    Mount(quarb_mount::MountAdapter, Vec<Render>),
    /// Any adapter behind the trait, with its locator renderer: what
    /// the opener hands over for a target.
    Remote(Dyn, Render),
}

/// A node's locator as its source renders it. The opener hands one
/// over with every adapter (`quarb_open::Mounted::render`), and the
/// binding dropped it and rendered by the names alone: three XML
/// elements of one name came back under one locator
/// (`/shelf/scroll` three times, where `qua` prints `[1]`, `[2]`,
/// `[3]`), from `open` and `mount` but not from `load`, which keeps
/// the typed adapter. Found by lang on the released 0.77.0.
type Render = Box<dyn Fn(NodeId) -> String>;

/// A node of a mount in the words of the command line: the mount's
/// name, then the source's own locator.
fn mount_locator(a: &quarb_mount::MountAdapter, renders: &[Render], node: NodeId) -> String {
    match a.decode(node) {
        None => "/".to_string(),
        Some((m, inner)) => quarb_mount::mounted_locator(a.mount_name(m), &renders[m](inner)),
    }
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

    fn execute(&self, query: &str, host: &Host) -> Result<QueryResult, String> {
        self.execute_html(query, host).map(|(r, _)| r)
    }

    /// Run `query`, keeping the HTML form a closing drawing
    /// (`@| tree`, `@| histogram`) leaves beside its text.
    fn execute_html(
        &self,
        query: &str,
        host: &Host,
    ) -> Result<(QueryResult, Option<String>), String> {
        let run = host.run();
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
            Doc::Mount(a, _) => go!(a),
            Doc::Remote(a, _) => go!(a),
        }
    }

    /// Run `query` with its closing `@| pretty` taken off: the rows
    /// (a koine `table` node as its rows' records), the text table,
    /// and the HTML grid.
    fn table(&self, query: &str, host: &Host) -> Result<(Vec<Value>, String, String), String> {
        let run = host.run();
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
                // The two grids under the command's options, as the
                // tool draws its closing table (the backlog's WI139):
                // the digits, the grid's own locale and its grouping.
                // This host prints under no locale of its own. (The
                // plain grid was drawn, and no option read.)
                let (text, html) = closing.drawn(&rows, None);
                Ok((rows, text, html))
            }};
        }
        match self {
            Doc::Json(a) => go!(a),
            Doc::Csv(a) => go!(a),
            Doc::Xml(a) => go!(a),
            Doc::Html(a) => go!(a),
            Doc::Text(a) => go!(a),
            Doc::Mount(a, _) => go!(a),
            Doc::Remote(a, _) => go!(a),
        }
    }

    /// The static plan of `query`: every step priced by the
    /// adapter's own estimate, under the budget's cap when given.
    fn plan(
        &self,
        query: &str,
        budget: Option<&quarb::plan::Budget>,
        host: &Host,
    ) -> Result<quarb::plan::Plan, String> {
        // (the plan reads the query as the run will: with the
        // host's libraries, so a command of the notebook's own is
        // known to it; it took a run of its own without them)
        let run = quarb::Run {
            session: None,
            host_names: None,
            ..host.run()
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
            Doc::Mount(a, _) => go!(a),
            Doc::Remote(a, _) => go!(a),
        }
    }

    fn render(&self, node: NodeId) -> String {
        match self {
            Doc::Json(a) => a.pointer(node),
            Doc::Csv(a) => a.locator(node),
            Doc::Xml(a) => a.locator(node),
            Doc::Html(a) => a.locator(node),
            Doc::Text(a) => a.locator(node),
            Doc::Mount(a, renders) => mount_locator(a, renders, node),
            Doc::Remote(_, render) => render(node),
        }
    }
}

/// A boxed adapter behind the one trait — the remote targets'
/// uniform carrier, a local type so `Doc` can name it; every
/// method forwards.
struct Dyn(Box<dyn ArborAdapter>);

impl Doc {
    /// The code level rides the boxed door (no typed variant).
    fn boxed_code(m: quarb_code::CodeModel) -> Doc {
        let m = std::rc::Rc::new(m);
        let r = m.clone();
        Doc::Remote(
            Dyn(Box::new(quarb_mount::Shared(m))),
            Box::new(move |n| r.locator(n)),
        )
    }
}

impl ArborAdapter for Dyn {
    quarb::forward_arbor_adapter!(0);
}

/// Open one source as a boxed adapter — the building block for a
/// multi-source [`mount`], through quarb-open like [`open`].
fn open_boxed(
    path: &str,
    graft: bool,
    no_graft: bool,
) -> Result<(Box<dyn ArborAdapter>, Render), String> {
    let opts = quarb_open::OpenOpts {
        graft,
        no_graft,
        ..Default::default()
    };
    quarb_open::open_target(path, &opts)
        .map(|m| (m.adapter, m.render))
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
        return Err(value_error("descend= is retired: write graft=True"));
    }
    if paths.is_empty() {
        return Err(value_error("mount needs at least one path"));
    }
    if paths.len() == 1 {
        return open(&paths[0], graft, no_graft, false);
    }
    let mut mounts: Vec<quarb_mount::Mount> = Vec::new();
    let mut renders: Vec<Render> = Vec::new();
    for path in &paths {
        // (the opener's rule first, as the other hosts name a
        // source: the readings in front and the options set aside.
        // The stem was taken of the whole string after `git:` alone.
        // The review of 2026-12-17, frontends B6.)
        let stem = quarb_open::default_mount_name(path).unwrap_or_else(|| {
            Path::new(path.strip_prefix("git:").unwrap_or(path))
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(path)
                .to_string()
        });
        // (in the words of every host's refusal of a name the root
        // holds; this function names a source by its file's name, so
        // the way out it names is the session's)
        if let Some(earlier) = mounts.iter().find(|m| m.name == stem) {
            return Err(value_error(format!(
                "mount '{path}': the root holds '{stem}' already, the source '{}'; two sources \
                 do not share a name: this function names a source by its file's name, and a \
                 Session mounts one under a name written, 'NAME=TARGET'",
                earlier.target.as_deref().unwrap_or(&earlier.name)
            )));
        }
        let (adapter, render) = open_boxed(path, graft, no_graft).map_err(value_error)?;
        renders.push(render);
        mounts.push(quarb_mount::Mount {
            name: stem,
            target: Some(path.clone()),
            adapter,
        });
    }
    Ok(Document {
        doc: Doc::Mount(
            quarb_mount::MountAdapter::try_new(mounts)
                .map_err(|e| value_error(format!("mount: {e}")))?,
            renders,
        ),
        fmt: "mount".into(),
        session: notebook_session(),
        hosted: Default::default(),
        apex: None,
    })
}

/// What a mount line does to the sources of a notebook's session (the
/// user's rulings of 2026-12-01: a notebook holds one session, as
/// quai does, and its mounts follow the session's rules,
/// [`quarb::mounting`]). `standing` and the result are `(name,
/// target)` pairs, the name `None` for an apex mount; `strings` are
/// the line's mount strings. Returns the sources that stand after
/// the line, what it is told as lines (the drop of an apex mount, a
/// mount that took another's place; at the level the session of
/// `memory_of` shows, the info that the sources which stay were read
/// again), whether a string brought a source, and the names of the
/// sources read again, for the session's own line. A refusal is the
/// rules' own sentence.
#[pyfunction]
#[pyo3(signature = (standing, strings, memory_of=None))]
#[allow(clippy::type_complexity)]
fn _session_mount(
    standing: Vec<(Option<String>, String)>,
    strings: Vec<String>,
    memory_of: Option<PyRef<'_, Document>>,
) -> PyResult<(
    Vec<(Option<String>, String)>,
    Vec<String>,
    bool,
    Vec<String>,
)> {
    use quarb::mounting::{Host, Standing, mount_into};
    let mut incoming = Vec::new();
    for string in &strings {
        if let Some(e) = quarb::refused_mount_name(string) {
            return Err(value_error(e.to_string()));
        }
        let read = quarb_open::read_mount_string(string).map_err(|e| value_error(e.to_string()))?;
        if quarb::Environment::is_environment_target(read.target.raw()) {
            return Err(value_error(format!(
                "'{string}' names an environment; a notebook's own namespace is the \
                 environment 'py', and another is mounted from a command line"
            )));
        }
        incoming.push(read);
    }
    let standing: Vec<Standing> = standing
        .into_iter()
        .map(|(name, target)| Standing {
            name,
            target: target.into(),
        })
        .collect();
    let host = Host {
        default_name: &quarb_open::default_mount_name,
        under_options: &quarb_open::target_under_options,
    };
    let mounting = mount_into(&standing, &incoming, &host).map_err(value_error)?;
    let brought = incoming.iter().any(|m| !m.target.raw().starts_with('?'));
    let level = match &memory_of {
        Some(had) => had.session.borrow().diagnostics,
        None => quarb::Severity::Warning,
    };
    Ok((
        mounting
            .sources
            .into_iter()
            .map(|s| (s.name, s.target.into_raw()))
            .collect(),
        mounting
            .warnings
            .iter()
            .filter(|d| d.severity.shown_at(level))
            .map(|d| d.line())
            .collect(),
        brought,
        mounting.read_again,
    ))
}

/// The sources of a notebook's session after `unmount NAME …` (the
/// user's ruling of 2026-12-01; [`quarb::mounting::unmount_from`]):
/// the named mounts gone, the others as they stood. A refusal is the
/// rules' own sentence, and nothing leaves.
#[pyfunction]
#[allow(clippy::type_complexity)]
fn _session_unmount(
    standing: Vec<(Option<String>, String)>,
    gone: Vec<String>,
) -> PyResult<(Vec<(Option<String>, String)>, Vec<String>)> {
    use quarb::mounting::{Host, Standing, unmount_from};
    let standing: Vec<Standing> = standing
        .into_iter()
        .map(|(name, target)| Standing {
            name,
            target: target.into(),
        })
        .collect();
    let host = Host {
        default_name: &quarb_open::default_mount_name,
        under_options: &quarb_open::target_under_options,
    };
    let left = unmount_from(&standing, &gone, &host).map_err(value_error)?;
    Ok((
        left.sources
            .into_iter()
            .map(|s| (s.name, s.target.into_raw()))
            .collect(),
        left.read_again,
    ))
}

/// The blocks of a `.quai` file's text, in the file's order: each
/// `("prose", text)` or `("cell", text)`, a cell's lines with their
/// indentation taken off. The engine's one splitter of the format
/// ([`quarb::quai_blocks`]), which `quai --run` reads a file by.
#[pyfunction]
fn _quai_blocks(text: &str) -> Vec<(&'static str, String)> {
    quarb::quai_blocks(text)
        .into_iter()
        .map(|block| match block {
            quarb::QuaiBlock::Prose(lines) => ("prose", lines.join("\n")),
            quarb::QuaiBlock::Cell(lines) => ("cell", lines.join("\n")),
        })
        .collect()
}

/// A model cell's statements as the model's parser splits them
/// (comments dropped, each without its `;`), or `None` for a cell
/// that is no model cell: one whose first word is no statement of a
/// model, and a cell of definitions alone or opening with one (`def`,
/// `macro`), which every host reads as definitions or as a query. A
/// cell that does not read as a model's text is refused in the
/// parser's words.
#[pyfunction]
fn _model_cell_statements(text: &str) -> PyResult<Option<Vec<String>>> {
    let first = text.split_whitespace().next().unwrap_or_default();
    if !quarb_model::STATEMENTS.contains(&first) || matches!(first, "def" | "macro") {
        return Ok(None);
    }
    quarb_model::parse_model(text).map_err(|e| value_error(e.to_string()))?;
    quarb_model::model_statements(text)
        .map(Some)
        .map_err(|e| value_error(e.to_string()))
}

/// Whether a text opens as a model cell does: its first word is a
/// statement of a model other than `def` and `macro`, which every
/// host reads as definitions or as a query (the rule a file's cell
/// is read by, `quarb_session::Session::read`).
#[pyfunction]
fn _opens_model_cell(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    quarb_model::STATEMENTS.contains(&first) && !matches!(first, "def" | "macro")
}

/// A model cell as a notebook's session takes one (the user's ruling
/// of 2026-12-02: the notebook's session takes a model cell, "(b)"):
/// its mount strings, for the session's rules, and the text of its
/// definitions, for the session's table. The declarations are read
/// again from the cell's text where the session's document is built
/// ([`_session_document`]). `None` for a text that opens as no model
/// cell; a cell the model's parser does not read is refused in its
/// words, under its code.
#[pyfunction]
fn _model_cell(text: &str) -> PyResult<Option<(Vec<String>, String)>> {
    if !_opens_model_cell(text) {
        return Ok(None);
    }
    let model = quarb_model::parse_model(text).map_err(|e| model_told("model cell", e))?;
    let strings = model
        .mounts
        .iter()
        .map(|m| {
            quarb::MountString {
                name: (!m.name.is_empty()).then(|| m.name.clone()),
                target: m.target.clone(),
            }
            .raw_text()
        })
        .collect();
    Ok(Some((strings, model.defs_text)))
}

/// A model's refusal as a session tells it, in the words of quai's:
/// under the refusal's code and with the statement as its site where
/// it bears one, `context` in front of the sentence.
fn model_told(context: &str, e: quarb_model::Refusal) -> PyErr {
    value_error(match e.code() {
        Some(_) => e
            .map_message(|m| format!("{context}: {m}"))
            .into_error()
            .to_string(),
        None => format!("{context}: {e}"),
    })
}

/// The model of a notebook's session: the declarations of its model
/// cells, each cell's after those of the cells before it
/// ([`quarb_model::Model::absorb`], as quai joins a file's).
fn session_model(cells: &[String]) -> PyResult<Option<quarb_model::Model>> {
    let mut model: Option<quarb_model::Model> = None;
    for cell in cells {
        let read = quarb_model::parse_model(cell).map_err(|e| model_told("model cell", e))?;
        match &mut model {
            None => model = Some(read),
            Some(so_far) => so_far.absorb(&read),
        }
    }
    Ok(model)
}

/// A document under a session's model: the model's layer over the
/// document's sources, held against them first, as every run under a
/// model is ([`quarb_model::ModelAdapter::check`]): what only the
/// sources can tell of a declaration (a `ref` whose container is not
/// there) is refused here, where the cell is taken.
fn modeled(doc: Doc, model: quarb_model::Model) -> PyResult<Doc> {
    // (a node the model derives renders as the model names it, and
    // every other as its source does: `ModelAdapter::locator` over
    // the document's own renderer)
    fn over<A: ArborAdapter + 'static>(
        base: A,
        render: impl Fn(&A, NodeId) -> String + 'static,
        model: quarb_model::Model,
    ) -> PyResult<Doc> {
        let enriched = std::rc::Rc::new(quarb_model::ModelAdapter::new(base, model));
        enriched
            .check()
            .map_err(|e| model_told("reading the model", e))?;
        let r = enriched.clone();
        Ok(Doc::Remote(
            Dyn(Box::new(quarb_mount::Shared(enriched))),
            Box::new(move |n| r.locator(n, |bn| render(r.base(), bn))),
        ))
    }
    match doc {
        Doc::Json(a) => over(a, |a, n| a.pointer(n), model),
        Doc::Csv(a) => over(a, |a, n| a.locator(n), model),
        Doc::Xml(a) => over(a, |a, n| a.locator(n), model),
        Doc::Html(a) => over(a, |a, n| a.locator(n), model),
        Doc::Text(a) => over(a, |a, n| a.locator(n), model),
        Doc::Mount(a, renders) => over(a, move |a, n| mount_locator(a, &renders, n), model),
        Doc::Remote(a, render) => over(a, move |_, n| render(n), model),
    }
}

/// The mount strings of a text that is mount statements and nothing
/// else (`mount lib=shelf.json authors=authors.csv;`, `mount
/// lib=?null=NA`, several statements, a `;` after each or none), each
/// as the text that reads back as itself. `None` for any other text:
/// a query, a cell that goes on to other statements. Read by the
/// model's parser, so a statement that does not read is refused in
/// its words, the colon statement of 0.75 with the line that replaces
/// it.
#[pyfunction]
fn _mount_statements(text: &str) -> PyResult<Option<Vec<String>>> {
    // every statement opens with the word: a `;` inside quotes is a
    // target's own
    let mut quoted = false;
    let mut start = 0;
    let mut statements = Vec::new();
    for (at, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                statements.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    statements.push(&text[start..]);
    let mut any = false;
    for statement in statements {
        let statement = statement.trim();
        if statement.is_empty() {
            continue;
        }
        let opens = statement.strip_prefix("mount").is_some_and(|rest| {
            rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == ':')
        });
        if !opens {
            return Ok(None);
        }
        any = true;
    }
    if !any {
        return Ok(None);
    }
    let model = quarb_model::parse_model(text).map_err(|e| value_error(e.to_string()))?;
    Ok(Some(
        model
            .mounts
            .iter()
            .map(|m| {
                quarb::MountString {
                    name: (!m.name.is_empty()).then(|| m.name.clone()),
                    target: m.target.clone(),
                }
                .raw_text()
            })
            .collect(),
    ))
}

/// The one document of a notebook's session over its sources, as the
/// session's rules name them: one source with no name is the apex
/// mount, its root the document's; any others are named mounts under
/// one root. `memory_of` is the document the session had: the new one
/// runs with the same session memory, so what the notebook pushed and
/// the settings it made stay across a mount. `model` is the text of
/// the session's model cells, in the order they were taken: their
/// declarations lie over the sources ([`modeled`]), and a document
/// they do not hold against is refused, the session's own standing.
#[pyfunction]
#[pyo3(signature = (sources, graft=false, no_graft=false, memory_of=None, model=None))]
fn _session_document(
    sources: Vec<(Option<String>, String)>,
    graft: bool,
    no_graft: bool,
    memory_of: Option<PyRef<'_, Document>>,
    model: Option<Vec<String>>,
) -> PyResult<Document> {
    let document = session_sources(sources, graft, no_graft, memory_of)?;
    match session_model(model.as_deref().unwrap_or_default())? {
        None => Ok(document),
        Some(model) => Ok(Document {
            doc: modeled(document.doc, model)?,
            ..document
        }),
    }
}

/// [`_session_document`] before the session's model is laid over it.
fn session_sources(
    sources: Vec<(Option<String>, String)>,
    graft: bool,
    no_graft: bool,
    memory_of: Option<PyRef<'_, Document>>,
) -> PyResult<Document> {
    let session = match &memory_of {
        Some(had) => had.session.clone(),
        None => notebook_session(),
    };
    match sources.as_slice() {
        // no source, as a session started with none: a bare root,
        // where an expression answers and a path finds nothing
        [] => Ok(Document {
            doc: Doc::parse("null", "json").map_err(value_error)?,
            fmt: "json".into(),
            session,
            hosted: Default::default(),
            apex: None,
        }),
        [(None, target)] => {
            let opts = quarb_open::OpenOpts {
                graft,
                no_graft,
                ..Default::default()
            };
            let m = quarb_open::open_target(target, &opts)
                .map_err(|e| value_error(format!("{e:#}")))?;
            Ok(Document {
                doc: Doc::Remote(Dyn(m.adapter), m.render),
                fmt: m.family.to_string(),
                session,
                hosted: Default::default(),
                apex: Some(quarb::target::source_name(target)),
            })
        }
        many => {
            let mut mounts = Vec::new();
            let mut renders: Vec<Render> = Vec::new();
            for (name, target) in many {
                let name = name
                    .clone()
                    .or_else(|| quarb_open::default_mount_name(target))
                    .ok_or_else(|| {
                        value_error(format!(
                            "'{target}' gives no name to mount it under: write one, \
                             'NAME={target}'"
                        ))
                    })?;
                let (adapter, render) = open_boxed(target, graft, no_graft).map_err(value_error)?;
                renders.push(render);
                mounts.push(quarb_mount::Mount {
                    name,
                    target: Some(target.clone()),
                    adapter,
                });
            }
            Ok(Document {
                doc: Doc::Mount(
                    quarb_mount::MountAdapter::try_new(mounts)
                        .map_err(|e| value_error(format!("mount: {e}")))?,
                    renders,
                ),
                fmt: "mount".into(),
                session,
                hosted: Default::default(),
                apex: None,
            })
        }
    }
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
    /// What the notebook the document stands in gives its runs: its
    /// variables and its commands. Empty outside one.
    hosted: std::cell::RefCell<Hosted>,
    /// The name a provenance gives the document's one source where it
    /// is mounted alone (`quarb::Run::apex_source`): the name of its
    /// target, where the document was opened from one. A document
    /// made from a text has no target and no name, and several
    /// sources are named by their mounts.
    apex: Option<String>,
}

/// What a notebook gives the runs of its documents (the user's
/// rulings of 2026-12-01).
#[derive(Default)]
struct Hosted {
    /// The notebook's variables, read as `$,name` where the session
    /// memory holds no value under the name: a Python callable,
    /// `lookup(name)`, answering the variable's value and raising
    /// `KeyError` where the notebook has none (any other exception
    /// is the refusal's sentence).
    names: Option<std::rc::Rc<Py<PyAny>>>,
    /// The environments the notebook mounted: its own namespace
    /// under `py`, so that a function a cell defined is a command
    /// (`| py:shout`).
    libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    /// The document's arbor, by its number ([`quarb::next_arbor`],
    /// taken at the first run): a session's memory outlives the
    /// document where a mount builds another over other sources, and
    /// a node reference filed from this one is none of that one's.
    arbor: std::cell::OnceCell<u64>,
}

/// What one run is given beside its query: the session memory, and
/// what the notebook hosts.
struct Host {
    session: quarb::SessionMemory,
    names: Option<std::rc::Rc<Py<PyAny>>>,
    libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    /// The arbor the run reads; `None` outside a document.
    arbor: Option<u64>,
    /// The name of the document's one source mounted alone
    /// (`Document::apex`).
    apex: Option<String>,
}

impl Host {
    /// A run outside any notebook: the session memory alone.
    fn plain(session: quarb::SessionMemory) -> Host {
        Host {
            session,
            names: None,
            libraries: Vec::new(),
            arbor: None,
            apex: None,
        }
    }

    /// The run's options: the invocation instant read now, the
    /// notebook's names with a memo that lives as long as the run.
    fn run(&self) -> quarb::Run {
        let (secs, nanos) = now_parts();
        // (the digests an entry of a provenance bears are the
        // session's settings as the run starts)
        let entry_digests = self.session.borrow().digests;
        quarb::Run {
            arbor: self.arbor,
            apex_source: self.apex.clone(),
            entry_digests,
            now: Some((secs, nanos)),
            session: Some(self.session.clone()),
            host_names: self.names.clone().map(|lookup| {
                std::rc::Rc::new(NotebookNames {
                    lookup,
                    read: Default::default(),
                }) as std::rc::Rc<dyn quarb::HostNames>
            }),
            libraries: self.libraries.clone(),
            // an environment is not mounted from a command line
            // here: the notebook's own Python is, by the session
            environment_pointer: Some(
                "in a notebook the cells' own Python is the environment 'py' ('| py:NAME' \
                 calls a function a cell defined), and from Python a document takes a \
                 module's functions by mount_namespace('{alias}', MODULE)"
                    .to_string(),
            ),
            ..Default::default()
        }
    }
}

/// A notebook's variables as the host's names of one run
/// ([`quarb::HostNames`]). What was read is kept for the run: a
/// name read by every thread crosses once (a frame becomes a table
/// once), and the query sees one value of it throughout.
struct NotebookNames {
    lookup: std::rc::Rc<Py<PyAny>>,
    read: std::cell::RefCell<std::collections::HashMap<String, Option<Result<Value, String>>>>,
}

impl quarb::HostNames for NotebookNames {
    fn read(&self, name: &str) -> Option<Result<Value, String>> {
        if let Some(kept) = self.read.borrow().get(name) {
            return kept.clone();
        }
        let got = Python::attach(|py| notebook_value(py, self.lookup.bind(py), name));
        self.read.borrow_mut().insert(name.to_string(), got.clone());
        got
    }

    fn place(&self) -> &str {
        "the notebook"
    }
}

/// The notebook's variable `name` as a value (the user's ruling of
/// 2026-12-01: "converting anything useful, mapping python types to
/// quarb (e.g. datetime to instant); DataFrame to quarb tables";
/// "Unconvertible value should be rejected appropriately (e.g.
/// trying $,f for a function f should point to the environment form
/// py:f)"). `None`: the notebook has no such name.
fn notebook_value(
    py: Python<'_>,
    lookup: &Bound<'_, PyAny>,
    name: &str,
) -> Option<Result<Value, String>> {
    let obj = match lookup.call1((name,)) {
        Ok(obj) => obj,
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyKeyError>(py) => return None,
        Err(e) => return Some(Err(e.value(py).to_string())),
    };
    // What is no value: a function and a class are called, a module
    // holds functions; each has its command.
    let is = |kind: &str| -> bool {
        py.import("inspect")
            .and_then(|m| m.getattr(kind))
            .and_then(|f| f.call1((&obj,)))
            .and_then(|b| b.is_truthy())
            .unwrap_or(false)
    };
    if is("ismodule") {
        return Some(Err(format!(
            "'$,{name}' reads a value and the notebook's '{name}' is a module: its functions are commands, '| py:{name}.NAME'"
        )));
    }
    if is("isclass") {
        return Some(Err(format!(
            "'$,{name}' reads a value and the notebook's '{name}' is a class: it is called as a command, '| py:{name}'"
        )));
    }
    if obj.is_callable() {
        return Some(Err(format!(
            "'$,{name}' reads a value and the notebook's '{name}' is a function: it is called as a command, '| py:{name}'"
        )));
    }
    Some(
        quarb_pyvalue::py_to_value(&obj)
            .map_err(|e| format!("reading the notebook's '{name}': {}", e.value(py))),
    )
}

/// A notebook's opening session memory: `--pretty=structures`.
fn notebook_session() -> quarb::SessionMemory {
    let memory = quarb::session_memory();
    memory.borrow_mut().pretty = quarb::PrettyMode::Structures;
    memory
}

impl Document {
    /// What a run of this document is given now.
    fn host(&self) -> Host {
        let hosted = self.hosted.borrow();
        Host {
            session: self.session.clone(),
            names: hosted.names.clone(),
            libraries: hosted.libraries.clone(),
            arbor: Some(*hosted.arbor.get_or_init(quarb::next_arbor)),
            apex: self.apex.clone(),
        }
    }

    fn run_query(&self, query: &str, budget: Option<&str>) -> PyResult<QueryResult> {
        if let Some(spec) = budget {
            let b = quarb::plan::Budget::parse(spec).map_err(value_error)?;
            let plan = self
                .doc
                .plan(query, Some(&b), &self.host())
                .map_err(value_error)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(value_error(quarb::QuarbError::refused(why).to_string()));
            }
        }
        self.doc.execute(query, &self.host()).map_err(value_error)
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
            let b = quarb::plan::Budget::parse(spec).map_err(value_error)?;
            let plan = self
                .doc
                .plan(query, Some(&b), &self.host())
                .map_err(value_error)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(value_error(quarb::QuarbError::refused(why).to_string()));
            }
        }
        let mode = self.session.borrow().pretty;
        if quarb::closes_with_table(query) {
            let (rows, text, grid) = self.doc.table(query, &self.host()).map_err(value_error)?;
            let values = rows
                .iter()
                .map(|v| value_to_py(py, v))
                .collect::<PyResult<Vec<_>>>()?;
            let html = quarb::rich::html_of(&[], Some(&grid), None, mode);
            return Ok((values, Some(text), html));
        }
        let (result, drawing) = self
            .doc
            .execute_html(query, &self.host())
            .map_err(value_error)?;
        let (values, plain): (Vec<Py<PyAny>>, Vec<Value>) = match result {
            QueryResult::Values(vs) => (
                vs.iter()
                    .map(|v| answer_to_py(py, v))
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
            value_error(format!(
                "set_pretty({word:?}): the setting is off, structures or always"
            ))
        })?;
        self.session.borrow_mut().pretty = mode;
        Ok(())
    }

    /// Hand the document the variables of the notebook it stands in
    /// (the user's ruling of 2026-12-01): `lookup(name)` answers a
    /// variable's value and raises `KeyError` where the notebook has
    /// none; any other exception it raises is the refusal's
    /// sentence. A query then reads a variable as `$,name` wherever
    /// the session memory holds no value under the name (a pushed
    /// name wins), converted as a library's answer is: a number, a
    /// text, a list, a dict as a record, a `datetime` as an instant,
    /// a `DataFrame` as a table. A function, a class and a module
    /// are refused toward their command (`| py:f`). `None` takes
    /// the notebook away.
    #[pyo3(signature = (lookup=None))]
    fn set_names(&self, lookup: Option<Py<PyAny>>) {
        self.hosted.borrow_mut().names = lookup.map(std::rc::Rc::new);
    }

    /// Mount a namespace of the notebook as an environment under
    /// `alias` (the user's ruling of 2026-12-01: "agreed with the
    /// py: environment"): `module` is the name the namespace's
    /// module is registered under in `sys.modules`. Its functions
    /// are then commands, `| py:shout`, `@| py:total`: the input the
    /// first positional parameter, operands in order, options the
    /// keywords. A function defined again in a later cell is read
    /// again. Mounting an alias a second time replaces the first.
    fn mount_namespace(&self, alias: &str, module: &str) -> PyResult<()> {
        let env = quarb_pyvalue::ModuleEnvironment::namespace(alias, module, "the notebook")
            .map_err(value_error)?;
        let mut hosted = self.hosted.borrow_mut();
        hosted.libraries.retain(|l| l.prefix() != alias);
        hosted.libraries.push(std::sync::Arc::new(env));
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
            QueryResult::Values(vs) => vs.iter().map(|v| answer_to_py(py, v)).collect(),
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
            let b = quarb::plan::Budget::parse(spec).map_err(value_error)?;
            let plan = self
                .doc
                .plan(query, Some(&b), &self.host())
                .map_err(value_error)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(value_error(quarb::QuarbError::refused(why).to_string()));
            }
        }
        let (result, html) = self
            .doc
            .execute_html(query, &self.host())
            .map_err(value_error)?;
        let values = match result {
            QueryResult::Values(vs) => vs
                .iter()
                .map(|v| answer_to_py(py, v))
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
            n => Err(value_error(format!(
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
                        "records() expects records (a query that ends in `| %` or in %(…)); got {other}"
                    ))),
                })
                .collect(),
            // (nothing is converted on the way: a node is a record
            // where the query says so, and the refusal says how)
            QueryResult::Nodes(_) => Err(PyTypeError::new_err(
                "records() expects records, and the query answered nodes: `| %` after it makes \
                 each node the record of its properties, %(…) a record of the fields named \
                 (values() answers the nodes' locators)",
            )),
        }
    }

    /// Execute `query` and return the result lines as strings, as
    /// the `qua` CLI renders them: the string-faithful layer
    /// ([`run`], [`run_file`]) over a document already opened, so
    /// `quarb.open(path).lines(query)` reads whatever `open` opens.
    fn lines(&self, query: &str) -> PyResult<Vec<String>> {
        render_lines(&self.doc, query, &self.host())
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
            let b = quarb::plan::Budget::parse(spec).map_err(value_error)?;
            let plan = self
                .doc
                .plan(query, Some(&b), &self.host())
                .map_err(value_error)?;
            if let Some(why) = b.exceeded_by(&plan) {
                return Err(value_error(quarb::QuarbError::refused(why).to_string()));
            }
        }
        let (rows, text, html) = self.doc.table(query, &self.host()).map_err(value_error)?;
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
            .map_err(value_error)?;
        let plan = self
            .doc
            .plan(query, b.as_ref(), &self.host())
            .map_err(value_error)?;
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
        doc: Doc::parse(text, format).map_err(value_error)?,
        fmt: format.to_string(),
        session: notebook_session(),
        hosted: Default::default(),
        apex: None,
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
                value_error(format!(
                    "cannot infer format from extension: {}",
                    path.display()
                ))
            })?
            .to_string(),
    };
    let text = std::fs::read_to_string(&path)?;
    Ok(Document {
        doc: Doc::parse(&text, &format).map_err(value_error)?,
        fmt: format,
        session: notebook_session(),
        hosted: Default::default(),
        apex: Some(quarb::target::source_name(&path.display().to_string())),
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
        return Err(value_error("descend= is retired: write graft=True"));
    }
    let opts = quarb_open::OpenOpts {
        graft,
        no_graft,
        ..Default::default()
    };
    let m = quarb_open::open_target(path, &opts).map_err(|e| value_error(format!("{e:#}")))?;
    Ok(Document {
        doc: Doc::Remote(Dyn(m.adapter), m.render),
        fmt: m.family.to_string(),
        session: notebook_session(),
        hosted: Default::default(),
        apex: Some(quarb::target::source_name(path)),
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
    .map_err(value_error)?;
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
        .map_err(|e| value_error(e.to_string()))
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
    .map_err(value_error)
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
    quarb::man::man(&args).map_err(value_error)
}

#[pyfunction]
fn defs_only(text: &str) -> PyResult<bool> {
    quarb::defs_only(text).map_err(|e| value_error(e.to_string()))
}

/// Execute `query` against `input` parsed as `format` and return
/// the result lines as strings — the qua CLI's exact rendering.
/// The low-level layer; prefer [`loads`] + [`Document`] for typed
/// results.
#[pyfunction]
fn run(query: &str, input: &str, format: &str) -> PyResult<Vec<String>> {
    let doc = Doc::parse(input, format).map_err(value_error)?;
    render_lines(&doc, query, &Host::plain(notebook_session()))
}

/// Execute `query` against the file at `path`, inferring the
/// format from the extension; result lines as strings, as with
/// [`run`].
#[pyfunction]
fn run_file(query: &str, path: PathBuf) -> PyResult<Vec<String>> {
    let format = format_of(&path).ok_or_else(|| {
        value_error(format!(
            "cannot infer format from extension: {}",
            path.display()
        ))
    })?;
    let input = std::fs::read_to_string(&path)?;
    let doc = Doc::parse(&input, format).map_err(value_error)?;
    render_lines(&doc, query, &Host::plain(notebook_session()))
}

fn render_lines(doc: &Doc, query: &str, host: &Host) -> PyResult<Vec<String>> {
    match doc.execute(query, host).map_err(value_error)? {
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
    // The interpreter is the one that loaded this module: its path
    // is the installation's already (a notebook's environments run
    // in it).
    quarb_pyvalue::foreign::interpreter_is_the_hosts();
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
    // (a table of an answer: its rows, which know their columns)
    m.add("Table", quarb_pyvalue::foreign::table_class(m.py())?)?;
    m.add_function(wrap_pyfunction!(loads, m)?)?;
    m.add_function(wrap_pyfunction!(load, m)?)?;
    m.add_function(wrap_pyfunction!(open, m)?)?;
    m.add_function(wrap_pyfunction!(mount, m)?)?;
    m.add_function(wrap_pyfunction!(_session_mount, m)?)?;
    m.add_function(wrap_pyfunction!(_session_document, m)?)?;
    m.add_function(wrap_pyfunction!(_mount_statements, m)?)?;
    m.add_function(wrap_pyfunction!(_quai_blocks, m)?)?;
    m.add_function(wrap_pyfunction!(_model_cell_statements, m)?)?;
    m.add_function(wrap_pyfunction!(_model_cell, m)?)?;
    m.add_function(wrap_pyfunction!(_opens_model_cell, m)?)?;
    m.add_function(wrap_pyfunction!(_session_unmount, m)?)?;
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
