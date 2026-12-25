//! Browser build of interactive Quarb — the `demo.quarb.org/quai`
//! session playground.
//!
//! One [`QuaiSession`] object wraps a [`quarb_session::Session`] over a
//! single pasted text document (the text-format adapter subset). It
//! carries the full `&N` / `&N!` / `&N=` fragment history, exactly as the
//! native `quai` REPL, and hands each line's result back to JS as
//! JSON. Persistence is the JS layer's job (an optional localStorage
//! checkbox): [`QuaiSession::state`] serializes the history and
//! [`QuaiSession::restore`] reloads it.

use quarb_session::{Doc, LocalExecutor, MemStore, Session, Source};
use serde_json::json;
use wasm_bindgen::prelude::*;

/// An error as the page takes it. Every error this module hands to
/// the page is made here, and its words pass through the mask here
/// ([`quarb::target::masked`]): a source's address may hold a token,
/// and a text that quotes it prints none.
fn js_error(message: &str) -> JsError {
    JsError::new(&quarb::target::masked(message))
}

/// Highlight a query as HTML `<span class="qh-…">` markup — the same
/// token model as the terminal (`highlight_ansi`) and the JupyterLab
/// CodeMirror extension. The playground uses it to color the input
/// line and the transcript echo.
#[wasm_bindgen]
pub fn highlight(query: &str) -> String {
    quarb::highlight::highlight_html(query)
}

/// The engine's table stylesheet, scoped under `.quarb-table`: a
/// host includes it once and every grid it renders is dressed.
#[wasm_bindgen]
pub fn table_css() -> String {
    quarb::TABLE_CSS.to_string()
}

/// The stylesheet of every rich form (the grid, the drawings, the
/// diagnostics block): what [`table_css`] names, under the rendering
/// rule's name (`quarb::rich::css`).
#[wasm_bindgen(js_name = richCss)]
pub fn rich_css() -> String {
    quarb::rich::css().to_string()
}

/// The engine version string, for the playground footer.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// The notation a format word names on the page: those of every
/// host's `?format=` option, and the ones the page's session reads
/// besides (a treebank, kaiv and daiv, TeX, a SQLite file fetched
/// with no name that says so).
fn page_format(word: &str) -> Option<&'static str> {
    quarb::format_word(word).or(match word {
        "conllu" => Some("conllu"),
        "kaiv" => Some("kaiv"),
        "daiv" => Some("daiv"),
        "tex" | "latex" => Some("tex"),
        "sqlite" | "db" => Some("sqlite"),
        _ => None,
    })
}

/// A notebook's model cell as the engine reads it, for the page that
/// fetches what the cell mounts: a JSON object `{"error", "mounts",
/// "rest"}`. `mounts` holds one object for each mount string of the
/// cell's `mount` statements, in order: `"name"` (the name written,
/// null where the string has none), `"default"` (the name a source
/// with none takes beside others, its file's; null where the target
/// gives none), `"target"` (the readings, the target and its options
/// as written) and `"reread"` (true for `NAME=?options`, which
/// fetches nothing: the session reads a mounted source again when
/// the cell is replayed). `rest` is the cell's other statements,
/// each closed with `;`, a line each: the model the page hands over
/// with the sources. `error` is the engine's own sentence where the
/// cell does not read (the colon statement of 0.75 among them, with
/// the line that replaces it), and null otherwise.
///
/// The page read the cell by a pattern of its own (`mount NAME:
/// TARGET;`, one source a statement, split at every `;`): a second
/// reader of the mount statement, which the one reader of mount
/// strings retired.
#[wasm_bindgen(js_name = modelCell)]
pub fn model_cell(text: &str) -> String {
    model_cell_read(text).to_string()
}

fn model_cell_read(text: &str) -> serde_json::Value {
    let refused =
        |why: String| json!({"error": quarb::target::masked(&why), "mounts": [], "rest": ""});
    // the cell reads as a model's text, or the parser says why not
    if let Err(e) = quarb_model::parse_model(text) {
        return refused(e.to_string());
    }
    let statements = match quarb_model::model_statements(text) {
        Ok(statements) => statements,
        Err(e) => return refused(e.to_string()),
    };
    let mut mounts = Vec::new();
    let mut rest = Vec::new();
    for stmt in statements {
        let strings = stmt
            .strip_prefix("mount")
            .filter(|after| after.starts_with(char::is_whitespace))
            .map(quarb::split_mount_strings);
        let Some(strings) = strings else {
            rest.push(format!("{stmt};"));
            continue;
        };
        for string in strings {
            // the page opens no source of a scheme of its own: before
            // a colon stands a reading, and a format is the target's
            // option, `?format=csv` (the user's ruling of 2026-12-02:
            // the page took a format word there through 0.75, and
            // no other host did)
            let read = match quarb::read_mount_string_with(string, &|_| false, &page_format) {
                Ok(read) => read,
                Err(e) => return refused(e.to_string()),
            };
            let reread = read.target.raw().starts_with('?');
            mounts.push(json!({
                "name": read.name,
                "default": if reread { None } else { default_name(read.target.raw()) },
                // (the page fetches it: as written)
                "target": read.target.raw(),
                "reread": reread,
            }));
        }
    }
    json!({"error": null, "mounts": mounts, "rest": rest.join("\n")})
}

/// Convert a JS `Date.now()` millisecond value to the engine's
/// `(seconds, nanos)` invocation instant.
fn now_parts(now_millis: f64) -> (i64, u32) {
    let secs = (now_millis / 1000.0).floor();
    let nanos = ((now_millis - secs * 1000.0) * 1_000_000.0).round() as u32;
    (secs as i64, nanos.min(999_999_999))
}

/// Standard base64 (with or without padding) — enough to carry an
/// uploaded database across the JS boundary without a dependency.
fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let chars: Vec<u8> = s
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
        .collect();
    let mut out = Vec::with_capacity(chars.len() * 3 / 4);
    for chunk in chars.chunks(4) {
        let mut acc = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            acc |= val(c)? << (18 - 6 * i);
        }
        let n = chunk.len();
        if n < 2 {
            return None;
        }
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

/// A source as the page handed it over, kept by the session: the
/// page fetched the bytes and the engine cannot, so a
/// `mount NAME=?options` line re-reads from here.
#[derive(Clone)]
struct Kept {
    name: String,
    format: String,
    text: Option<String>,
    bytes: Option<Vec<u8>>,
    url: Option<String>,
    /// The mount options as a target writes them after `?`.
    options: String,
    /// A model cell's mount always names its root, one mount as
    /// several (spec: .quai).
    named: bool,
    /// The files the options name (`conllu=`, `cast=`, …), each by
    /// the option's value as written and its text: the page fetched
    /// them, the session holds them for a later re-read.
    files: Vec<(String, String)>,
}

/// The sources of a `sources_json` array: `{"name", "format",
/// "text"}` objects, or `"bytes_b64"` for a binary source (a
/// database, a site's tarball), each with optional `"url"`,
/// `"options"` (the mount options, `null=NA&decimal=comma`) and
/// `"named"`.
fn parse_sources(sources_json: &str) -> Result<Vec<Kept>, String> {
    let sources: serde_json::Value =
        serde_json::from_str(sources_json).map_err(|e| format!("bad sources array: {e}"))?;
    let mut kept = Vec::new();
    for s in sources.as_array().into_iter().flatten() {
        let field = |k: &str| s.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        let (Some(name), Some(format)) = (field("name"), field("format")) else {
            return Err("each source needs name and format".into());
        };
        let bytes = match field("bytes_b64") {
            Some(b64) => Some(b64_decode(&b64).ok_or_else(|| format!("'{name}': bad base64"))?),
            None => None,
        };
        let text = field("text");
        if bytes.is_none() && text.is_none() {
            return Err(format!("'{name}': a source needs text or bytes_b64"));
        }
        kept.push(Kept {
            name,
            format,
            text,
            bytes,
            url: field("url"),
            options: field("options")
                .map(|o| o.trim_start_matches('?').to_string())
                .unwrap_or_default(),
            named: s.get("named").and_then(|v| v.as_bool()).unwrap_or(false),
            files: s
                .get("files")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    Some((
                        f.get("name")?.as_str()?.to_owned(),
                        f.get("text")?.as_str()?.to_owned(),
                    ))
                })
                .collect(),
        });
    }
    if kept.is_empty() {
        return Err("no sources to mount".into());
    }
    Ok(kept)
}

/// Why a session's sources do not stand: the sentence the page
/// shows and, where a source could not be read, the same failure as
/// a diagnostic under the code every host tells it by (the user's
/// ruling of 2026-12-22, L110: "agreed, (a)"), `SOURCE_NOT_OPENED`
/// at the mount. The sentence names the mount and gives the
/// reader's own words, as it did; the page fetched the target, and
/// its failure to fetch is the page's to tell. A failure the engine
/// raised under a code keeps it: what the options alone show wrong
/// (an option that is not known, a value that an option does not
/// take, an option that the source's kind does not take) is `SYNTAX`
/// at the mount, as the session crate's reader raises it. Any other
/// refusal is its sentence alone, as before.
struct NotStanding {
    why: String,
    diagnostic: Option<quarb::Diagnostic>,
}

impl From<String> for NotStanding {
    fn from(why: String) -> NotStanding {
        NotStanding {
            why,
            diagnostic: None,
        }
    }
}

impl NotStanding {
    /// A source that could not be read, in the sentence `why`;
    /// `coded` is the engine's own error where the failure is one.
    fn unread(why: String, coded: Option<&quarb::QuarbError>) -> NotStanding {
        let mut diagnostic = match coded {
            Some(e) => e.diagnostic(),
            None => quarb::Diagnostic::error(quarb::diagnostic::SOURCE_NOT_OPENED, "mount", ""),
        };
        diagnostic.message = quarb::target::masked(&why).into_owned();
        NotStanding {
            why,
            diagnostic: Some(diagnostic),
        }
    }

    /// The envelope of a line that the refusal ends: the sentence as
    /// the error, and the diagnostic, where there is one, as the
    /// array's one item ([`error_envelope`] writes a query's error
    /// so).
    fn envelope(self) -> String {
        envelope_full(
            "",
            vec![],
            None,
            Some(self.why),
            Vec::new(),
            None,
            self.diagnostic.into_iter().collect(),
        )
    }
}

/// The mounted [`Doc`] of the kept sources, each read as the native
/// opener reads a target ([`Doc::read`]: its format word, its mount
/// options, the composing layer). A single source mounts path-bare
/// at the root, as one source on the command line does; several
/// mount as named children — and so does a single source carrying
/// `named`, the way a model cell's `mount NAME=TARGET;` always
/// names its root (spec: .quai).
fn build(
    sources: &[Kept],
) -> Result<(Doc, std::collections::HashMap<String, quarb::NodeId>), NotStanding> {
    let named = sources.iter().any(|s| s.named);
    let mut parts: Vec<(String, Doc)> = Vec::new();
    let mut urls: Vec<(String, String)> = Vec::new();
    for s in sources {
        let doc = if s.format == "site" {
            // A website as one source: `text` is a JSON object
            // `{"base": "https://example.org/", "pages": {path: html}}`
            // — the web level over the memory store, every page
            // grafted at the text level on entry.
            let text = s
                .text
                .as_deref()
                .ok_or_else(|| format!("'{}': a site source needs text", s.name))?;
            site_doc(text).map_err(|e| NotStanding::unread(format!("'{}': {e}", s.name), None))?
        } else {
            let files: Vec<(&str, &str)> = s
                .files
                .iter()
                .map(|(n, t)| (n.as_str(), t.as_str()))
                .collect();
            Doc::read(&Source {
                format: &s.format,
                text: s.text.as_deref(),
                bytes: s.bytes.as_deref(),
                options: &s.options,
                url: s.url.as_deref(),
                files: &files,
            })
            .map_err(|e| {
                NotStanding::unread(
                    format!("'{}': {e:#}", s.name),
                    e.chain()
                        .find_map(|cause| cause.downcast_ref::<quarb::QuarbError>()),
                )
            })?
        };
        // A source that knows its URL joins the acquisition story:
        // relative hrefs resolve against it, and the arrow can land
        // on it from a sibling source.
        if let Some(url) = &s.url
            && s.bytes.is_none()
        {
            urls.push((s.name.clone(), url.clone()));
        }
        parts.push((s.name.clone(), doc));
    }
    let doc = match parts.len() {
        // A single source stays path-bare at the root — unless it
        // asked for its name.
        1 if !named => parts.remove(0).1,
        _ => Doc::mount_docs(parts).map_err(|e| format!("{e:#}"))?,
    };
    let roots = doc.url_roots(&urls);
    Ok((doc, roots))
}

/// The executor over the kept sources, under the model's
/// declarations when there is one.
fn executor_of(
    sources: &[Kept],
    model: Option<&str>,
    now_millis: f64,
) -> Result<LocalExecutor, NotStanding> {
    // a session whose last mount was taken away has no source, as a
    // calculator's: a bare root
    let (doc, roots) = if sources.is_empty() {
        (Doc::bare(), Default::default())
    } else {
        build(sources)?
    };
    let model = match model {
        Some(text) => {
            Some(quarb_model::parse_model(text).map_err(|e| format!("parsing model: {e}"))?)
        }
        None => None,
    };
    // (one source that no mount names is mounted alone, and a
    // provenance names it by the name the page keeps it under)
    let apex = match sources {
        [one] if !one.named => Some(one.name.clone()),
        _ => None,
    };
    Ok(LocalExecutor::new(doc, now_parts(now_millis), false)
        .with_apex_source(apex)
        .with_model(model)
        .with_url_roots(roots))
}

/// The statements of a line or a cell that re-read mounted sources
/// under options: `mount NAME=?options` (the name left out where
/// one source is mounted), one or several, a `;` after each or
/// none. On a line every statement must be one: `None` where the
/// text is anything else. In a notebook's model cell (`in_file`)
/// the other statements were applied when the session opened and
/// are passed over; `None` where the cell re-reads nothing.
fn remount_statements(text: &str, in_file: bool) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    for stmt in text.split(';') {
        let stmt = stmt.trim();
        if stmt.is_empty() {
            continue;
        }
        // the mount strings of 0.76: `mount NAME=?options`, `mount
        // ?options` for the one source, several in a statement
        let re_read: Option<Vec<(String, String)>> = stmt
            .strip_prefix("mount")
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .map(quarb::split_mount_strings)
            .filter(|strings| !strings.is_empty())
            .and_then(|strings| {
                strings
                    .iter()
                    .map(|string| {
                        let read = quarb::read_mount_string(string, &|_| true).ok()?;
                        let options = read.target.raw().strip_prefix('?')?;
                        Some((read.name.unwrap_or_default(), options.to_string()))
                    })
                    .collect()
            });
        match re_read {
            Some(pairs) => out.extend(pairs),
            None if in_file => continue,
            None => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A kept source as the session's mounting rules see it
/// ([`quarb_session::mounting`]): its name where it has one (a source
/// alone that did not ask for its name is the apex mount), and what
/// tells it from another, the URL it came from or its name.
fn standing_of(sources: &[Kept]) -> Vec<quarb_session::mounting::Standing> {
    let named = sources.len() > 1 || sources.iter().any(|s| s.named);
    sources
        .iter()
        .map(|s| quarb_session::mounting::Standing {
            name: named.then(|| s.name.clone()),
            target: s.url.clone().unwrap_or_else(|| s.name.clone()).into(),
        })
        .collect()
}

/// A mount string's target as the page fetches it, and the mount
/// options it carries. Of a URL the pairs after its LAST `?` are the
/// mount's (ruling 2026-11-14): a URL's own query stands before a
/// second one, `…/api?page=2?format=json`, and `…/api?page=2?` is a
/// URL with a query and a mount with no option. It is the rule the
/// page's notebooks have had; the session's own line took a URL
/// whole with no options, so the same string read two ways on one
/// page. Of any other target the options open at the first `?`.
fn fetch_and_options(target: &str) -> (std::borrow::Cow<'_, str>, &str) {
    use std::borrow::Cow;
    if target.contains("://") {
        // (a fragment is the URL's: no option stands in it, and it
        // stays on the URL)
        let (body, fragment) = match target.find('#') {
            Some(at) => (&target[..at], &target[at..]),
            None => (target, ""),
        };
        match body.rfind('?') {
            Some(at) if fragment.is_empty() => (Cow::Borrowed(&body[..at]), &body[at + 1..]),
            Some(at) => (
                Cow::Owned(format!("{}{fragment}", &body[..at])),
                &body[at + 1..],
            ),
            None => (Cow::Borrowed(target), ""),
        }
    } else {
        let (path, options) = quarb::target_and_options(target);
        (Cow::Borrowed(path), options.unwrap_or_default())
    }
}

/// The name a target with none takes beside other sources: the stem
/// of its last path segment.
fn default_name(target: &str) -> Option<String> {
    // the readings in front are no part of the file's name (`mount
    // text:oncall.txt` beside another source is `/oncall`; the word
    // was taken into the stem, which no step spells, and the mount
    // was refused for want of a name)
    let mut target = target;
    while let Some((word, rest)) = target.split_once(':') {
        if rest.starts_with("//") || !quarb::source::READINGS.contains(&word) {
            break;
        }
        target = rest;
    }
    let (path, _) = fetch_and_options(target);
    let path = path.split(['?', '#']).next().unwrap_or(&path);
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    let stem = last.rsplit_once('.').map_or(last, |(stem, _)| stem);
    (!stem.is_empty() && quarb::bare_step_spells(stem)).then(|| stem.to_string())
}

/// Where the session's sources stand, as a mount line's note says it.
fn mounted_line(sources: &[Kept]) -> String {
    match sources {
        [one] if !one.named => "/ (an apex mount: the one source is the root)".to_string(),
        many => many
            .iter()
            .map(|s| format!("/{}", s.name))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The web level over pages in memory, riding the session's Boxed
/// door the way kaiv does: the adapter is Rc-shared between the
/// Doc and its locator renderer.
fn site_doc(text: &str) -> Result<Doc, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("reading the site: {e}"))?;
    let base = v
        .get("base")
        .and_then(|b| b.as_str())
        .unwrap_or("")
        .to_string();
    let pages = v
        .get("pages")
        .and_then(|p| p.as_object())
        .ok_or_else(|| "a site needs a \"pages\" object of path to html".to_string())?;
    let files = pages
        .iter()
        .filter_map(|(path, html)| {
            html.as_str().map(|h| quarb_web::PageFile {
                path: path.clone(),
                html: h.to_string(),
            })
        })
        .collect();
    let store = quarb_web::MemoryStore::build(
        quarb_web::SiteInput {
            base_url: base,
            snapshot: None,
        },
        files,
    );
    let a = std::rc::Rc::new(quarb_web::WebAdapter::new(store));
    let r = a.clone();
    Ok(Doc::Boxed(
        quarb_session::doc::Dyn(Box::new(quarb_mount::Shared(a))),
        Box::new(move |n| r.locator(n)),
        "web",
    ))
}

/// One diagnostic as the page reads it: `{severity, code, site,
/// message, tail}`, the severity word in lower case; `tail` is the
/// door to the code's remedy (`Narrow first: man SORT_NOT_PUSHED`),
/// null for a code that has none.
fn diag_json(d: &quarb::Diagnostic) -> serde_json::Value {
    // the manual is a line of the session here
    quarb::diagnostic::set_manual_door("man");
    json!({
        "severity": d.severity.word(),
        "code": d.code,
        "site": d.site,
        "message": d.message,
        "tail": d.tail(),
    })
}

/// The envelope of a withheld answer: `error` the displayed message
/// (as before), and the same error as the diagnostics array's one
/// item with its code and site (a Quarb error's own; `ERROR` at
/// `query` for a host failure).
fn error_envelope(label: &str, e: &anyhow::Error) -> String {
    let message = format!("{e:#}");
    let d = match e.downcast_ref::<quarb::QuarbError>() {
        Some(q) => q.diagnostic(),
        None => quarb::Diagnostic::error(quarb::diagnostic::ERROR, "query", message.clone()),
    };
    envelope_full(
        label,
        vec![],
        None,
        Some(message),
        Vec::new(),
        None,
        vec![d],
    )
}

/// A result envelope for JS: the `&N` label, the output lines, and an
/// optional note or error (exactly one of note/error, or neither).
fn envelope(
    label: &str,
    lines: Vec<String>,
    note: Option<String>,
    error: Option<String>,
) -> String {
    envelope_refs(label, lines, note, error, Vec::new())
}

/// The envelope of a line that asks for the manual
/// ([`quarb::man::line`]): the page's lines under no label, or the
/// door's message as the error; `None` for any other line.
fn manual(line: &str) -> Option<String> {
    // The build, for the root word `version`: this one reads what
    // the page hands it, as text or as bytes.
    // (the readers are the session crate's to name, by its features)
    let readers = quarb_session::readers();
    let listed = match readers.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => readers.join(""),
    };
    quarb::man::set_build(quarb::man::Build {
        name: "quai-wasm",
        version: env!("CARGO_PKG_VERSION"),
        commit: option_env!("QUARB_BUILD_COMMIT"),
        has: vec![
            (
                "adapters",
                format!("{listed}, from the page's text or bytes"),
            ),
            ("Python libraries", "none".to_string()),
        ],
    });
    Some(match quarb::man::line(line)? {
        Ok(text) => envelope("", text.lines().map(String::from).collect(), None, None),
        Err(e) => envelope("", vec![], None, Some(e)),
    })
}

/// [`envelope`], carrying the run's unresolved external
/// references — the identifiers (URLs) the query referenced
/// (`::href-->`) but could not reach. The host may acquire them,
/// remount, and re-run.
fn envelope_refs(
    label: &str,
    lines: Vec<String>,
    note: Option<String>,
    error: Option<String>,
    refs: Vec<String>,
) -> String {
    envelope_html(label, lines, note, error, refs, None)
}

/// [`envelope_refs`], carrying the HTML grid of a result whose
/// closing command is `@| pretty` (`html`, null otherwise): the
/// host draws it in place of the lines, dressed by
/// [`table_css`] once.
fn envelope_html(
    label: &str,
    lines: Vec<String>,
    note: Option<String>,
    error: Option<String>,
    refs: Vec<String>,
    html: Option<String>,
) -> String {
    envelope_full(label, lines, note, error, refs, html, Vec::new())
}

/// [`envelope_html`] with the run's diagnostics (spec: Diagnostics):
/// the warnings and infos beside an answer, in raising order; for a
/// withheld answer the error itself as the first and only item, so
/// a host reads one array whatever the outcome.
fn envelope_full(
    label: &str,
    lines: Vec<String>,
    note: Option<String>,
    error: Option<String>,
    refs: Vec<String>,
    html: Option<String>,
    diagnostics: Vec<quarb::Diagnostic>,
) -> String {
    // (every envelope is made here, and the error and the note it
    // carries pass through the mask here: a source's address may
    // hold a token, and a text that quotes it prints none)
    let said = |text: Option<String>| text.map(|t| quarb::target::masked(&t).into_owned());
    let (note, error) = (said(note), said(error));
    json!({
        "label": label,
        "lines": lines,
        "html": html,
        "note": note,
        "diagnostics": diagnostics.iter().map(diag_json).collect::<Vec<_>>(),
        "error": error,
        "refs": refs,
    })
    .to_string()
}

/// How many results a line answered, when every one of them is a
/// file record, a record with the fields `path` and `content`
/// (`| file(PATH)` makes one): what [`QuaiSession::archive`] packs.
fn file_records(cells: &[quarb_session::Cell]) -> Option<usize> {
    let is_file = |c: &quarb_session::Cell| match c {
        quarb_session::Cell::Value(quarb::Value::Record(r)) => {
            r.get("path").is_some() && r.get("content").is_some()
        }
        _ => false,
    };
    (!cells.is_empty() && cells.iter().all(is_file)).then_some(cells.len())
}

/// The envelope with its `files` member: the count of
/// [`file_records`], written only where there is one, so a page
/// offers the archive where the member is a number.
fn with_files(envelope: String, files: Option<usize>) -> String {
    match (files, envelope.strip_suffix('}')) {
        (Some(n), Some(open)) => format!("{open},\"files\":{n}}}"),
        _ => envelope,
    }
}

/// The files a line's results name, packed into the archive `name`
/// asks for by its ending (`.zip`, `.tar`, `.tar.gz`, `.tgz`) and
/// stamped `now_millis`, by the code `qua --save NAME.zip` packs
/// with. The error is the line to show.
fn packed(cells: &[quarb_session::Cell], name: &str, now_millis: f64) -> Result<Vec<u8>, String> {
    use quarb_archive::pack::{Packing, files, pack};
    let packing = Packing::of_name(name)
        .ok_or_else(|| format!("{name}: an archive's name ends in .zip, .tar, .tar.gz or .tgz"))?;
    let values: Vec<quarb::Value> = cells
        .iter()
        .map(|c| match c {
            quarb_session::Cell::Value(v) => v.clone(),
            // a node is no file record: the packer says so, by its
            // locator
            quarb_session::Cell::Node(locator) => quarb::Value::Str(locator.clone()),
        })
        .collect();
    let files = files(&values)?;
    pack(
        &files,
        packing,
        (now_millis / 1000.0).floor().max(0.0) as u64,
    )
}

#[wasm_bindgen]
pub struct QuaiSession {
    session: Session,
    /// What the session is mounted from, for a re-read under
    /// options (`mount NAME=?options`).
    sources: Vec<Kept>,
    /// The model the page handed over with the sources.
    model: Option<String>,
    now_millis: f64,
}

impl QuaiSession {
    /// A session over the kept sources.
    fn open(
        sources: Vec<Kept>,
        model: Option<String>,
        now_millis: f64,
    ) -> Result<QuaiSession, String> {
        // (a constructor's error is its text: the page has no array
        // of diagnostics to read before a session stands)
        let executor = Box::new(
            executor_of(&sources, model.as_deref(), now_millis).map_err(|refused| refused.why)?,
        );
        Ok(QuaiSession {
            session: Session::new(executor, Box::new(MemStore)),
            sources,
            model,
            now_millis,
        })
    }

    /// The mount strings of a mount line that brings sources, read by
    /// the model's parser, or the sentence that refuses the line: one
    /// that does not read (the colon statement of 0.75, in the
    /// parser's words, with the line that replaces it), one that
    /// mixes re-reads with new sources, an environment.
    fn brought_by(&self, text: &str) -> Result<Vec<quarb::MountString>, String> {
        let model = quarb_model::parse_model(text).map_err(|e| e.to_string())?;
        let mut incoming = Vec::new();
        for m in &model.mounts {
            if m.target.raw().starts_with('?') {
                return Err(
                    "a mount line either reads mounted sources again ('mount NAME=?options') \
                     or brings sources ('mount NAME=TARGET'): write the two on lines of their own"
                        .into(),
                );
            }
            if quarb::Environment::is_environment_target(m.target.raw()) {
                return Err(format!(
                    "mount '{}' names an environment ({}); a browser's session mounts sources, \
                     and an environment is mounted from a command line",
                    m.name, m.target
                ));
            }
            incoming.push(quarb::MountString {
                name: (!m.name.is_empty()).then(|| m.name.clone()),
                target: m.target.clone(),
            });
        }
        if incoming.is_empty() {
            return Err(
                "a mount line brings sources, 'mount NAME=TARGET', or reads mounted ones again \
                 under options, 'mount NAME=?null=NA&decimal=comma'"
                    .into(),
            );
        }
        Ok(incoming)
    }

    /// What the session's rules make of a line's mount strings over
    /// the sources that stand ([`quarb_session::mounting`]: a mount
    /// over an apex mount drops it, named mounts add up, a standing
    /// name is replaced).
    fn ruled(
        &self,
        incoming: &[quarb::MountString],
    ) -> Result<quarb_session::mounting::Mounting, String> {
        let host = quarb_session::mounting::Host {
            default_name: &default_name,
            under_options: &quarb_session::mounting::under_options,
        };
        quarb_session::mounting::mount_into(&standing_of(&self.sources), incoming, &host)
    }

    /// The reply to a mount line that brings sources, `mount
    /// NAME=TARGET` (the user's rulings of 2026-12-01: the statement
    /// is a session's line). The session cannot fetch, so it asks the
    /// page: the envelope's `"fetch"` lists what to fetch, each
    /// `{"name", "target", "options"}` in the order written (`name`
    /// the one the source will stand under, null for an apex mount),
    /// and the page then calls [`addSources`](Self::add_sources) with
    /// what it got, in that order, and this line. Nothing is
    /// committed yet. The envelope's `"error"` still says that a new
    /// source is the page's to add: a page that knows `"fetch"` acts
    /// on it and shows no error, and one that does not shows a
    /// sentence that is true of it. What can be refused before the
    /// fetch is.
    fn mount_asked(&self, text: &str) -> String {
        let refused = |why: String| envelope("", vec![], None, Some(why));
        let incoming = match self.brought_by(text) {
            Ok(incoming) => incoming,
            Err(why) => return refused(why),
        };
        let mounting = match self.ruled(&incoming) {
            Ok(mounting) => mounting,
            Err(why) => return refused(why),
        };
        let fetch: Vec<serde_json::Value> = incoming
            .iter()
            .enumerate()
            .map(|(nth, m)| {
                let name = mounting
                    .origin
                    .iter()
                    .position(|o| *o == quarb_session::mounting::Origin::Brought(nth))
                    .and_then(|at| mounting.sources[at].name.clone());
                let (target, options) = fetch_and_options(m.target.raw());
                json!({"name": name, "target": target, "options": options})
            })
            .collect();
        json!({
            "label": "",
            "lines": Vec::<String>::new(),
            "html": null,
            "note": null,
            "diagnostics": Vec::<serde_json::Value>::new(),
            "error": "a mount line reads a mounted source again under options, \
                      'mount NAME=?null=NA&decimal=comma'; a new source is the page's to add",
            "refs": Vec::<String>::new(),
            "fetch": fetch,
        })
        .to_string()
    }

    /// The reply to `remount` (the user's ruling of 2026-12-01: every
    /// source read again, "re-reading the file from disk for example,
    /// or reloading the page"). The session cannot fetch: where a
    /// source came from a URL it asks the page, as a mount line does
    /// (`"fetch"`, each `{"name", "target", "options"}`, and
    /// `"remount": true`), and the page hands what it got to
    /// [`addSources`](Self::add_sources) with the line `remount`.
    /// Where no source has a URL the session reads again what it
    /// holds and says so.
    fn remount_asked(&mut self, line: &str) -> String {
        let fetch: Vec<serde_json::Value> = self
            .sources
            .iter()
            .filter_map(|s| {
                let url = s.url.as_ref()?;
                Some(json!({"name": s.name, "target": url, "options": s.options}))
            })
            .collect();
        if fetch.is_empty() {
            return self.remounted(Vec::new(), line);
        }
        json!({
            "label": "",
            "lines": Vec::<String>::new(),
            "html": null,
            "note": null,
            "diagnostics": Vec::<serde_json::Value>::new(),
            "error": "remount reads every source again, and the page fetches them: this page \
                      does not",
            "refs": Vec::<String>::new(),
            "fetch": fetch,
            "remount": true,
        })
        .to_string()
    }

    /// `remount` with what the page fetched again, each in place of
    /// the source of its name; a source that was not fetched is read
    /// again from what the session holds.
    fn remounted(&mut self, fetched: Vec<Kept>, line: &str) -> String {
        let refused = |why: String| envelope("", vec![], None, Some(why));
        let mut sources = self.sources.clone();
        for new in fetched {
            let Some(old) = sources.iter_mut().find(|s| s.name == new.name) else {
                return refused(format!(
                    "no source is mounted as '{}'; the sources: {}",
                    new.name,
                    self.sources
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            };
            old.format = new.format;
            old.text = new.text;
            old.bytes = new.bytes;
            if !new.files.is_empty() {
                old.files = new.files;
            }
        }
        // (the read is this line's own work, told by no info: where
        // the memory holds values with origins the line says that
        // they answer none after it, the user's ruling of 2026-12-19,
        // AS170; asked of the reading that stands, before it goes)
        let told = if self.session.origins_at_stake() {
            vec![quarb_session::mounting::origins_lost_info("remount")]
        } else {
            Vec::new()
        };
        self.stand(
            sources,
            line,
            |stands| format!("remounted: {}", mounted_line(stands)),
            told,
        )
    }

    /// `unmount NAME …` (the user's ruling of 2026-12-01): the named
    /// mounts leave the session; what it holds of the others stays,
    /// and so do the history and what the session pushed.
    fn unmounted(&mut self, gone: &[String], line: &str) -> String {
        use quarb_session::mounting::{Host, Origin, unmount_from};
        let host = Host {
            default_name: &default_name,
            under_options: &quarb_session::mounting::under_options,
        };
        let left = match unmount_from(&standing_of(&self.sources), gone, &host) {
            Ok(left) => left,
            Err(why) => return envelope("", vec![], None, Some(why)),
        };
        let sources: Vec<Kept> = left
            .origin
            .iter()
            .filter_map(|origin| match origin {
                Origin::Kept(was) => {
                    // one named mount left stays a named mount
                    let mut kept = self.sources[*was].clone();
                    kept.named = true;
                    Some(kept)
                }
                _ => None,
            })
            .collect();
        let gone = gone
            .iter()
            .map(|n| format!("/{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        let again = quarb_session::mounting::read_again_said(&left.read_again);
        self.stand(
            sources,
            line,
            |stands| match stands {
                [] => format!("unmounted: {gone}; nothing is mounted"),
                some => format!("unmounted: {gone}; mounted: {}{again}", mounted_line(some)),
            },
            left.warnings,
        )
    }

    /// Put `sources` in the session's place: the executor rebuilt over
    /// them, the session's settings and what it pushed kept, the line
    /// committed. Refused, the session is as it was and the line
    /// takes no label.
    fn stand(
        &mut self,
        sources: Vec<Kept>,
        line: &str,
        said: impl FnOnce(&[Kept]) -> String,
        warnings: Vec<quarb::Diagnostic>,
    ) -> String {
        let executor = match executor_of(&sources, self.model.as_deref(), self.now_millis) {
            Ok(executor) => executor,
            Err(refused) => return refused.envelope(),
        };
        let executor = match self.session.session_memory() {
            Some(memory) => executor.with_session(memory),
            None => executor,
        };
        self.sources = sources;
        // (asked of the reading that stands, before it is replaced:
        // the values filed with origins answer none afterwards, and
        // the info that says the sources were read again says so)
        // (`remount` brings its own line of it and no other)
        let mut warnings = warnings;
        if self.session.origins_at_stake()
            && !quarb_session::mounting::tells_origins_lost(&warnings)
        {
            quarb_session::mounting::say_origins_lost(&mut warnings);
        }
        self.session.set_executor(Box::new(executor));
        let label = format!("&{}", self.session.line_no());
        self.session.commit(line.trim(), Vec::new());
        let note = said(&self.sources);
        envelope_full(&label, vec![], Some(note), None, Vec::new(), None, warnings)
    }

    /// `mount NAME=?options` (spec: .quai, the mount line; ruling
    /// 2026-11-12): re-read the named source under the options, the
    /// history and the labels kept. A line that brings a source asks
    /// the page to fetch it ([`mount_asked`](Self::mount_asked)): the
    /// page holds the door to the network. In a notebook's replay
    /// (`in_file`) a model cell that names targets was applied when
    /// the session opened and is left to that. `None` for any other
    /// text.
    fn remount(&mut self, text: &str, in_file: bool) -> Option<String> {
        let first = text.split_whitespace().next().unwrap_or_default();
        let model_cell = in_file
            && quarb_model::STATEMENTS.contains(&first)
            && !matches!(first, "def" | "macro");
        if first != "mount" && !first.starts_with("mount:") && !model_cell {
            return None;
        }
        let Some(statements) = remount_statements(text, in_file) else {
            if in_file {
                return None;
            }
            // one that brings a source asks the page to fetch it
            return Some(self.mount_asked(text));
        };
        let names = || {
            self.sources
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        // (the site of what the line is told: its first mount
        // string, as the plan of a mount line names it)
        let site = statements
            .first()
            .map(|(name, options)| match name.is_empty() {
                true => format!("?{options}"),
                false => format!("{name}=?{options}"),
            })
            .unwrap_or_default();
        // every statement resolved before anything is re-read
        let mut changes: Vec<(usize, String)> = Vec::new();
        for (name, options) in statements {
            let at = if name.is_empty() {
                if self.sources.len() != 1 {
                    return Some(envelope(
                        "",
                        vec![],
                        None,
                        Some(format!(
                            "name the source to re-read, 'mount NAME=?{options}'; the \
                             sources: {}",
                            names()
                        )),
                    ));
                }
                0
            } else {
                match self.sources.iter().position(|s| s.name == name) {
                    Some(at) => at,
                    None => {
                        return Some(envelope(
                            "",
                            vec![],
                            None,
                            Some(format!(
                                "no source is mounted as '{name}'; the sources: {}",
                                names()
                            )),
                        ));
                    }
                }
            };
            changes.push((at, options));
        }
        let before: Vec<(usize, String)> = changes
            .iter()
            .map(|(at, _)| (*at, self.sources[*at].options.clone()))
            .collect();
        for (at, options) in &changes {
            self.sources[*at].options = options.clone();
        }
        let executor = match executor_of(&self.sources, self.model.as_deref(), self.now_millis) {
            Ok(executor) => executor,
            Err(refused) => {
                for (at, options) in before {
                    self.sources[at].options = options;
                }
                return Some(refused.envelope());
            }
        };
        // the session's settings and what it pushed stay with it
        let executor = match self.session.session_memory() {
            Some(memory) => executor.with_session(memory),
            None => executor,
        };
        // (asked of the reading that stands, before it is replaced)
        let origins_at_stake = self.session.origins_at_stake();
        self.session.set_executor(Box::new(executor));
        let label = format!("&{}", self.session.line_no());
        self.session.commit(text, Vec::new());
        // Where the sources stand, and which were read again beside
        // the line's own: the status every mount line gives, in every
        // host (it said `NAME re-read under OPTIONS` here and nothing
        // in the others).
        let again: Vec<String> = self
            .sources
            .iter()
            .enumerate()
            .filter(|(at, _)| !changes.iter().any(|(changed, _)| changed == at))
            .map(|(_, s)| s.name.clone())
            .collect();
        let note = format!(
            "mounted: {}{}",
            mounted_line(&self.sources),
            quarb_session::mounting::read_again_said(&again)
        );
        let mounts: Vec<serde_json::Value> = changes
            .iter()
            .map(|(at, options)| json!({"name": self.sources[*at].name, "options": options}))
            .collect();
        // The info a line that reads a source again gives in every
        // host (SOURCES_REMOUNTED): the sources beside the line's
        // own were read again with it. This line said nothing here
        // where quai said it (lang's finding of 2026-12-08).
        let mut told: Vec<quarb::Diagnostic> =
            quarb_session::mounting::read_again_info(&again, &site)
                .into_iter()
                .collect();
        if origins_at_stake {
            quarb_session::mounting::say_origins_lost(&mut told);
        }
        Some(
            json!({
                "label": label,
                "lines": Vec::<String>::new(),
                "html": null,
                "note": note,
                "diagnostics": told.iter().map(diag_json).collect::<Vec<_>>(),
                "error": null,
                "refs": Vec::<String>::new(),
                "mount": mounts,
            })
            .to_string(),
        )
    }
}

#[wasm_bindgen]
impl QuaiSession {
    /// Open a session over `input` parsed as `format` (json, yaml,
    /// toml, csv, tsv, xml, html, markdown). `now_millis` pins the
    /// session's `now()` (pass `Date.now()`).
    #[wasm_bindgen(constructor)]
    pub fn new(format: &str, input: &str, now_millis: f64) -> Result<QuaiSession, JsError> {
        let one = Kept {
            name: format.to_string(),
            format: format.to_string(),
            text: Some(input.to_string()),
            bytes: None,
            url: None,
            options: String::new(),
            named: false,
            files: Vec::new(),
        };
        // the one document's error as it was: the parser's own
        QuaiSession::open(vec![one], None, now_millis).map_err(|e| {
            let own = e.strip_prefix(&format!("'{format}': ")).unwrap_or(&e);
            js_error(own)
        })
    }

    /// Open a session over *several* documents mounted as named
    /// children of one root, so a single query — including a `<=>`
    /// join — spans them all (`/name/...` paths). `sources_json` is a
    /// JSON array of `{"name", "format", "text"}` objects — or, for
    /// binary sources (an uploaded `.db`), `{"name", "format":
    /// "sqlite", "bytes_b64"}`. Names must be distinct. A single
    /// source mounts at the root, path-bare, exactly as the
    /// one-document constructor does.
    pub fn mount(sources_json: &str, now_millis: f64) -> Result<QuaiSession, JsError> {
        parse_sources(sources_json)
            .and_then(|sources| QuaiSession::open(sources, None, now_millis))
            .map_err(|e| js_error(&e))
    }

    /// [`mount`], enriched by a `--model` file (`model_text`): the
    /// session runs every line against the derived structure the
    /// model declares over the mounted sources — value containers,
    /// references, and pair edges. The model's own `mount` statements
    /// are ignored here (the sources come from the caller, not from
    /// disk the wasm cannot read); its `node`/`ref`/`edge`/`def`
    /// statements apply.
    #[wasm_bindgen(js_name = mountWithModel)]
    pub fn mount_with_model(
        sources_json: &str,
        model_text: &str,
        now_millis: f64,
    ) -> Result<QuaiSession, JsError> {
        parse_sources(sources_json)
            .and_then(|sources| {
                QuaiSession::open(sources, Some(model_text.to_string()), now_millis)
            })
            .map_err(|e| js_error(&e))
    }

    /// Run a line and render its results as exportable markup:
    /// `kind` is `md`, `html`, or `txt`. Text-level node results
    /// render structurally (sections back to headings, lists to
    /// lists); anything else degrades to prose lines. History refs
    /// (`&N`) resolve as in a normal line.
    pub fn render(&self, line: &str, kind: &str) -> Result<String, JsError> {
        // the HTML export is the rich form (the grid, a drawing) with
        // the stylesheet and the diagnostics, as the panel shows it;
        // the text lines in a `<pre>` where there is none
        if kind == "html" {
            return self
                .session
                .export_rich(line)
                .map_err(|e| js_error(&format!("{e:#}")));
        }
        self.session
            .export(line, kind)
            .map_err(|e| js_error(&format!("{e:#}")))
    }

    /// The session's `--pretty` setting from the host: `off`,
    /// `structures` or `always` — what `session(--pretty=…)` sets from
    /// a line. The extension opens at `structures`, the playground
    /// at `off` (its button runs the command).
    #[wasm_bindgen(js_name = setPretty)]
    pub fn set_pretty(&self, word: &str) -> Result<(), JsError> {
        let mode = quarb::PrettyMode::parse(word).ok_or_else(|| {
            js_error(&format!(
                "setPretty({word:?}): the setting is off, structures or always"
            ))
        })?;
        self.session.set_pretty(mode);
        Ok(())
    }

    /// The session's `--pretty` setting as its word.
    #[wasm_bindgen(getter)]
    pub fn pretty(&self) -> String {
        self.session.pretty_mode().word().to_string()
    }

    /// Hand over what the page fetched for a mount line, or for
    /// `remount`, and commit the line (the user's rulings of
    /// 2026-12-01). The line's reply named what to fetch (`"fetch"`);
    /// `sources_json` is those sources in that order, as
    /// [`mount`](Self::mount) takes them. A mount line is applied
    /// under the session's rules: a mount over an apex mount drops it
    /// (the reply's diagnostics carry APEX_DROPPED), named mounts add
    /// up, a mount under a name that stands takes its place
    /// (MOUNT_REPLACED). The history, the labels and what the session
    /// pushed stay. A refusal leaves the session as it was and
    /// commits nothing.
    #[wasm_bindgen(js_name = addSources)]
    pub fn add_sources(&mut self, sources_json: &str, line: &str) -> String {
        let refused = |why: String| envelope("", vec![], None, Some(why));
        let line = line.trim();
        if line.trim_end_matches(';').trim_end() == "remount" {
            // (an empty array: nothing was fetched again)
            let fetched = match parse_sources(sources_json) {
                Ok(fetched) => fetched,
                Err(e) if e == "no sources to mount" => Vec::new(),
                Err(e) => return refused(e),
            };
            return self.remounted(fetched, line);
        }
        let incoming = match self.brought_by(line) {
            Ok(incoming) => incoming,
            Err(why) => return refused(why),
        };
        let fetched = match parse_sources(sources_json) {
            Ok(fetched) => fetched,
            Err(e) => return refused(e),
        };
        if fetched.len() != incoming.len() {
            return refused(format!(
                "addSources: the line brings {} source(s) and {} were handed over",
                incoming.len(),
                fetched.len()
            ));
        }
        let mounting = match self.ruled(&incoming) {
            Ok(mounting) => mounting,
            Err(why) => return refused(why),
        };
        use quarb_session::mounting::Origin;
        let mut sources = Vec::with_capacity(mounting.sources.len());
        for (source, origin) in mounting.sources.iter().zip(&mounting.origin) {
            sources.push(match *origin {
                // (a line that brings sources reads none again)
                Origin::Kept(was) | Origin::Reread(was) => {
                    let mut kept = self.sources[was].clone();
                    if let Some(name) = &source.name {
                        kept.name = name.clone();
                        kept.named = true;
                    }
                    kept
                }
                Origin::Brought(nth) => {
                    let mut new = fetched[nth].clone();
                    let (target, options) = fetch_and_options(incoming[nth].target.raw());
                    if let Some(name) = &source.name {
                        new.name = name.clone();
                    }
                    new.named = source.name.is_some();
                    if new.options.is_empty() {
                        new.options = options.to_string();
                    }
                    if new.url.is_none() && target.contains("://") {
                        new.url = Some(target.into_owned());
                    }
                    new
                }
            });
        }
        let again = quarb_session::mounting::read_again_said(&mounting.read_again);
        self.stand(
            sources,
            line,
            |stands| format!("mounted: {}{again}", mounted_line(stands)),
            mounting.warnings,
        )
    }

    /// The `&N` a fresh line will claim.
    #[wasm_bindgen(getter)]
    pub fn line(&self) -> usize {
        self.session.line_no()
    }

    /// The fragment table (`def &1: …;` lines), for a history panel.
    pub fn history(&self) -> String {
        self.session.history().to_string()
    }

    /// Clear the history and restart numbering.
    pub fn reset(&mut self) {
        self.session.reset();
    }

    /// Serialize the durable state for localStorage.
    pub fn state(&self) -> String {
        json!({
            "line_no": self.session.line_no(),
            "defs_text": self.session.history(),
        })
        .to_string()
    }

    /// Restore a persisted state (from localStorage).
    pub fn restore(&mut self, state_json: &str) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(state_json) {
            let defs = v
                .get("defs_text")
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string();
            let line_no = v.get("line_no").and_then(|n| n.as_u64()).unwrap_or(1) as usize;
            self.session.restore(defs, line_no);
        }
    }

    /// Run one notebook-shaped cell, mirroring the Quarb kernel: a
    /// defs-only cell (allowing `#` comment lines) extends the macro
    /// table; anything else runs whole as a query — newlines are
    /// whitespace to the engine, and a cell may carry inline `def`s
    /// ahead of its query (the pivot-macro shape).
    pub fn run_cell(&mut self, text: &str) -> String {
        let stripped = quarb::strip_defs_comments(text);
        let t = stripped.trim();
        if t.is_empty() {
            return envelope("", vec![], None, None);
        }
        // `man sort`: the manual, as on a line
        if let Some(page) = manual(t) {
            return page;
        }
        // What the cell is, as every host of a session reads one
        // (`Session::read`): the previous-line forms refused (a
        // notebook names its cell, ruling 2026-11-11), definitions
        // alone, a model cell, a line's stored result or its live
        // reading (they went to the engine here, which has no such
        // suffixes, while `quai --run` read them), a query.
        let label = format!("&{}", self.session.line_no());
        match self.session.read(t, quarb_session::Reader::Cell) {
            quarb_session::Read::Manual(page) => match page {
                Ok(text) => envelope("", text.lines().map(String::from).collect(), None, None),
                Err(e) => envelope("", vec![], None, Some(e)),
            },
            quarb_session::Read::Refused(why) => envelope("", vec![], None, Some(why)),
            // A definition cell takes its ordinal and answers nothing.
            quarb_session::Read::Definitions(text) => match self.session.add_def(&text) {
                Ok(()) => envelope(&label, vec![], Some("definitions added".into()), None),
                Err(e) => envelope("", vec![], None, Some(format!("{e:#}"))),
            },
            // A model cell (spec: .quai, Kinds): `mount NAME:
            // ?options` in it is a re-read under options; the rest
            // the page applied when it opened the session
            // (`mountWithModel`). Here it takes its ordinal, so the
            // labels match the file's, and answers nothing.
            quarb_session::Read::Remount => self.remount_asked(t),
            quarb_session::Read::Unmount(gone) => self.unmounted(&gone, t),
            quarb_session::Read::Model(_) | quarb_session::Read::Mount(_) => {
                if let Some(reply) = self.remount(t, true) {
                    return reply;
                }
                self.session.commit(t, Vec::new());
                envelope(
                    &label,
                    vec![],
                    Some("model cell — applied when the session opened".into()),
                    None,
                )
            }
            quarb_session::Read::Stored(n) => self.replay_stored(&label, n),
            quarb_session::Read::Query { text, fresh } => self.run_query(&label, &text, fresh),
        }
    }

    /// Run one cell of a notebook being replayed, as `quai --run`
    /// does: [`run_cell`](Self::run_cell), but a cell that is
    /// refused keeps its ordinal, so the labels after it are the
    /// file's (the page's loader replays with this; a cell the
    /// reader edits and runs again is a line of the session, and a
    /// failed line takes no label). The manual's page takes none
    /// here either, as in the file.
    pub fn replay_cell(&mut self, text: &str) -> String {
        let label = format!("&{}", self.session.line_no());
        let reply = self.run_cell(text);
        let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&reply) else {
            return reply;
        };
        let refused = v.get("error").is_some_and(|e| !e.is_null());
        let unlabelled = v.get("label").and_then(|l| l.as_str()) == Some("");
        if refused && unlabelled {
            let stripped = quarb::strip_defs_comments(text);
            self.session.commit(stripped.trim(), Vec::new());
            v["label"] = json!(label);
            return v.to_string();
        }
        reply
    }

    /// The files the results of line `n` name, as one archive's
    /// bytes (the user's ruling of 2026-12-03: a cell's download
    /// offers the archive `qua --save NAME.zip` writes when its
    /// results are file records). `n` is the ordinal of the line's
    /// label, `&n`; the line's envelope said how many files there
    /// are (`files`). Thrown, as the line to show: a line with no
    /// stored result, a result that is no file record, a path that
    /// leaves the archive or stands twice, a name that asks for no
    /// archive.
    pub fn archive(&self, n: usize, name: &str, now_millis: f64) -> Result<Vec<u8>, JsError> {
        self.archive_of(n, name, now_millis)
            .map_err(|why| js_error(&why))
    }

    fn archive_of(&self, n: usize, name: &str, now_millis: f64) -> Result<Vec<u8>, String> {
        let cells = self
            .session
            .frozen(n)
            .ok_or_else(|| format!("&{n} has no stored result (line {n} hasn't run)"))?;
        packed(cells, name, now_millis)
    }

    /// Run one input line, returning a JSON envelope (label, lines,
    /// note, error). Mirrors the native REPL's dispatch: `def`/`macro`
    /// definitions, `&N=` stored result, `&N!` live re-read, and
    /// ordinary queries.
    pub fn run(&mut self, line: &str) -> String {
        let line = line.trim();
        if line.is_empty() {
            return envelope("", vec![], None, None);
        }
        // `man sort`, `man @|`, `man syntax`: the manual. The page
        // has no shell and no colon commands; this line is its door
        // (the user, 2026-11-12). It is no query: it takes no label.
        if let Some(page) = manual(line) {
            return page;
        }
        // What the line is, as every host of a session reads it
        // (`Session::read`): a re-read of a mounted source, `&_` and
        // `&-N` resolved to their labels, a definition, a line's
        // stored result or its live reading, a query.
        let label = format!("&{}", self.session.line_no());
        match self.session.read(line, quarb_session::Reader::Line) {
            // (taken above, where the build is told to the manual)
            quarb_session::Read::Manual(page) => match page {
                Ok(text) => envelope("", text.lines().map(String::from).collect(), None, None),
                Err(e) => envelope("", vec![], None, Some(e)),
            },
            // The mount statement as a line. `mount NAME=?options`
            // re-reads a mounted source under options (ruling
            // 2026-11-12): it takes its ordinal, as a notebook's
            // model cell does, and answers nothing. One that brings a
            // source asks the page to fetch it. `remount` reads every
            // source again.
            quarb_session::Read::Mount(_) => self
                .remount(line, false)
                .unwrap_or_else(|| envelope("", vec![], None, None)),
            quarb_session::Read::Remount => self.remount_asked(line),
            quarb_session::Read::Unmount(gone) => self.unmounted(&gone, line),
            quarb_session::Read::Refused(e) => envelope("", vec![], None, Some(e)),
            // A definition extends the table but is not run; it takes
            // its ordinal all the same.
            quarb_session::Read::Definitions(text) => match self.session.add_def(&text) {
                Ok(()) => envelope(&label, vec![], Some("definition added".into()), None),
                Err(e) => envelope("", vec![], None, Some(format!("{e:#}"))),
            },
            quarb_session::Read::Stored(n) => self.replay_stored(&label, n),
            quarb_session::Read::Query { text, fresh } => self.run_query(&label, &text, fresh),
            // A line that opens with a statement of the model grammar
            // is a model cell in a session that holds its sources
            // (`quai`; the user's ruling of 2026-12-22, IM107). The
            // page applies a model when it opens the session and
            // cannot take one after, so the line is refused here in
            // words that say where the statement goes. (It was
            // refused as a query.)
            quarb_session::Read::Model(_) => envelope(
                "",
                vec![],
                None,
                Some(
                    "a model statement on a line is taken by a session that holds its \
                     sources; in the page the model is applied when the session opens: write \
                     the statement in the notebook's model cell"
                        .into(),
                ),
            ),
        }
    }

    /// A line's stored result, replayed (its rich form under the
    /// session's setting, as any line's); it takes the next ordinal.
    fn replay_stored(&mut self, label: &str, n: usize) -> String {
        match self.session.frozen(n).cloned() {
            Some(cells) => {
                let lines = cells.iter().map(|c| c.display()).collect();
                let html = self.session.rich_of(&cells);
                self.session.record_frozen(n, cells);
                envelope_html(label, lines, None, None, Vec::new(), html)
            }
            None => envelope(
                "",
                vec![],
                None,
                Some(format!(
                    "&{n}= has no captured result (line {n} hasn't run)"
                )),
            ),
        }
    }

    /// A query run and committed under its text. Every line goes
    /// through the rendering rule (2026-11-09): the rich form beside
    /// the lines where the session's setting draws one.
    fn run_query(&mut self, label: &str, query: &str, fresh: bool) -> String {
        let result = if fresh {
            self.session.eval_fresh(query).map(|cells| {
                let html = self.session.rich_of(&cells);
                (cells, html)
            })
        } else {
            self.session.eval_rich(query)
        };
        match result {
            Ok((cells, html)) => {
                let refs = self.session.refs();
                // (each result's line, with the lines of the
                // provenance layer under it where the session asks)
                let lines = self.session.printed_plain(&cells);
                let files = file_records(&cells);
                let note = if self.session.commit(query, cells) {
                    None
                } else {
                    Some(format!("{label} is not referenceable"))
                };
                let diagnostics = self.session.diagnostics();
                let envelope = envelope_full(label, lines, note, None, refs, html, diagnostics);
                with_files(envelope, files)
            }
            Err(e) => error_envelope("", &e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line whose results are file records says how many, and
    /// its stored result packs into the archive a name asks for.
    #[test]
    fn a_lines_files_pack_into_an_archive() {
        use std::io::Read as _;
        let poem = "# The poem\n\nThree canticles.\n\n## The frame\n\nLast words.\n";
        let mut s = QuaiSession::new("text-markdown", poem, 1_764_747_000_000.0).unwrap();
        let r: serde_json::Value = serde_json::from_str(
            &s.run("//section | markdown | file((::lemma | slug('-')) ++ '.md')"),
        )
        .unwrap();
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["files"], 2, "{r}");
        let n: usize = r["label"].as_str().unwrap()[1..].parse().unwrap();
        let tar = s.archive_of(n, "poem.tar", 1_764_747_000_000.0).unwrap();
        let mut ar = tar::Archive::new(&tar[..]);
        let members: Vec<(String, String)> = ar
            .entries()
            .unwrap()
            .map(|e| {
                let mut e = e.unwrap();
                let name = e.path().unwrap().to_string_lossy().into_owned();
                let mut text = String::new();
                e.read_to_string(&mut text).unwrap();
                (name, text)
            })
            .collect();
        assert_eq!(
            members,
            [
                (
                    "the-poem.md".to_string(),
                    "# The poem\n\nThree canticles.\n\n## The frame\n\nLast words.".to_string()
                ),
                (
                    "the-frame.md".to_string(),
                    "## The frame\n\nLast words.".to_string()
                ),
            ]
        );
        assert!(s.archive_of(n, "poem.zip", 0.0).unwrap().starts_with(b"PK"));
        assert!(
            s.archive_of(n, "poem.tar.gz", 0.0)
                .unwrap()
                .starts_with(&[0x1f, 0x8b])
        );
        // a line of other results has no such member, and says why
        // it packs nothing
        let r: serde_json::Value = serde_json::from_str(&s.run("//section::lemma")).unwrap();
        assert!(r.get("files").is_none(), "{r}");
        let m: usize = r["label"].as_str().unwrap()[1..].parse().unwrap();
        assert_eq!(
            s.archive_of(m, "poem.zip", 0.0).unwrap_err(),
            "result 1 is a text: a file is a record with the fields 'path' and 'content' \
             ('| file(PATH)' makes one)"
        );
        assert_eq!(
            s.archive_of(n, "poem.db", 0.0).unwrap_err(),
            "poem.db: an archive's name ends in .zip, .tar, .tar.gz or .tgz"
        );
        assert_eq!(
            s.archive_of(99, "poem.zip", 0.0).unwrap_err(),
            "&99 has no stored result (line 99 hasn't run)"
        );
    }

    #[test]
    fn the_envelope_carries_the_rich_form_under_the_setting() {
        let csv = "Port,Draught (m)\nPiraeus,18.5\nKoper,14\n";
        let mut s = QuaiSession::new("csv", csv, 1_753_500_000_000.0).unwrap();
        // the playground's default: off
        assert_eq!(s.pretty(), "off");
        let r: serde_json::Value = serde_json::from_str(&s.run("/row @| #")).unwrap();
        assert!(r["html"].is_null(), "{r}");
        // the panel's default: structures
        s.set_pretty("structures").unwrap();
        let r: serde_json::Value = serde_json::from_str(&s.run("/row @| #")).unwrap();
        let html = r["html"].as_str().expect("a table value renders");
        assert!(html.starts_with("<table class=\"quarb-table\">"), "{html}");
        assert!(r["lines"][0].as_str().unwrap().starts_with("#(@("), "{r}");
        // the frozen replay keeps the form; a line sets the setting
        let label = r["label"].as_str().unwrap().to_string();
        let r: serde_json::Value = serde_json::from_str(&s.run(&format!("{label}="))).unwrap();
        assert!(r["html"].as_str().is_some(), "{r}");
        s.run("session(--pretty=off)");
        assert_eq!(s.pretty(), "off");
        let r: serde_json::Value = serde_json::from_str(&s.run("/row @| #")).unwrap();
        assert!(r["html"].is_null(), "{r}");
        // the export: the document form
        s.set_pretty("structures").unwrap();
        let doc = s.render("/row @| #", "html").unwrap();
        assert!(
            doc.starts_with("<style>") && doc.contains("quarb-table"),
            "{doc}"
        );
        assert!(rich_css().contains(".quarb-table th .type"));
    }

    /// The mount statement is a session's line (the user's rulings of
    /// 2026-12-01): the session cannot fetch, so a line that brings a
    /// source asks the page (`"fetch"`), and the page hands what it
    /// got to `addSources`, which applies the session's rules: a
    /// mount over an apex mount drops it, named mounts add up, a
    /// standing name is replaced. The history and what the session
    /// pushed stay. `remount` asks for every source that has a URL.
    #[test]
    fn a_mount_line_asks_the_page_and_takes_what_it_fetched() {
        let org =
            r#"[{"name": "org", "format": "json", "text": "{\"teams\": [{\"name\": \"core\"}]}"}]"#;
        let mut s = QuaiSession::mount(org, 1_753_500_000_000.0).unwrap();
        let said = |r: &str| -> serde_json::Value { serde_json::from_str(r).unwrap() };
        assert_eq!(said(&s.run("/teams/* @| count"))["lines"][0], "1");
        // (a push answers nothing)
        assert!(said(&s.run("= 5 | ,x"))["error"].is_null());
        // the line asks; nothing is committed yet
        let line = "mount duty=https://example.org/duty.csv";
        let r = said(&s.run(line));
        assert_eq!(
            r["fetch"],
            json!([{"name": "duty", "target": "https://example.org/duty.csv", "options": ""}]),
            "{r}"
        );
        assert_eq!(s.line(), 3);
        // the page hands what it fetched: the apex mount is dropped,
        // and the reply says so under its code
        let duty = r#"[{"name": "duty", "format": "csv", "text": "who,day\nada,mon\n"}]"#;
        let r = said(&s.add_sources(duty, line));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["label"], "&3", "{r}");
        assert_eq!(r["note"], "mounted: /duty", "{r}");
        assert_eq!(r["diagnostics"][0]["code"], "APEX_DROPPED", "{r}");
        assert_eq!(
            r["diagnostics"][0]["message"],
            "'org' stood at the root with no name, an apex mount, and left the session: an apex \
             mount stands alone, and 'duty=https://example.org/duty.csv' was mounted over it; \
             to have both, 'mount org=org duty=https://example.org/duty.csv'",
            "{r}"
        );
        assert_eq!(said(&s.run("/duty/row @| count"))["lines"][0], "1");
        // what the session pushed and its history stand
        assert_eq!(said(&s.run("= $,x"))["lines"][0], "5");
        assert!(
            s.history().contains("def &1: /teams/* @| count ;"),
            "{}",
            s.history()
        );
        // named mounts add up; a source with no name takes its file's
        // (The URL's own query stands before a second `?`, the pairs
        // after the last one being the mount's, ruling 2026-11-14:
        // the line took a URL whole, where a notebook's cell on the
        // same page read `?v=2` as the mount's options.)
        let line = "mount https://example.org/data/org.json?v=2?";
        let r = said(&s.run(line));
        assert_eq!(r["fetch"][0]["name"], "org", "{r}");
        assert_eq!(
            r["fetch"][0]["target"], "https://example.org/data/org.json?v=2",
            "{r}"
        );
        let r = said(&s.add_sources(org, line));
        // (what stood and stays is read again with the line: the
        // note says so, and an info does)
        assert_eq!(r["note"], "mounted: /duty, /org (read again: /duty)", "{r}");
        assert_eq!(r["diagnostics"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["diagnostics"][0]["code"], "SOURCES_REMOUNTED", "{r}");
        assert_eq!(said(&s.run("/org/teams/* @| count"))["lines"][0], "1");
        // a mount under a name that stands takes its place, and says so
        let line = "mount duty=https://example.org/other.csv";
        let other = r#"[{"name": "x", "format": "csv", "text": "who,day\nada,mon\nbob,tue\n"}]"#;
        assert_eq!(said(&s.run(line))["fetch"][0]["name"], "duty");
        let r = said(&s.add_sources(other, line));
        assert_eq!(r["note"], "mounted: /duty, /org (read again: /org)", "{r}");
        assert_eq!(r["diagnostics"][0]["code"], "MOUNT_REPLACED", "{r}");
        assert_eq!(said(&s.run("/duty/row @| count"))["lines"][0], "2");
        // refused before any fetch: a name no bare step spells (it is
        // no name, and what is written is no target this line can
        // name), an environment, a line that mixes the two acts
        let r = said(&s.run("mount sh=shell:"));
        assert!(r["fetch"].is_null(), "{r}");
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("names an environment"),
            "{r}"
        );
        let r = said(&s.run("mount duty=?null=NA more=https://example.org/more.csv"));
        assert!(r["fetch"].is_null(), "{r}");
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("write the two on lines of their own"),
            "{r}"
        );
        // at the hand-over: the count is held
        let before = s.line();
        let r = said(&s.add_sources(
            org,
            "mount a=https://a.example/a.json b=https://a.example/b.json",
        ));
        assert_eq!(
            r["error"], "addSources: the line brings 2 source(s) and 1 were handed over",
            "{r}"
        );
        assert_eq!(s.line(), before);
        // `remount`: every source that came from a URL is asked for
        // again, and what the page hands over stands in its place
        let r = said(&s.run("remount"));
        assert_eq!(r["remount"], true, "{r}");
        assert_eq!(
            r["fetch"],
            json!([
                {"name": "duty", "target": "https://example.org/other.csv", "options": ""},
                {"name": "org", "target": "https://example.org/data/org.json?v=2", "options": ""}
            ]),
            "{r}"
        );
        let again =
            r#"[{"name": "duty", "format": "csv", "text": "who,day\nada,mon\nbob,tue\ncy,wed\n"}]"#;
        let r = said(&s.add_sources(again, "remount"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["note"], "remounted: /duty, /org", "{r}");
        assert_eq!(said(&s.run("/duty/row @| count"))["lines"][0], "3");
        assert_eq!(said(&s.run("= $,x"))["lines"][0], "5");
    }

    /// A model cell as the page asks for it: the mount strings of
    /// its `mount` statements and its other statements, read by the
    /// engine's readers; the colon statement of 0.75 is the parser's
    /// refusal, in its words.
    #[test]
    fn a_model_cell_is_read_for_the_page() {
        let r = model_cell_read(
            "mount org=https://quarb.org/x/org.json duty=text:oncall.txt?notes=omit;\n\
             mount \"my shelf.json\";  # a comment; with a semicolon\n\
             def &odd: /org/teams/*[::name = \"a;b\"];\n",
        );
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(
            r["mounts"],
            json!([
                {"name": "org", "default": "org", "target": "https://quarb.org/x/org.json",
                 "reread": false},
                {"name": "duty", "default": "oncall", "target": "text:oncall.txt?notes=omit",
                 "reread": false},
                {"name": null, "default": null, "target": "my shelf.json", "reread": false},
            ]),
            "{r}"
        );
        // a cell of its own that reads a mounted source again under
        // options: nothing to fetch
        let again = model_cell_read("mount org=?null=NA;");
        assert_eq!(
            again["mounts"],
            json!([{"name": "org", "default": null, "target": "?null=NA", "reread": true}]),
            "{again}"
        );
        // the other statements as they stand, a `;` inside a string
        // the statement's own
        assert_eq!(
            r["rest"], "def &odd: /org/teams/*[::name = \"a;b\"];",
            "{r}"
        );
        // the statement of 0.75, and a word that is no reading
        let r = model_cell_read("mount org: https://quarb.org/x/org.json;");
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.contains("mount org=https://quarb.org/x/org.json")),
            "{r}"
        );
        let r = model_cell_read("mount x=foo:data.txt;");
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.contains("'foo:' is no reading")),
            "{r}"
        );
        // a format word before a colon is refused with the string
        // that replaces it (the page took one through 0.75): the
        // format is the target's option
        for (written, replaced) in [
            (
                "mount x=csv:https://quarb.org/data;",
                "x=https://quarb.org/data?format=csv",
            ),
            (
                "mount md:https://quarb.org/notes?v=2?;",
                "https://quarb.org/notes?v=2?format=markdown",
            ),
            (
                "mount g=text:tsv:grain.txt?null=NA;",
                "g=text:grain.txt?null=NA&format=tsv",
            ),
            // (a notation the page's session reads beyond every
            // host's)
            (
                "mount db=sqlite:https://quarb.org/blog;",
                "db=https://quarb.org/blog?format=sqlite",
            ),
        ] {
            let r = model_cell_read(written);
            assert!(
                r["error"].as_str().is_some_and(|e| e.contains(
                    "is no reading: a format is an option of the target, written after it"
                ) && e.ends_with(&format!("'{replaced}'"))),
                "{written}: {r}"
            );
        }
        // the option is the one spelling
        let r = model_cell_read("mount x=https://quarb.org/data?format=csv;");
        assert_eq!(
            r["mounts"][0]["target"], "https://quarb.org/data?format=csv",
            "{r}"
        );
    }

    /// A URL's own query stands before a second `?`, and the pairs
    /// after its last one are the mount's (ruling 2026-11-14): one
    /// rule for a notebook's cell and for the session's own line.
    #[test]
    fn a_urls_options_open_at_its_last_question_mark() {
        let split = |t: &str| {
            let (url, options) = fetch_and_options(t);
            (url.into_owned(), options.to_string())
        };
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(split("https://x.org/a.csv"), s("https://x.org/a.csv", ""));
        assert_eq!(
            split("https://x.org/a.csv?null=NA"),
            s("https://x.org/a.csv", "null=NA")
        );
        assert_eq!(
            split("https://x.org/api?page=2?format=json"),
            s("https://x.org/api?page=2", "format=json")
        );
        assert_eq!(
            split("https://x.org/api?page=2?"),
            s("https://x.org/api?page=2", "")
        );
        assert_eq!(
            split("text:https://x.org/p.html?notes=omit#top"),
            s("text:https://x.org/p.html#top", "notes=omit")
        );
        // a path's options open at its first `?`
        assert_eq!(split("docs?include=?ar.txt"), s("docs", "include=?ar.txt"));
        assert_eq!(
            default_name("https://x.org/api?page=2?format=json").as_deref(),
            Some("api")
        );
    }

    /// The provenance layer in the browser's session (spec: The
    /// Provenance Layer): after `session(--prov)` each result's line
    /// has under it a line for each of its fields with where it was
    /// read, as the reference tool prints them, and `--prov=off`
    /// ends it. A source given as text has no file, so its instant is
    /// the moment of reading, the session's own.
    #[test]
    fn the_session_shows_the_layer_where_it_is_asked() {
        let two = r#"[{"name": "org", "format": "json", "text": "{\"n\": 1}"},
                      {"name": "duty", "format": "csv", "text": "who\nada\n"}]"#;
        let mut s = QuaiSession::mount(two, 1_753_500_000_000.0).unwrap();
        let said = |r: &str| -> serde_json::Value { serde_json::from_str(r).unwrap() };
        let query = "/duty/row | %(w = ::who; n = 1)";
        assert_eq!(said(&s.run(query))["lines"][0], "%(w = \"ada\"; n = 1)");
        let r = said(&s.run("session(--prov)"));
        assert!(r["error"].is_null(), "{r}");
        let r = said(&s.run(query));
        // (the place is the mount's name, a colon and the path under
        // it; no digest, the session asking for none)
        assert_eq!(
            r["lines"][0],
            "%(w = \"ada\"; n = 1)\n    w  duty:/row::who@2025-07-26T03:20:00Z\
             \n    n",
            "{r}"
        );
        assert!(r["html"].is_null(), "{r}");
        let r = said(&s.run("session(--prov=off)"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(said(&s.run(query))["lines"][0], "%(w = \"ada\"; n = 1)");
    }

    /// `unmount NAME …`: the named mounts leave, what is held of the
    /// others stays, and the last one away leaves a session with no
    /// source, from which a source with no name is an apex mount again.
    #[test]
    fn unmount_takes_named_mounts_away() {
        let two = r#"[{"name": "org", "format": "json", "text": "{\"n\": 1}"},
                      {"name": "duty", "format": "csv", "text": "who\nada\n"}]"#;
        let mut s = QuaiSession::mount(two, 1_753_500_000_000.0).unwrap();
        let said = |r: &str| -> serde_json::Value { serde_json::from_str(r).unwrap() };
        assert!(said(&s.run("= 5 | ,x"))["error"].is_null());
        let r = said(&s.run("unmount duty"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(
            r["note"], "unmounted: /duty; mounted: /org (read again: /org)",
            "{r}"
        );
        assert_eq!(r["diagnostics"][0]["code"], "SOURCES_REMOUNTED", "{r}");
        assert_eq!(r["diagnostics"][0]["severity"], "info", "{r}");
        assert_eq!(r["label"], "&2", "{r}");
        // one named mount left stays at its name
        assert_eq!(said(&s.run("/org/n::"))["lines"][0], "1");
        let r = said(&s.run("unmount wheat"));
        assert_eq!(
            r["error"], "no source is mounted as 'wheat'; the sources: org",
            "{r}"
        );
        let r = said(&s.run("unmount org;"));
        assert_eq!(r["note"], "unmounted: /org; nothing is mounted", "{r}");
        assert_eq!(said(&s.run("= $,x + 1"))["lines"][0], "6");
        assert_eq!(said(&s.run("unmount org"))["error"], "nothing is mounted");
        // an apex mount has no name to unmount it by
        let one = r#"[{"name": "org", "format": "json", "text": "{\"n\": 1}"}]"#;
        let mut s = QuaiSession::mount(one, 1_753_500_000_000.0).unwrap();
        assert_eq!(
            said(&s.run("unmount org"))["error"],
            "the session's source is an apex mount and has no name; a mount over it takes its \
             place ('mount NAME=TARGET')"
        );
    }

    /// `remount` where no source came from a URL reads again what the
    /// session holds; the colon statement of 0.75 is refused in the
    /// model's words.
    #[test]
    fn remount_of_held_sources_and_the_retired_statement() {
        let grain = r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,7\n"}]"#;
        let mut s = QuaiSession::mount(grain, 1_753_500_000_000.0).unwrap();
        let said = |r: &str| -> serde_json::Value { serde_json::from_str(r).unwrap() };
        let r = said(&s.run("remount"));
        assert!(r["error"].is_null(), "{r}");
        assert!(r["fetch"].is_null(), "{r}");
        assert_eq!(
            r["note"], "remounted: / (an apex mount: the one source is the root)",
            "{r}"
        );
        assert_eq!(r["label"], "&1", "{r}");
        let r = said(&s.run("mount grain: https://example.org/grain.csv"));
        assert_eq!(
            r["error"],
            "the mount statement takes mount strings since 0.76, a name and its target joined by \
             '=': write 'mount grain=https://example.org/grain.csv;' (it was 'mount grain: \
             https://example.org/grain.csv;')",
            "{r}"
        );
    }

    /// `man sort` as a line and as a cell (the user, 2026-11-12): the
    /// page has no shell and no colon commands, so the line is its
    /// door to the manual. It is no query: no label, the history as
    /// it was.
    #[test]
    fn man_is_a_line_of_the_session() {
        let csv = "Port,Draught (m)\nPiraeus,18.5\nKoper,14\n";
        let mut s = QuaiSession::new("csv", csv, 1_753_500_000_000.0).unwrap();
        let read = |text: String| -> serde_json::Value { serde_json::from_str(&text).unwrap() };
        let r = read(s.run("man upper"));
        assert_eq!(r["label"], "", "{r}");
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["lines"][0], "upper — the text in upper case", "{r}");
        // a glyph, a pipe (its page, then its commands), the glyphs
        let r = read(s.run("man <=>"));
        assert_eq!(r["lines"][0], "<=> — correlation", "{r}");
        let r = read(s.run("man '@|'"));
        assert_eq!(r["lines"][0], "@| — aggregation pipe", "{r}");
        assert!(
            r["lines"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l.as_str().unwrap().starts_with("tree ")),
            "{r}"
        );
        let r = read(s.run("man syntax"));
        assert!(r["lines"].as_array().unwrap().len() > 250, "{r}");
        let r = read(s.run("man --ru upper"));
        assert!(r["lines"][0].as_str().unwrap().contains("верхнем"), "{r}");
        // a cell the same
        let r = read(s.run_cell("man sort"));
        assert!(
            r["lines"][0].as_str().unwrap().starts_with("sort — "),
            "{r}"
        );
        // a word the manual lacks is the error, and nothing else
        let r = read(s.run("man qqqq"));
        assert!(
            r["error"].as_str().unwrap().contains("no command 'qqqq'"),
            "{r}"
        );
        // no line of these took a label: the first query is &1
        assert_eq!(s.line(), 1);
        let r = read(s.run("/row @| count"));
        assert_eq!(r["label"], "&1", "{r}");
        // a query that only looks like it is still a query
        let r = read(s.run("/row[::Port = \"man\"] @| count"));
        assert_eq!(r["label"], "&2", "{r}");
    }

    /// `&_` and `&-N` (ruling 2026-11-11): the line form resolves
    /// them to a label, the history carries the label, and a
    /// notebook cell is told to name its cell.
    #[test]
    fn the_previous_line_forms_are_the_line_s() {
        let csv = "Port,Draught (m)\nPiraeus,18.5\nKoper,14\n";
        let mut s = QuaiSession::new("csv", csv, 1_753_500_000_000.0).unwrap();
        let run = |s: &mut QuaiSession, line: &str| -> serde_json::Value {
            serde_json::from_str(&s.run(line)).unwrap()
        };
        let r = run(&mut s, "&_");
        assert_eq!(r["error"], "'&_': no line before this one", "{r}");
        let r = run(&mut s, "/row::Port");
        assert_eq!(r["label"], "&1", "{r}");
        let r = run(&mut s, "&_ @| count");
        assert_eq!(r["label"], "&2", "{r}");
        assert_eq!(r["lines"][0], "2", "{r}");
        // a failed line takes no label and is not the previous line
        let r = run(&mut s, "/row::Port |");
        assert!(r["error"].is_string(), "{r}");
        let r = run(&mut s, "&-2 | upper");
        assert_eq!(r["label"], "&3", "{r}");
        assert_eq!(r["lines"][0], "PIRAEUS", "{r}");
        let r = run(&mut s, "&_=");
        assert_eq!(r["lines"][1], "KOPER", "{r}");
        // what a saved notebook is written from
        let history = s.history();
        assert!(history.contains("def &2: &1 @| count ;"), "{history}");
        assert!(history.contains("def &3: &1 | upper ;"), "{history}");
        assert!(!history.contains("&_"), "{history}");
        // a notebook cell names its cell
        let r: serde_json::Value = serde_json::from_str(&s.run_cell("&_ @| count")).unwrap();
        assert_eq!(
            r["error"],
            "'&_' is the interactive form of a session: a notebook names its cell ('&N')",
            "{r}"
        );
    }

    fn read(text: String) -> serde_json::Value {
        serde_json::from_str(&text).unwrap()
    }

    fn lines(r: &serde_json::Value) -> Vec<String> {
        r["lines"]
            .as_array()
            .map(|a| a.iter().map(|l| l.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    /// `graft(NOTATION)` in a query, in the browser's session (the
    /// user, 2026-11-12): every source the page hands over is read
    /// with the composing layer a native mount gets, so a text
    /// grafts and the thread walks into it. It was refused ("this
    /// host has none").
    ///
    /// The text is a literal on a pipe from the root: a query that
    /// opens with the expression head reads no source and navigates
    /// nowhere (the user's ruling of 2026-12-22 on the head), and
    /// these queries walk into what they graft.
    #[test]
    fn a_text_grafts_in_the_session() {
        let mut s = QuaiSession::new("json", r#"{"a": 1}"#, 1_753_500_000_000.0).unwrap();
        let r = read(
            s.run(r#"^ | "{\"scrolls\": [\"Iliad\", \"Odyssey\"]}" | graft(json) | /scrolls/*::"#),
        );
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(lines(&r), ["Iliad", "Odyssey"], "{r}");
        let r = read(s.run(r#"^ | "<p>One <b>bold</b> word" | graft(html) | //b::"#));
        assert_eq!(lines(&r), ["bold"], "{r}");
        let r = read(s.run(
            r#"^ | "<scroll pages=\"24\"><title>Iliad</title></scroll>" | graft(xml) | /scroll/title::"#,
        ));
        assert_eq!(lines(&r), ["Iliad"], "{r}");
        // a reading of a lone string, by the session's own readers
        let r = read(
            s.run(r##"^ | "# Proem\n\nSing, goddess." | graft(text:markdown) | //paragraph::"##),
        );
        assert!(r["error"].is_null(), "{r}");
        // the source's own nodes are as they were
        let r = read(s.run("/a::"));
        assert_eq!(lines(&r), ["1"], "{r}");
        // several sources: the graft lands in a mount's layer
        let sources = r#"[{"name": "a", "format": "json", "text": "{\"k\": 1}"},
                          {"name": "b", "format": "csv", "text": "x,y\n1,2\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run(r#"^ | "[1, 2, 3]" | graft(json) | /* | :: @| sum"#));
        assert_eq!(lines(&r), ["6"], "{r}");
        let r = read(s.run("/b/row | ::y"));
        assert_eq!(lines(&r), ["2"], "{r}");
    }

    /// The formats the loader may name beside the old ones: line
    /// atoms, the property reading of YAML and TOML under their own
    /// names, a reading of a notation through the koine reader.
    #[test]
    fn the_session_reads_lines_the_second_readings_and_the_koine_formats() {
        let mut s = QuaiSession::new("lines", "one\ntwo\nthree\n", 1_753_500_000_000.0).unwrap();
        let r = read(s.run("/* @| count"));
        assert_eq!(lines(&r), ["3"], "{r}");
        let r = read(s.run("/*[2]::"));
        assert_eq!(lines(&r), ["two"], "{r}");

        let mut s =
            QuaiSession::new("yaml2", "room:\n  library: Mouseion\n  open: true\n", 1.0).unwrap();
        let r = read(s.run("/room | %"));
        assert_eq!(
            lines(&r),
            [r#"%(library = "Mouseion"; open = true)"#],
            "{r}"
        );
        let mut s = QuaiSession::new("toml2", "[room]\nlibrary = \"Mouseion\"\n", 1.0).unwrap();
        let r = read(s.run("/room::library"));
        assert_eq!(lines(&r), ["Mouseion"], "{r}");

        // TEI at the text level, by its declared identity
        let tei = r#"<?xml version="1.0"?>
<TEI xmlns="http://www.tei-c.org/ns/1.0"><teiHeader><fileDesc><titleStmt><title>Proem</title></titleStmt>
<publicationStmt><p>x</p></publicationStmt><sourceDesc><p>x</p></sourceDesc></fileDesc></teiHeader>
<text><body><div><head>Book One</head><p>Sing, goddess, the wrath.</p><p>Many a brave soul.</p></div></body></text></TEI>"#;
        let mut s = QuaiSession::new("text-xml", tei, 1.0).unwrap();
        let r = read(s.run("//section/paragraph @| count"));
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run("//section::lemma"));
        assert_eq!(lines(&r), ["Book One"], "{r}");
        // the corpus reading of the same text: its tokens beneath
        let mut s = QuaiSession::new("corpus-xml", tei, 1.0).unwrap();
        let r = read(s.run("//section/paragraph[1]//token<word> @| count"));
        assert_eq!(lines(&r), ["4"], "{r}");
    }

    /// A recall may head a pipeline in the browser's session as in
    /// the terminal's (the review of 2026-11-23): `&1= | …` runs over
    /// line 1's frozen answer, `&1! | …` over the line read afresh.
    /// The browser refused the first and handed the second to the
    /// engine, which has no such `!`.
    #[test]
    fn a_recall_heads_a_pipeline() {
        let sources =
            r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,7\nKoper,5\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run("/row | ::port"));
        assert_eq!(lines(&r), ["Piraeus", "Koper"], "{r}");
        let r = read(s.run("&1= @| count"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run("&1! @| count"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(lines(&r), ["2"], "{r}");
        // a line that has not run has no frozen answer
        let r = read(s.run("&9= @| count"));
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.contains("&9= has no captured result")),
            "{r}"
        );
        // a frozen reference inside a line is told where it stands
        let r = read(s.run("= (&1=) | dim"));
        assert!(
            r["error"]
                .as_str()
                .is_some_and(|e| e.contains("or at its head")),
            "{r}"
        );
        // the suffix of 0.74 is refused by name, wherever it stands
        // (the user's ruling of 2026-11-25)
        for line in ["&1#", "&1# @| count", "= (&1#) | dim"] {
            let r = read(s.run(line));
            assert_eq!(
                r["error"], "'&1#' is retired: the stored result of line 1 is '&1='",
                "{line}: {r}"
            );
        }
        // and a table's sigil in a line is the query's own
        let r = read(s.run("/row @| # | dim"));
        assert!(r["error"].is_null(), "{r}");
    }

    /// A notebook's cell reads the history's suffixes as a line does
    /// and as `quai --run` reads them (the session's one reading,
    /// `Session::read`): the browser's cell sent `&1=` and `&1!` to
    /// the engine, which has no such suffixes, so a notebook that
    /// replayed in the terminal failed in the page.
    #[test]
    fn a_cell_reads_the_history_suffixes() {
        let sources =
            r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,7\nKoper,5\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run_cell("/row | ::port"));
        assert_eq!(lines(&r), ["Piraeus", "Koper"], "{r}");
        let r = read(s.run_cell("&1="));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["label"], "&2", "{r}");
        assert_eq!(lines(&r), ["Piraeus", "Koper"], "{r}");
        let r = read(s.run_cell("&1! @| count"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run_cell("(=1=) @| count"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run_cell("&1#"));
        assert_eq!(
            r["error"], "'&1#' is retired: the stored result of line 1 is '&1='",
            "{r}"
        );
    }

    /// A line that reads one source again under options reads the
    /// sources beside it again too, and says so as quai does: the
    /// info SOURCES_REMOUNTED under the line's mount string (lang's
    /// finding of 2026-12-08: the line said nothing here). Where the
    /// session's memory holds a value filed with origins the info
    /// says that they answer none after it (the user's ruling of
    /// 2026-12-08, AS159), once: the values of an earlier reading
    /// have none left to lose.
    #[test]
    fn a_re_read_under_options_tells_what_was_read_again() {
        let sources = r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,NA\n", "named": true},
                          {"name": "ports", "format": "json", "text": "{\"n\": 2}", "named": true}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let plain = "/ports read again: a line that changes the sources reads every source that \
                     stands";
        let r = read(s.run("mount grain=?null=NA"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(
            r["note"], "mounted: /grain, /ports (read again: /ports)",
            "{r}"
        );
        assert_eq!(r["diagnostics"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["diagnostics"][0]["code"], "SOURCES_REMOUNTED", "{r}");
        assert_eq!(r["diagnostics"][0]["severity"], "info", "{r}");
        assert_eq!(r["diagnostics"][0]["site"], "grain=?null=NA", "{r}");
        assert_eq!(r["diagnostics"][0]["message"], plain, "{r}");
        // A push asks for nothing (the user's ruling of 2026-12-08,
        // AS178): a value filed by a line that tracked no origins
        // has none, a later line that asks does not bring them
        // back, and a line that reads the sources again has nothing
        // to say of it.
        let r = read(s.run("/grain/row[1]::port | ,plain"));
        assert!(r["error"].is_null(), "{r}");
        let r = read(s.run("= $,plain | :%origin:id"));
        assert_eq!(lines(&r), ["null"], "{r}");
        let r = read(s.run("mount grain=?null=NA"));
        assert_eq!(r["diagnostics"][0]["message"], plain, "{r}");
        // a value filed with its origins, by a line that asks for
        // them with the key it reads: the next line that reads the
        // sources again says what becomes of them
        let r = read(s.run("/grain/row[1]::port | ,p | :%origin:id"));
        assert!(r["error"].is_null(), "{r}");
        let r = read(s.run("= $,p | :%origin:id"));
        assert!(!lines(&r).is_empty() && lines(&r)[0] != "null", "{r}");
        let r = read(s.run("mount grain=?"));
        assert_eq!(
            r["diagnostics"][0]["message"],
            format!("{plain}, and the values in the session's memory answer no origins after it"),
            "{r}"
        );
        let r = read(s.run("= $,p | :%origin:id"));
        assert_eq!(lines(&r), ["null"], "{r}");
        // read again once more: the line's own info alone
        let r = read(s.run("mount grain=?null=NA"));
        assert_eq!(r["diagnostics"][0]["message"], plain, "{r}");
        // `remount` says of the origins what such a line says, and
        // that alone, the read being its own work (the user's ruling
        // of 2026-12-19, AS170); where the memory holds no value
        // with origins of the reading that goes, it says nothing
        let r = read(s.run("/grain/row[1]::port | ,p | :%origin:id"));
        assert!(r["error"].is_null(), "{r}");
        let r = read(s.run("remount"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["diagnostics"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["diagnostics"][0]["code"], "SOURCES_REMOUNTED", "{r}");
        assert_eq!(r["diagnostics"][0]["severity"], "info", "{r}");
        assert_eq!(r["diagnostics"][0]["site"], "remount", "{r}");
        assert_eq!(
            r["diagnostics"][0]["message"],
            "the values in the session's memory answer no origins after the sources are read \
             again",
            "{r}"
        );
        let r = read(s.run("= $,p | :%origin:id"));
        assert_eq!(lines(&r), ["null"], "{r}");
        let r = read(s.run("remount"));
        assert!(r["error"].is_null(), "{r}");
        assert!(r["diagnostics"].as_array().unwrap().is_empty(), "{r}");
        // one source alone: nothing beside it is read again
        let sources = r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,NA\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run("mount ?null=NA"));
        assert!(r["error"].is_null(), "{r}");
        assert!(r["diagnostics"].as_array().unwrap().is_empty(), "{r}");
    }

    /// `mount NAME=?options` (ruling 2026-11-12): a line of the
    /// session re-reads a mounted source under the options a native
    /// mount writes after `?`. It takes its ordinal and answers
    /// nothing; the history and the labels stay, and the reply
    /// tells the page what was set.
    #[test]
    fn a_mount_line_re_reads_a_source_under_options() {
        let sources = r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,NA\nKoper,\"1,5\"\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run("/row | ::tons"));
        assert_eq!(lines(&r), ["NA", "1,5"], "{r}");
        assert_eq!(r["label"], "&1");
        // the name left out with one source
        let r = read(s.run("mount ?null=NA&decimal=comma"));
        assert!(r["error"].is_null(), "{r}");
        assert_eq!(r["label"], "&2", "{r}");
        // where the sources stand, as every mount line says it (it
        // said `grain re-read under null=NA&decimal=comma`)
        assert_eq!(
            r["note"], "mounted: / (an apex mount: the one source is the root)",
            "{r}"
        );
        assert_eq!(r["mount"][0]["name"], "grain", "{r}");
        assert_eq!(r["mount"][0]["options"], "null=NA&decimal=comma", "{r}");
        let r = read(s.run("/row | ::tons"));
        assert_eq!(lines(&r), ["null", "1.5"], "{r}");
        assert_eq!(r["label"], "&3");
        // the earlier line reads the source as it now is
        let r = read(s.run("&1"));
        assert_eq!(lines(&r), ["null", "1.5"], "{r}");
        // by name, with a closing semicolon; no options resets
        let r = read(s.run("mount grain=?;"));
        assert_eq!(
            r["note"], "mounted: / (an apex mount: the one source is the root)",
            "{r}"
        );
        let r = read(s.run("/row[1] | ::tons"));
        assert_eq!(lines(&r), ["NA"], "{r}");
        // an option the source does not take is refused, the source
        // left as it was, no label taken
        let before = s.line();
        let r = read(s.run("mount grain=?nulls=NA"));
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("unknown option 'nulls='"),
            "{r}"
        );
        assert_eq!(r["label"], "", "{r}");
        assert_eq!(s.line(), before);
        let r = read(s.run("/row[1] | ::tons"));
        assert_eq!(lines(&r), ["NA"], "{r}");
        // a name that mounts nothing; a line that names a target
        let r = read(s.run("mount wheat=?null=NA"));
        assert_eq!(
            r["error"], "no source is mounted as 'wheat'; the sources: grain",
            "{r}"
        );
        let r = read(s.run("mount more=https://example.org/more.csv"));
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .starts_with("a mount line reads a mounted source again under options"),
            "{r}"
        );
        // the session's settings stay with it across a re-read
        s.set_pretty("structures").unwrap();
        s.run("mount ?null=NA");
        assert_eq!(s.pretty(), "structures");

        // a semicolon file opens under the option the page hands over
        let sources = r#"[{"name": "grain", "format": "csv", "text": "port;tons\nPiraeus;1,5\n",
                           "options": "delimiter=semicolon&decimal=comma"},
                          {"name": "ports", "format": "json", "text": "{\"n\": 2}"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run("/grain/row | ::tons"));
        assert_eq!(lines(&r), ["1.5"], "{r}");
        // several sources: the name is asked for
        let r = read(s.run("mount ?decimal=point"));
        assert_eq!(
            r["error"],
            "name the source to re-read, 'mount NAME=?decimal=point'; the sources: grain, ports",
            "{r}"
        );
        // an option of another format is told so: the mount string's
        // fault, under its code at the mount
        let r = read(s.run("mount ports=?delimiter=semicolon"));
        assert_eq!(
            r["error"],
            "'ports': parse error: \"delimiter=semicolon\" is a CSV option, and this source is \
             read as json",
            "{r}"
        );
        assert_eq!(r["diagnostics"][0]["code"], "SYNTAX", "{r}");
        assert_eq!(r["diagnostics"][0]["site"], "mount", "{r}");
        // a page grabbed as plain text is read again as what it is
        let sources = r#"[{"name": "page1", "format": "text", "text": "port,tons\nPiraeus,5\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(s.run("mount ?format=csv"));
        assert!(r["error"].is_null(), "{r}");
        let r = read(s.run("/row | ::tons"));
        assert_eq!(lines(&r), ["5"], "{r}");
        // a notebook's model cell: what it mounts was applied when
        // the session opened, what it re-reads is done now
        let sources = r#"[{"name": "grain", "format": "csv", "text": "port,tons\nPiraeus,NA\n", "named": true}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        let r = read(
            s.replay_cell("mount grain=https://example.org/grain.csv;\nmount grain=?null=NA;"),
        );
        assert_eq!(r["label"], "&1", "{r}");
        assert_eq!(r["note"], "mounted: /grain", "{r}");
        let r = read(s.replay_cell("/grain/row | ::tons"));
        assert_eq!(lines(&r), ["null"], "{r}");
        let r = read(s.replay_cell("mount grain=https://example.org/grain.csv;"));
        assert_eq!(
            r["note"], "model cell — applied when the session opened",
            "{r}"
        );
        // the unit convention and the root, as a native mount takes them
        let sources =
            r#"[{"name": "trip", "format": "csv", "text": "leg,distance_km\na,12\nb,30\n"}]"#;
        let mut s = QuaiSession::mount(sources, 1_753_500_000_000.0).unwrap();
        s.run("mount ?autounits");
        let r = read(s.run("/row | ::distance @| sum"));
        assert_eq!(lines(&r), ["42_km"], "{r}");
    }

    /// A notebook's replay keeps the file's ordinals (the user,
    /// 2026-11-12): a cell that is refused takes its number, as
    /// `quai --run` gives it, so the labels after it are the
    /// page's. A line the reader types still takes none.
    /// Base64 of a fixture's bytes, as a page hands a binary source.
    fn b64(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// A mount whose refusal is its text: `QuaiSession::mount` answers
    /// a `JsError`, which exists in a browser alone.
    fn mount(sources: &str, now: f64) -> Result<QuaiSession, String> {
        QuaiSession::open(parse_sources(sources)?, None, now)
    }

    const PROSE: &str = "Tom opened his jacket. Becky laughed.\n";
    const LAYER: &str = "# text = Tom opened his jacket.\n\
        1\tTom\tTom\tPROPN\t_\t_\t2\tnsubj\t_\t_\n\
        2\topened\topen\tVERB\t_\t_\t0\troot\t_\t_\n\
        3\this\this\tPRON\t_\t_\t4\tposs\t_\t_\n\
        4\tjacket\tjacket\tNOUN\t_\t_\t2\tobj\t_\tSpaceAfter=No\n\
        5\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n\n\
        # text = Becky laughed.\n\
        1\tBecky\tBecky\tPROPN\t_\t_\t2\tnsubj\t_\t_\n\
        2\tlaughed\tlaugh\tVERB\t_\t_\t0\troot\t_\tSpaceAfter=No\n\
        3\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n\n";
    const CAST: &str = "id,name,mention\ntom,Tom Sawyer,Tom\nbecky,Becky Thatcher,Becky\n";

    /// One source as a page hands it, with the files its options name.
    fn source(format: &str, options: &str, files: &[(&str, &str)]) -> String {
        serde_json::json!([{
            "name": "book", "format": format, "text": PROSE, "named": true,
            "options": options,
            "files": files.iter().map(|(n, t)| serde_json::json!({"name": n, "text": t})).collect::<Vec<_>>(),
        }])
        .to_string()
    }

    /// `notes=mounted` and `notes=hidden` in the browser's session, as
    /// the native opener takes them (the user's words of 2026-11-27:
    /// "?notes=mounted and ?notes=hidden"): on every text reading, the
    /// text and koine levels too.
    #[test]
    fn notes_mount_in_the_tree_by_the_option() {
        let now = 1_753_500_000_000.0;
        const WRATH: &str = "# The Wrath\n\nSing, goddess[^1], the wrath of Achilles.[^2]\n\n\
                             [^1]: The Muse is meant.\n[^2]: Its cause is told later.\n";
        let page = |format: &str, options: &str, text: &str| {
            serde_json::json!([{
                "name": "book", "format": format, "text": text, "named": true,
                "options": options, "files": [],
            }])
            .to_string()
        };
        let said = |format: &str, options: &str, query: &str| {
            let mut s = mount(&page(format, options, WRATH), now).unwrap();
            lines(&read(s.run(query))).join(" ")
        };
        for format in ["text-md", "koine-md"] {
            assert_eq!(said(format, "", "/book/* | :name"), "section", "{format}");
            for how in ["mounted", "hidden", "omit"] {
                let options = format!("notes={how}");
                assert_eq!(
                    said(format, &options, "/book/* | :name"),
                    "section footnotes",
                    "{format} {how}"
                );
                assert_eq!(
                    said(format, &options, "/book//footnote @| count"),
                    "2",
                    "{format} {how}"
                );
            }
        }
        let tokens = "/book//token @| count";
        assert_eq!(said("corpus-md", "", tokens), "11");
        assert_eq!(said("corpus-md", "notes=mounted", tokens), "22");
        assert_eq!(
            said(
                "corpus-md",
                "notes=mounted",
                "/book//footnote//token[1] | :::n"
            ),
            "12 17"
        );
        for how in ["hidden", "omit"] {
            let options = format!("notes={how}");
            assert_eq!(said("corpus-md", &options, tokens), "11", "{how}");
            assert_eq!(
                said("corpus-md", &options, "/book//footnote @| count"),
                "2",
                "{how}"
            );
        }
        // another word, and a source that is no text
        for (format, text, options, told) in [
            (
                "text-md",
                WRATH,
                "notes=all",
                "notes=all — notes= takes mounted or hidden",
            ),
            (
                "corpus-md",
                WRATH,
                "notes=all",
                "corpus: notes=all — notes= takes mounted or hidden",
            ),
            (
                "json",
                "{}",
                "notes=mounted",
                "is an option of the text readings",
            ),
        ] {
            let e = mount(&page(format, options, text), now).err().unwrap();
            assert!(e.contains(told), "{format} {options}: {e}");
        }
    }

    /// `scheme=` and `milestones=inline` in the browser's session, as
    /// the native opener takes them: on every text reading (the
    /// session held `scheme=` to the literary one).
    #[test]
    fn a_scheme_and_its_marks_under_every_reading() {
        let now = 1_753_500_000_000.0;
        const MARK: &str =
            "\\id MRK\n\\c 1\n\\p\n\\v 1 The beginning of the Good News.\n\\p\n\\v 4 John came.\n";
        let page = |format: &str, options: &str, text: &str| {
            serde_json::json!([{
                "name": "book", "format": format, "text": text, "named": true,
                "options": options, "files": [],
            }])
            .to_string()
        };
        let said = |format: &str, options: &str, query: &str| {
            let mut s = mount(&page(format, options, MARK), now).unwrap();
            lines(&read(s.run(query))).join(" ")
        };
        for format in ["text-usfm", "koine-usfm", "corpus-usfm", "lit-usfm"] {
            // (with no option: milestones under `usfm`)
            assert_eq!(said(format, "", "*//*<scheme> | :name"), "usfm", "{format}");
            assert_eq!(said(format, "", "*//usfm/* @| count"), "3", "{format}");
            assert_eq!(
                said(format, "scheme=web", "*//web/*::value"),
                "mrk.1 mrk.1.1 mrk.1.4",
                "{format}"
            );
            assert_eq!(
                said(format, "scheme=web", "/book//paragraph[3]::"),
                "John came.",
                "{format}"
            );
            assert_eq!(
                said(format, "scheme=web&milestones=inline", "/book//paragraph::"),
                "mrk [mrk.1] [mrk.1.1] The beginning of the Good News. [mrk.1.4] John came.",
                "{format}"
            );
        }
        assert_eq!(
            said(
                "corpus-usfm",
                "scheme=web",
                r#"/book//token[:: = "John"] | %(::milestone; here = (<-milestone::value))"#
            ),
            r#"%(milestone = "mrk.1.4"; here = "mrk.1.4")"#
        );
        // another word, and a source that is no text
        for (format, text, options, told) in [
            (
                "text-usfm",
                MARK,
                "milestones=brackets",
                "milestones=brackets — milestones= takes inline",
            ),
            (
                "json",
                "{}",
                "scheme=web",
                "is an option of the text readings",
            ),
            (
                "json",
                "{}",
                "milestones=inline",
                "is an option of the text readings",
            ),
        ] {
            let e = mount(&page(format, options, text), now).err().unwrap();
            assert!(e.contains(told), "{format} {options}: {e}");
        }
    }

    #[test]
    fn a_mount_option_names_a_second_file() {
        let now = 1_753_500_000_000.0;
        // the annotation layer, by the name the option wrote: a full
        // URL in a published notebook
        let layer = "https://data.example/book.conllu";
        let mut s = mount(
            &source("corpus", &format!("conllu={layer}"), &[(layer, LAYER)]),
            now,
        )
        .unwrap();
        let r = read(s.run(r#"/book//token[::upos = "VERB"] | %(form = ::; ::lemma)"#));
        assert_eq!(
            lines(&r),
            [
                r#"%(form = "opened"; lemma = "open")"#,
                r#"%(form = "laughed"; lemma = "laugh")"#
            ],
            "{r}"
        );
        // without the layer the tokens are the tokenizer's: no tags
        let mut s = mount(&source("corpus", "", &[]), now).unwrap();
        let r = read(s.run(r#"/book//token[::upos = "VERB"] @| count"#));
        assert_eq!(lines(&r), ["0"], "{r}");
        // the layer and a cast table together; the table alone
        let mut s = mount(
            &source(
                "corpus",
                "conllu=book.conllu&cast=cast.csv",
                &[("book.conllu", LAYER), ("cast.csv", CAST)],
            ),
            now,
        )
        .unwrap();
        let r = read(s.run("/book//token[::prosopon] | %(form = ::; ::prosopon; ::upos)"));
        assert_eq!(
            lines(&r),
            [
                r#"%(form = "Tom"; prosopon = "tom"; upos = "PROPN")"#,
                r#"%(form = "Becky"; prosopon = "becky"; upos = "PROPN")"#
            ],
            "{r}"
        );
        // a given segmentation: one sentence where the tokenizer
        // finds two
        let given = mount(
            &source(
                "corpus",
                "sentences=book.sentences",
                &[("book.sentences", PROSE)],
            ),
            now,
        );
        let mut s = given.unwrap();
        let r = read(s.run("/book//sentence @| count"));
        assert_eq!(lines(&r), ["1"], "{r}");
        // a file the page did not hand over is named
        let e = mount(&source("corpus", "conllu=book.conllu", &[]), now)
            .err()
            .unwrap();
        assert!(
            e.contains("conllu=book.conllu names a file this host was not handed"),
            "{e}"
        );
        // a command is never run; an option of the readings on
        // another source, and the layer over a treebank, are refused
        // as the native opener refuses them
        let e = mount(&source("corpus", "annotate=cat", &[]), now)
            .err()
            .unwrap();
        assert!(e.contains("runs a command over the text"), "{e}");
        let e = mount(&source("text", "cast=cast.csv", &[("cast.csv", CAST)]), now)
            .err()
            .unwrap();
        assert!(
            e.contains("is an option of the corpus: and lit: readings"),
            "{e}"
        );
        let treebank = serde_json::json!([{
            "name": "book", "format": "corpus-conllu", "text": LAYER,
            "options": "conllu=book.conllu",
            "files": [{"name": "book.conllu", "text": LAYER}],
        }])
        .to_string();
        let e = mount(&treebank, now).err().unwrap();
        assert!(e.contains("a treebank is its own annotation"), "{e}");
        // a plain text that opens with a curly quote: its ninth
        // byte is inside a character, and sniffing it for a DOCTYPE
        // once cut there
        let curly = serde_json::json!([{
            "name": "book", "format": "corpus", "named": true,
            "text": "\u{201c}Tom!\u{201d}\n\nNo answer.\n",
            "options": "cast=cast.csv",
            "files": [{"name": "cast.csv", "text": CAST}],
        }])
        .to_string();
        let mut s = mount(&curly, now).unwrap();
        let r = read(s.run("/book//token[::prosopon] | ::prosopon"));
        assert_eq!(lines(&r), ["tom"], "{r}");
        // a mount line re-reads the source with a file the session
        // already holds, and refuses one it does not
        let mut s = mount(
            &source(
                "corpus",
                "cast=cast.csv",
                &[("cast.csv", CAST), ("book.conllu", LAYER)],
            ),
            now,
        )
        .unwrap();
        let r = read(s.run("/book//token[::prosopon] @| count"));
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run("mount book=?conllu=book.conllu"));
        assert!(r["error"].is_null(), "{r}");
        let r = read(s.run(r#"/book//token[::upos = "VERB"] @| count"#));
        assert_eq!(lines(&r), ["2"], "{r}");
        let r = read(s.run("mount book=?places=places.csv"));
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("places=places.csv names a file this host was not handed"),
            "{r}"
        );
    }

    #[test]
    fn the_session_reads_a_workbook_an_archive_and_a_word_processors_file() {
        let now = 1_753_500_000_000.0;
        let one = |name: &str, format: &str, bytes: &[u8], options: &str| {
            serde_json::json!([{
                "name": name, "format": format, "bytes_b64": b64(bytes),
                "named": true, "options": options,
            }])
            .to_string()
        };
        // a workbook: every sheet a table, as the opener mounts one
        let ledger = include_bytes!("../tests/fixtures/ledger.xlsx");
        let mut s = mount(&one("ledger", "xlsx", ledger, ""), now).unwrap();
        let r = read(s.run("/ledger/* | :name"));
        assert_eq!(lines(&r), ["scrolls", "loans"], "{r}");
        let r = read(s.run(r#"/ledger/scrolls/*[::shelf = "epic"] | ::title"#));
        assert_eq!(lines(&r), ["Iliad", "Odyssey", "Theogony"], "{r}");
        // under a mount option
        let mut s = mount(&one("scrolls", "xlsx", ledger, "root=/scrolls"), now).unwrap();
        let r = read(s.run("/scrolls/* | ::lines @| sum"));
        assert_eq!(lines(&r), ["28824"], "{r}");
        // an archive, zip or tar by its bytes: the members, and a
        // member that names a notation walked into
        let members = [
            "/room/catalogue.md",
            "/room/epic/iliad.txt",
            "/room/epic/odyssey.txt",
            "/room/lyric/sappho.txt",
            "/room/notes.json",
        ];
        for (format, bytes) in [
            (
                "zip",
                &include_bytes!("../tests/fixtures/east-room.zip")[..],
            ),
            (
                "tar",
                &include_bytes!("../tests/fixtures/east-room.tar.gz")[..],
            ),
        ] {
            let mut s = mount(&one("room", format, bytes, ""), now).unwrap();
            let r = read(s.run("/room//*<file> | :name-path"));
            assert_eq!(lines(&r), members, "{format}: {r}");
            let r = read(s.run("/room/notes.json/keeper::"));
            assert_eq!(lines(&r), ["Callimachus"], "{format}: {r}");
        }
        // an archive inside an archive opens in place: a zip that
        // holds a zip, a member of the inner one walked into
        let nested = include_bytes!("../tests/fixtures/shipment.zip");
        let mut s = mount(&one("shipment", "zip", nested, ""), now).unwrap();
        let r = read(s.run("/shipment/east-room.zip/notes.json/keeper::"));
        assert_eq!(lines(&r), ["Callimachus"], "{r}");
        let r = read(s.run("/shipment/east-room.zip/epic/* | :name"));
        assert_eq!(lines(&r), ["iliad.txt", "odyssey.txt"], "{r}");
        // a Word document and an OpenDocument text: the text level,
        // and the prose as a corpus
        for (kind, bytes) in [
            (
                "docx",
                &include_bytes!("../tests/fixtures/pinakes.docx")[..],
            ),
            ("odt", &include_bytes!("../tests/fixtures/pinakes.odt")[..]),
        ] {
            let text = format!("text-{kind}");
            let mut s = mount(&one("pinakes", &text, bytes, ""), now).unwrap();
            let r = read(s.run("/pinakes//section | ::lemma"));
            assert_eq!(
                lines(&r),
                ["The Pinakes", "The epic shelf", "The lyric shelf"],
                "{kind}: {r}"
            );
            let corpus = format!("corpus-{kind}");
            let mut s = mount(&one("pinakes", &corpus, bytes, ""), now).unwrap();
            // the title the file's properties declare is no token
            // (ruling 2026-11-15; its two words were counted: 60).
            // And every word is a token once: the table's twelve
            // stood under their cells and again under the two rows
            // (58), and the quotation's fifteen had no token at all
            // (46 without the rows' copies).
            // A note stands outside the tree (ruling 2026-11-27):
            // the footnote's nine are no part of the text's count,
            // and the search of the whole arbor counts them.
            let r = read(s.run("/pinakes//token @| count"));
            assert_eq!(lines(&r), ["52"], "{kind}: {r}");
            let r = read(s.run("*//token @| count"));
            assert_eq!(lines(&r), ["61"], "{kind}: {r}");
            // the literary reading has no vocabulary to read there
            let lit = format!("lit-{kind}");
            for options in ["", "notes=omit"] {
                let e = mount(&one("pinakes", &lit, bytes, options), now)
                    .err()
                    .unwrap();
                assert!(e.contains("whose prose corpus: reads"), "{kind}: {e}");
            }
            let koine = format!("koine-{kind}");
            let e = mount(&one("pinakes", &koine, bytes, ""), now)
                .err()
                .unwrap();
            assert!(e.contains("at the text level alone"), "{kind}: {e}");
        }
        // a worksheet the reader fails on is left out, and the first
        // line the session reports says so, once; a chart sheet is
        // left out without a word
        let torn = include_bytes!("../tests/fixtures/torn.xlsx");
        let _ = quarb::take_at_mount();
        let mut s = mount(&one("ledger", "xlsx", torn, ""), now).unwrap();
        let r = read(s.run("/ledger/* | :name"));
        assert_eq!(lines(&r), ["scrolls"], "{r}");
        let told: Vec<&str> = r["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["code"].as_str().unwrap())
            .collect();
        assert_eq!(told, ["UNREADABLE_SHEET"], "{r}");
        assert!(
            r["diagnostics"][0]["message"]
                .as_str()
                .unwrap()
                .starts_with("the sheet 'torn' could not be read and is left out: "),
            "{r}"
        );
        let r = read(s.run("/ledger/scrolls/* @| count"));
        assert!(
            r["diagnostics"].as_array().is_none_or(|d| d.is_empty()),
            "{r}"
        );
        // handed over as text, a binary source says what it is
        let e = mount(
            r#"[{"name": "ledger", "format": "xlsx", "text": "PK"}]"#,
            now,
        )
        .err()
        .unwrap();
        assert!(e.contains("a workbook is handed over as bytes"), "{e}");
    }

    #[test]
    fn a_refused_cell_keeps_its_label_in_a_replay() {
        let csv = "leader,ships\nAgamemnon,100\nNestor,90\n";
        let mut s = QuaiSession::new("csv", csv, 1_753_500_000_000.0).unwrap();
        let r = read(s.replay_cell("/row @| count"));
        assert_eq!(r["label"], "&1", "{r}");
        let r = read(s.replay_cell("/row @| #[:shipz > 60]"));
        assert!(
            r["error"].as_str().unwrap().contains("no column 'shipz'"),
            "{r}"
        );
        assert_eq!(r["label"], "&2", "{r}");
        let r = read(s.replay_cell("/row[..1] | ::leader"));
        assert_eq!(r["label"], "&3", "{r}");
        assert_eq!(lines(&r), ["Agamemnon"], "{r}");
        // the manual takes no ordinal in a file either
        let r = read(s.replay_cell("man upper"));
        assert_eq!(r["label"], "", "{r}");
        let r = read(s.replay_cell("/row @| count"));
        assert_eq!(r["label"], "&4", "{r}");
        // a line of the session that fails takes none
        let r = read(s.run("/row @| #[:shipz > 60]"));
        assert_eq!(r["label"], "", "{r}");
        let r = read(s.run("/row @| count"));
        assert_eq!(r["label"], "&5", "{r}");
    }

    #[test]
    fn a_hash_in_a_query_is_the_querys_own() {
        for line in [
            "//table[1] | #",
            "//table[1] | #(--null=@(\"—\"))",
            "= @(%(a = 1)) | # | dim",
            "# a comment",
            "&3",
        ] {
            assert_eq!(quarb_session::embedded_ref(line, '#'), None, "{line}");
            assert_eq!(quarb_session::embedded_ref(line, '='), None, "{line}");
        }
        // the stored result's reference, and the one 0.74 wrote
        assert_eq!(quarb_session::embedded_ref("&3= | count", '='), Some(3));
        assert_eq!(quarb_session::embedded_ref("(&12=) | dim", '='), Some(12));
        assert_eq!(quarb_session::embedded_ref("&3=", '='), Some(3));
        assert_eq!(quarb_session::embedded_ref("&3 = 4", '='), None);
        assert_eq!(quarb_session::embedded_ref("(&12#) | dim", '#'), Some(12));
        // inside a text the characters are no reference
        assert_eq!(
            quarb_session::embedded_ref(r#"= "see &3# and &3= there""#, '#'),
            None
        );
        assert_eq!(
            quarb_session::embedded_ref(r#"= "see &3# and &3= there""#, '='),
            None
        );
    }
}
