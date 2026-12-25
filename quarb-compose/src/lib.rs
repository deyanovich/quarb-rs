//! Adapter composition: descend *through* a leaf into its content.
//!
//! A filesystem's `.json` file, an archive's `config.xml` entry, a
//! message's HTML part — trees of files are full of leaves whose
//! *content* is itself a tree in another notation. Composition
//! grafts that inner tree onto the outer one: wrap any adapter in
//! a [`ComposeAdapter`] and a leaf whose name or content says
//! "parse me" gains the parsed arbor as its children:
//!
//! ```text
//! /data/store.json/books/*[/price:: < 12]/title::
//!       └ outer (fs) ┘└──── inner (json) ────┘
//! ```
//!
//! The graft happens on first touch, lazily: a leaf is only read
//! and parsed when navigation actually enters it. Detection is by
//! extension (`.json`, `.xml`, `.html`/`.htm`/`.xhtml`/`.svg`,
//! `.csv`/`.tsv`), else by sniffing the content's first
//! character; a parse failure simply leaves the leaf a leaf.
//! Archive leaves (`.zip`, `.tar`, `.tar.gz`) are binary, so they
//! graft by *path* rather than content — available when the outer
//! substrate has real paths (see
//! [`ComposeAdapter::with_source_paths`]) — and the grafted
//! archive composes in turn, so one path runs filesystem → tar →
//! JSON without a seam. The
//! inner root is *identified with* the outer leaf node — the leaf
//! itself answers the inner root's children — so there is no
//! phantom node between the file and its content.
//!
//! Locators show the boundary with a bang, jar-URL style:
//! `store.json!/books/1`.

use quarb::source::SourceDecoding;
use quarb::{ArborAdapter, GraftRefusal, NodeId, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

/// A parsed inner arbor.
enum Inner {
    Json(quarb_json::JsonAdapter),
    Xml(quarb_xml::XmlAdapter),
    Html(quarb_html::HtmlAdapter),
    Text(quarb_text::TextModel),
    Csv(quarb_csv::CsvAdapter),
    #[cfg(feature = "source")]
    Syntax(quarb_tree_sitter::TreeSitterAdapter),
    #[cfg(feature = "source")]
    Code(quarb_code::CodeModel),
    /// A grafted archive, itself composed so its own parseable
    /// entries graft in turn.
    Archive(Box<ComposeAdapter<quarb_archive::ArchiveAdapter>>),
}

impl Inner {
    fn adapter(&self) -> &dyn ArborAdapter {
        match self {
            Inner::Json(a) => a,
            Inner::Xml(a) => a,
            Inner::Html(a) => a,
            Inner::Text(a) => a,
            Inner::Csv(a) => a,
            #[cfg(feature = "source")]
            Inner::Syntax(a) => a,
            #[cfg(feature = "source")]
            Inner::Code(a) => a,
            Inner::Archive(a) => &**a,
        }
    }

    fn locator(&self, node: NodeId) -> String {
        match self {
            Inner::Json(a) => a.pointer(node),
            Inner::Xml(a) => a.locator(node),
            Inner::Html(a) => a.locator(node),
            Inner::Text(a) => a.locator(node),
            Inner::Csv(a) => a.locator(node),
            #[cfg(feature = "source")]
            Inner::Syntax(a) => a.locator(node),
            #[cfg(feature = "source")]
            Inner::Code(a) => a.locator(node),
            Inner::Archive(a) => a.locator(node, |o| a.outer().locator(o)),
        }
    }
}

/// The level source-file leaves graft at: the syntax level (the
/// literal parse — the default) or the code level (identifiers
/// as names). Chosen per mount by the `code:` target prefix, and
/// inherited by nested composes (an archive inside a `code:`
/// mount grafts its source entries at the code level too) — the
/// filesystem-into-declarations namespace has no seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceGraft {
    #[default]
    Syntax,
    Code,
}

/// The level marked-up documents (`.html`, `.htm`, `.md`) graft
/// at: their DOM by default, or the text level — sections,
/// paragraphs, lists, and what the page declares about itself
/// in its head — when the mount asks for the reader's model
/// (`text:` on an archive or directory).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DocumentGraft {
    #[default]
    Dom,
    Text,
}

/// The reading data documents (JSON, JSON lines, YAML, TOML: a
/// leaf, a member, a cell or a string in one of them) graft under:
/// scalars as child nodes by default, or as properties, the
/// property reading (`json2`, `yaml2`, `toml2`), where the mount
/// asks with `?graft=json2` (a list, `?graft=json2,yaml2`). The
/// choice is the mount's and nested composes inherit it; the
/// command says its own, `graft(json2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataGraft {
    pub json: bool,
    pub yaml: bool,
    pub toml: bool,
}

/// The property readings a graft can take, as `?graft=` and
/// `graft(…)` name them.
pub const DATA_GRAFTS: &[&str] = &["json2", "yaml2", "toml2"];

impl DataGraft {
    /// The value of `?graft=`: one property reading or several,
    /// comma-separated. `Err` names the word that is none.
    pub fn parse(label: &str) -> Result<Self, String> {
        let mut graft = DataGraft::default();
        for word in label.split(',').map(str::trim) {
            match graft.with(word) {
                Some(g) => graft = g,
                None => {
                    return Err(format!(
                        "graft={label:?}: {word:?} names no reading a graft takes (one of {})",
                        DATA_GRAFTS.join(", ")
                    ));
                }
            }
        }
        Ok(graft)
    }

    /// This choice with one property reading more; None for a word
    /// that names none.
    fn with(self, word: &str) -> Option<Self> {
        Some(match word {
            "json2" => DataGraft { json: true, ..self },
            "yaml2" => DataGraft { yaml: true, ..self },
            "toml2" => DataGraft { toml: true, ..self },
            _ => return None,
        })
    }

    fn reading(on: bool) -> quarb_json::Reading {
        if on {
            quarb_json::Reading::Property
        } else {
            quarb_json::Reading::default()
        }
    }
}

/// The declaration reporter a host hands the source boundary: by
/// the source's name, the XML prologue for XML-family names, the
/// HTML prescan for HTML names, both tried (prologue first) for a
/// name that says nothing — a plain text file declares nothing
/// either way.
pub fn declared_encoding(name: &str, bytes: &[u8]) -> Option<String> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xml" | "svg" | "xhtml" | "fb2" | "tei" | "rss" | "atom" | "opml" | "xsd" | "xsl" => {
            quarb_xml::declared_encoding(bytes)
        }
        "html" | "htm" => quarb_html::declared_encoding(bytes),
        // RTF's header names its code page (`\ansicpg1251`).
        "rtf" => quarb_text_rtf::declared_encoding(bytes),
        _ => quarb_xml::declared_encoding(bytes).or_else(|| quarb_html::declared_encoding(bytes)),
    }
}

/// The rule a host mount carries: `?encoding=` validated at open,
/// the reporter above.
pub fn source_decoding(
    explicit: Option<&str>,
) -> Result<SourceDecoding, quarb::source::SourceError> {
    SourceDecoding::default()
        .with_declared(declared_encoding)
        .with_option(explicit)
}

/// Read one file at the source boundary under the host rule:
/// `?encoding=`, then a byte-order mark, then what the file
/// declares, then strict UTF-8.
pub fn read_source(
    path: &std::path::Path,
    explicit: Option<&str>,
) -> std::io::Result<Result<quarb::source::Decoded, quarb::source::SourceError>> {
    let bytes = std::fs::read(path)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    Ok(source_decoding(explicit).and_then(|d| d.decode(name, &bytes)))
}

/// What a symbolic link points at, as the link holds it, where the
/// read of `path` failed because the link leads to nothing: the file
/// it names is not there, at the first step or at the end of a chain
/// of links. `None` for any other failure (a link that loops, a
/// permission, a file that is no link), which keeps the system's
/// words.
fn link_to_nothing(path: &std::path::Path, failed: &std::io::Error) -> Option<String> {
    if failed.kind() != std::io::ErrorKind::NotFound {
        return None;
    }
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|md| md.file_type().is_symlink());
    if !is_link {
        return None;
    }
    Some(std::fs::read_link(path).ok()?.display().to_string())
}

/// The bytes of an archive's member: the hook an archive mount and
/// every archive grafted inside another hand to
/// [`ComposeAdapter::with_source_bytes`].
pub fn archive_member_bytes(a: &quarb_archive::ArchiveAdapter, node: NodeId) -> Option<Vec<u8>> {
    a.member_bytes(node)
}

/// Why a leaf's content cannot be read, as its substrate says it
/// ([`ComposeAdapter::with_source_unread`]).
pub enum Unread {
    /// The reason, in words: the member is encrypted, or packed in a
    /// way the reader does not unpack.
    Why(String),
    /// The leaf is a symbolic link that leads to nothing, and this
    /// is the path it points at.
    LinkToNothing(String),
}

/// Why an archive's member cannot be read, where it cannot (it is
/// encrypted, or packed in a way the reader does not unpack, or it
/// is a symbolic link that leads to nothing in the archive): the
/// hook an archive mount and every archive grafted inside another
/// hand to [`ComposeAdapter::with_source_unread`].
pub fn archive_member_unread(a: &quarb_archive::ArchiveAdapter, node: NodeId) -> Option<Unread> {
    match a.link_to_nothing(node) {
        Some(points_at) => Some(Unread::LinkToNothing(points_at)),
        None => a.member_unread(node).map(Unread::Why),
    }
}

/// Why an archive inside another did not open, without the word that
/// opens every error of the archive adapter: the line that tells it
/// names the notation already, "could not be read as archive: …",
/// and read "as archive: archive: …".
fn archive_said(e: &quarb_archive::ArchiveError) -> String {
    let said = format!("{e:#}");
    match said.strip_prefix("archive: ") {
        Some(rest) => rest.to_string(),
        None => said,
    }
}

/// Whether a leaf's name says archive: the one list quarb-archive
/// keeps.
fn archive_name(name: &str) -> bool {
    quarb_archive::archive_extension(name.rsplit('.').next().unwrap_or(""))
}

/// The notations a leaf can be declared to carry (spec: Grafting):
/// the one vocabulary `?format=NOTATION` on a mount and `<NOTATION>`
/// on a step share, the Quarb Readings' names of the formats. Source
/// languages come besides, by their grammar names.
pub const NOTATIONS: &[&str] = &[
    "json", "jsonl", "yaml", "toml", "xml", "html", "markdown", "text", "csv", "tsv", "fb2",
];

/// The source languages' words in that vocabulary (`<rs>`,
/// `?format=py`, `graft(c)`): the syntax adapter's extensions, none
/// where this build reads no source.
pub fn source_words() -> &'static [&'static str] {
    #[cfg(feature = "source")]
    {
        quarb_tree_sitter::EXTENSIONS
    }
    #[cfg(not(feature = "source"))]
    {
        &[]
    }
}

/// The source languages' words as a refusal lists them: each with
/// its long name where it has one (`rs or rust`), in the syntax
/// adapter's order; empty where this build reads no source.
pub fn source_words_listed() -> String {
    source_words()
        .iter()
        .map(|w| match LONG_NAMES.iter().find(|(_, ext)| ext == w) {
            Some((long, _)) => format!("{w} or {long}"),
            None => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A source language's long name beside the word it is a synonym of
/// (`graft(rust)`, `?format=python`): the syntax adapter's own list,
/// held here too so that a build without the source reading says
/// the same words are notations' names.
pub const LONG_NAMES: &[(&str, &str)] = &[("rust", "rs"), ("python", "py"), ("javascript", "js")];

/// The vocabulary as a refusal lists it: the notations, then the
/// source languages' words where this build reads source. (A refusal
/// said "or a source language" and named none, of a writer who had
/// written `rust` where the word is `rs`.)
pub fn vocabulary_listed() -> String {
    let notations = NOTATIONS.join(", ");
    match source_words() {
        [] => notations,
        _ => format!(
            "{notations}, or a source language's word ({})",
            source_words_listed()
        ),
    }
}

/// The canonical notation a name declares by its extension (`.json`,
/// `.yml`, `.htm`, `.ndjson`), a source language by its grammar's
/// extension; None for no extension or one no reader takes.
pub fn notation_of_name(name: &str) -> Option<String> {
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    let n = match ext.as_str() {
        "json" => "json",
        "jsonl" | "ndjson" => "jsonl",
        "xml" | "svg" | "xhtml" => "xml",
        "fb2" => "fb2",
        "html" | "htm" => "html",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "txt" => "text",
        "csv" => "csv",
        "tsv" => "tsv",
        _ => {
            #[cfg(feature = "source")]
            if quarb_tree_sitter::supported(&ext) {
                return Some(ext);
            }
            return None;
        }
    };
    Some(n.to_string())
}

/// Whether a word names a notation (`?format=`, `<NOTATION>`).
pub fn is_notation(name: &str) -> bool {
    let n = canonical_notation(name);
    if NOTATIONS.contains(&n.as_str()) {
        return true;
    }
    #[cfg(feature = "source")]
    if quarb_tree_sitter::supported(&n) {
        return true;
    }
    false
}

/// A notation's canonical spelling: the extension synonyms read as
/// their notation (`yml` yaml, `md` markdown, `ndjson` jsonl, `txt`
/// text).
pub fn canonical_notation(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    match n.as_str() {
        "yml" => "yaml".into(),
        "md" => "markdown".into(),
        "ndjson" => "jsonl".into(),
        "txt" | "plain" => "text".into(),
        "htm" => "html".into(),
        // a source language's long name is its word (the user's
        // ruling of 2026-11-29: `graft(rust)` and `?format=rust`
        // were refused, the word being `rs`)
        _ => match LONG_NAMES.iter().find(|(long, _)| *long == n) {
            Some((_, ext)) => (*ext).to_string(),
            None => n,
        },
    }
}

/// Whether a trait at a step asserts a notation: a notation's own
/// word, a source language's by its extension. A language's LONG
/// name there is the trait a source file bears already, by its
/// extension and with nothing read (the filesystem's, the name the
/// code level's `:::lang` answers): `//*<rust>` is the Rust files,
/// where `<rs>` reads a text as Rust. (Whether the long name asserts
/// at a step too waits for the user's word; this is the one place
/// that decides it.)
fn asserted_by_trait(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    is_notation(name) && !LONG_NAMES.iter().any(|(long, _)| *long == n)
}

/// The notation a text declares about itself in its first bytes
/// (the Quarb Readings' declared identity): an XML declaration or a
/// DOCTYPE. Nothing else counts; a brace or a bracket is a guess,
/// not a declaration.
pub fn self_declared(content: &str) -> Option<&'static str> {
    let t = content.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with("<?xml") {
        return Some("xml");
    }
    // by `get`: the ninth byte of a text that opens with a curly
    // quote is no character boundary, and a cut there panics
    if t.get(..9)
        .is_some_and(|w| w.eq_ignore_ascii_case("<!doctype"))
    {
        let rest = t[9..].trim_start();
        return Some(
            if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case("html") {
                "html"
            } else {
                "xml"
            },
        );
    }
    None
}

/// Parse `content` as `notation` (canonical): the reader that
/// notation names, at the mount's graft levels. None when the text
/// does not parse as it, or no reader here takes the notation.
/// Whether the notation's reader may refuse a text: a text handed
/// to [`parse_as`] under such a name that comes back unread is not
/// written in it. The marked-up notations and plain text read
/// whatever is written.
fn refusing_notation(name: &str) -> bool {
    let n = canonical_notation(name);
    #[cfg(feature = "source")]
    if quarb_tree_sitter::supported(&n) {
        return true;
    }
    matches!(
        n.as_str(),
        "json" | "jsonl" | "xml" | "fb2" | "yaml" | "toml" | "csv" | "tsv"
    )
}

/// A text read as `notation`, or why it could not be: the parser's
/// own sentence (a file of a grafted directory that does not parse is
/// told of with it, READING).
fn parse_told(
    notation: &str,
    content: &str,
    graft: SourceGraft,
    doc: DocumentGraft,
    data: DataGraft,
    csv: quarb_csv::CsvOptions,
) -> Result<Inner, String> {
    #[cfg(not(feature = "source"))]
    let _ = graft;
    let ext = canonical_notation(notation);
    match ext.as_str() {
        "json" => {
            return quarb_json::JsonAdapter::parse_as(content, DataGraft::reading(data.json))
                .map(Inner::Json)
                .map_err(|e| e.to_string());
        }
        "jsonl" => {
            return quarb_json::JsonAdapter::parse_lines_as(content, DataGraft::reading(data.json))
                .map(Inner::Json)
                .map_err(|e| e.to_string());
        }
        "xml" => {
            // A FictionBook declared by its namespace grafts at the
            // text level through the koine route when the level
            // asks for it; the DOM otherwise, like any XML.
            #[cfg(feature = "koine")]
            if doc == DocumentGraft::Text
                && quarb_text_koine::detect_xml_kind(content) == Some("fb2")
                && let Ok(m) = quarb_text_koine::parse_xml_as(content, "fb2")
            {
                return Ok(Inner::Text(m));
            }
            return quarb_xml::XmlAdapter::parse(content)
                .map(Inner::Xml)
                .map_err(|e| e.to_string());
        }
        "fb2" => {
            #[cfg(feature = "koine")]
            if doc == DocumentGraft::Text
                && let Ok(m) = quarb_text_koine::parse_xml_as(content, "fb2")
            {
                return Ok(Inner::Text(m));
            }
            return quarb_xml::XmlAdapter::parse(content)
                .map(Inner::Xml)
                .map_err(|e| e.to_string());
        }
        "html" => {
            return Ok(match doc {
                DocumentGraft::Dom => Inner::Html(quarb_html::HtmlAdapter::parse(content)),
                DocumentGraft::Text => Inner::Text(quarb_text_html::parse(content)),
            });
        }
        "yaml" => {
            return quarb_yaml::parse_as(content, DataGraft::reading(data.yaml))
                .map(Inner::Json)
                .map_err(|e| e.to_string());
        }
        "toml" => {
            return quarb_toml::parse_as(content, DataGraft::reading(data.toml))
                .map(Inner::Json)
                .map_err(|e| e.to_string());
        }
        "markdown" => {
            return Ok(match doc {
                DocumentGraft::Dom => Inner::Html(quarb_markdown::parse(content)),
                // (a member of an archive, a cell: no file of its
                // own whose bytes a place could count)
                DocumentGraft::Text => {
                    let mut model = quarb_text_markdown::parse(content);
                    model.forget_source_offsets();
                    Inner::Text(model)
                }
            });
        }
        // Plain text grafts at the text level (blank-line
        // paragraphs); html/md keep their DOM-level graft.
        "text" => return Ok(Inner::Text(quarb_text::TextModel::parse_plain(content))),
        "csv" => {
            return quarb_csv::CsvAdapter::parse_declared(content, b',', csv)
                .map(Inner::Csv)
                .map_err(|e| e.to_string());
        }
        "tsv" => {
            return quarb_csv::CsvAdapter::parse_declared(content, b'\t', csv)
                .map(Inner::Csv)
                .map_err(|e| e.to_string());
        }
        #[cfg(feature = "source")]
        ext if quarb_tree_sitter::supported(ext) => {
            return match graft {
                SourceGraft::Syntax => quarb_tree_sitter::TreeSitterAdapter::parse(content, ext)
                    .map(Inner::Syntax)
                    .map_err(|e| e.to_string()),
                SourceGraft::Code => quarb_code::CodeModel::parse(content, ext)
                    .map(Inner::Code)
                    .map_err(|e| e.to_string()),
            };
        }
        _ => {}
    }
    Err(format!("no reader takes the notation {notation:?}"))
}

/// [`parse_told`] where the reason of a failure is not wanted.
fn parse_as(
    notation: &str,
    content: &str,
    graft: SourceGraft,
    doc: DocumentGraft,
    data: DataGraft,
    csv: quarb_csv::CsvOptions,
) -> Option<Inner> {
    parse_told(notation, content, graft, doc, data, csv).ok()
}

/// The text reading of a string in the notations this crate
/// parses at the text level: plain text, Markdown, HTML, RTF,
/// CoNLL-U, and the XML vocabularies the koine route knows.
fn text_reading_native(notation: &str, text: &str) -> Option<Inner> {
    let model = match notation {
        "text" | "plain" => quarb_text::TextModel::parse_plain(text),
        // (a string is no file: no place in one)
        "markdown" | "md" => {
            let mut model = quarb_text_markdown::parse(text);
            model.forget_source_offsets();
            model
        }
        "html" | "htm" => quarb_text_html::parse(text),
        "rtf" => quarb_text_rtf::parse(text.as_bytes()).ok()?,
        "conllu" => quarb_text::TextModel::parse_conllu_text(text).ok()?,
        #[cfg(feature = "koine")]
        "fb2" | "usfm" | "sfm" | "tei" | "docbook" | "jats" | "usx" | "osis" | "rnc"
        | "opencorpora" | "proiel" => {
            let kind = match notation {
                "sfm" => "usfm",
                k => k,
            };
            quarb_text_koine::parse_xml_as(text, kind).ok()?
        }
        #[cfg(feature = "koine")]
        "xml" => {
            let kind = quarb_text_koine::detect_xml_kind(text)?;
            quarb_text_koine::parse_xml_as(text, kind).ok()?
        }
        _ => return None,
    };
    Some(Inner::Text(model))
}

/// Whether a reading operand named no notation and the string
/// declared none (`graft(code)` over plain text).
fn named_is_text(label: &str) -> bool {
    label.ends_with(":text")
}

/// The code reading of a string: the language by its extension or
/// its name (`rs`/`rust`, `py`/`python`, `js`/`javascript`, `c`).
#[cfg(feature = "source")]
fn code_graft(text: &str, language: &str) -> Option<Inner> {
    let ext = match language {
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        other => other,
    };
    if !quarb_tree_sitter::supported(ext) {
        return None;
    }
    quarb_code::CodeModel::parse(text, ext)
        .ok()
        .map(Inner::Code)
}

#[cfg(not(feature = "source"))]
fn code_graft(_text: &str, _language: &str) -> Option<Inner> {
    None
}

/// One graft: an inner arbor mounted at an outer leaf.
struct Graft {
    outer: NodeId,
    inner: Inner,
    /// The notation the leaf was read as.
    notation: String,
}

/// Grafted node ids carry this tag bit; the rest indexes the intern
/// table. The bit sits at the top of the 56-bit id window that
/// `MountAdapter` leaves an inner adapter — it reserves the high byte
/// (bits 56–63) for the mount index — so a grafted id survives being
/// packed into a mount and still round-trips. It must stay below bit
/// 56 for that reason; the top bit (1 << 63) collided with the mount
/// byte. Outer adapters use small sequential indices, far below this
/// bit, so a set bit 55 unambiguously marks a graft.
const GRAFT_BIT: u64 = 1 << 55;

/// Any adapter, with parseable leaf content grafted as subtrees.
/// A host's reader for a document leaf: the path in, its text-level
/// model out, or `None` to leave the leaf to the default grafting.
pub type DocumentReader = std::rc::Rc<dyn Fn(&std::path::Path) -> Option<quarb_text::TextModel>>;

/// A host's reader for a document leaf that has no path: the outer
/// adapter and the leaf in, its text-level model out (a row's body
/// under `?doc=`, a model file's `document` member), or `None` to
/// leave the leaf to the default grafting (spec: The Corpus Reading).
pub type DocumentNodes<A> = std::rc::Rc<dyn Fn(&A, NodeId) -> Option<quarb_text::TextModel>>;

/// A host's reading of a lone string (spec: Grafting,
/// `graft(READING:NOTATION)`): the reading's name (`text`, `corpus`,
/// `lit`, `koine`), the notation the string is to be read as, and
/// the string in; its text-level model out, `Some(Err)` the
/// reading's own refusal, `None` where the host has no such reading.
pub type StringReader =
    std::rc::Rc<dyn Fn(&str, &str, &str) -> Option<Result<quarb_text::TextModel, String>>>;

/// The readings a graft operand may name as a prefix
/// (`graft(text:markdown)`), as the mount prefixes spell them.
pub const READINGS: &[&str] = &["text", "corpus", "lit", "koine", "code", "web"];

pub struct ComposeAdapter<A: ArborAdapter> {
    outer: A,
    grafts: RefCell<Vec<Graft>>,
    /// Outer leaf → its graft index (`None`: probed, not
    /// parseable).
    probed: RefCell<HashMap<NodeId, Option<usize>>>,
    /// (graft, inner id) → interned composite id, and the reverse.
    interned: RefCell<HashMap<(usize, NodeId), NodeId>>,
    reverse: RefCell<Vec<(usize, NodeId)>>,
    /// What the layer has learnt of the names that repeat among a
    /// parent's children, for the paths it answers: the outer
    /// arbor's, and each graft's own.
    outer_ordinals: quarb::SiblingOrdinals,
    graft_ordinals: RefCell<HashMap<usize, std::rc::Rc<quarb::SiblingOrdinals>>>,
    /// Maps an outer leaf to a filesystem path, when the outer
    /// substrate has one. Enables archive grafts, which are
    /// binary and open by path rather than parsing from text.
    source_path: Option<fn(&A, NodeId) -> Option<PathBuf>>,
    /// The path a message names an outer leaf by, where the substrate
    /// has one to give that reads as the mount's target was written
    /// ([`with_told_paths`](Self::with_told_paths)).
    told_path: Option<fn(&A, NodeId) -> Option<PathBuf>>,
    /// Maps an outer leaf to its bytes, when the outer substrate
    /// holds them and has no path to give (a member of an archive).
    /// Enables the graft of an archive inside an archive.
    source_bytes: Option<fn(&A, NodeId) -> Option<Vec<u8>>>,
    /// Maps an outer leaf to the reason its content cannot be read,
    /// when the outer substrate can say (a member of an archive that
    /// is encrypted, or packed in a way its reader does not unpack).
    /// The layer tells of such a leaf as it tells of a file it
    /// could not open.
    source_unread: Option<fn(&A, NodeId) -> Option<Unread>>,
    /// The level source-file leaves graft at.
    source_graft: SourceGraft,
    /// The level marked-up documents graft at.
    document_graft: DocumentGraft,
    /// The reading data documents graft under.
    data_graft: DataGraft,
    /// Maps an outer leaf to the URL its document is served
    /// from, so a text-level graft joins relative references
    /// against it and `-->` can land on a sibling document.
    document_url: Option<fn(&A, NodeId) -> Option<String>>,
    /// URL → outer leaf, built on first `document_by_ref`.
    urls: RefCell<Option<HashMap<String, NodeId>>>,
    /// The host's own reading of a document leaf, by path: when it
    /// answers, its model is the graft (a corpus reading with its
    /// tokens, a format this crate does not parse); when it
    /// declines, the leaf grafts as it otherwise would.
    document_reader: Option<DocumentReader>,
    /// The mount's rule at the source boundary (`?encoding=` and
    /// the declaration reporter): every leaf this layer reads by
    /// path decodes under it, and the layer answers `:::encoding`
    /// / `:::replaced` on the leaf it grafted. A leaf with no path
    /// grafts from the outer adapter's text as before.
    decoding: SourceDecoding,
    /// Per graft: the record of its decoding, when this layer did
    /// it.
    decoded: RefCell<HashMap<usize, (String, usize)>>,
    /// The mount's `?delimiter=` / `?decimal=`, for the delimited
    /// leaves it grafts.
    csv: quarb_csv::CsvOptions,
    /// The mount's `?format=NOTATION`: every leaf beneath reads as
    /// it (spec: Grafting).
    default_notation: Option<String>,
    /// The host's reading of document leaves that have no path.
    document_nodes: Option<DocumentNodes<A>>,
    /// The host's reading of the members of an archive grafted
    /// beneath this layer: handed to the layer over each such
    /// archive as its own reading of document leaves, and on to the
    /// archives inside it.
    member_documents: Option<DocumentNodes<quarb_archive::ArchiveAdapter>>,
    /// The grafts made on demand from a text (`graft(NOTATION)`):
    /// each a free root, its `outer` the composite id of its own
    /// inner root rather than an outer leaf, so nothing of the
    /// outer substrate is asked about it.
    free: RefCell<std::collections::HashSet<usize>>,
    /// The host's readings of a lone string, for
    /// `graft(READING:NOTATION)`.
    string_reader: Option<StringReader>,
    /// Graft on demand only: no leaf is probed for a declared
    /// notation (the layer a host puts over a plain source so that
    /// `graft(NOTATION)` and a `<NOTATION>` trait at a step have a
    /// composing layer to answer from, the leaves otherwise as they
    /// were).
    on_demand_only: bool,
    /// The documents grafted from a text property a step named
    /// under a notation, by node, property and notation: one free
    /// root each, the same every time the step asks.
    property_grafts: RefCell<HashMap<(NodeId, String, String), NodeId>>,
    /// Where each of those documents came from, by graft: the node
    /// and the property's name. Its root answers to that name under
    /// that node, as a grafted leaf keeps its name and its parent,
    /// so the way up, the locator and the provenance cross the
    /// boundary as they do at a leaf.
    property_origin: RefCell<HashMap<usize, (NodeId, String)>>,
}

impl<A: ArborAdapter> ComposeAdapter<A> {
    pub fn new(outer: A) -> Self {
        ComposeAdapter {
            outer,
            grafts: RefCell::new(Vec::new()),
            probed: RefCell::new(HashMap::new()),
            interned: RefCell::new(HashMap::new()),
            reverse: RefCell::new(Vec::new()),
            outer_ordinals: quarb::SiblingOrdinals::default(),
            graft_ordinals: RefCell::new(HashMap::new()),
            source_path: None,
            told_path: None,
            source_bytes: None,
            source_unread: None,
            source_graft: SourceGraft::default(),
            document_graft: DocumentGraft::default(),
            data_graft: DataGraft::default(),
            document_url: None,
            urls: RefCell::new(None),
            document_reader: None,
            decoding: SourceDecoding::default(),
            decoded: RefCell::new(HashMap::new()),
            csv: quarb_csv::CsvOptions::default(),
            default_notation: None,
            document_nodes: None,
            member_documents: None,
            free: RefCell::new(std::collections::HashSet::new()),
            string_reader: None,
            on_demand_only: false,
            property_grafts: RefCell::new(HashMap::new()),
            property_origin: RefCell::new(HashMap::new()),
        }
    }

    /// Graft on demand only (`graft(NOTATION)`, a `<NOTATION>` trait
    /// at a step): no leaf is read for a declared notation of its
    /// own, so a plain source keeps its leaves as they were.
    pub fn on_demand_only(mut self) -> Self {
        self.on_demand_only = true;
        self
    }

    /// The host's readings of a lone string (`graft(corpus:latex)`):
    /// without one, a reading prefix other than `code` refuses.
    pub fn with_string_reader(mut self, reader: StringReader) -> Self {
        self.string_reader = Some(reader);
        self
    }

    /// The delimited-text options for this mount (builder-style).
    /// The host's reading of document leaves by node: a leaf the
    /// reader answers grafts as that text-level model (the leaves
    /// `?doc=` names, a model file's `document` members).
    pub fn with_document_nodes(mut self, reader: DocumentNodes<A>) -> Self {
        self.document_nodes = Some(reader);
        self
    }

    /// The host's reading of the members of an archive grafted
    /// beneath this layer (an archive inside an archive, at any
    /// depth): a member the reader answers grafts as that text-level
    /// model, as a leaf does under
    /// [`with_document_nodes`](Self::with_document_nodes). A mount of
    /// an archive under a reading hands its reader to both, so that a
    /// member reads alike at every depth.
    pub fn with_member_documents(
        mut self,
        reader: DocumentNodes<quarb_archive::ArchiveAdapter>,
    ) -> Self {
        self.member_documents = Some(reader);
        self
    }

    /// Every leaf beneath the mount reads as `notation`, the mount's
    /// `?format=NOTATION` (spec: Grafting); a leaf whose text does not
    /// parse as it stays a leaf.
    pub fn with_default_notation(mut self, notation: Option<String>) -> Self {
        self.default_notation = notation.map(|n| canonical_notation(&n));
        self
    }

    pub fn with_csv_options(mut self, csv: quarb_csv::CsvOptions) -> Self {
        self.csv = csv;
        self
    }

    /// The source-boundary rule for this mount (builder-style):
    /// the `?encoding=` option and the reporter the host chose.
    /// Reaches grafted archives too.
    pub fn with_decoding(mut self, decoding: SourceDecoding) -> Self {
        self.decoding = decoding;
        self
    }

    /// Hand document leaves to the host's reader first
    /// (builder-style); needs the outer leaves' paths
    /// ([`with_source_paths`](Self::with_source_paths)).
    pub fn with_document_reader(mut self, reader: DocumentReader) -> Self {
        self.document_reader = Some(reader);
        self
    }

    /// Declare where each outer leaf's document is served from
    /// (builder-style): a text-level graft joins its relative
    /// references against that URL, and `-->` from any graft
    /// lands on the leaf holding the referenced document (its
    /// fragment's bearer when named) without a host registration.
    pub fn with_document_urls(mut self, document_url: fn(&A, NodeId) -> Option<String>) -> Self {
        self.document_url = Some(document_url);
        self
    }

    /// The outer leaf serving `url` (fragment-stripped), from the
    /// declared URLs; the whole outer tree is walked once.
    fn leaf_by_url(&self, url: &str) -> Option<NodeId> {
        let f = self.document_url?;
        if self.urls.borrow().is_none() {
            let mut map = HashMap::new();
            let mut stack = vec![self.outer.root()];
            while let Some(n) = stack.pop() {
                let kids = self.outer.children(n);
                if kids.is_empty() {
                    if let Some(u) = f(&self.outer, n) {
                        map.entry(u.split('#').next().unwrap_or(&u).to_string())
                            .or_insert(n);
                    }
                } else {
                    stack.extend(kids);
                }
            }
            *self.urls.borrow_mut() = Some(map);
        }
        self.urls.borrow().as_ref()?.get(url).copied()
    }

    /// Choose the level source-file leaves graft at
    /// (builder-style; the default is the syntax level).
    pub fn with_source_graft(mut self, graft: SourceGraft) -> Self {
        self.source_graft = graft;
        self
    }

    /// Choose the level marked-up documents graft at
    /// (builder-style; the default is the DOM).
    pub fn with_document_graft(mut self, graft: DocumentGraft) -> Self {
        self.document_graft = graft;
        self
    }

    /// Choose the reading data documents graft under
    /// (builder-style; the default reads scalars as child nodes).
    pub fn with_data_graft(mut self, graft: DataGraft) -> Self {
        self.data_graft = graft;
        self
    }

    /// Like [`new`](Self::new), with a hook mapping outer leaves
    /// to filesystem paths, so archive leaves (`.zip`,
    /// `.tar[.gz]`) graft too. The grafted archive composes in
    /// turn: its own parseable entries graft, and one path walks
    /// filesystem → archive → document.
    pub fn with_source_paths(outer: A, source_path: fn(&A, NodeId) -> Option<PathBuf>) -> Self {
        ComposeAdapter {
            source_path: Some(source_path),
            ..Self::new(outer)
        }
    }

    /// A hook mapping outer leaves to the path a message names them
    /// by (builder-style): the file under the target as the mount
    /// wrote it, where the path a file is opened by is absolute.
    pub fn with_told_paths(mut self, told: fn(&A, NodeId) -> Option<PathBuf>) -> Self {
        self.told_path = Some(told);
        self
    }

    /// A hook mapping outer leaves to their bytes (builder-style):
    /// an archive leaf with no filesystem path, a member of an
    /// archive, grafts from them, and composes in turn.
    pub fn with_source_bytes(mut self, bytes: fn(&A, NodeId) -> Option<Vec<u8>>) -> Self {
        self.source_bytes = Some(bytes);
        self
    }

    /// A hook mapping outer leaves to the reason their content
    /// cannot be read, where it cannot (builder-style): a member of
    /// an archive that is encrypted, or packed in a way the reader
    /// does not unpack. A path that enters such a leaf under its
    /// declared notation is told of it (READING), as it is of a file
    /// that could not be opened.
    pub fn with_source_unread(mut self, unread: fn(&A, NodeId) -> Option<Unread>) -> Self {
        self.source_unread = Some(unread);
        self
    }

    /// The wrapped adapter (for outer-specific calls).
    pub fn outer(&self) -> &A {
        &self.outer
    }

    /// A combined locator: `outer_locator(leaf)!inner-path` for
    /// grafted nodes.
    pub fn locator(&self, node: NodeId, outer_locator: impl Fn(NodeId) -> String) -> String {
        self.locator_of(node, &outer_locator)
    }

    /// (by reference: the locator of a named property's document
    /// asks for its node's, which may lie in a graft itself)
    fn locator_of(&self, node: NodeId, outer_locator: &dyn Fn(NodeId) -> String) -> String {
        match self.split(node) {
            None => outer_locator(node),
            Some((g, inner)) => {
                let grafts = self.grafts.borrow();
                let graft = &grafts[g];
                if self.free.borrow().contains(&g) {
                    // a property a step named: the node, the name,
                    // and the path inside the document
                    if let Some((at, name)) = self.property_origin.borrow().get(&g).cloned() {
                        return Self::property_path(
                            &self.locator_of(at, outer_locator),
                            &name,
                            &graft.inner.locator(inner),
                        );
                    }
                    // A graft on demand has no outer leaf: the text
                    // it was parsed from stands for the source.
                    return format!("graft({})!{}", graft.notation, graft.inner.locator(inner));
                }
                format!(
                    "{}!{}",
                    outer_locator(graft.outer),
                    graft.inner.locator(inner)
                )
            }
        }
    }

    /// Graft a text on demand (spec: Grafting, `graft(NOTATION)`).
    /// The operand is written as a mount target is: `NOTATION` reads
    /// the string under the notation's default reading (`json`; the
    /// DOM for `markdown` and `html`; `text` is plain text under its
    /// only reading); `READING:NOTATION` reads it under that
    /// reading over that notation, as `READING:file.ext` would read
    /// a source (`text:markdown`, `corpus:latex`, `koine:markdown`,
    /// `lit:tei`, `code:rust`); `READING` alone takes the notation
    /// the string declares (an XML declaration, a DOCTYPE) and plain
    /// text otherwise; no operand takes the default reading of a
    /// self-declaring string and refuses one that declares nothing.
    /// The parsed document becomes a free root, parentless in the
    /// arbor, that a path walks into. A text that is not written in
    /// the notation named is `NotWritten`, which the command answers
    /// with null and tells; `Refused` names what the operand did not
    /// name. The `web` reading reads a crawl, not a lone string, and
    /// refuses.
    pub fn graft_text(&self, text: &str, operand: Option<&str>) -> Result<NodeId, GraftRefusal> {
        let shown_operand = operand;
        // A property reading names its notation and the reading at
        // once (`graft(json2)`: JSON, scalars as properties), the
        // word `?graft=` takes on a mount. The command says what it
        // wants and the mount's option does not reach it: `?graft=`
        // is for the grafts the mount makes of its own leaves, as
        // the document level is (`graft(markdown)` is the DOM under
        // a `text:` mount too).
        let (operand, data) = match operand.map(str::trim) {
            Some(word) if DATA_GRAFTS.contains(&word) => (
                Some(word.trim_end_matches('2')),
                DataGraft::default().with(word).unwrap_or_default(),
            ),
            other => (other, DataGraft::default()),
        };
        let (reading, named): (Option<&str>, Option<String>) = match operand {
            None | Some("") => (None, None),
            Some(op) => match op.split_once(':') {
                Some((r, n)) if READINGS.contains(&r) => (
                    Some(r),
                    (!n.trim().is_empty()).then(|| canonical_notation(n)),
                ),
                None if READINGS.contains(&op) => (Some(op), None),
                _ => (None, Some(canonical_notation(op))),
            },
        };
        let shown = shown_operand.unwrap_or("").trim();
        if reading == Some("web") {
            return Err(GraftRefusal::Refused(format!(
                "graft({shown}): the web reading reads a crawl, not a lone string"
            )));
        }
        let declared = self_declared(text).map(str::to_string);
        let notation = match (reading, named) {
            (_, Some(n)) => n,
            (Some(_), None) => declared.unwrap_or_else(|| "text".to_string()),
            (None, None) => declared.ok_or_else(|| {
                format!(
                    "graft: the text declares no notation (no XML declaration or DOCTYPE); \
                     name one, graft(NOTATION), with NOTATION one of {}; or a reading, \
                     graft(text), graft(corpus:markdown)",
                    vocabulary_listed()
                )
            })?,
        };
        let label = match reading {
            Some(r) => format!("{r}:{notation}"),
            // the word that pastes back: `graft(json2)!/…`
            None if DATA_GRAFTS.contains(&shown) => shown.to_string(),
            None => notation.clone(),
        };
        let inner = match reading {
            None => {
                if !is_notation(&notation) {
                    return Err(GraftRefusal::Refused(format!(
                        "graft({shown}): '{notation}' names no notation; one of {}; a \
                         property reading, {}; or a reading over a notation, \
                         graft(text:markdown)",
                        vocabulary_listed(),
                        DATA_GRAFTS.join(", ")
                    )));
                }
                // The notation's default reading: the DOM for the
                // marked-up ones, plain text for `text`.
                // `json2` reads JSON and, failing that, JSON lines,
                // as the `json2:` mount does.
                let parse = |notation: &str| {
                    parse_as(
                        notation,
                        text,
                        self.source_graft,
                        DocumentGraft::Dom,
                        data,
                        self.csv.clone(),
                    )
                };
                // a text that is not written in the notation: null
                // and a warning, the command's (spec: Grafting)
                parse(&notation)
                    .or_else(|| (shown == "json2").then(|| parse("jsonl")).flatten())
                    .ok_or_else(|| GraftRefusal::NotWritten {
                        notation: shown.to_string(),
                        text: text.to_string(),
                    })?
            }
            Some("code") => {
                if named_is_text(&label) {
                    return Err(GraftRefusal::Refused(
                        "graft(code): name the language, graft(code:rust), graft(code:py)"
                            .to_string(),
                    ));
                }
                code_graft(text, &notation).ok_or_else(|| {
                    format!(
                        "graft({shown}): no source language '{notation}' here (rs/rust, \
                         py/python, js/javascript, c), or the text does not parse as it"
                    )
                })?
            }
            Some(r) => {
                // The host's reading first; the text reading of the
                // notations this crate parses stands where the host
                // has none.
                let host = self
                    .string_reader
                    .as_ref()
                    .and_then(|read| read(r, &notation, text));
                match host {
                    Some(Ok(model)) => Inner::Text(model),
                    Some(Err(m)) => {
                        return Err(GraftRefusal::Refused(format!("graft({shown}): {m}")));
                    }
                    None => match (r, text_reading_native(&notation, text)) {
                        ("text", Some(inner)) => inner,
                        _ if self.string_reader.is_none() => {
                            return Err(GraftRefusal::Refused(format!(
                                "graft({shown}): the '{r}:' reading of a string is not available \
                                 in this host"
                            )));
                        }
                        _ => {
                            return Err(GraftRefusal::Refused(format!(
                                "graft({shown}): the '{r}:' reading does not read {notation}"
                            )));
                        }
                    },
                }
            }
        };
        let notation = label;
        let root = inner.adapter().root();
        let g = {
            let mut grafts = self.grafts.borrow_mut();
            grafts.push(Graft {
                // filled below with the root's own composite id
                outer: NodeId(0),
                inner,
                notation,
            });
            grafts.len() - 1
        };
        let id = self.intern(g, root);
        self.grafts.borrow_mut()[g].outer = id;
        self.free.borrow_mut().insert(g);
        Ok(id)
    }

    /// The node and the property a graft's root was read from, where
    /// `inner` is the root of the document a step grafted from a
    /// named property.
    fn property_root(&self, g: usize, inner: NodeId) -> Option<(NodeId, String)> {
        let origin = self.property_origin.borrow().get(&g).cloned()?;
        (inner == self.grafts.borrow()[g].inner.adapter().root()).then_some(origin)
    }

    /// Why an outer leaf's content cannot be read, where the
    /// substrate says so
    /// ([`with_source_unread`](Self::with_source_unread)).
    fn leaf_unread(&self, node: NodeId) -> Option<Unread> {
        self.source_unread.and_then(|why| why(&self.outer, node))
    }

    /// READING's line of a leaf its substrate cannot read: a symbolic
    /// link to nothing in the words a directory's has, and any other
    /// in the words of a file that could not be opened as `notation`.
    fn told_unread(&self, node: NodeId, notation: &str, unread: &Unread) {
        match unread {
            Unread::Why(why) => self.unread(node, notation, why),
            Unread::LinkToNothing(points_at) => self.told(
                node,
                &format!("is a symbolic link to nothing (it points at '{points_at}')"),
            ),
        }
    }

    /// The text an outer leaf holds, as the probe reads it: through
    /// its path under the mount's rule where it has one, its value
    /// otherwise. `None` for a leaf that holds no text.
    fn leaf_text(&self, node: NodeId) -> Option<String> {
        let name = self.outer.name(node)?;
        match self
            .source_path
            .and_then(|path_of| path_of(&self.outer, node))
            .and_then(|p| std::fs::read(p).ok())
        {
            Some(bytes) => Some(self.decoding.decode(&name, &bytes).ok()?.text),
            None => match self.outer.default_value(node)? {
                Value::Str(s) => Some(s),
                _ => None,
            },
        }
    }

    /// The graft's fill for a node inside a grafted document: the
    /// outer leaf's provenance (its path and its time) and the node's
    /// path inside the document. The time keeps the rung the leaf
    /// answers it on (the user's ruling of 2026-12-08, AS160): a
    /// file's modification time is the source's, a commit's date the
    /// datum's own, which a reproducible run prints. (Every leaf's
    /// time was re-labelled as the source's, so a node grafted out
    /// of a repository's file lost the commit's date under
    /// `--reproducible`.)
    fn graft_fill(&self, outer_leaf: NodeId, inner_path: String) -> quarb::Provenance {
        let mut fill = self.outer.provenance(outer_leaf);
        fill.path = Some(inner_path);
        // (the leaf is the root of its document, and no node inside
        // the document is)
        fill.document = false;
        fill
    }

    /// A grafted node's entries over the layer's fill. A document
    /// that records nothing of the node leaves the fill as its one
    /// entry, whatever the fill holds: the path through the leaf is
    /// the layer's to say, and a list drops an entry that is a path
    /// and nothing else ([`quarb::ProvenanceList::single`]), so that
    /// a layer above made the path anew from the names, with no `!`
    /// where it enters the document.
    fn layered(list: quarb::ProvenanceList, fill: quarb::Provenance) -> quarb::ProvenanceList {
        if list.entries.is_empty() {
            return quarb::ProvenanceList {
                entries: vec![fill],
                elided: list.elided,
            };
        }
        list.or(fill)
    }

    /// A node of the outer arbor by its locator path, the file among
    /// its steps (`/epic/iliad.txt`).
    fn outer_path(&self, node: NodeId) -> String {
        quarb::locator_path_held(&self.outer, node, &self.outer_ordinals)
    }

    /// A node of graft `g` by its path inside the grafted document:
    /// what that document's own layer says (a graft inside the graft
    /// marks its own crossing), else its locator path.
    fn inner_path(&self, g: usize, said: Option<String>, inner: NodeId) -> String {
        if let Some(path) = said {
            return path;
        }
        let held = self
            .graft_ordinals
            .borrow_mut()
            .entry(g)
            .or_default()
            .clone();
        let grafts = self.grafts.borrow();
        quarb::locator_path_held(grafts[g].inner.adapter(), inner, &held)
    }

    /// The path of a node inside a file that was grafted, under the
    /// outer arbor (the user's ruling of 2026-12-05, D20): the file
    /// is a part of the path and `!` stands at the graft's boundary,
    /// `/notes.json!/rooms/1`, as the locator of such a node prints.
    /// The path was the node's place inside the file alone, with the
    /// file as the source.
    fn crossed_path(&self, outer_leaf: NodeId, inner_path: &str) -> String {
        format!("{}!{inner_path}", self.outer_path(outer_leaf))
    }

    /// The path of a node of the document a step grafted from a
    /// named property (spec: Grafting, "its root is located by that
    /// name, `/row[1]/meta`, and the nodes within it through the
    /// notation boundary, `/row[1]/meta!/geo/city`"): the path of the
    /// node that has the property, the name as a step writes it, and
    /// after `!` the path inside the document, which the root has
    /// none of. One text for the print and for `:path`. (The path
    /// was the place inside the document alone, `/geo/city`, which
    /// names no node under the mount, and the root printed
    /// `/row[1]/meta!/`: the review of 2026-12-17, fix F19.)
    fn property_path(at: &str, name: &str, inner_path: &str) -> String {
        let at = if at == "/" { "" } else { at };
        let step = quarb::step_name(name);
        if inner_path == "/" {
            format!("{at}/{step}")
        } else {
            format!("{at}/{step}!{inner_path}")
        }
    }

    /// The fill for a node of a graft made on demand: no outer leaf
    /// stands behind it, so only the node's path inside the parsed
    /// document is known here; the text's own origins ride the
    /// thread that grafted it.
    fn free_fill(inner_path: String) -> quarb::Provenance {
        quarb::Provenance {
            path: Some(inner_path),
            ..quarb::Provenance::default()
        }
    }

    /// Decode a composite id.
    fn split(&self, node: NodeId) -> Option<(usize, NodeId)> {
        if node.0 & GRAFT_BIT == 0 {
            return None;
        }
        self.reverse
            .borrow()
            .get((node.0 & !GRAFT_BIT) as usize)
            .copied()
    }

    fn intern(&self, graft: usize, inner: NodeId) -> NodeId {
        if let Some(&id) = self.interned.borrow().get(&(graft, inner)) {
            return id;
        }
        let mut rev = self.reverse.borrow_mut();
        let id = NodeId(GRAFT_BIT | rev.len() as u64);
        rev.push((graft, inner));
        self.interned.borrow_mut().insert((graft, inner), id);
        id
    }

    /// Whether a literal scope names a childless outer node, one a
    /// child step would read into as a graft. The root is no leaf;
    /// a scope that names several nodes, or none, counts as one.
    fn scope_is_leaf(&self, scope: &[&str]) -> bool {
        let mut at = self.outer.root();
        for name in scope {
            let mut hits = self.outer.children_named(at, name).into_iter();
            let Some(first) = hits.next() else {
                return true;
            };
            if hits.next().is_some() {
                return true;
            }
            at = first;
        }
        at != self.outer.root() && self.outer_childless(at)
    }

    /// Whether an outer node has no child. Asked as a child step
    /// that keeps one result ([`ArborAdapter::select`] under a limit
    /// of one): an adapter that reads a prefix by key answers from
    /// one row. Where it does not say, the node's listing is asked.
    /// (The listing was asked always: to learn that a table is not
    /// empty every row of it was read, so a plan over a database
    /// read the table it was pricing, `--plan '/loans/7'` 1.7 MB of
    /// a 2.8 MB file.)
    fn outer_childless(&self, at: NodeId) -> bool {
        let first = quarb::StepPlan {
            axis: quarb::PlanAxis::Child,
            name: None,
            conjuncts: Vec::new(),
            traits: Vec::new(),
            limit: Some(1),
            cap: quarb::Cap::NONE,
            order: None,
        };
        match self.outer.select(at, &first) {
            Some(found) => found.nodes.is_empty(),
            None => self.outer.children(at).is_empty(),
        }
    }

    /// The graft at an outer leaf, probing (read + parse) on first
    /// touch. Only childless outer nodes with text content are
    /// candidates.
    fn graft_at(&self, node: NodeId) -> Option<usize> {
        self.graft_probe(node, None)
    }

    /// Read an outer leaf as `notation`, the query's `<NOTATION>` at
    /// a step (spec: Grafting): true when the leaf is grafted as that
    /// notation afterwards, whether by this call or before it.
    pub fn graft_as(&self, node: NodeId, notation: &str) -> bool {
        let want = canonical_notation(notation);
        if let Some(Some(g)) = self.probed.borrow().get(&node).copied() {
            return self.grafts.borrow()[g].notation == want;
        }
        // a leaf probed as nothing may still read under a request
        self.probed.borrow_mut().remove(&node);
        match self.graft_probe(node, Some(&want)) {
            Some(g) => self.grafts.borrow()[g].notation == want,
            None => false,
        }
    }

    fn graft_probe(&self, node: NodeId, requested: Option<&str>) -> Option<usize> {
        // A leaf the query read under a notation, at a step or by
        // `graft`, stays grafted for the walk that follows: the
        // layer that grafts on demand only probes nothing of its
        // own, and what was asked of it is there. (It answered that
        // nothing was grafted before it looked, so the step kept the
        // leaf and the next step found no children under it.)
        let known = self.probed.borrow().get(&node).copied();
        if let Some(Some(g)) = known {
            return Some(g);
        }
        if self.on_demand_only && requested.is_none() {
            return None;
        }
        if let Some(g) = known {
            return g;
        }
        let g = (|| {
            if !self.outer.children(node).is_empty() {
                return None;
            }
            // a document leaf the host reads by node (spec: The
            // Corpus Reading): its model is the graft
            if let Some(read) = &self.document_nodes
                && let Some(model) = read(&self.outer, node)
            {
                let mut grafts = self.grafts.borrow_mut();
                grafts.push(Graft {
                    outer: node,
                    inner: Inner::Text(model),
                    notation: "document".into(),
                });
                return Some(grafts.len() - 1);
            }
            let name = self.outer.name(node)?;
            // An archive leaf: opened by its path where the substrate
            // has one (a directory's file), else from its bytes where it
            // holds them (a member of an archive: a zip inside a zip).
            // The grafted archive composes in turn, and hands its
            // own members' bytes on, so the nesting has no fixed
            // depth.
            // (`Err`: an archive by its name that does not open, or
            // whose bytes its holder cannot read, with the reason;
            // `Ok(None)`: no bytes to open)
            let nested = || -> Result<Option<quarb_archive::ArchiveAdapter>, String> {
                if let Some(path_of) = self.source_path
                    && let Some(path) = path_of(&self.outer, node)
                {
                    return quarb_archive::ArchiveAdapter::open_with_decoding(
                        &path,
                        self.decoding.clone(),
                    )
                    .map(Some)
                    .map_err(|e| archive_said(&e));
                }
                let Some(bytes) = self.source_bytes.and_then(|f| f(&self.outer, node)) else {
                    return match self.leaf_unread(node) {
                        Some(Unread::Why(why)) => Err(why),
                        Some(Unread::LinkToNothing(points_at)) => Err(format!(
                            "it is a symbolic link to nothing (it points at '{points_at}')"
                        )),
                        None => Ok(None),
                    };
                };
                quarb_archive::ArchiveAdapter::from_bytes_with_decoding(
                    &bytes,
                    self.decoding.clone(),
                )
                .map(Some)
                .map_err(|e| archive_said(&e))
            };
            let opened = if archive_name(&name) {
                nested().unwrap_or_else(|why| {
                    self.unread(node, "archive", &why);
                    None
                })
            } else {
                None
            };
            if let Some(a) = opened {
                let mut composed = ComposeAdapter::new(a)
                    .with_source_bytes(archive_member_bytes)
                    .with_source_unread(archive_member_unread)
                    .with_source_graft(self.source_graft)
                    .with_document_graft(self.document_graft)
                    .with_data_graft(self.data_graft)
                    .with_decoding(self.decoding.clone())
                    .with_csv_options(self.csv.clone())
                    .with_default_notation(self.default_notation.clone());
                // (the host's reading of an archive's members goes
                // down with the archive, and on to those inside it)
                if let Some(read) = &self.member_documents {
                    composed = composed
                        .with_document_nodes(read.clone())
                        .with_member_documents(read.clone());
                }
                let inner = Inner::Archive(Box::new(composed));
                let mut grafts = self.grafts.borrow_mut();
                grafts.push(Graft {
                    outer: node,
                    inner,
                    notation: "archive".into(),
                });
                return Some(grafts.len() - 1);
            }
            if let Some(read) = &self.document_reader
                && let Some(path_of) = self.source_path
                && let Some(path) = path_of(&self.outer, node)
                && let Some(model) = read(&path)
            {
                let mut grafts = self.grafts.borrow_mut();
                grafts.push(Graft {
                    outer: node,
                    inner: Inner::Text(model),
                    notation: "document".into(),
                });
                return Some(grafts.len() - 1);
            }
            // A leaf grafts only as declared (spec: Grafting): by
            // the substrate (a json column), by the mount's
            // `?format=`, by its name's extension, or by what the
            // bytes say of themselves (an XML declaration, a
            // DOCTYPE). A leaf nothing declares is a leaf, unread;
            // a named leaf whose extension no reader takes (an
            // image, a binary) likewise. Only a nameless leaf is
            // worth reading for its own declaration.
            let declared = requested
                .map(|r| canonical_notation(r))
                .or_else(|| {
                    self.outer
                        .declared_notation(node)
                        .map(|n| canonical_notation(&n))
                })
                .or_else(|| self.default_notation.clone())
                .or_else(|| notation_of_name(&name));
            if declared.is_none() && name.contains('.') {
                return None;
            }
            // Through the path when there is one: the bytes meet
            // the boundary here, under the mount's rule, and the
            // record stays with the graft. A leaf whose bytes refuse
            // to decode (not UTF-8, nothing declared) stays a leaf.
            // A file whose notation is declared and that cannot be
            // read, decoded or parsed is told of, once (READING, a
            // warning; the user's ruling of 2026-12-01): it answers as
            // a node with no children, and it did so in silence, so
            // that a path into a broken file read as an empty answer.
            // A leaf whose notation nothing declares is not read,
            // and nothing is said of it. Nor is a text the QUERY
            // asked to read under a notation (`/meta<json>`,
            // `graft(json)`): that request has its own word where
            // the text is not written in it, NOT_IN_NOTATION, raised
            // by the step or the command.
            let declares = declared.is_some() && requested.is_none();
            let told_as = declared.clone().unwrap_or_else(|| "text".to_string());
            let mut record = None;
            let opened = self
                .source_path
                .and_then(|path_of| path_of(&self.outer, node));
            let read = opened.as_deref().map(std::fs::read);
            let content = match read {
                Some(Ok(bytes)) => match self.decoding.decode(&name, &bytes) {
                    Ok(d) => {
                        record = Some((d.encoding, d.replaced));
                        d.text
                    }
                    Err(e) => {
                        if declares {
                            self.unread(node, &told_as, &e.to_string());
                        }
                        return None;
                    }
                },
                Some(Err(e)) => {
                    if declares {
                        // a symbolic link to nothing is told of in its
                        // own words, where the system's are "No such
                        // file or directory" of a name the listing
                        // shows (the user's ruling of 2026-12-02)
                        match opened.as_deref().and_then(|p| link_to_nothing(p, &e)) {
                            Some(points_at) => self.told(
                                node,
                                &format!(
                                    "is a symbolic link to nothing (it points at '{points_at}')"
                                ),
                            ),
                            None => self.unread(node, &told_as, &e.to_string()),
                        }
                    }
                    return None;
                }
                None => {
                    // A leaf with no path whose content its substrate
                    // cannot read (a member of an archive that is
                    // encrypted, or packed in a way the reader does
                    // not unpack) is told of as a file that cannot be
                    // opened is (the user's ruling of 2026-12-21,
                    // lang's L28). It was listed, and a path into it
                    // read as an empty answer with nothing said.
                    // Asked before the value is: the value's own
                    // READING speaks of a null, and one file is told
                    // of once.
                    if let Some(unread) = self.leaf_unread(node) {
                        if declares {
                            self.told_unread(node, &told_as, &unread);
                        }
                        return None;
                    }
                    match self.outer.default_value(node)? {
                        Value::Str(s) => s,
                        _ => return None,
                    }
                }
            };
            let notation = declared.or_else(|| self_declared(&content).map(str::to_string))?;
            let mut inner = match parse_told(
                &notation,
                &content,
                self.source_graft,
                self.document_graft,
                self.data_graft,
                self.csv.clone(),
            ) {
                Ok(inner) => inner,
                Err(why) => {
                    if requested.is_none() {
                        self.unread(node, &notation, &why);
                    }
                    return None;
                }
            };
            if let (Inner::Text(model), Some(f)) = (&mut inner, self.document_url)
                && let Some(u) = f(&self.outer, node)
            {
                model.set_document_url(&u);
            }
            let mut grafts = self.grafts.borrow_mut();
            grafts.push(Graft {
                outer: node,
                inner,
                notation,
            });
            if let Some(r) = record {
                self.decoded.borrow_mut().insert(grafts.len() - 1, r);
            }
            Some(grafts.len() - 1)
        })();
        self.probed.borrow_mut().insert(node, g);
        g
    }

    /// READING, the warning: the file at `node`, which the listing
    /// holds and whose notation is declared, could not be read as it.
    fn unread(&self, node: NodeId, notation: &str, reason: &str) {
        self.told(node, &format!("could not be read as {notation}: {reason}"));
    }

    /// READING's line of the file at `node`: what is the matter with
    /// it (`said`, the words after the file's name), and what it
    /// answers as. Raised where the mounts' diagnostics are (a run in
    /// progress tells it with its own): the probe is remembered, so a
    /// file is told of once while the mount's reading stands.
    ///
    /// The message opens with the file's name, as the one its adapter
    /// raises of a value it could not read does
    /// ([`quarb::warn_once_from_source`]), and a file has one READING
    /// in a run: this one. The value's line is not raised where this
    /// one waits, and where the value was asked first its line is
    /// taken back here.
    fn told(&self, node: NodeId, said: &str) {
        // A file's alone (the ruling was given of a grafted directory's
        // files): a substrate that hands the layer neither paths nor
        // bytes holds no files. A table's cell whose column declares
        // a notation stays a leaf in silence, as it did, and as the
        // plan that hands the predicate to the database answers it,
        // which reads no cell here and could say nothing.
        if self.source_path.is_none() && self.source_bytes.is_none() {
            return;
        }
        // The site is the file's path in the source's arbor; the
        // message names it by its path under the target as the mount
        // wrote it (`east-room/catalogue.md`), not by the absolute
        // path it is opened by, which is the machine's; an archive's
        // member has no path and is named by the site.
        let at = quarb::name_path(&self.outer, node);
        let file = self
            .told_path
            .or(self.source_path)
            .and_then(|path_of| path_of(&self.outer, node))
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| at.clone());
        let head = format!("'{file}' ");
        let of_this_file = |d: &quarb::Diagnostic| {
            d.code == quarb::diagnostic::READING && d.message.starts_with(&head)
        };
        quarb::retract_diagnostics(&of_this_file);
        for waits in quarb::take_at_mount() {
            if !of_this_file(&waits) {
                quarb::raise_at_mount(waits);
            }
        }
        // (Not as the run's own, which a source's warning is: a run
        // whose diagnostics are dropped, a model's count over its
        // base, would take the line along, and the probe is
        // remembered, so the file would stay silent while the mount
        // stands.)
        quarb::raise_at_mount(quarb::Diagnostic::warning(
            quarb::diagnostic::READING,
            at,
            format!("{head}{said}; it answers as a node with no children"),
        ));
    }

    /// Map an inner node up: the inner root becomes the outer
    /// leaf.
    fn wrap(&self, graft: usize, inner: NodeId) -> NodeId {
        let grafts = self.grafts.borrow();
        if inner == grafts[graft].inner.adapter().root() {
            grafts[graft].outer
        } else {
            drop(grafts);
            self.intern(graft, inner)
        }
    }
}

impl<A: ArborAdapter> ArborAdapter for ComposeAdapter<A> {
    fn root(&self) -> NodeId {
        self.outer.root()
    }

    fn graft_text(
        &self,
        text: &str,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        Some(ComposeAdapter::graft_text(self, text, notation))
    }

    fn grafts_on_demand(&self) -> bool {
        true
    }
    fn form_of(&self, node: NodeId) -> Option<quarb::Form> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().form_of(inner),
            None => self.outer.form_of(node),
        }
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match self.split(node) {
            Some((g, inner)) => {
                let ids: Vec<NodeId> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().children(inner)
                };
                ids.into_iter().map(|c| self.wrap(g, c)).collect()
            }
            None => {
                let outer = self.outer.children(node);
                if !outer.is_empty() {
                    return outer;
                }
                match self.graft_at(node) {
                    Some(g) => {
                        let ids: Vec<NodeId> = {
                            let grafts = self.grafts.borrow();
                            let a = grafts[g].inner.adapter();
                            a.children(a.root())
                        };
                        ids.into_iter().map(|c| self.wrap(g, c)).collect()
                    }
                    None => Vec::new(),
                }
            }
        }
    }

    /// A child by name: the outer source's own lookup first (a
    /// database reads `/books/7` by key), and the listing only where
    /// the node may hold a grafted document — a leaf with a path or
    /// with text. A miss on a node that cannot hold one stays a
    /// miss, without listing its children.
    fn children_named(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        match self.split(node) {
            Some((g, inner)) => {
                let ids: Vec<NodeId> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().children_named(inner, name)
                };
                ids.into_iter().map(|c| self.wrap(g, c)).collect()
            }
            None => {
                let named = self.outer.children_named(node, name);
                if !named.is_empty() {
                    return named;
                }
                // (or an archive leaf the substrate holds the bytes of:
                // it has no text, and its members are its children)
                let holds_archive = || {
                    self.source_bytes.is_some()
                        && self.outer.name(node).is_some_and(|n| archive_name(&n))
                };
                // (or a leaf whose content the substrate cannot
                // read: the listing probes it and tells of it, where
                // its value, asked here, would be told of as a null)
                if self.source_path.is_none()
                    && self.leaf_unread(node).is_none()
                    && !matches!(self.outer.default_value(node), Some(Value::Str(_)))
                    && !holds_archive()
                {
                    return Vec::new();
                }
                self.children(node)
                    .into_iter()
                    .filter(|&c| self.answers_to(c, name))
                    .collect()
            }
        }
    }

    fn name(&self, node: NodeId) -> Option<String> {
        match self.split(node) {
            Some((g, inner)) => {
                // the document of a named property answers to the
                // property's name
                if let Some((_, name)) = self.property_root(g, inner) {
                    return Some(name);
                }
                self.grafts.borrow()[g].inner.adapter().name(inner)
            }
            None => self.outer.name(node),
        }
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match self.split(node) {
            Some((g, inner)) => {
                // and stands under the node that holds the property
                if let Some((at, _)) = self.property_root(g, inner) {
                    return Some(at);
                }
                let p = self.grafts.borrow()[g].inner.adapter().parent(inner)?;
                Some(self.wrap(g, p))
            }
            None => self.outer.parent(node),
        }
    }

    fn child_host(&self, node: NodeId) -> NodeId {
        match self.split(node) {
            Some((g, inner)) => {
                let h = self.grafts.borrow()[g].inner.adapter().child_host(inner);
                self.wrap(g, h)
            }
            None => self.outer.child_host(node),
        }
    }

    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().properties(inner),
            None => self.outer.properties(node),
        }
    }

    /// The walk is open when the outer tree opens to it (a graft is
    /// read whole once reached).
    fn walks_for_references(&self) -> bool {
        self.outer.walks_for_references()
    }
    /// A grafted document is held once it is reached, whatever the
    /// tree it stands in.
    fn siblings_held(&self, parent: NodeId) -> bool {
        match self.split(parent) {
            Some((g, inner)) => {
                let grafts = self.grafts.borrow();
                let a = grafts[g].inner.adapter();
                a.walks_for_references() || a.siblings_held(inner)
            }
            None => self.outer.siblings_held(parent),
        }
    }
    /// A declaration answers on its own side of the boundary; across
    /// it only a reference property of the source's own can reach.
    fn can_refer_to(&self, source: NodeId, target: NodeId) -> Option<bool> {
        match (self.split(source), self.split(target)) {
            (None, None) => self.outer.can_refer_to(source, target),
            (Some((g, s)), Some((h, t))) if g == h => {
                self.grafts.borrow()[g].inner.adapter().can_refer_to(s, t)
            }
            _ => self.ref_property(source).map(|_| true),
        }
    }
    fn reference_properties(&self, source: NodeId, target: NodeId) -> Vec<String> {
        match (self.split(source), self.split(target)) {
            (None, None) => self.outer.reference_properties(source, target),
            (Some((g, s)), Some((h, t))) if g == h => self.grafts.borrow()[g]
                .inner
                .adapter()
                .reference_properties(s, t),
            _ => self.ref_property(source).into_iter().collect(),
        }
    }
    /// The outer source's own index over a scope of its own nodes
    /// (a database reading `/books/*` by key).
    fn index_referrers(
        &self,
        scope: &str,
        property: &str,
        label: Option<&str>,
        target: NodeId,
    ) -> Option<Vec<NodeId>> {
        match self.split(target) {
            None => self.outer.index_referrers(scope, property, label, target),
            Some(_) => None,
        }
    }
    fn tree_identities(&self) -> Vec<(String, NodeId)> {
        self.outer.tree_identities()
    }
    fn reverse_label(&self, target: NodeId) -> Option<String> {
        match self.split(target) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().reverse_label(inner),
            None => self.outer.reverse_label(target),
        }
    }
    fn resolve_needs_label(&self, node: NodeId, property: &str) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .resolve_needs_label(inner, property),
            None => self.outer.resolve_needs_label(node, property),
        }
    }
    fn property_names(&self, node: NodeId) -> Vec<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .property_names(inner),
            // The graft root IS the outer leaf: the properties the
            // grafted document's root answers are the leaf's (see
            // `property`), so they are among its names. (A JSON
            // column's cell answered `::total` and listed no
            // property: `:props` was empty at the graft and right
            // one step in.)
            None => {
                let mut names = self.outer.property_names(node);
                if let Some(g) = self.graft_at(node) {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    for name in a.property_names(a.root()) {
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                }
                names
            }
        }
    }
    /// The outer source, or any document grafted so far.
    fn resolves_references(&self) -> bool {
        self.outer.resolves_references()
            || self
                .grafts
                .borrow()
                .iter()
                .any(|g| g.inner.adapter().resolves_references())
    }

    /// The outer tree's non-tree nodes, then each graft's (the
    /// grafts already read).
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        let mut out = self.outer.non_tree_nodes();
        let grafts = self.grafts.borrow();
        for (g, graft) in grafts.iter().enumerate() {
            out.extend(
                graft
                    .inner
                    .adapter()
                    .non_tree_nodes()
                    .into_iter()
                    .map(|n| self.wrap(g, n)),
            );
        }
        out
    }

    /// A written name reaches a node by the owning adapter's rule
    /// (its aliases included).
    fn answers_to(&self, node: NodeId, name: &str) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .answers_to(inner, name),
            None => self.outer.answers_to(node, name),
        }
    }

    /// The graft root IS the outer leaf, so the leaf wears the
    /// grafted document's own traits too — a page's declared tags
    /// on the file that holds it.
    fn traits(&self, node: NodeId) -> Vec<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().traits(inner),
            None => {
                let mut out = self.outer.traits(node);
                if let Some(g) = self.graft_at(node) {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    for t in a.traits(a.root()) {
                        if !out.contains(&t) {
                            out.push(t);
                        }
                    }
                }
                out
            }
        }
    }

    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .property(inner, name),
            // The graft root IS the outer leaf, so a property the
            // outer can't answer falls through to the grafted
            // document's root — `::key` dual exposure works *at*
            // the graft, not only one level in.
            None => self.outer.property(node, name).or_else(|| {
                // (the empty name is the node's default projection,
                // which is the leaf's own value: a leaf whose value
                // is null is not opened under its notation to look
                // for a member of that name)
                if name.is_empty() {
                    return None;
                }
                let g = self.graft_at(node)?;
                let grafts = self.grafts.borrow();
                let a = grafts[g].inner.adapter();
                a.property(a.root(), name)
            }),
        }
    }

    fn default_value(&self, node: NodeId) -> Option<Value> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().default_value(inner),
            // A leaf that did not graft (plain text, a format this
            // crate does not parse) is still a source: read through
            // its path under the mount's rule, so `?encoding=` and
            // a declaration reach it. The outer adapter's own text
            // (strict UTF-8) stands where there is no path.
            None => {
                if self.decoding.explicit.is_some()
                    && self.outer.children(node).is_empty()
                    && let Some(path_of) = self.source_path
                    && let Some(p) = path_of(&self.outer, node)
                    && p.is_file()
                    && let Ok(bytes) = std::fs::read(&p)
                {
                    let name = self.outer.name(node).unwrap_or_default();
                    return self
                        .decoding
                        .decode(&name, &bytes)
                        .ok()
                        .map(|d| Value::Str(d.text));
                }
                self.outer.default_value(node)
            }
        }
    }

    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().metadata(inner, key),
            // Like properties: what the outer cannot answer, the
            // grafted document's root may (`:::level`, a reader's
            // own key, on the file that holds the document).
            None => self.outer.metadata(node, key).or_else(|| {
                // The names the kinds of the documents under this
                // root bore: asked of the root after a run, and
                // answered by every document the run opened, their
                // fields gathered, as a mount gathers its mounts'
                // (`lit:DIR`, a directory of editions). The first
                // document that answered was taken alone, so beside
                // a text a JSON document's `<array>` was not told
                // (KIND_RENAMED): an archive of `a.txt` and `b.json`
                // answered 0 with no word, one of `a.json` and
                // `b.txt` with the warning. (The review of
                // 2026-12-17, adapters W5.)
                if key == quarb::adapter::KINDS_RENAMED && node == self.outer.root() {
                    let mut renamed: Vec<(String, Value)> = Vec::new();
                    for g in self.grafts.borrow().iter() {
                        let a = g.inner.adapter();
                        if let Some(Value::Record(fields)) = a.metadata(a.root(), key) {
                            for (was, now) in fields.iter() {
                                if !renamed.iter().any(|(k, _)| k == was) {
                                    renamed.push((was.clone(), now.clone()));
                                }
                            }
                        }
                    }
                    return (!renamed.is_empty()).then(|| Value::record(renamed));
                }
                let g = self.graft_at(node)?;
                if matches!(key, "encoding" | "replaced") {
                    // A leaf the host's reader read by path has no
                    // record yet: decode its bytes under the mount's
                    // rule once, for the record alone.
                    if !self.decoded.borrow().contains_key(&g)
                        && let Some(path_of) = self.source_path
                        && let Some(p) = path_of(&self.outer, node)
                        && let Ok(bytes) = std::fs::read(&p)
                    {
                        let name = self.outer.name(node).unwrap_or_default();
                        if let Ok(d) = self.decoding.decode(&name, &bytes) {
                            self.decoded
                                .borrow_mut()
                                .insert(g, (d.encoding, d.replaced));
                        }
                    }
                    if let Some((enc, replaced)) = self.decoded.borrow().get(&g) {
                        return Some(match key {
                            "encoding" => Value::Str(enc.clone()),
                            _ => Value::Int(*replaced as i64),
                        });
                    }
                }
                let grafts = self.grafts.borrow();
                let a = grafts[g].inner.adapter();
                a.metadata(a.root(), key)
            }),
        }
    }

    fn metadata_keys(&self, node: NodeId) -> Vec<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().metadata_keys(inner),
            None => {
                let mut keys = self.outer.metadata_keys(node);
                if self.graft_at(node).is_some() {
                    for k in ["encoding", "replaced"] {
                        if self.metadata(node, k).is_some() && !keys.iter().any(|x| x == k) {
                            keys.push(k.to_string());
                        }
                    }
                }
                keys
            }
        }
    }

    /// A graft's own aliases are not merged: a node either belongs
    /// to the outer document or to a graft, and the alias list is
    /// consulted only after the owning adapter's `property` misses.
    fn aliased_metadata(&self, node: NodeId) -> &'static [&'static str] {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .aliased_metadata(inner),
            None => self.outer.aliased_metadata(node),
        }
    }

    /// A graft is a provenance layer: the grafted document's own
    /// components win, and the outer *leaf* it was parsed from fills
    /// the rest (with an fs outer: the file's path and mtime). The
    /// jar-style composite locator is deliberately not the source —
    /// `?src` names a document, and the intra-document address is
    /// dpid's job.
    fn provenance(&self, node: NodeId) -> quarb::Provenance {
        match self.split(node) {
            Some((g, inner)) => {
                // Clone what we need out of the borrow before calling
                // into `self.outer` (which may re-enter the graft
                // tables).
                let (mut inner_prov, outer_leaf) = {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    (a.provenance(inner), grafts[g].outer)
                };
                let inner_path = self.inner_path(g, inner_prov.path.take(), inner);
                if self.free.borrow().contains(&g) {
                    if let Some((at, name)) = self.property_origin.borrow().get(&g).cloned() {
                        let mut fill = self.provenance(at);
                        fill.path = Some(Self::property_path(
                            fill.path.as_deref().unwrap_or("/"),
                            &name,
                            &inner_path,
                        ));
                        fill.document = false;
                        return inner_prov.or(fill);
                    }
                    return inner_prov.or(Self::free_fill(inner_path));
                }
                let path = self.crossed_path(outer_leaf, &inner_path);
                inner_prov.or(self.graft_fill(outer_leaf, path))
            }
            None => {
                let mut said = self.outer.provenance(node);
                if said.path.is_none() {
                    said.path = Some(self.outer_path(node));
                }
                said
            }
        }
    }
    /// The same layering, entry by entry.
    fn provenance_list(&self, node: NodeId) -> quarb::ProvenanceList {
        match self.split(node) {
            Some((g, inner)) => {
                let (mut inner_list, outer_leaf) = {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    (a.provenance_list(inner), grafts[g].outer)
                };
                // (every entry of one node stands at one place: the
                // path the first says, else the node's own)
                let said = inner_list.entries.first().and_then(|e| e.path.clone());
                for e in &mut inner_list.entries {
                    e.path = None;
                }
                let inner_path = self.inner_path(g, said, inner);
                if self.free.borrow().contains(&g) {
                    if let Some((at, name)) = self.property_origin.borrow().get(&g).cloned() {
                        let mut fill = self.provenance(at);
                        fill.path = Some(Self::property_path(
                            fill.path.as_deref().unwrap_or("/"),
                            &name,
                            &inner_path,
                        ));
                        fill.document = false;
                        return Self::layered(inner_list, fill);
                    }
                    return Self::layered(inner_list, Self::free_fill(inner_path));
                }
                let path = self.crossed_path(outer_leaf, &inner_path);
                Self::layered(inner_list, self.graft_fill(outer_leaf, path))
            }
            None => {
                let mut said = self.outer.provenance_list(node);
                if said.entries.iter().any(|e| e.path.is_none()) {
                    let path = self.outer_path(node);
                    for e in &mut said.entries {
                        e.path.get_or_insert_with(|| path.clone());
                    }
                }
                said
            }
        }
    }

    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        match self.split(node) {
            Some((g, inner)) => {
                let t = self.grafts.borrow()[g]
                    .inner
                    .adapter()
                    .resolve(inner, property, hint)?;
                Some(self.wrap(g, t))
            }
            None => self.outer.resolve(node, property, hint),
        }
    }

    /// A trait test reaches the graft — and, on the outer leaf,
    /// the graft's root, as `traits` does.
    fn has_trait(&self, node: NodeId, name: &str) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .has_trait(inner, name),
            None => {
                // `<json>` on a step reads the leaf as JSON (spec:
                // Grafting): the trait holds when it grafts as such
                if asserted_by_trait(name) && self.outer.children(node).is_empty() {
                    return self.graft_as(node, name) || self.outer.has_trait(node, name);
                }
                self.outer.has_trait(node, name)
                    || self.graft_at(node).is_some_and(|g| {
                        let grafts = self.grafts.borrow();
                        let a = grafts[g].inner.adapter();
                        a.has_trait(a.root(), name)
                    })
            }
        }
    }

    /// An outer leaf that holds a text which the notation `name`
    /// was asked to read and does not (spec: Grafting): the trait
    /// test above read it and no graft came of it. A leaf that is
    /// read in another notation is left out, as a null and a leaf
    /// with no text are; a notation that has no reader to refuse a
    /// text (`markdown`, `html`, `text` read whatever is written)
    /// never answers.
    fn not_in_notation(&self, node: NodeId, name: &str) -> Option<String> {
        if self.split(node).is_some() || !asserted_by_trait(name) || !refusing_notation(name) {
            return None;
        }
        if !self.outer.children(node).is_empty() || self.graft_as(node, name) {
            return None;
        }
        // probed under the request and nothing grafted: what was
        // read, the same way the probe reads it
        if !matches!(self.probed.borrow().get(&node), Some(None)) {
            return None;
        }
        self.leaf_text(node)
    }

    /// A leaf grafts where it lies under a notation's plain name, or
    /// under what it declares where none is named, and the thread
    /// stays on it; any other operand (a reading, a property
    /// reading) reads the leaf's text as a text topic's is read, a
    /// free root. A node inside a graft, or one with children, has
    /// only its value to read, which the command takes.
    fn graft_node(
        &self,
        node: NodeId,
        notation: Option<&str>,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        if self.split(node).is_some() || !self.outer.children(node).is_empty() {
            return None;
        }
        let named = match notation.map(str::trim) {
            Some(op) if is_notation(op) && !DATA_GRAFTS.contains(&op) => {
                Some(canonical_notation(op))
            }
            Some(_) => None,
            None => self
                .outer
                .declared_notation(node)
                .map(|n| canonical_notation(&n))
                .or_else(|| self.default_notation.clone())
                .or_else(|| self.outer.name(node).and_then(|n| notation_of_name(&n))),
        };
        if let Some(n) = named {
            if self.graft_as(node, &n) {
                return Some(Ok(node));
            }
            if let Some(text) = self.not_in_notation(node, &n) {
                return Some(Err(GraftRefusal::NotWritten {
                    notation: notation.map_or(n, |op| op.trim().to_string()),
                    text,
                }));
            }
        }
        let text = self.leaf_text(node)?;
        Some(ComposeAdapter::graft_text(self, &text, notation))
    }

    /// A text property a step names under a notation: its document,
    /// a free root, kept by node, property and notation.
    fn graft_property(
        &self,
        node: NodeId,
        name: &str,
        notation: &str,
    ) -> Option<Result<NodeId, GraftRefusal>> {
        if !asserted_by_trait(notation) {
            return None;
        }
        let key = (node, name.to_string(), canonical_notation(notation));
        if let Some(&root) = self.property_grafts.borrow().get(&key) {
            return Some(Ok(root));
        }
        let Value::Str(text) = self.property(node, name)? else {
            return None;
        };
        let root = ComposeAdapter::graft_text(self, &text, Some(notation));
        if let Ok(root) = root {
            if let Some((g, _)) = self.split(root) {
                self.property_origin
                    .borrow_mut()
                    .insert(g, (node, name.to_string()));
            }
            self.property_grafts.borrow_mut().insert(key, root);
        }
        Some(root)
    }

    fn ref_property(&self, node: NodeId) -> Option<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().ref_property(inner),
            None => self.outer.ref_property(node),
        }
    }

    /// A graft's external references (a text-level ref leaving
    /// its document) come through; an outer leaf's own do too.
    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        hint: Option<&str>,
    ) -> Option<quarb::ExternalRef> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .external_ref(inner, property, hint),
            None => self.outer.external_ref(node, property, hint),
        }
    }

    fn ref_label(&self, node: NodeId, property: &str) -> Option<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .ref_label(inner, property),
            None => self.outer.ref_label(node, property),
        }
    }

    /// A fragment lands inside the document: on an outer leaf
    /// that holds a graft, inside that graft.
    fn resolve_fragment(&self, node: NodeId, fragment: &str) -> Option<NodeId> {
        match self.split(node) {
            Some((g, inner)) => {
                let t = self.grafts.borrow()[g]
                    .inner
                    .adapter()
                    .resolve_fragment(inner, fragment)?;
                Some(self.wrap(g, t))
            }
            None => match self.graft_at(node) {
                Some(g) => {
                    let t = {
                        let grafts = self.grafts.borrow();
                        let a = grafts[g].inner.adapter();
                        a.resolve_fragment(a.root(), fragment)?
                    };
                    Some(self.wrap(g, t))
                }
                None => self.outer.resolve_fragment(node, fragment),
            },
        }
    }

    /// The leaf serving a URL, from the declared document URLs;
    /// else whatever the outer answers.
    fn document_by_ref(&self, id: &str) -> Option<NodeId> {
        if let Some(leaf) = self.leaf_by_url(id) {
            // The graft is parsed here so a fragment can land.
            let _ = self.graft_at(leaf);
            return Some(leaf);
        }
        self.outer.document_by_ref(id)
    }

    /// A reverse index answers on one side of the boundary only:
    /// inside a graft, the graft's own; on the outer tree, the
    /// outer's declared references (a catalog key, a model `ref`),
    /// which no graft can hold a referrer for.
    fn reverse_resolve(
        &self,
        node: NodeId,
        property: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Vec<NodeId>> {
        match self.split(node) {
            Some((g, inner)) => {
                let v = self.grafts.borrow()[g]
                    .inner
                    .adapter()
                    .reverse_resolve(inner, property, hint)?;
                Some(v.into_iter().map(|t| self.wrap(g, t)).collect())
            }
            None => self.outer.reverse_resolve(node, property, hint),
        }
    }

    /// Inside a graft the graft's index answers; on the outer tree
    /// a name may also live inside grafts, so the walk stays.
    fn descendants_named(&self, node: NodeId, name: &str) -> Option<Vec<(NodeId, usize)>> {
        let (g, inner) = self.split(node)?;
        let v = self.grafts.borrow()[g]
            .inner
            .adapter()
            .descendants_named(inner, name)?;
        Some(v.into_iter().map(|(t, d)| (self.wrap(g, t), d)).collect())
    }

    fn descendants_where(
        &self,
        node: NodeId,
        name: &str,
        property: &str,
        value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        let (g, inner) = self.split(node)?;
        let v = self.grafts.borrow()[g]
            .inner
            .adapter()
            .descendants_where(inner, name, property, value)?;
        Some(v.into_iter().map(|(t, d)| (self.wrap(g, t), d)).collect())
    }

    fn select(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        match self.split(from) {
            // Inside a graft: its adapter's own answer, wrapped.
            Some((g, inner)) => {
                let sel = self.grafts.borrow()[g]
                    .inner
                    .adapter()
                    .select(inner, plan)?;
                Some(quarb::Selection {
                    nodes: sel
                        .nodes
                        .into_iter()
                        .map(|(t, d)| (self.wrap(g, t), d))
                        .collect(),
                    applied: sel.applied,
                })
            }
            // Outside: the outer adapter's descendants may cross
            // into grafts, which the walk handles; a child step is
            // this adapter's own `children_named`.
            // A prefix the plan asks for (`@| [..n]` right after the
            // step, ruling 2026-11-05) is the outer source's to cut
            // where it lists its rows lazily; its nodes are its own.
            None => match plan.axis {
                quarb::PlanAxis::Child => plan
                    .limit
                    .and_then(|_| self.outer.select(from, plan))
                    .or_else(|| quarb::adapter::select_by_hooks(self, from, plan)),
                quarb::PlanAxis::Descendant => {
                    plan.limit.and_then(|_| self.outer.select(from, plan))
                }
            },
        }
    }

    fn index_lookup(&self, scope: &str, property: &str, value: &Value) -> Option<Vec<NodeId>> {
        self.outer.index_lookup(scope, property, value)
    }

    fn select_plan(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<Vec<bool>> {
        self.outer.select_plan(scope, plan)
    }

    /// The outer source prices its own tree. Where this layer grafts
    /// by kind, a leaf beneath the scope may be a document it has not
    /// read, so a step that reaches into leaves (a descendant step
    /// anywhere, a child step from a leaf) keeps the outer's lower
    /// bound and loses its upper one: a strict budget refuses it as
    /// unbounded, a lenient one lets the walk price it. A layer that
    /// grafts on demand only reads no leaf the query does not name,
    /// so the outer's estimate stands.
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let e = self.outer.estimate(scope, plan)?;
        if self.on_demand_only {
            return Some(e);
        }
        let reaches_leaves = match plan.axis {
            quarb::PlanAxis::Descendant => true,
            quarb::PlanAxis::Child => self.scope_is_leaf(scope),
        };
        if !reaches_leaves {
            return Some(e);
        }
        Some(quarb::Estimate {
            nodes: (e.nodes.0, u64::MAX),
            confidence: quarb::Confidence::Bound,
            ..e
        })
    }

    fn has_node(&self, node: NodeId) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().has_node(inner),
            None => self.outer.has_node(node),
        }
    }

    fn unit_scale(&self, expr: &str) -> Option<(f64, String)> {
        self.outer.unit_scale(expr)
    }

    // The hooks that are the outer source's alone, forwarded as they
    // are: a document's unit names (a kaiv document's `.faiv`
    // imports), its metadata catalogue, the graph it declares and the
    // measures it stores, what it withholds. Every source carries
    // this layer now (grafting on demand), so a hook this layer does
    // not forward is a hook no source answers.
    fn unit_names(&self) -> Vec<String> {
        self.outer.unit_names()
    }

    fn metadata_catalogue(&self) -> &'static [&'static str] {
        self.outer.metadata_catalogue()
    }

    fn graph_bound(&self) -> usize {
        self.outer.graph_bound()
    }

    fn graph_declarations(&self) -> Vec<quarb::GraphDeclaration> {
        self.outer.graph_declarations()
    }

    fn graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
    ) -> Option<Vec<Value>> {
        if nodes.iter().any(|&n| self.split(n).is_some()) {
            return None;
        }
        self.outer.graph_measure(scope, step, measure, nodes)
    }

    fn store_graph_measure(
        &self,
        scope: &str,
        step: &str,
        measure: &str,
        nodes: &[NodeId],
        values: &[Value],
    ) {
        if nodes.iter().all(|&n| self.split(n).is_none()) {
            self.outer
                .store_graph_measure(scope, step, measure, nodes, values);
        }
    }

    fn acyclic_link(&self, node: NodeId, label: &str) -> Option<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .acyclic_link(inner, label),
            None => self.outer.acyclic_link(node, label),
        }
    }

    fn nodes_withheld(&self) -> bool {
        self.outer.nodes_withheld()
    }

    fn withheld_properties(&self) -> Vec<String> {
        self.outer.withheld_properties()
    }

    fn property_withheld(&self, node: NodeId, name: &str) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .property_withheld(inner, name),
            None => self.outer.property_withheld(node, name),
        }
    }

    fn declared_notation(&self, node: NodeId) -> Option<String> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .declared_notation(inner),
            None => self.outer.declared_notation(node),
        }
    }

    fn link_property_names(&self, source: NodeId, label: &str, target: NodeId) -> Vec<String> {
        match (self.split(source), self.split(target)) {
            (None, None) => self.outer.link_property_names(source, label, target),
            (Some((g, s)), Some((h, t))) if g == h => self.grafts.borrow()[g]
                .inner
                .adapter()
                .link_property_names(s, label, t),
            _ => Vec::new(),
        }
    }

    fn edge_weights(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        row: Option<NodeId>,
        forward: bool,
    ) -> Vec<Value> {
        match (self.split(source), self.split(target)) {
            (None, None) => self.outer.edge_weights(source, label, target, row, forward),
            (Some((g, s)), Some((h, t))) if g == h => {
                let row = row.and_then(|r| match self.split(r) {
                    Some((k, inner)) if k == g => Some(inner),
                    _ => None,
                });
                self.grafts.borrow()[g]
                    .inner
                    .adapter()
                    .edge_weights(s, label, t, row, forward)
            }
            _ => Vec::new(),
        }
    }

    fn prefetch_properties(&self, nodes: &[NodeId], names: &[&str]) {
        let outer: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|&n| self.split(n).is_none())
            .collect();
        if !outer.is_empty() {
            self.outer.prefetch_properties(&outer, names);
        }
    }

    fn count(&self, from: NodeId, plan: &quarb::StepPlan<'_>) -> Option<usize> {
        match self.split(from) {
            Some(_) => None,
            None => self.outer.count(from, plan),
        }
    }

    fn row_columns(&self, node: NodeId) -> Option<Vec<String>> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g].inner.adapter().row_columns(inner),
            None => self.outer.row_columns(node),
        }
    }

    /// A grafted document's surface, its container named from the
    /// leaf it is grafted on.
    fn surface(&self, node: NodeId) -> Option<quarb::Surface> {
        match self.split(node) {
            Some((g, inner)) => {
                let (surface, outer) = {
                    let grafts = self.grafts.borrow();
                    (grafts[g].inner.adapter().surface(inner)?, grafts[g].outer)
                };
                Some(surface.under(&quarb::name_path(self, outer)))
            }
            None => self.outer.surface(node),
        }
    }

    fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .judged_by_the_run(inner, name),
            // The graft root IS the outer leaf (see `property_names`):
            // a key the grafted document's root lacks is judged as
            // the document judges it, whatever the leaf's own source
            // says of its cells. (A misspelled key was told one level
            // down inside a JSON cell and was silent at the cell
            // itself: `/orders/1/payload::citty` answered null with
            // no word. The articles' review of 2026-11-26, A24.)
            None => match self.graft_at(node) {
                Some(g) => {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    a.judged_by_the_run(a.root(), name)
                }
                None => self.outer.judged_by_the_run(node, name),
            },
        }
    }

    /// The outer source's mounts: the composing layer grafts below
    /// leaves and leaves the root as it is.
    fn mount_names(&self) -> Option<Vec<String>> {
        self.outer.mount_names()
    }

    /// As the adapter that owns the node's children says. A node of a
    /// grafted document answers as the document does. The leaf a
    /// graft stands at has the document's root's children, so it
    /// answers as that root does, by the root's own traits where the
    /// document says nothing: the leaf wears the file's traits beside
    /// them, and read by those the members of a JSON object in a file
    /// of a directory stood as the elements of a document, in the
    /// order they were written. Every other node is the outer
    /// source's.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .children_stand(inner),
            None => match self.graft_at(node) {
                Some(g) => {
                    let grafts = self.grafts.borrow();
                    let a = grafts[g].inner.adapter();
                    let root = a.root();
                    Some(a.children_stand(root).unwrap_or_else(|| {
                        quarb::adapter::ChildrenStand::of_traits(&a.traits(root))
                    }))
                }
                None => self.outer.children_stand(node),
            },
        }
    }

    /// The children the source that owns the node declares for it: a
    /// grafted document's own answer for its nodes, the outer
    /// source's for the rest (a database's tables under the layer
    /// that grafts its cells). A leaf that holds a grafted document
    /// stands for the document's root, as its children do.
    fn declared_children(&self, node: NodeId) -> Option<quarb::adapter::DeclaredChildren> {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .declared_children(inner),
            None => self.outer.declared_children(node).or_else(|| {
                let g = self.graft_at(node)?;
                let grafts = self.grafts.borrow();
                let a = grafts[g].inner.adapter();
                a.declared_children(a.root())
            }),
        }
    }

    fn intrinsic(&self, node: NodeId) -> NodeId {
        match self.split(node) {
            Some((g, inner)) => {
                let i = self.grafts.borrow()[g].inner.adapter().intrinsic(inner);
                self.intern(g, i)
            }
            None => self.outer.intrinsic(node),
        }
    }

    fn row_text(&self, node: NodeId, f: &mut dyn FnMut(&[&str])) -> bool {
        match self.split(node) {
            Some(_) => false,
            None => self.outer.row_text(node, f),
        }
    }

    /// The outer source's own hint for its nodes; a leaf that may
    /// still graft (the layer probes leaves) may hold a document
    /// below, so the hint stands open there.
    fn may_hold_below(&self, node: NodeId, name: Option<&str>, traits: &[&str]) -> bool {
        match self.split(node) {
            Some((g, inner)) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .may_hold_below(inner, name, traits),
            None => {
                // (a leaf grafted on demand holds its document)
                self.outer.may_hold_below(node, name, traits)
                    || (!self.on_demand_only && self.outer.children(node).is_empty())
                    || matches!(self.probed.borrow().get(&node), Some(Some(_)))
            }
        }
    }

    fn quantifier_bound(&self) -> usize {
        self.outer.quantifier_bound()
    }

    fn frontier_bound(&self) -> usize {
        self.outer.frontier_bound()
    }

    fn whole_listings(&self) {
        self.outer.whole_listings()
    }

    /// The outer source looks again; a grafted document was read
    /// off a leaf and stays that leaf's.
    fn refresh(&self) {
        self.outer.refresh();
        self.outer_ordinals.clear();
        self.graft_ordinals.borrow_mut().clear();
    }

    fn prefetch_links(&self, nodes: &[NodeId], dir: quarb::LinkDir) {
        let outer: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| self.split(*n).is_none())
            .collect();
        if !outer.is_empty() {
            self.outer.prefetch_links(&outer, dir);
        }
    }

    // A step that names what it follows reads that reference alone
    // in the outer source; a grafted document's links are in memory.
    fn prefetch_links_by(&self, nodes: &[NodeId], dir: quarb::LinkDir, by: quarb::LinkBy<'_>) {
        let outer: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| self.split(*n).is_none())
            .collect();
        if !outer.is_empty() {
            self.outer.prefetch_links_by(&outer, dir, by);
        }
    }

    fn link_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.split(node) {
            Some(_) => self.link_rows(node),
            None => self.outer.link_rows_by(node, label),
        }
    }

    fn backlink_rows_by(&self, node: NodeId, label: &str) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.split(node) {
            Some(_) => self.backlink_rows(node),
            None => self.outer.backlink_rows_by(node, label),
        }
    }

    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        match self.split(node) {
            Some((g, inner)) => {
                let ls: Vec<(String, NodeId)> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().links(inner)
                };
                ls.into_iter().map(|(l, n)| (l, self.wrap(g, n))).collect()
            }
            None => self.outer.links(node),
        }
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        match self.split(node) {
            Some((g, inner)) => {
                let ls: Vec<(String, NodeId)> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().backlinks(inner)
                };
                ls.into_iter().map(|(l, n)| (l, self.wrap(g, n))).collect()
            }
            None => self.outer.backlinks(node),
        }
    }

    fn link_consumed(&self, source: NodeId, label: &str) -> bool {
        match self.split(source) {
            Some((g, inner)) => {
                let grafts = self.grafts.borrow();
                grafts[g].inner.adapter().link_consumed(inner, label)
            }
            None => self.outer.link_consumed(source, label),
        }
    }

    // The row-bearing forms and the edges `edges` collects, each
    // node and row wrapped: the trait defaults would read `links`
    // and lose the row and the grafted level's own edge rule.
    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.split(node) {
            Some((g, inner)) => {
                let rows: Vec<(String, NodeId, Option<NodeId>)> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().link_rows(inner)
                };
                rows.into_iter()
                    .map(|(l, t, row)| (l, self.wrap(g, t), row.map(|r| self.wrap(g, r))))
                    .collect()
            }
            None => self.outer.link_rows(node),
        }
    }

    fn edge_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.split(node) {
            Some((g, inner)) => {
                let rows: Vec<(String, NodeId, Option<NodeId>)> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().edge_rows(inner)
                };
                rows.into_iter()
                    .map(|(l, t, row)| (l, self.wrap(g, t), row.map(|r| self.wrap(g, r))))
                    .collect()
            }
            None => self.outer.edge_rows(node),
        }
    }

    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        match self.split(node) {
            Some((g, inner)) => {
                let rows: Vec<(String, NodeId, Option<NodeId>)> = {
                    let grafts = self.grafts.borrow();
                    grafts[g].inner.adapter().backlink_rows(inner)
                };
                rows.into_iter()
                    .map(|(l, s, row)| (l, self.wrap(g, s), row.map(|r| self.wrap(g, r))))
                    .collect()
            }
            None => self.outer.backlink_rows(node),
        }
    }

    // A grafted level that cannot walk its links back says so for
    // its own nodes, the outer source for the rest.
    fn backlinks_unsupported(&self, node: NodeId, label: Option<&str>) -> bool {
        match self.split(node) {
            Some((g, inner)) => {
                let grafts = self.grafts.borrow();
                grafts[g]
                    .inner
                    .adapter()
                    .backlinks_unsupported(inner, label)
            }
            None => self.outer.backlinks_unsupported(node, label),
        }
    }

    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        // An edge lives on one side of the graft boundary: both
        // endpoints are inner (same graft) or both outer.
        match (self.split(source), self.split(target)) {
            (Some((g, src)), Some((gt, tgt))) if g == gt => self.grafts.borrow()[g]
                .inner
                .adapter()
                .link_property(src, label, tgt, name),
            (None, None) => self.outer.link_property(source, label, target, name),
            _ => None,
        }
    }

    /// Two positions of one text stand on one side of the graft
    /// boundary, in one graft (`text:span`).
    fn prose_between(
        &self,
        start: NodeId,
        start_at: Option<i64>,
        end: Option<NodeId>,
        end_at: Option<i64>,
    ) -> Option<String> {
        match (self.split(start), end.map(|end| self.split(end))) {
            (Some((g, from)), None) => self.grafts.borrow()[g]
                .inner
                .adapter()
                .prose_between(from, start_at, None, end_at),
            (Some((g, from)), Some(Some((h, to)))) if g == h => self.grafts.borrow()[g]
                .inner
                .adapter()
                .prose_between(from, start_at, Some(to), end_at),
            (None, None) | (None, Some(None)) => {
                self.outer.prose_between(start, start_at, end, end_at)
            }
            _ => None,
        }
    }
}
