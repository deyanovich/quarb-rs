//! The koine adapter for the Quarb text level: `koine:doc.atk` —
//! the reader's model from an atrep document, lowered through the
//! resolved sim-name vocabulary of its dialektos (the koine hub
//! design row in lang/TODO.md).
//!
//! An atrep document — parsed by the atrep crate, settled by
//! `kanonizo::tasso` — lowers into the shared `quarb-text` block
//! vocabulary, so `//section[::lemma ...]`, `//footnote`, and
//! `//index-mark` read identically over a `.atk` file and every
//! other text-level mount. Foreign formats arrive through
//! **atrep's endomorphosis importers** (`atrep::endo`): Markdown,
//! HTML, reStructuredText, Org, and djot import into their mirror
//! dialects (`at-markdown`, `at-html`, …) and lower here through
//! those dialects' resolved sim names — the semantic mapping
//! stays in atrep, this crate stays one vocabulary reader. The
//! per-format `text:` adapters remain the sibling route (the
//! multi-view); the dialect-faithful reading (`quarb-atrep`, sims
//! by their own names) remains the plain mount.
//!
//! The mapping keys on **resolved sim names** — the dialektos
//! vocabulary, cited from the atrep std dialects (koine,
//! at-prosa, at-poesia, at-drama) — never on raw symbols:
//!
//! - **Headings** come in both shapes. The enclosing
//!   para-simmeres (`title`, `part`, `chapter`, `section`, …)
//!   become flat [`Block::Heading`]s whose level is their
//!   heading-nesting depth, so the shared derivation rebuilds
//!   exactly the source nesting. The flat dialects' `heading-1`
//!   … `heading-6` endos carry their level in the name, and the
//!   derivation builds the outline the usual way. Flat sibling
//!   list items (at-markdown has no list containers) wrap into
//!   runs.
//! - **The apparatus** maps family to family: `footnote` →
//!   footnote, `endnote` → endnote, `aside` → aside; a deixis
//!   becomes the callout, the body block the note body.
//!   `chapter-endnote` reads as the endnote family in this
//!   version (the placement doctrine; a fourth model family is
//!   the recorded alternative). `manuscript-note` — critical
//!   apparatus, "not part of the Text itself" — is out of the
//!   reader's model by design.
//! - **Index marks**: the `index` endo yields an `index-mark`
//!   carrying the full entry path as `::term` (`>` sub-entries
//!   kept as written) while its displayed segment — the last —
//!   stays in the prose; `index-hidden` yields the mark alone.
//! - **Lists** (`unordered-list`/`ordered-list` and their items,
//!   `definition-list`/`definition-item` with the item lemma)
//!   and **blockquote**/`epigraph` (hypograph as attribution)
//!   map onto their text-level counterparts; `quotation` and the
//!   emphasis endos flatten into prose.
//! - **References** (`ref`, `heading-ref`, `page-ref`,
//!   `line-ref`, `cite`) keep their key as written in the prose
//!   — the reader sees a mark there (the LaTeX adapter's
//!   convention).
//! - **Verbatim** blocks keep their text as authored
//!   (`:::lang` from the first genos); an `englossis` reads as
//!   verbatim in its embedded dialect's name; verse stichoi
//!   lower as `poetry`/`stanza`/`line`, the line's taxis the
//!   citation coordinate.
//! - **Tables** (litogramma's stichoi table: pipe cells, a
//!   dash-run separating the header row) lower through the
//!   shared [`Block::Table`] rule.
//! - Unknown para-simmeres are transparent — their lemma opens
//!   as a paragraph, their children flow — so semantic
//!   containers (`theorema`, drama structure, …) degrade to
//!   readable prose instead of vanishing. `toc`,
//!   `section-break`, media, axiomata, and anaphors are out of
//!   the linear text.

use std::path::Path;

use atrep::dendron::{Block as ABlock, Inline, Strophe, Taxis};
use atrep::dialektos::{self, Dialektos};
use atrep::{Checked, kanonizo};
use quarb_text::{Block, Cell, Container, NoteFamily, Part, TextModel};

/// An error mounting a document at the koine reading.
#[derive(Debug, thiserror::Error)]
pub enum KoineError {
    #[error(transparent)]
    Atrep(#[from] atrep::Error),
    #[error("input is an atrep dialektos definition, not a document")]
    NotADocument,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error(
        "unknown koine format {0:?} — known: md, html, rst, org, djot, tei, docbook, jats, usx, osis, atd"
    )]
    UnknownFormat(String),
}

/// What a mount asks of the milestones its source declares, under
/// any of the readings (the user's rulings of 2026-11-27).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Citing {
    /// `?scheme=`: the scheme a scripture's chapter and verse markers
    /// become milestones under (at-usfm's; `web`, and the values
    /// `jhn.3.16`), and the scheme `::milestone` reads where a
    /// document holds several.
    pub scheme: Option<String>,
    /// `?milestones=inline` ("Let's add a ?milestones=inline mount
    /// option that simply inserts them into the plain text as
    /// "[jhn.3.16]" - that way users can use simple pattern matching
    /// to find them"): each milestone of the scheme `::milestone`
    /// reads is written into the prose at its place, as its value in
    /// square brackets. The text is prose then: tokenized, counted.
    pub inline: bool,
}

thread_local! {
    static CITING: std::cell::RefCell<Citing> = std::cell::RefCell::new(Citing::default());
}

/// Run `f`, a read of this crate's, under what the mount asks of the
/// milestones: every entry point of the crate reads it, whatever the
/// reading. The opener sets it around the read of one source; what
/// stood before stands again after.
pub fn with_citing<R>(citing: Citing, f: impl FnOnce() -> R) -> R {
    struct Restore(Citing);
    impl Drop for Restore {
        fn drop(&mut self) {
            CITING.with(|c| *c.borrow_mut() = std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(CITING.with(|c| std::mem::replace(&mut *c.borrow_mut(), citing)));
    f()
}

fn citing() -> Citing {
    CITING.with(|c| c.borrow().clone())
}

/// [`with_citing`] under a scheme the caller names itself (the
/// literary entry points' `scheme` argument), the rest as it stands.
fn under_scheme<R>(scheme: Option<&str>, f: impl FnOnce() -> R) -> R {
    match scheme {
        Some(s) => with_citing(
            Citing {
                scheme: Some(s.to_string()),
                ..citing()
            },
            f,
        ),
        None => f(),
    }
}

/// The scheme a scripture's milestones bear where the mount names
/// none: the convention its values are written in, USFM's book codes
/// with the source's own numbers (`jhn.3.16`), whichever of the three
/// formats the source is.
const SCRIPTURE: &str = "usfm";

/// A scripture's chapter and verse markers are milestones with
/// full-path values (`jhn.3.16`), under the scheme the mount names
/// (`?scheme=web`) and, where it names none, under `usfm` (the
/// user's rulings of 2026-11-27: to lang's "should a scripture's
/// chapter and verse markers be milestones with NO option", "Agreed
/// with all three recommendations"; then of the name, which was
/// `milestone`: "I don't think "jhn.3.16" is a universal milestone
/// format (certainly not in the Orthodox world, not sure about
/// Catholic), so it must have some kind of scheme name", and to
/// lang's "I recommend `usfm`", "Agreed with all three
/// recommendations").
/// They were milestones only under `?scheme=`: a bare mount of a
/// gospel held none, and `?milestones=inline` alone wrote nothing.
/// A scripture is a document of atrep's scripture dialect: what its
/// USFM, USX and OSIS importers write. Under a scheme the mount
/// names the rewrite is asked of every document, as it was. Before
/// the document is settled.
fn apply_scheme(doc: &mut atrep::Document) {
    match citing().scheme {
        Some(scheme) => atrep::endo::usfm_apply_scheme(doc, &scheme),
        None if doc.dialect_id == "at-usfm" => atrep::endo::usfm_apply_scheme(doc, SCRIPTURE),
        None => {}
    }
}

/// Mount a document file (`.atd` source or `.atk` kanon) at the
/// text level. `kanonizo::tasso` settles taxis and autonyms first,
/// so note onyms are always present.
pub fn parse_file(path: &Path) -> Result<TextModel, KoineError> {
    match atrep::check_any(path)? {
        Checked::Dialektos(_) => Err(KoineError::NotADocument),
        Checked::Document(mut doc) => {
            let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let dial = dialektos::resolve(&base, &doc.dialect_id)?;
            apply_scheme(&mut doc);
            kanonizo::tasso(&mut doc, &dial, &base)?;
            let head = head_meta(&doc, &dial);
            let mut model = finish_model(blocks(&doc, &dial));
            model.set_head_meta(head);
            Ok(model)
        }
    }
}

/// Mount document text; `dir` anchors dialektos resolution (the
/// std dialektoi resolve regardless).
pub fn parse_str(source: &str, dir: &Path) -> Result<TextModel, KoineError> {
    match atrep::check_source(source, &dir.join("<memory>.atd"))? {
        Checked::Dialektos(_) => Err(KoineError::NotADocument),
        Checked::Document(mut doc) => {
            let dial = dialektos::resolve(dir, &doc.dialect_id)?;
            apply_scheme(&mut doc);
            kanonizo::tasso(&mut doc, &dial, dir)?;
            let head = head_meta(&doc, &dial);
            let mut model = finish_model(blocks(&doc, &dial));
            model.set_head_meta(head);
            Ok(model)
        }
    }
}

/// Import Markdown through atrep's endomorphosis (`at-markdown`)
/// and lower it — `koine:notes.md`.
///
/// A YAML header at the top is what the document declares about
/// itself, as on the text level (`quarb-text-markdown`): it comes
/// off before the import, which would read it as a rule and a
/// heading, and lands on the document node.
pub fn parse_markdown(text: &str) -> Result<TextModel, KoineError> {
    let Some((entries, body)) = quarb_yaml::front_matter(text) else {
        return import(atrep::endo::markdown_to_document(text)?);
    };
    let mut model = import(atrep::endo::markdown_to_document(body)?)?;
    let mut head = quarb_text::HeadMeta::from_header(entries);
    // what the import declared stands where the header is silent
    let was = model.head_meta().clone();
    head.declared = was.declared;
    head.title = head.title.or(was.title);
    head.description = head.description.or(was.description);
    head.author = head.author.or(was.author);
    head.category = head.category.or(was.category);
    head.published = head.published.or(was.published);
    head.modified = head.modified.or(was.modified);
    for t in &was.tags {
        head.tag(t);
    }
    model.set_head_meta(head);
    Ok(model)
}

/// Import HTML through atrep's endomorphosis (`at-html`) and
/// lower it — `koine:page.html`.
pub fn parse_html(text: &str) -> Result<TextModel, KoineError> {
    import(atrep::endo::html_to_document(text)?)
}

/// Import reStructuredText through atrep's endomorphosis
/// (`at-rst`) and lower it — `koine:doc.rst`.
pub fn parse_rst(text: &str) -> Result<TextModel, KoineError> {
    import(atrep::endo::rst_to_document(text)?)
}

/// Import Org through atrep's endomorphosis (`at-org`) and lower
/// it — `koine:notes.org`.
pub fn parse_org(text: &str) -> Result<TextModel, KoineError> {
    import(atrep::endo::org_to_document(text)?)
}

/// Import djot through atrep's endomorphosis (`at-djot`) and
/// lower it — `koine:doc.dj`.
pub fn parse_djot(text: &str) -> Result<TextModel, KoineError> {
    import(atrep::endo::djot_to_document(text)?)
}

/// Import one of the XML vocabularies by its declared identity —
/// `kind` as detected by [`detect_xml_kind`] or forced by
/// `?format=`: `"tei"`, `"docbook"`, `"jats"`, `"usx"`, `"osis"`,
/// `"fb2"`.
pub fn parse_xml_as(text: &str, kind: &str) -> Result<TextModel, KoineError> {
    let doc = match kind {
        "usfm" => atrep::endo::usfm_to_document(text)?,
        // (under a scheme a TEI verse text gets its line milestones,
        // as the literary reading's does)
        "tei" => match citing().scheme {
            Some(scheme) => atrep::endo::tei_to_document_lines(text, Some(&scheme))?,
            None => atrep::endo::tei_to_document(text)?,
        },
        // FictionBook 2: titled sections, epigraphs and citations as
        // quotation blocks, poems as strophes, notes as footnotes;
        // the description's title and author as declared identity.
        "fb2" => atrep::fb2::fb2_to_document(text)?,
        "docbook" => atrep::endo::docbook_to_document(text)?,
        "jats" => atrep::endo::jats_to_document(text)?,
        "usx" => atrep::endo::usx_to_document(text)?,
        "osis" => atrep::endo::osis_to_document(text)?,
        "rnc" => atrep::epimerismos::rnc_to_document(text)?,
        "opencorpora" => atrep::epimerismos::opencorpora_to_document(text)?,
        "proiel" => atrep::epimerismos::proiel_to_document(text)?,
        other => return Err(KoineError::UnknownFormat(other.to_string())),
    };
    import_from(doc, false, has_header(kind))
}

/// The XML vocabularies that keep what the document declares in a
/// header element of its own, apart from the body: TEI's
/// `teiHeader`, FictionBook's `description`, DocBook's root `info`,
/// JATS's `front`. The importer hoists that header to the top of
/// the document as title, author and abstract lines; here they are
/// the document's `::head` and no part of its text (ruling
/// 2026-11-14). A native `.atd` / `.atk` writes those lines in its
/// own text and keeps them.
fn has_header(kind: &str) -> bool {
    matches!(kind, "tei" | "fb2" | "docbook" | "jats")
}

/// Which XML vocabulary a document declares itself to be — from
/// its root default namespace, its DOCTYPE public identifier, or
/// an unambiguous root element name, in that order. Declarations
/// only: a bare `<article>` with neither namespace nor doctype is
/// genuinely ambiguous (JATS vs DocBook 4) and returns `None` —
/// the `?format=` override is the escape hatch, never a guess.
pub fn detect_xml_kind(text: &str) -> Option<&'static str> {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    let mut reader = Reader::from_str(text);
    // Decode through the reader: `unescape_value` disappears once
    // any crate in the build turns on quick-xml's `encoding`
    // feature (calamine 0.27 does), the decoder form reads either way.
    let decoder = reader.decoder();
    let mut buf = Vec::new();
    let mut doctype: Option<String> = None;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::DocType(d)) => {
                doctype = Some(String::from_utf8_lossy(d.as_ref()).to_string());
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let xmlns = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == b"xmlns")
                    .and_then(|a| {
                        a.decode_and_unescape_value(decoder)
                            .ok()
                            .map(|v| v.to_string())
                    });
                if let Some(ns) = xmlns.as_deref() {
                    match ns {
                        "http://www.tei-c.org/ns/1.0" => return Some("tei"),
                        "http://docbook.org/ns/docbook" => return Some("docbook"),
                        "http://www.bibletechnologies.net/2003/OSIS/namespace" => {
                            return Some("osis");
                        }
                        "http://www.gribuser.ru/xml/fictionbook/2.0" => return Some("fb2"),
                        _ => {}
                    }
                }
                if let Some(d) = doctype.as_deref() {
                    if d.contains("//NLM//") || d.contains("JATS") {
                        return Some("jats");
                    }
                    if d.contains("//OASIS//DTD DocBook") {
                        return Some("docbook");
                    }
                    if d.contains("//TEI") {
                        return Some("tei");
                    }
                }
                let name = e.name();
                let local = name.local_name();
                return match local.as_ref() {
                    b"TEI" | b"teiCorpus" => Some("tei"),
                    b"FictionBook" => Some("fb2"),
                    b"usx" => Some("usx"),
                    b"osis" => Some("osis"),
                    b"book" => Some("docbook"),
                    // The parsed corpora: OpenCorpora's
                    // `<annotation>`, PROIEL's `<proiel>`, and the
                    // Russian National Corpus's XHTML-shaped export,
                    // told from a web page by its `<ana` analyses.
                    b"annotation" => Some("opencorpora"),
                    b"proiel" => Some("proiel"),
                    b"html" if text.contains("<ana ") => Some("rnc"),
                    // <article> alone: JATS or DocBook 4 — refuse.
                    _ => None,
                };
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// Settle an imported mirror-dialect document and lower it: the
/// endomorphosis did the format work in atrep; this crate reads
/// the dialect vocabulary.
fn import(doc: atrep::Document) -> Result<TextModel, KoineError> {
    import_with(doc, false)
}

fn import_with(doc: atrep::Document, lit: bool) -> Result<TextModel, KoineError> {
    import_from(doc, lit, false)
}

/// [`import_with`]; with `header`, the hoisted header the importer
/// wrote at the top leaves the text once it is read into the head.
fn import_from(mut doc: atrep::Document, lit: bool, header: bool) -> Result<TextModel, KoineError> {
    let dial = dialektos::resolve(Path::new("."), &doc.dialect_id)?;
    apply_scheme(&mut doc);
    kanonizo::tasso(&mut doc, &dial, Path::new("."))?;
    let head = head_meta(&doc, &dial);
    if header {
        let mut hoisted = hoisted_header(&doc, &dial);
        // the colophon is what the header's publication statement
        // declares: the head's ([`head_meta`]), and no part of the
        // text. A native document's colophon is a block of its text
        // and stays there, as its title line does.
        hoisted.extend(colophons(&doc).iter().map(|(at, _)| *at));
        let mut at = 0;
        doc.blocks.retain(|_| {
            at += 1;
            !hoisted.contains(&(at - 1))
        });
    }
    let mut model = finish_model(blocks_with(&doc, &dial, lit));
    model.set_head_meta(head);
    Ok(model)
}

/// The blocks of the hoisted header, by index: the title, author,
/// editor, abstract and languages lines standing before the first
/// block of the text itself (an ordinary paragraph, a section, a
/// verse). (The editor's line was not among them: a TEI header's
/// `<editor role="translator">` stood in the text as its first
/// paragraph, tokens and all.)
fn hoisted_header(doc: &atrep::Document, dial: &Dialektos) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, block) in doc.blocks.iter().enumerate() {
        match block {
            ABlock::Paragraph(inlines) => match inlines.as_slice() {
                [Inline::Endo { symbol, .. }]
                    if matches!(
                        sim_name(dial, symbol).as_str(),
                        "title" | "author" | "editor" | "abstract" | "languages"
                    ) =>
                {
                    out.push(i)
                }
                _ => break,
            },
            ABlock::Para { symbol, .. } if sim_name(dial, symbol) == "abstract" => out.push(i),
            ABlock::Para { .. } | ABlock::Stichoi { .. } => break,
            _ => {}
        }
    }
    out
}

/// The colophons of a document: every embedded `kolophon` block
/// at its top level, by index, with its fields (atrep 0.3.11). An
/// importer writes one, as the document's last block, from the
/// publication statement of a TEI header (`publisher`, `pubPlace`,
/// `date`) or a DocBook `info`: the fields `officina`, `locus` and
/// `datum`, the bibliography's own campi. A field's name is
/// canonicalized through the dialektos, so a colophon authored
/// under any of its aliases lands on the same name; a name outside
/// the vocabulary stands as written.
fn colophons(doc: &atrep::Document) -> Vec<(usize, Vec<ColophonField>)> {
    let kolophon = dialektos::resolve(Path::new("."), "kolophon").ok();
    let canon = |term: &str| -> String {
        kolophon
            .as_ref()
            .and_then(|d| d.vocabularies.get("campi"))
            .map(|v| v.canonicalize(term).to_string())
            .unwrap_or_else(|| term.to_string())
    };
    let mut out = Vec::new();
    for (at, block) in doc.blocks.iter().enumerate() {
        let ABlock::MonadEnglossis {
            dialect, children, ..
        } = block
        else {
            continue;
        };
        if dialect != "kolophon" {
            continue;
        }
        let mut fields = Vec::new();
        for field in children {
            if let ABlock::Para {
                lemma, children, ..
            } = field
            {
                let name = canon(flat(lemma).trim());
                let value = children
                    .iter()
                    .map(block_text)
                    .collect::<Vec<_>>()
                    .join(" ");
                let chronos = children.iter().find_map(|child| match child {
                    ABlock::Paragraph(inlines) => inlines.iter().find_map(|i| match i {
                        Inline::Monosim { symbol, param, .. } if symbol == CHRONOS => {
                            Some(param.clone())
                        }
                        _ => None,
                    }),
                    _ => None,
                });
                if !name.is_empty() && !value.trim().is_empty() {
                    fields.push(ColophonField {
                        name,
                        value,
                        chronos,
                    });
                }
            }
        }
        out.push((at, fields));
    }
    out
}

/// The at-aphanes chronos: the normalized value of a date, unseen
/// beside its wording (`@?-(1776-02-17)17 February 1776`). atrep
/// 0.3.12 opens a colophon's `datum` with one where the source
/// gives the date a value (TEI's `when`, or `from` and `to` as an
/// interval, `2015/2022`).
const CHRONOS: &str = "?-";

/// One field of a colophon: its canonical name, its text as the
/// document words it, and the chronos of a date that carries one.
struct ColophonField {
    name: String,
    value: String,
    chronos: Option<String>,
}

/// A colophon's fields as declarations of the head: each under its
/// own name in the record `::head` (`::head:officina`,
/// `::head:locus`, `::head:datum`), the text as the document words
/// it. The curated `::published` is the first `datum` that says
/// when: by its chronos where it carries one (an edition's "17
/// February 1776" with the value 1776-02-17), else by its text
/// ([`quarb_text::HeadMeta::published_of`]).
fn declare_colophon(head: &mut quarb_text::HeadMeta, colophons: &[(usize, Vec<ColophonField>)]) {
    for field in colophons.iter().flat_map(|(_, fields)| fields) {
        head.declare(&field.name, &field.value);
        if field.name == "datum" && head.published.is_none() {
            head.published = field
                .chronos
                .as_deref()
                .and_then(quarb_text::HeadMeta::published_of)
                .or_else(|| quarb_text::HeadMeta::published_of(&field.value));
        }
    }
}

/// The document's declared identity, as the html reading declares
/// its head: the hoisted header at the top (`=` title, `=:` author,
/// `="` abstract — a FictionBook's description, a TEI title
/// statement) is the record `::head` on the document node
/// (`::head:title`, `::head:author`, `::head:abstract`), and the
/// curated `::title`, `::author`, `::description`. In a native
/// document those lines are lines of its text and stay there; an
/// import from a vocabulary with a header element drops them from
/// the text ([`has_header`]).
fn head_meta(doc: &atrep::Document, dial: &Dialektos) -> quarb_text::HeadMeta {
    let mut head = quarb_text::HeadMeta::default();
    for block in &doc.blocks {
        let ABlock::Paragraph(inlines) = block else {
            // The abstract is a block of its own (`="`); any other
            // structural block ends the hoisted header.
            if let ABlock::Para {
                symbol, children, ..
            } = block
                && sim_name(dial, symbol) == "abstract"
            {
                let text = children
                    .iter()
                    .filter_map(|c| match c {
                        ABlock::Paragraph(i) => Some(flat(i)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                head.declare("abstract", &text);
                if head.description.is_none() && !text.trim().is_empty() {
                    head.description = Some(quarb_text::normalize_ws(&text));
                }
                continue;
            }
            if matches!(block, ABlock::Para { .. } | ABlock::Stichoi { .. }) {
                break;
            }
            continue;
        };
        let [
            Inline::Endo {
                symbol, content, ..
            },
        ] = inlines.as_slice()
        else {
            continue;
        };
        let text = flat(content);
        match sim_name(dial, symbol).as_str() {
            "title" => {
                head.declare("title", &text);
                if head.title.is_none() {
                    head.title = Some(quarb_text::normalize_ws(&text));
                }
            }
            "author" => {
                head.declare("author", &text);
                if head.author.is_none() {
                    head.author = Some(quarb_text::normalize_ws(&text));
                }
            }
            // (an editor or a translator the header names: declared,
            // `::head:editor`, and no author)
            "editor" => head.declare("editor", &text),
            "abstract" => {
                head.declare("abstract", &text);
                if head.description.is_none() {
                    head.description = Some(quarb_text::normalize_ws(&text));
                }
            }
            // The dictionary vocabulary: the languages line, the
            // index language first — `::head:languages`.
            "languages" => {
                for code in text.split(|c: char| c.is_whitespace() || c == ',') {
                    if !code.is_empty() {
                        head.declare("languages", code);
                    }
                }
            }
            _ => {}
        }
    }
    declare_colophon(&mut head, &colophons(doc));
    head
}

/// The dictionary vocabulary's inline sims (lexigramma's names)
/// and the node name each lowers to, with which genos-borne
/// property the node carries (`kind` or `lang`).
fn dict_inline(name: &str) -> Option<(&'static str, Option<&'static str>)> {
    Some(match name {
        "variant" => ("variant", Some("kind")),
        "pronunciation" => ("pronunciation", Some("kind")),
        "syllabification" => ("syllabification", None),
        "grammar" => ("grammar", None),
        "grammar-label" => ("grammar-label", None),
        "etymology" => ("etymology", None),
        "usage-label" => ("label", Some("kind")),
        "equivalent" => ("equivalent", Some("lang")),
        "citation" => ("citation", None),
        "inflection" => ("inflection", Some("kind")),
        "languages" => ("languages", None),
        _ => return None,
    })
}

/// A genos as the spec's kind value: usage labels by their
/// lexigramma genoses, variants and pronunciations by theirs.
fn dict_kind(kind: &str, genos: &str) -> Option<&'static str> {
    Some(match (kind, genos) {
        ("label", "reg") => "register",
        ("label", "dom") => "domain",
        ("label", "geo") => "geography",
        ("label", "time") => "period",
        ("label", "lang") => "language",
        ("variant", "spelling") => "spelling",
        ("variant", "dialect") => "dialect",
        ("variant", "inflection" | "inflected") => "inflected",
        ("pronunciation", "ipa") => "ipa",
        ("pronunciation", "respell") => "respell",
        _ => return None,
    })
}

/// The literary reading (`lit:`) of a document file: every inline
/// simmere kept as a node named by its sim, its genoses as
/// traits, the aphanes monosims as its properties.
pub fn parse_lit_file(path: &Path) -> Result<TextModel, KoineError> {
    parse_lit_file_with(path, None)
}

/// [`parse_lit_file`] under a citation scheme: the
/// at-usfm chapter and verse markers become milestones with
/// full-path values under `scheme` (`scheme:jhn.3.16`), and
/// `::cite` answers under it.
pub fn parse_lit_file_with(path: &Path, scheme: Option<&str>) -> Result<TextModel, KoineError> {
    under_scheme(scheme, || match atrep::check_any(path)? {
        Checked::Dialektos(_) => Err(KoineError::NotADocument),
        Checked::Document(mut doc) => {
            let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let dial = dialektos::resolve(&base, &doc.dialect_id)?;
            apply_scheme(&mut doc);
            kanonizo::tasso(&mut doc, &dial, &base)?;
            let head = head_meta(&doc, &dial);
            let mut model = finish_model(blocks_with(&doc, &dial, true));
            model.set_head_meta(head);
            Ok(model)
        }
    })
}

/// The literary reading of document text; `dir` anchors dialektos
/// resolution.
pub fn parse_lit_str(source: &str, dir: &Path) -> Result<TextModel, KoineError> {
    match atrep::check_source(source, &dir.join("<memory>.atd"))? {
        Checked::Dialektos(_) => Err(KoineError::NotADocument),
        Checked::Document(mut doc) => {
            let dial = dialektos::resolve(dir, &doc.dialect_id)?;
            apply_scheme(&mut doc);
            kanonizo::tasso(&mut doc, &dial, dir)?;
            let head = head_meta(&doc, &dial);
            let mut model = finish_model(blocks_with(&doc, &dial, true));
            model.set_head_meta(head);
            Ok(model)
        }
    }
}

/// The literary reading of one of the literary XML vocabularies —
/// `"tei"`, `"usx"`, `"osis"`, `"fb2"` — through atrep's importer,
/// which emits the aphanes monosims from the source's attributes.
pub fn parse_lit_xml_as(text: &str, kind: &str) -> Result<TextModel, KoineError> {
    parse_lit_xml_as_with(text, kind, None)
}

/// [`parse_lit_xml_as`] under a citation scheme —
/// also the route for USFM (`"usfm"`), whose chapter and verse
/// markers the scheme turns into milestones.
pub fn parse_lit_xml_as_with(
    text: &str,
    kind: &str,
    scheme: Option<&str>,
) -> Result<TextModel, KoineError> {
    under_scheme(scheme, || {
        let scheme = citing().scheme;
        let doc = match kind {
            "usfm" => atrep::endo::usfm_to_document(text)?,
            // Under a scheme a TEI verse text gets line milestones
            // (`book.line` at every fifth `<l n>`) beside its own.
            "tei" => atrep::endo::tei_to_document_lines(text, scheme.as_deref())?,
            "usx" => atrep::endo::usx_to_document(text)?,
            "osis" => atrep::endo::osis_to_document(text)?,
            "fb2" => atrep::fb2::fb2_to_document(text)?,
            "rnc" => atrep::epimerismos::rnc_to_document(text)?,
            "opencorpora" => atrep::epimerismos::opencorpora_to_document(text)?,
            "proiel" => atrep::epimerismos::proiel_to_document(text)?,
            other => return Err(KoineError::UnknownFormat(other.to_string())),
        };
        import_from(doc, true, has_header(kind))
    })
}

/// Lower a settled document into the block event stream —
/// exposed for tests and tooling.
pub fn blocks(doc: &atrep::Document, dial: &Dialektos) -> Vec<Block> {
    blocks_with(doc, dial, false)
}

/// [`blocks`] in the literary reading when `lit` is set: inline
/// simmeres become [`Block::Span`]s (byte offsets into the
/// normalized text of their block, genoses, aphanes fields), a
/// dialogue line a [`Block::DialogueLine`], a milestone a
/// [`Block::Milestone`], a paragraph's own aphanes monosims a
/// [`Block::Annotate`]. The text level's flattening reading is
/// `lit = false`.
pub fn blocks_with(doc: &atrep::Document, dial: &Dialektos, lit: bool) -> Vec<Block> {
    let mut lower = Lower {
        out: Vec::new(),
        pending: Vec::new(),
        heading_depth: 0,
        lit,
        // The dictionary vocabulary (spec: The Dictionary
        // Vocabulary): lexigramma's sims lower to entries, senses
        // and the inline apparatus whatever the reading.
        dict: doc.dialect_id == "lexigramma",
        seen_entry: false,
        open_spans: Vec::new(),
        para_fields: Vec::new(),
        note_bodies: Vec::new(),
        notes: 0,
        placed: false,
        inline: citing().inline,
        inline_scheme: citing().scheme,
        carry: Vec::new(),
        writing: false,
        written: Vec::new(),
    };
    lower.seq(&doc.blocks, dial);
    lower.out
}

/// Import a Word document through atrep's importer (`atrep::docx`,
/// declared structure only — the parity with the native `text:`
/// reading) and lower it — `koine:report.docx`, the second route
/// beside `text:report.docx`.
pub fn parse_docx(bytes: &[u8]) -> Result<TextModel, KoineError> {
    let mut doc = atrep::docx::docx_to_document(bytes)?;
    let dial = dialektos::resolve(Path::new("."), &doc.dialect_id)?;
    word_captions(&mut doc.blocks, &dial);
    import(doc)
}

/// A Word table's two captions, set where the ruling on captions
/// puts them (2026-12-21, lang's L87, "(c)", for both routes): a
/// caption paragraph is the lemma of the table directly before it
/// where that table has none yet, and of the table directly after it
/// otherwise, and one that no table takes stays a paragraph.
///
/// atrep's importer hangs a caption that follows a table on that
/// table as its foot, the hypograph, also where the table has a head
/// already, and the lowering reads a table's head, else its foot. So
/// the foot of a table with both was in no node: of two tables each
/// captioned above, the second caption was lost and the second table
/// had none. Here such a foot goes where the ruling has it: to the
/// table that follows directly where that one has no head, and
/// otherwise it is a paragraph after its table. A table with a foot
/// alone keeps it, and the lowering reads it as the lemma.
///
/// Kept to the Word import: a table of a native document that is
/// written with a head and a foot has both by its author's hand.
fn word_captions(blocks: &mut Vec<ABlock>, dial: &Dialektos) {
    let is_table =
        |b: &ABlock| matches!(b, ABlock::Para { symbol, .. } if sim_name(dial, symbol) == "table");
    let mut i = 0;
    while i < blocks.len() {
        // (what a section, a list or a quotation holds, first)
        match &mut blocks[i] {
            ABlock::Para {
                symbol, children, ..
            } if sim_name(dial, symbol) != "table" => word_captions(children, dial),
            ABlock::ParaDiaphane { children, .. } | ABlock::MonadEnglossis { children, .. } => {
                word_captions(children, dial)
            }
            _ => {}
        }
        let foot = match &mut blocks[i] {
            ABlock::Para {
                symbol,
                lemma,
                hypograph,
                ..
            } if sim_name(dial, symbol) == "table"
                && !lemma.is_empty()
                && !hypograph.is_empty() =>
            {
                Some(std::mem::take(hypograph))
            }
            _ => None,
        };
        if let Some(foot) = foot {
            let below_has_none = blocks.get(i + 1).is_some_and(|b| {
                is_table(b) && matches!(b, ABlock::Para { lemma, .. } if lemma.is_empty())
            });
            match blocks.get_mut(i + 1) {
                Some(ABlock::Para { lemma, .. }) if below_has_none => *lemma = foot,
                _ => {
                    blocks.insert(i + 1, ABlock::Paragraph(foot));
                    i += 1;
                }
            }
        }
        i += 1;
    }
}

/// Import a Lingvo DSL dictionary (`.dsl`; the encoding by its
/// byte-order mark or `#SOURCE_CODE_PAGE` header) through atrep's
/// importer into lexigramma and lower it under the dictionary
/// vocabulary — `koine:webster.dsl`. `abbreviations` is the file
/// an `#INCLUDE` names, when the caller has it.
pub fn parse_dsl(bytes: &[u8], abbreviations: Option<&[u8]>) -> Result<TextModel, KoineError> {
    let doc = match abbreviations {
        Some(a) => atrep::dsl::dsl_to_document_with_abbreviations(bytes, a)?,
        None => atrep::dsl::dsl_to_document(bytes)?,
    };
    import(doc)
}

/// [`parse_dsl`] over a file: `.dsl.dz` (gzip) is decompressed,
/// and the file an `#INCLUDE` names is read beside it.
pub fn parse_dsl_file(path: &Path) -> Result<TextModel, KoineError> {
    let bytes = read_dsl_bytes(path)?;
    let abbreviations = match atrep::dsl::dsl_include(&bytes)? {
        Some(name) => {
            let p = path.parent().unwrap_or(Path::new(".")).join(&name);
            Some(read_dsl_bytes(&p)?)
        }
        None => None,
    };
    parse_dsl(&bytes, abbreviations.as_deref())
}

/// The file's bytes, a `.dz` member decompressed (gzip).
fn read_dsl_bytes(path: &Path) -> Result<Vec<u8>, KoineError> {
    let bytes = std::fs::read(path)?;
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dz"))
        || bytes.starts_with(&[0x1f, 0x8b])
    {
        use std::io::Read;
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(&bytes[..]).read_to_end(&mut out)?;
        return Ok(out);
    }
    Ok(bytes)
}

/// Whether a path names a Lingvo DSL dictionary: `.dsl`, or
/// `.dsl.dz`.
pub fn is_dsl_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .unwrap_or_default();
    name.ends_with(".dsl") || name.ends_with(".dsl.dz")
}

/// The encoding a DSL file declares, for the source boundary's
/// record: a UTF-16 byte-order mark, else its `#SOURCE_CODE_PAGE`
/// header (Lingvo's names map onto the Encoding Standard's
/// labels), else nothing (UTF-8).
pub fn dsl_declared_encoding(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some("utf-16le".to_string());
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some("utf-16be".to_string());
    }
    let head = std::str::from_utf8(&bytes[..bytes.len().min(2048)]).ok()?;
    let line = head.lines().find(|l| l.starts_with("#SOURCE_CODE_PAGE"))?;
    let value = line.split('"').nth(1)?.trim();
    Some(match value {
        "Cyrillic" => "windows-1251".to_string(),
        "Latin" | "Western" => "windows-1252".to_string(),
        "EasternEuropean" => "windows-1250".to_string(),
        "Greek" => "windows-1253".to_string(),
        "Turkish" => "windows-1254".to_string(),
        "Hebrew" => "windows-1255".to_string(),
        "Arabic" => "windows-1256".to_string(),
        "Baltic" => "windows-1257".to_string(),
        "Vietnamese" => "windows-1258".to_string(),
        "Thai" => "windows-874".to_string(),
        other => other.to_string(),
    })
}

/// The flat heading endos (at-html and its heirs): the level
/// lives in the name.
fn flat_heading_level(name: &str) -> Option<u8> {
    let n = name.strip_prefix("heading-")?;
    n.parse::<u8>().ok().filter(|n| (1..=6).contains(n))
}

/// The enclosing heading sims. Level is nesting depth, so the
/// ladder order here is irrelevant; membership is what matters.
const HEADINGS: &[&str] = &[
    "title",
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "subsubsubsection",
    "act",
    "scene",
];

/// Sims whose content is not part of the linear text.
const SKIP: &[&str] = &[
    "toc",
    "section-break",
    "ordinal",
    "manuscript-note",
    "index-marker",
];

/// One bibliogramma entry block, lowered: the sim's lemma is the
/// citation key, its genos the genus, its `field` children the
/// campi — every term canonicalized through the bibliogramma
/// dialektos, so a bibliography authored in any covered language
/// (or imported from BibTeX/BibLaTeX, whose names are aliases)
/// lands on the same Latin canon.
fn bib_entry(block: &ABlock, bg: &Dialektos) -> Option<Block> {
    let ABlock::Para {
        lemma,
        children,
        ann,
        ..
    } = block
    else {
        return None;
    };
    let key = flat(lemma);
    if key.trim().is_empty() {
        return None;
    }
    let canon = |vocab: &str, term: &str| -> String {
        bg.vocabularies
            .get(vocab)
            .map(|v| v.canonicalize(term).to_string())
            .unwrap_or_else(|| term.to_string())
    };
    let genus = ann.genoses.first().map(|g| canon("genera", g));
    let mut fields = Vec::new();
    for f in children {
        if let ABlock::Para {
            lemma: fname,
            children: fval,
            ..
        } = f
        {
            let campus = canon("campi", &flat(fname));
            let value = fval.iter().map(block_text).collect::<Vec<_>>().join(" ");
            fields.push((campus, value));
        }
    }
    Some(Block::Bib {
        key,
        text: String::new(),
        fields,
        genus,
    })
}

/// Build the model and, when the document carried a
/// bibliography (an embedded bibliogramma englossis), attach
/// the field alias census so any covered name answers.
fn finish_model(blocks: Vec<Block>) -> TextModel {
    let has_bib = blocks.iter().any(|b| matches!(b, Block::Bib { .. }));
    let mut model = TextModel::build(blocks);
    if has_bib {
        attach_bib_aliases(&mut model);
    }
    // (the scheme `::milestone` reads, where the mount names one)
    if let Some(scheme) = citing().scheme {
        model.set_cite_scheme(&scheme);
    }
    model
}

/// Attach the bib-field alias census to a model another reading
/// built with `bib` entries under the Latin canon (Word's sources
/// list through quarb-text-docx), so `::author`, `::title`,
/// `::year` answer there too.
pub fn attach_bib_aliases(model: &mut TextModel) {
    if let Ok(bg) = dialektos::resolve(Path::new("."), "bibliogramma") {
        model.set_bib_aliases(bib_alias_census(&bg));
    }
}

/// The bib-field alias census: every campus alias (lowercased)
/// → its canonical Latin campus, from the bibliogramma
/// vocabulary — BibLaTeX's field names are its English rows, so
/// `::author` / `::journaltitle` answer beside `::auctor` /
/// `::ephemeris`, in any covered language.
fn bib_alias_census(bg: &Dialektos) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for vocab in ["campi", "genera"] {
        if let Some(v) = bg.vocabularies.get(vocab) {
            for (canon, aliases) in &v.terms {
                for a in aliases {
                    map.insert(a.to_lowercase(), canon.clone());
                }
            }
        }
    }
    map
}

/// Read a standalone BibTeX / BibLaTeX file as a text-level
/// document of `bib` entries — atrep's own importer parses it
/// into bibliogramma, and the same lowering serves both the
/// embedded englossis and the mounted file.
pub fn parse_bibtex(source: &str) -> Result<TextModel, KoineError> {
    let doc = atrep::endo::bibtex_to_document(source).map_err(KoineError::Atrep)?;
    let bg = dialektos::resolve(Path::new("."), "bibliogramma")?;
    let mut blocks = Vec::new();
    for b in &doc.blocks {
        if let Some(entry) = bib_entry(b, &bg) {
            blocks.push(entry);
        }
    }
    let mut model = TextModel::build(blocks);
    model.set_bib_aliases(bib_alias_census(&bg));
    Ok(model)
}

/// Inline apparatus collected while flattening a paragraph,
/// emitted after its block in source order.
enum Pending {
    /// A note callout: the body's onym, its family, and the
    /// callout's offset in the block when the note was inline.
    Note(String, NoteFamily, Option<u32>),
    Mark(String),
    /// A mention met in flow: (target, internal).
    Ref(String, bool),
    /// A standalone onym anchor: a point bearer at this position.
    Point(String),
    /// A citation mark: the key, and the locator when the cite
    /// monosim opened an endo-diaphane whose text is the pinpoint.
    Cite(String, Option<String>),
    /// The literary reading: an inline simmere as a span of the
    /// block being flattened (pre-order: pushed at its start, the
    /// end filled in after its content).
    Span {
        kind: String,
        lo: u32,
        hi: u32,
        genoses: Vec<String>,
        fields: Vec<(String, String)>,
    },
    /// The literary reading: a milestone at a byte offset, with
    /// what its source says of it beside its scheme (its unit).
    Milestone {
        scheme: String,
        value: String,
        at: u32,
        genoses: Vec<String>,
    },
    /// The dictionary vocabulary: an inline node with text of its
    /// own that is not in the prose (an inflection lookup key).
    Hidden {
        kind: String,
        text: String,
        genoses: Vec<String>,
        fields: Vec<(String, String)>,
    },
    /// The parsing pack: a token the source parsed,
    /// at byte offsets, with its parsings and its onym.
    Parsed {
        lo: u32,
        hi: u32,
        onym: Option<String>,
        parsings: Vec<quarb_text::Parsing>,
    },
    /// The parsing pack: a declared sentence at byte offsets.
    Periodos {
        lo: u32,
        hi: u32,
        id: String,
    },
}

/// at-epimerismos, the parsing pack: its monosims by symbol.
const PERIODOS: &str = "!.";
const LEXEMA: &str = "!=";
const MEROS: &str = "!/";
const PAREPOMENA: &str = "!%";
const SEMASIA: &str = "!&";
const KEPHALE: &str = "!>";
const SCHESIS: &str = "!-";

fn is_pack(symbol: &str) -> bool {
    matches!(
        symbol,
        LEXEMA | MEROS | PAREPOMENA | SEMASIA | KEPHALE | SCHESIS
    )
}

/// The parsings a token diaphane opens with: its leading pack
/// monosims, a lexema opening each parsing.
fn parsings_of(content: &[Inline]) -> Vec<quarb_text::Parsing> {
    let mut out: Vec<quarb_text::Parsing> = Vec::new();
    for inline in content {
        let Inline::Monosim { symbol, param, .. } = inline else {
            break;
        };
        if !is_pack(symbol) {
            break;
        }
        if out.is_empty() || (symbol == LEXEMA && out.last().is_some_and(|p| p.lexema.is_some())) {
            out.push(quarb_text::Parsing::default());
        }
        let p = out.last_mut().expect("opened");
        let v = Some(param.clone());
        match symbol.as_str() {
            LEXEMA => p.lexema = v,
            MEROS => p.meros = v,
            PAREPOMENA => p.parepomena = v,
            SEMASIA => p.semasia = v,
            KEPHALE => p.kephale = v,
            SCHESIS => p.schesis = v,
            _ => {}
        }
    }
    out
}

struct Lower {
    out: Vec<Block>,
    pending: Vec<Pending>,
    heading_depth: u8,
    /// The literary reading is on: keep the inline simmeres.
    lit: bool,
    /// The document is a dictionary (lexigramma): entries, senses
    /// and the inline apparatus lower under the dictionary
    /// vocabulary, whatever the reading.
    dict: bool,
    /// An entry has been met: a definition list before the first
    /// entry is the abbreviations list.
    seen_entry: bool,
    /// Indices into `pending` of the spans open around the text
    /// being flattened (innermost last): an aphanes monosim
    /// annotates the innermost open span.
    open_spans: Vec<usize>,
    /// Aphanes monosims met outside any span: the block's own.
    para_fields: Vec<(String, String)>,
    /// The bodies of the inline notes met while flattening the
    /// current block (onym, family, text), emitted after it.
    note_bodies: Vec<(String, NoteFamily, String)>,
    /// A running number for the inline notes' onyms.
    notes: u32,
    /// The inline content being flattened is the own text of the
    /// flow block its marks are filed on (a paragraph, a heading, a
    /// line of dialogue or of verse): a callout's place in it is its
    /// place in the block. In a lemma, a hypograph or a cell it is
    /// not, and the callout keeps none.
    placed: bool,
    /// `?milestones=inline` ([`Citing::inline`]): the milestones of
    /// one scheme are written into the prose as `[value]`.
    inline: bool,
    /// The scheme whose milestones are written: the mount's
    /// `?scheme=`, else the first met (the one `::milestone` reads).
    inline_scheme: Option<String>,
    /// The values of the milestones whose mark waits for the next
    /// paragraph or line of verse: one that closes its block ("a
    /// milestone that closes its block is written at the start of the
    /// next"), one met where no such text is (a heading, a lemma).
    carry: Vec<String>,
    /// The content being flattened is a paragraph's or a line's
    /// ([`Lower::flatten_flow`]): a mark is written where its
    /// milestone is met.
    writing: bool,
    /// The marks written into the text being flattened: the index of
    /// each one's milestone among the pending, where its `[` stands
    /// and where its `]` ends.
    written: Vec<(usize, usize, usize)>,
}

/// Whether a monosim is an at-aphanes sim: the unseen pack's
/// symbols all begin with `?`. Its sim name (`prosopon`, `chora`,
/// `skopos`, …) is the property the value answers under.
fn is_aphanes(symbol: &str) -> bool {
    symbol.starts_with('?')
}

/// Callouts that have no place: met where the text is no block's
/// own prose (a table's caption or header).
fn unplace(marks: &mut [Pending]) {
    for p in marks {
        if let Pending::Note(_, _, at) = p {
            *at = None;
        }
    }
}

/// Push text with whitespace normalized as `normalize_ws` would:
/// runs collapse to one space, none at the start. Offsets taken
/// on the result survive the builder's own normalization.
fn push_norm(out: &mut String, s: &str) {
    for c in s.chars() {
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

impl Lower {
    fn block(&mut self, block: &ABlock, dial: &Dialektos) {
        match block {
            ABlock::Paragraph(inlines) => {
                // A flat heading — a heading-N endo alone in its
                // paragraph (the at-html family): the level lives
                // in the name; the shared derivation builds the
                // outline as it does for h1/h2.
                if let [
                    Inline::Endo {
                        symbol,
                        content,
                        ann,
                        ..
                    },
                ] = inlines.as_slice()
                    && let Some(level) = flat_heading_level(&sim_name(dial, symbol))
                {
                    let lemma = self.flatten_placed(content, dial);
                    self.out.push(Block::Heading { level, lemma });
                    if let Some(onym) = &ann.onym {
                        self.out.push(Block::Label { onym: onym.clone() });
                    }
                    self.drain_pending();
                    return;
                }
                // The literary reading: a dramatis-persona line
                // (at-drama `@:! name !:@`, a TEI castItem) is a cast
                // entry — the name its lemma, an onym its id.
                if self.lit
                    && let [
                        Inline::Endo {
                            symbol,
                            content,
                            ann,
                            ..
                        },
                    ] = inlines.as_slice()
                    && sim_name(dial, symbol) == "dramatis-persona"
                {
                    let lemma = self.flatten(content, dial);
                    self.out.push(Block::Character {
                        lemma,
                        onym: ann.onym.clone(),
                        text: String::new(),
                        genoses: ann.genoses.clone(),
                    });
                    self.drain_pending();
                    return;
                }
                // The literary reading: a paragraph that is one
                // dialogue line (at-drama `@:-…-:@`, TEI's
                // whole-paragraph `<said>`) is a speech block; the
                // aphanes monosims first inside it are its fields.
                if self.lit
                    && let [
                        Inline::Endo {
                            symbol,
                            content,
                            ann,
                            ..
                        },
                    ] = inlines.as_slice()
                    && sim_name(dial, symbol) == "dialogue-line"
                {
                    let text = self.flatten_flow(content, dial);
                    let mut fields = std::mem::take(&mut self.para_fields);
                    fields.retain(|(k, _)| !k.is_empty());
                    // (a line of dialogue is the speaker's words: the
                    // reading's one trait for a spoken block)
                    let mut genoses = ann.genoses.clone();
                    if !genoses.iter().any(|g| g == quarb_text::SPOKEN) {
                        genoses.push(quarb_text::SPOKEN.to_string());
                    }
                    self.out.push(Block::DialogueLine {
                        text,
                        genoses,
                        fields,
                    });
                    self.drain_pending();
                    return;
                }
                let text = self.flatten_flow(inlines, dial);
                // A paragraph that is only a milestone (a chapter
                // marker between paragraphs) has no prose of its
                // own: the milestone stands at the END of the flow
                // block before it, not at offset 0 of it.
                if text.is_empty() {
                    for pending in &mut self.pending {
                        if let Pending::Milestone { at, .. } = pending {
                            *at = u32::MAX;
                        }
                    }
                }
                self.out.push(Block::Paragraph { text });
                if self.lit && !self.para_fields.is_empty() {
                    let fields = std::mem::take(&mut self.para_fields);
                    self.out.push(Block::Annotate { fields });
                }
                self.drain_pending();
            }
            ABlock::Para {
                symbol,
                taxis,
                lemma,
                children,
                hypograph,
                ann,
                ..
            } => {
                let name = sim_name(dial, symbol);
                let name = name.as_str();
                if SKIP.contains(&name) {
                    return;
                }
                let taxis_n = match taxis {
                    Some(Taxis::Explicit(n)) => Some(*n as i64),
                    _ => None,
                };
                match name {
                    // The dictionary vocabulary: an entry is a
                    // record named by its headword (the lemma; the
                    // taxis its homograph number), a sense a block
                    // under it numbered at its depth, nested as the
                    // dictionary subdivides; the definition is the
                    // sense's own paragraphs.
                    "entry" if self.dict => {
                        self.seen_entry = true;
                        let lemma = self.flatten_placed(lemma, dial);
                        self.out.push(Block::Open {
                            kind: Container::Entry {
                                taxis: taxis_n,
                                onym: ann.onym.clone(),
                            },
                            lemma: (!lemma.is_empty()).then_some(lemma),
                        });
                        self.drain_part(Part::Lemma);
                        self.drain_pending();
                        self.seq(children, dial);
                        self.out.push(Block::Close { hypograph: None });
                    }
                    "sense" if self.dict => {
                        let lemma = self.flatten_placed(lemma, dial);
                        self.out.push(Block::Open {
                            kind: Container::Sense { taxis: taxis_n },
                            lemma: (!lemma.is_empty()).then_some(lemma),
                        });
                        self.drain_part(Part::Lemma);
                        self.drain_pending();
                        self.seq(children, dial);
                        self.out.push(Block::Close { hypograph: None });
                    }
                    // The table model (litogramma's table / row /
                    // header-row / cell sims, the spans as monosims
                    // first inside a cell): rows are records, cells
                    // fields named by their column — the shared
                    // table rule's shape.
                    "table" => {
                        self.table_rows(lemma, children, hypograph, dial);
                    }
                    // The abbreviations list (lexigramma's
                    // `abbreviations` sim, `@[[ … ]]@`): the
                    // definition list it wraps is the list of that
                    // kind, which the labels resolve against.
                    "abbreviations" if self.dict => {
                        for child in children {
                            match child {
                                ABlock::Para {
                                    symbol, children, ..
                                } if sim_name(dial, symbol) == "definition-list" => {
                                    self.out.push(Block::Open {
                                        kind: Container::UnorderedList,
                                        lemma: None,
                                    });
                                    self.out.push(Block::Annotate {
                                        fields: vec![(
                                            "kind".to_string(),
                                            "abbreviations".to_string(),
                                        )],
                                    });
                                    for item in children {
                                        self.block(item, dial);
                                    }
                                    self.out.push(Block::Close { hypograph: None });
                                }
                                other => self.block(other, dial),
                            }
                        }
                    }
                    _ if HEADINGS.contains(&name) => {
                        // (the heading is the section's own text: a
                        // callout in it keeps its place. TEI's and
                        // FictionBook's headings arrive here, and
                        // their callouts had none.)
                        let lemma = self.flatten_placed(lemma, dial);
                        self.heading_depth += 1;
                        self.out.push(Block::Heading {
                            level: self.heading_depth,
                            lemma,
                        });
                        // The section's own onym (`#@(name)`)
                        // names it — the block-style bearer.
                        if let Some(onym) = &ann.onym {
                            self.out.push(Block::Label { onym: onym.clone() });
                        }
                        self.drain_pending();
                        self.seq(children, dial);
                        self.heading_depth -= 1;
                    }
                    "footnote" | "endnote" | "chapter-endnote" | "aside" => {
                        let family = match name {
                            "footnote" => NoteFamily::Footnote,
                            "aside" => NoteFamily::Aside,
                            // chapter-endnote reads as the endnote
                            // family in this version (placement).
                            _ => NoteFamily::Endnote,
                        };
                        self.out.push(Block::Open {
                            kind: Container::Note {
                                onym: ann.onym.clone().unwrap_or_default(),
                                family,
                                margin: false,
                            },
                            lemma: None,
                        });
                        // A note's body is an aside in the stream:
                        // the marks that wait for the text's next
                        // paragraph (`?milestones=inline`) wait
                        // through it, and what closes the body's own
                        // last paragraph is written nowhere. (The
                        // body took them: the mark of a milestone
                        // that closed a paragraph was written into
                        // that paragraph's footnote. The model was
                        // mended for the same shape, `asides` of
                        // `TextModel::build`, and the writer of the
                        // marks was not. The review of 2026-12-17,
                        // text B11.)
                        let carried = std::mem::take(&mut self.carry);
                        self.seq(children, dial);
                        self.carry = carried;
                        self.out.push(Block::Close { hypograph: None });
                    }
                    "unordered-list" | "ordered-list" | "definition-list" => {
                        self.out.push(Block::Open {
                            kind: if name == "ordered-list" {
                                Container::OrderedList { start: 1 }
                            } else {
                                Container::UnorderedList
                            },
                            lemma: None,
                        });
                        // The dictionary vocabulary: a definition
                        // list standing before the first entry of a
                        // dictionary, outside the `abbreviations`
                        // sim (a hand-written list left undeclared,
                        // or the importer's shape before the sim),
                        // is the abbreviations list as well.
                        if name == "definition-list" && self.dict && !self.seen_entry {
                            self.out.push(Block::Annotate {
                                fields: vec![("kind".to_string(), "abbreviations".to_string())],
                            });
                        }
                        for child in children {
                            self.block(child, dial);
                        }
                        self.out.push(Block::Close { hypograph: None });
                    }
                    "unordered-item" | "ordered-item" | "definition-item" => {
                        let lemma = self.flatten_placed(lemma, dial);
                        self.out.push(Block::Open {
                            kind: Container::Item,
                            lemma: (!lemma.is_empty()).then_some(lemma),
                        });
                        self.drain_part(Part::Lemma);
                        self.seq(children, dial);
                        self.out.push(Block::Close { hypograph: None });
                    }
                    "blockquote" | "epigraph" => {
                        self.out.push(Block::Open {
                            kind: Container::Blockquote,
                            lemma: None,
                        });
                        self.seq(children, dial);
                        let hypograph = self.flatten_placed(hypograph, dial);
                        self.out.push(Block::Close {
                            hypograph: (!hypograph.is_empty()).then_some(hypograph),
                        });
                        self.drain_part(Part::Hypograph);
                        self.drain_pending();
                    }
                    // A `definition` (@;) flows inside its item.
                    "definition" => {
                        self.seq(children, dial);
                    }
                    // A `dialogue` (@:) — TEI's `<said who>` and
                    // `<sp><speaker>` arrive as this sim — is the
                    // speech: a container that holds what the speech
                    // holds, its paragraphs, a verse, a block stage
                    // direction, with the speech prefix as its lemma
                    // (the user's ruling of 2026-11-26: litogramma's
                    // structure mapped as it is, in every reading).
                    // It was the first paragraph relabelled, and the
                    // rest of the speech plain siblings after it.
                    // (the sim is `speech` since the ruling of
                    // 2026-11-26 and was `dialogue`: both are read,
                    // so a pack is read before and after the swap)
                    "speech" | "dialogue" | ":" => {
                        let held = self.para_fields.len();
                        let speaker = self.flatten_placed(lemma, dial);
                        self.out.push(Block::Open {
                            kind: Container::Speech,
                            lemma: (!speaker.is_empty()).then_some(speaker),
                        });
                        // The speech's own unseen metadata stands
                        // first inside the block, in its lemma (TEI's
                        // `who`: `@: @?:(hamlet)HAMLET`): the
                        // speech's fields, where they were its first
                        // paragraph's, which was the speech.
                        self.annotate_with_fields_since(held);
                        // A callout on the speaker line is the
                        // speech's, at its place in the line (the
                        // user's ruling of 2026-11-27: "Agreed with
                        // the edge leaving the speech and counting
                        // into the speaker line"). It stayed pending
                        // and fell to the speech's first paragraph,
                        // with no place.
                        self.drain_part(Part::Lemma);
                        let at = self.out.len();
                        self.seq(children, dial);
                        self.mark_spoken(at);
                        let hypograph = self.flatten_placed(hypograph, dial);
                        self.out.push(Block::Close {
                            hypograph: (!hypograph.is_empty()).then_some(hypograph),
                        });
                        self.drain_part(Part::Hypograph);
                        self.drain_pending();
                    }
                    // The literary reading: a cast entry with a
                    // description (at-drama `@:!! name … !!:@(id)`)
                    // is a character node, the description its text.
                    "character" if self.lit => {
                        let lemma = self.flatten(lemma, dial);
                        let text = children
                            .iter()
                            .filter_map(|c| match c {
                                ABlock::Paragraph(inlines) => Some(self.flatten(inlines, dial)),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        self.out.push(Block::Character {
                            lemma,
                            onym: ann.onym.clone(),
                            text,
                            genoses: ann.genoses.clone(),
                        });
                        self.drain_pending();
                    }
                    _ => {
                        // Unknown para-simmere: transparent — the
                        // lemma opens as a paragraph, children
                        // flow, the hypograph closes as one.
                        let at = self.out.len();
                        let lemma = self.flatten_placed(lemma, dial);
                        if !lemma.is_empty() {
                            self.out.push(Block::Paragraph { text: lemma });
                            self.drain_pending();
                        }
                        self.seq(children, dial);
                        let hypograph = self.flatten_placed(hypograph, dial);
                        if !hypograph.is_empty() {
                            self.out.push(Block::Paragraph { text: hypograph });
                            self.drain_pending();
                        }
                        // The literary reading: the paragraphs of a
                        // named simmere with no reading of its own
                        // wear its sim as a trait — the block form's
                        // `-block` dropped, since the paragraph kind
                        // already says block (at-drama's
                        // `stage-direction-block`, TEI's block
                        // `<stage>`: `paragraph<stage-direction>`) —
                        // and its genoses with it.
                        if self.lit && dial.sims.contains_key(symbol.as_str()) {
                            let mut genoses = vec![name.trim_end_matches("-block").to_string()];
                            genoses.extend(ann.genoses.iter().cloned());
                            let tail: Vec<Block> = self.out.drain(at..).collect();
                            for block in tail {
                                let para = matches!(block, Block::Paragraph { .. });
                                self.out.push(block);
                                if para {
                                    self.out.push(Block::Wear {
                                        genoses: genoses.clone(),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            ABlock::Stichoi {
                symbol,
                lemma,
                strophes,
                hypograph,
                ..
            } => {
                let name = symbol
                    .as_deref()
                    .map(|s| sim_name(dial, s))
                    .unwrap_or_else(|| "stichoi".to_string());
                if name == "table" {
                    self.table(lemma, strophes, hypograph, dial);
                } else {
                    // The verse vocabulary: stichoi
                    // lower as verse/stanza/line, the line
                    // taxis the citation coordinate.
                    let held = self.para_fields.len();
                    // (each part's marks apart: a callout keeps its
                    // place in the part it stands in)
                    let before = std::mem::take(&mut self.pending);
                    let lemma = self.flatten_placed(lemma, dial);
                    let mut of_the_lemma = std::mem::take(&mut self.pending);
                    let hypograph = self.flatten_placed(hypograph, dial);
                    let of_the_hypograph = std::mem::take(&mut self.pending);
                    self.pending = before;
                    // A verse dialogue (at-drama's `@:~ Speaker …
                    // ~:@`) is a speech that holds a verse: the
                    // lemma is the speech's prefix, not the verse's
                    // title, and what it holds unseen (the speaker's
                    // id) is the speech's. (It was a verse with the
                    // speaker as its lemma: no speech, no cast link,
                    // the speaker's name read among the verse's
                    // words, and the speaker's id left for the next
                    // paragraph to take.)
                    let speech = matches!(name.as_str(), "verse-speech" | "verse-dialogue");
                    if speech {
                        self.out.push(Block::Open {
                            kind: Container::Speech,
                            lemma: (!lemma.is_empty()).then_some(lemma.clone()),
                        });
                        self.annotate_with_fields_since(held);
                    }
                    let lemma = if speech { String::new() } else { lemma };
                    // (the speaker line's callouts are the speech's,
                    // each at its place in the line, as a prose
                    // speech's are; what else the line holds is filed
                    // with the verse, as it was)
                    if speech {
                        let rest = std::mem::replace(&mut self.pending, of_the_lemma);
                        self.drain_part(Part::Lemma);
                        of_the_lemma = std::mem::replace(&mut self.pending, rest);
                    }
                    // What the lemma and the hypograph hold anchors
                    // at the verse block; what a line holds anchors
                    // at that line, whose offsets it carries. The
                    // lines are numbered as the block's lowering
                    // numbers them: the empty ones are dropped.
                    let mut of_the_block = std::mem::take(&mut self.pending);
                    // (each kept line's marks, by its number, and
                    // whether they stand in the line or close it)
                    let mut of_the_lines: Vec<(usize, bool, Vec<Pending>)> = Vec::new();
                    let mut line_no = 0usize;
                    // A line of nothing is no line, and what stands
                    // alone in it is read as the Readings read a
                    // mark that is a block by itself. A milestone
                    // stands at the start of the line that follows
                    // ("a milestone that closes its block leads to
                    // the first token of the next block"), at the
                    // end of the last line where none does. A
                    // callout closes the line before it ("it closes
                    // the line before it, through a stanza's end as
                    // well, and where no line precedes it the edge
                    // leaves the block itself and carries no `at`"),
                    // and the other marks go where it goes. (They
                    // were let go with the line: a note written
                    // alone in a line was cited by nothing and left
                    // the reading, and a page's milestone there was
                    // no milestone. The review of 2026-12-17, text
                    // B8.)
                    let mut waiting: Vec<Pending> = Vec::new();
                    let strophes: Vec<Vec<String>> = strophes
                        .iter()
                        .map(|s| {
                            s.0.iter()
                                .map(|line| {
                                    let text = self.flatten_flow(line, dial);
                                    let marks = std::mem::take(&mut self.pending);
                                    if !text.trim().is_empty() {
                                        line_no += 1;
                                        let mut here = std::mem::take(&mut waiting);
                                        here.extend(marks);
                                        if !here.is_empty() {
                                            of_the_lines.push((line_no, false, here));
                                        }
                                    } else {
                                        let mut alone = Vec::new();
                                        for mark in marks {
                                            match mark {
                                                Pending::Milestone {
                                                    scheme,
                                                    value,
                                                    genoses,
                                                    ..
                                                } => waiting.push(Pending::Milestone {
                                                    scheme,
                                                    value,
                                                    at: 0,
                                                    genoses,
                                                }),
                                                // (the callouts first: one
                                                // that is a block by itself
                                                // is said so to the lowering
                                                // right before it)
                                                Pending::Note(onym, family, _) => alone
                                                    .insert(0, Pending::Note(onym, family, None)),
                                                other => alone.push(other),
                                            }
                                        }
                                        if line_no == 0 {
                                            of_the_block.append(&mut alone);
                                        } else if !alone.is_empty() {
                                            of_the_lines.push((line_no, true, alone));
                                        }
                                    }
                                    text
                                })
                                .collect()
                        })
                        .collect();
                    // (a milestone after the last line closes the poem)
                    if !waiting.is_empty() {
                        let closing: Vec<Pending> = waiting
                            .into_iter()
                            .map(|mark| match mark {
                                Pending::Milestone {
                                    scheme,
                                    value,
                                    genoses,
                                    ..
                                } => Pending::Milestone {
                                    scheme,
                                    value,
                                    at: u32::MAX,
                                    genoses,
                                },
                                other => other,
                            })
                            .collect();
                        if line_no == 0 {
                            of_the_block.extend(closing);
                        } else {
                            of_the_lines.push((line_no, false, closing));
                        }
                    }
                    self.out.push(Block::Verse {
                        lemma: (!lemma.is_empty()).then_some(lemma),
                        strophes,
                        hypograph: (!hypograph.is_empty()).then_some(hypograph),
                    });
                    // (a verse speech's verse is the speaker's words)
                    if speech && self.lit {
                        self.out.push(Block::Wear {
                            genoses: vec![quarb_text::SPOKEN.to_string()],
                        });
                    }
                    self.pending = of_the_block;
                    self.drain_pending_only();
                    self.pending = of_the_lemma;
                    if !speech {
                        self.drain_part(Part::Lemma);
                    }
                    self.drain_pending_only();
                    self.pending = of_the_hypograph;
                    self.drain_part(Part::Hypograph);
                    self.drain_pending_only();
                    for (line, closes, marks) in of_the_lines {
                        self.out.push(Block::AtLine { line });
                        // (a run handed over empty says that what
                        // follows is a block by itself, and the
                        // lowering reads a callout there as closing
                        // the block the stream stands in)
                        if closes {
                            self.out.push(Block::Text {
                                text: String::new(),
                            });
                        }
                        self.pending = marks;
                        self.drain_pending_only();
                    }
                    if speech {
                        self.out.push(Block::Close { hypograph: None });
                    }
                    self.drain_pending();
                }
            }
            ABlock::ParaDiaphane { children, .. } => {
                self.seq(children, dial);
            }
            ABlock::VerbatimBlock { content, ann } => {
                self.out.push(Block::Verbatim {
                    lang: ann.genoses.first().cloned(),
                    // As authored, without the block's own frame
                    // newlines (the other adapters' behavior).
                    text: content.trim_matches('\n').to_string(),
                });
            }
            ABlock::MonadEnglossis {
                dialect, children, ..
            } => {
                // An embedded bibliogramma is the bibliography:
                // its entries become bib blocks, campi and genera
                // canonicalized to the Latin vocabulary. Any other
                // foreign-dialect subtree reads as verbatim in
                // that dialect's name.
                if dialect == "bibliogramma"
                    && let Ok(bg) = dialektos::resolve(Path::new("."), "bibliogramma")
                {
                    for child in children {
                        if let Some(b) = bib_entry(child, &bg) {
                            self.out.push(b);
                        }
                    }
                    return;
                }
                let text = children
                    .iter()
                    .map(block_text)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                self.out.push(Block::Verbatim {
                    lang: Some(dialect.clone()),
                    text,
                });
            }
            // Media, transclusions, and axiomata are not the
            // linear text.
            ABlock::Enmedia { .. }
            | ABlock::EnmediaHashed { .. }
            | ABlock::AnaphorEnglossis { .. }
            | ABlock::AnaphorEnlexis { .. }
            | ABlock::ParaAxioma { .. }
            | ABlock::AxiomaRefBlock { .. } => {}
        }
    }

    /// Lower the table model: `row` / `header-row` children, each
    /// holding `cell` blocks (the optional lemma names the column
    /// explicitly, winning over the header's); an `hspan` /
    /// `vspan` monosim first inside a cell covers the cells the
    /// columns to the right / the rows below omit, which become
    /// empty cells so every row stays a record of the same width.
    fn table_rows(
        &mut self,
        lemma: &[Inline],
        children: &[ABlock],
        hypograph: &[Inline],
        dial: &Dialektos,
    ) {
        let mut headers: Option<Vec<String>> = None;
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        // The marks met in the cells: a body cell's by its row among
        // the body rows and its place in the row, both from one; a
        // header cell's are the table's, a header cell being no
        // node.
        let mut of_the_table: Vec<Pending> = std::mem::take(&mut self.pending);
        let mut of_the_cells: Vec<(usize, usize, Vec<Pending>)> = Vec::new();
        // Columns a cell above spans into: (column, rows left).
        let mut reserved: Vec<(usize, usize)> = Vec::new();
        let take_reserved = |reserved: &mut Vec<(usize, usize)>, col: usize| -> bool {
            match reserved.iter().position(|(c, _)| *c == col) {
                Some(i) => {
                    reserved[i].1 -= 1;
                    if reserved[i].1 == 0 {
                        reserved.remove(i);
                    }
                    true
                }
                None => false,
            }
        };
        for child in children {
            let ABlock::Para {
                symbol, children, ..
            } = child
            else {
                continue;
            };
            let kind = sim_name(dial, symbol);
            if kind != "row" && kind != "header-row" {
                continue;
            }
            let mut row: Vec<Cell> = Vec::new();
            let mut row_marks: Vec<(usize, Vec<Pending>)> = Vec::new();
            let mut col = 0usize;
            let mut cells = children.iter().filter_map(|c| match c {
                ABlock::Para {
                    symbol,
                    lemma,
                    children,
                    ..
                } if sim_name(dial, symbol) == "cell" => Some((lemma, children)),
                _ => None,
            });
            loop {
                if take_reserved(&mut reserved, col) {
                    row.push(Cell::from(""));
                    col += 1;
                    continue;
                }
                let Some((lemma, blocks)) = cells.next() else {
                    break;
                };
                let (text, hspan, vspan) = self.cell_text(blocks, dial);
                let mut marks = std::mem::take(&mut self.pending);
                // (The marks met in the cell's label: its callouts
                // are the cell's, with no place, as they were. What
                // else is met there has its place in the label's
                // text, which is no node's own prose: the table's,
                // as a header cell's.)
                let label = self.flatten(lemma, dial);
                for mark in std::mem::take(&mut self.pending) {
                    match mark {
                        Pending::Note(..) => marks.push(mark),
                        other => of_the_table.push(other),
                    }
                }
                if !marks.is_empty() {
                    row_marks.push((row.len() + 1, marks));
                }
                row.push(Cell {
                    label: (!label.is_empty()).then_some(label),
                    text,
                    ..Default::default()
                });
                if vspan > 1 {
                    reserved.push((col, vspan - 1));
                }
                col += 1;
                for _ in 1..hspan {
                    row.push(Cell::from(""));
                    col += 1;
                }
            }
            while take_reserved(&mut reserved, col) {
                row.push(Cell::from(""));
                col += 1;
            }
            if kind == "header-row" {
                if headers.is_none() {
                    headers = Some(row.into_iter().map(|c| c.text).collect());
                }
                of_the_table.extend(row_marks.into_iter().flat_map(|(_, m)| m));
            } else {
                rows.push(row);
                of_the_cells.extend(row_marks.into_iter().map(|(cell, m)| (rows.len(), cell, m)));
            }
        }
        let lemma = self.flatten(lemma, dial);
        let hypograph = self.flatten(hypograph, dial);
        of_the_table.append(&mut self.pending);
        unplace(&mut of_the_table);
        let caption = if !lemma.is_empty() {
            Some(lemma)
        } else if !hypograph.is_empty() {
            Some(hypograph)
        } else {
            None
        };
        // the body cells that hold a text, in reading order: a cell
        // that holds none is no node
        let texted: Vec<(usize, usize)> = rows
            .iter()
            .enumerate()
            .flat_map(|(r, row)| {
                row.iter()
                    .enumerate()
                    .filter(|(_, c)| !c.text.trim().is_empty())
                    .map(move |(k, _)| (r + 1, k + 1))
            })
            .collect();
        self.out.push(Block::Table {
            lemma: caption,
            headers,
            rows,
        });
        // The table's own marks, then each cell's on its cell.
        //
        // A cell's marks are the cell's, whatever they are (Readings,
        // The Apparatus: "the edge leaves the node the callout stands
        // in, or a token of it, and never a neighbouring block"; The
        // Literary Reading: a span's ends are "the span's place in
        // its block's text"). The cell was told only where a callout
        // was among its marks: a span, a milestone, a parsed token
        // or a declared sentence met in a cell with no callout was
        // filed on the flow block before the table, with the place
        // it has in the cell's text. The span read a stretch of
        // another paragraph, the milestone led to a word of it, and
        // a declared sentence whose end fell inside a character
        // there ended the process. (The review of 2026-12-17, text
        // B2.)
        //
        // The table's own, where no callout is among them, are filed
        // as they were, on the flow block before the table.
        let noted = |marks: &[Pending]| marks.iter().any(|p| matches!(p, Pending::Note(..)));
        if noted(&of_the_table) {
            self.out.push(Block::AtCell { row: 0, cell: 0 });
        }
        self.pending = of_the_table;
        self.drain_pending_only();
        for (row, cell, marks) in of_the_cells {
            if texted.binary_search(&(row, cell)).is_ok() {
                self.out.push(Block::AtCell { row, cell });
                self.pending = marks;
                self.drain_pending_only();
                continue;
            }
            // A cell that holds no text is no node. Its milestones
            // stand where the next text begins, the next cell's that
            // holds one, and where none follows, at the end of the
            // last. Whatever else it holds is filed as it was.
            let (mut milestones, rest): (Vec<Pending>, Vec<Pending>) = marks
                .into_iter()
                .partition(|p| matches!(p, Pending::Milestone { .. }));
            if noted(&rest) {
                self.out.push(Block::AtCell { row, cell });
            }
            self.pending = rest;
            self.drain_pending_only();
            if milestones.is_empty() {
                continue;
            }
            let next = texted.iter().find(|&&at| at > (row, cell)).copied();
            if let Some((row, cell)) = next.or(texted.last().copied()) {
                for p in &mut milestones {
                    if let Pending::Milestone { at, .. } = p {
                        *at = if next.is_some() { 0 } else { u32::MAX };
                    }
                }
                self.out.push(Block::AtCell { row, cell });
            }
            self.pending = milestones;
            self.drain_pending_only();
        }
        self.drain_pending();
    }

    /// A cell's text (its blocks' prose, joined) and its spans
    /// (1 when none): the `hspan` / `vspan` monosims stand first
    /// inside the cell's first paragraph.
    fn cell_text(&mut self, blocks: &[ABlock], dial: &Dialektos) -> (String, usize, usize) {
        let mut hspan = 1usize;
        let mut vspan = 1usize;
        let mut parts: Vec<String> = Vec::new();
        for (i, block) in blocks.iter().enumerate() {
            match block {
                ABlock::Paragraph(inlines) => {
                    let mut rest: &[Inline] = inlines;
                    if i == 0 {
                        while let Some(Inline::Monosim { symbol, param, .. }) = rest.first() {
                            match sim_name(dial, symbol).as_str() {
                                "hspan" => hspan = param.trim().parse().unwrap_or(1).max(1),
                                "vspan" => vspan = param.trim().parse().unwrap_or(1).max(1),
                                _ => break,
                            }
                            rest = &rest[1..];
                        }
                    }
                    // (a callout's place is in the cell's text: the
                    // paragraphs read before it, and the space that
                    // joins them, stand before its own)
                    let from = self.pending.len();
                    let base = parts.iter().map(String::len).sum::<usize>() + parts.len();
                    let text = self.flatten_placed(rest, dial);
                    // (and so is every other mark's: a span, a
                    // milestone, a parsed token and a declared
                    // sentence of a cell's second paragraph had the
                    // place they have in that paragraph alone)
                    let base = base as u32;
                    for p in self.pending.iter_mut().skip(from) {
                        match p {
                            Pending::Note(_, _, Some(at)) => *at += base,
                            Pending::Milestone { at, .. } if *at != u32::MAX => *at += base,
                            Pending::Span { lo, hi, .. }
                            | Pending::Parsed { lo, hi, .. }
                            | Pending::Periodos { lo, hi, .. } => {
                                *lo += base;
                                *hi += base;
                            }
                            _ => {}
                        }
                    }
                    if !text.is_empty() {
                        parts.push(text);
                    }
                }
                other => {
                    let text = block_text(other);
                    if !text.trim().is_empty() {
                        parts.push(quarb_text::normalize_ws(&text));
                    }
                }
            }
        }
        (parts.join(" "), hspan, vspan)
    }

    /// Lower litogramma's stichoi table: one row per line, cells
    /// split on pipes, a dash-run line separating the header row.
    fn table(
        &mut self,
        lemma: &[Inline],
        strophes: &[Strophe],
        hypograph: &[Inline],
        dial: &Dialektos,
    ) {
        let lines: Vec<String> = strophes
            .iter()
            .flat_map(|s| s.0.iter().map(|line| flat(line)))
            .collect();
        let is_rule = |l: &str| {
            !l.trim().is_empty() && l.trim().chars().all(|c| c == '-' || c.is_whitespace())
        };
        let split = lines.iter().position(|l| is_rule(l));
        let (headers, body): (Option<Vec<String>>, &[String]) = match split {
            Some(i) => (
                lines.get(i.wrapping_sub(1)).map(|h| cells_of(h)),
                &lines[i + 1..],
            ),
            None => (None, &lines[..]),
        };
        let rows: Vec<Vec<Cell>> = body
            .iter()
            .filter(|l| !is_rule(l) && !l.trim().is_empty())
            .map(|l| cells_of(l).into_iter().map(Cell::from).collect())
            .collect();
        let lemma = self.flatten(lemma, dial);
        let hypograph = self.flatten(hypograph, dial);
        let caption = if !lemma.is_empty() {
            Some(lemma)
        } else if !hypograph.is_empty() {
            Some(hypograph)
        } else {
            None
        };
        self.out.push(Block::Table {
            lemma: caption,
            headers,
            rows,
        });
    }

    /// Flatten inline content to prose, collecting the apparatus:
    /// a deixis contributes its callout (and no marker text), an
    /// index endo its mark (the displayed segment stays in the
    /// prose; `index-hidden` leaves none), reference monosims keep
    /// their key as written.
    /// Emit the pending marks as those of a part of the block just
    /// pushed, its lemma or its hypograph, where a callout is among
    /// them: it is the block's, at its place in that part. Where
    /// none is, they stay pending and are filed as they were.
    fn drain_part(&mut self, part: Part) {
        if self.pending.iter().any(|p| matches!(p, Pending::Note(..))) {
            self.out.push(Block::AtPart { part });
            self.drain_pending_only();
        }
    }

    /// [`Lower::flatten_placed`] for the text of a paragraph or of a
    /// line of verse, where `?milestones=inline` writes the marks:
    /// the ones carried here first, then each where its milestone is
    /// met. A mark that would close the text is the next text's, and
    /// its milestone stands at the end of this block; a text with
    /// nothing of its own takes no mark.
    fn flatten_flow(&mut self, inlines: &[Inline], dial: &Dialektos) -> String {
        if !self.inline {
            return self.flatten_placed(inlines, dial);
        }
        let was = (
            std::mem::replace(&mut self.placed, true),
            std::mem::replace(&mut self.writing, true),
        );
        self.written.clear();
        let carried = std::mem::take(&mut self.carry);
        let mut out = String::new();
        for value in &carried {
            out.push('[');
            out.push_str(value);
            out.push_str("] ");
        }
        let lead = out.len();
        self.flatten_into(inlines, dial, &mut out);
        (self.placed, self.writing) = was;
        out.truncate(out.trim_end().len());
        let mut closing = Vec::new();
        while let Some(&(pending, start, end)) = self.written.last() {
            if end < out.len() {
                break;
            }
            if let Some(Pending::Milestone { value, at, .. }) = self.pending.get_mut(pending) {
                closing.insert(0, value.split_whitespace().collect::<Vec<_>>().join(" "));
                *at = u32::MAX;
            }
            out.truncate(start);
            out.truncate(out.trim_end().len());
            self.written.pop();
        }
        self.written.clear();
        if out.len() < lead {
            // nothing of its own: the marks wait on
            out.clear();
            self.carry = carried;
        }
        self.carry.extend(closing);
        out
    }

    /// [`Lower::flatten`] for the own text of a flow block: a
    /// callout met in it keeps its place ([`Lower::placed`]).
    fn flatten_placed(&mut self, inlines: &[Inline], dial: &Dialektos) -> String {
        let was = std::mem::replace(&mut self.placed, true);
        let text = self.flatten(inlines, dial);
        self.placed = was;
        text
    }

    fn flatten(&mut self, inlines: &[Inline], dial: &Dialektos) -> String {
        let mut out = String::new();
        self.flatten_into(inlines, dial, &mut out);
        // `push_norm` left at most one trailing space; the result
        // is what `normalize_ws` would give, so the literary
        // reading's offsets hold.
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        out
    }

    fn flatten_into(&mut self, inlines: &[Inline], dial: &Dialektos, out: &mut String) {
        for inline in inlines {
            match inline {
                Inline::Text(t) => push_norm(out, t),
                Inline::Endo {
                    symbol,
                    content,
                    ann,
                    ..
                } => match sim_name(dial, symbol).as_str() {
                    "index" | "index-hidden" => {
                        let term = flat(content);
                        if sim_name(dial, symbol) == "index" {
                            // The last `>` segment is displayed.
                            out.push_str(term.rsplit('>').next().unwrap_or(&term).trim());
                        }
                        self.pending.push(Pending::Mark(term));
                    }
                    // The link endo: the grammata IS the target
                    // (at-org's own definition), and the endo
                    // importers emit the bare `><` symbol across
                    // dialects — so both spellings answer. The
                    // target stays in the prose (the importers'
                    // "desc (url)" normalization already put the
                    // authored text beside it) and the mention
                    // becomes a ref node; a `#fragment` target is
                    // internal.
                    // An inline-bodied note (at-usfm's `\f`, a
                    // `note` simmere): the body is a note of its
                    // family, never the block's prose; the callout
                    // stands at its offset.
                    "note" => {
                        let family = if ann.genoses.iter().any(|g| g == "fe") {
                            NoteFamily::Endnote
                        } else {
                            NoteFamily::Footnote
                        };
                        self.notes += 1;
                        let onym = format!("note-{}", self.notes);
                        let text = flat(content);
                        self.pending.push(Pending::Note(
                            onym.clone(),
                            family,
                            self.placed.then_some(out.len() as u32),
                        ));
                        self.note_bodies.push((onym, family, text));
                    }
                    name if name == "link" || symbol == "><" => {
                        let target = flat(content);
                        self.flatten_into(content, dial, out);
                        let t = target.trim().to_string();
                        if !t.is_empty() {
                            let internal = t.starts_with('#');
                            self.pending.push(Pending::Ref(t, internal));
                        }
                    }
                    // The dictionary vocabulary: the inline
                    // apparatus — a variant, a pronunciation, the
                    // grammatical line and labels, the etymology, a
                    // usage label, an equivalent, a citation — is
                    // a span named by its sim with its kind (or
                    // language) from the genos, whatever the
                    // reading; an inflection is a hidden node
                    // (never in the prose); the languages line is
                    // head metadata.
                    name if self.dict && dict_inline(name).is_some() => {
                        let (kind, field) = dict_inline(name).expect("checked");
                        if kind == "inflection" {
                            let mut fields = Vec::new();
                            if ann.genoses.iter().any(|g| g == "sort") {
                                fields.push(("kind".to_string(), "sort".to_string()));
                            }
                            self.pending.push(Pending::Hidden {
                                kind: kind.to_string(),
                                text: flat(content),
                                genoses: Vec::new(),
                                fields,
                            });
                            continue;
                        }
                        if kind == "languages" {
                            continue;
                        }
                        let mut fields = Vec::new();
                        let mut genoses = Vec::new();
                        for g in &ann.genoses {
                            match (field, g.as_str()) {
                                (Some("lang"), lang) => {
                                    fields.push(("lang".to_string(), lang.to_string()))
                                }
                                (Some("kind"), g) => match dict_kind(kind, g) {
                                    Some(k) => fields.push(("kind".to_string(), k.to_string())),
                                    None => genoses.push(g.to_string()),
                                },
                                _ => genoses.push(g.to_string()),
                            }
                        }
                        let idx = self.pending.len();
                        self.pending.push(Pending::Span {
                            kind: kind.to_string(),
                            lo: out.len() as u32,
                            hi: 0,
                            genoses,
                            fields,
                        });
                        self.open_spans.push(idx);
                        self.flatten_into(content, dial, out);
                        self.open_spans.pop();
                        let hi = out.trim_end().len() as u32;
                        if let Pending::Span { lo, hi: h, .. } = &mut self.pending[idx] {
                            while (*lo as usize) < hi as usize
                                && out.as_bytes()[*lo as usize] == b' '
                            {
                                *lo += 1;
                            }
                            *h = hi.max(*lo);
                        }
                    }
                    // The literary reading keeps every other
                    // inline simmere as a span named by its sim,
                    // in pre-order: its entry is pushed before its
                    // content is flattened and closed after.
                    name if self.lit => {
                        let idx = self.pending.len();
                        self.pending.push(Pending::Span {
                            kind: name.to_string(),
                            lo: out.len() as u32,
                            hi: 0,
                            genoses: ann.genoses.clone(),
                            fields: Vec::new(),
                        });
                        self.open_spans.push(idx);
                        self.flatten_into(content, dial, out);
                        self.open_spans.pop();
                        let hi = out.trim_end().len() as u32;
                        if let Pending::Span { lo, hi: h, .. } = &mut self.pending[idx] {
                            // A span never starts on the space
                            // that separates it from the word before.
                            while (*lo as usize) < hi as usize
                                && out.as_bytes()[*lo as usize] == b' '
                            {
                                *lo += 1;
                            }
                            *h = hi.max(*lo);
                        }
                    }
                    _ => self.flatten_into(content, dial, out),
                },
                // The parsing pack: a diaphane opened
                // by the periodos is a declared sentence, one
                // opened by a token monosim a parsed token — both
                // at their offsets in the prose, the monosims
                // never in it.
                Inline::EndoDiaphane { content, ann } => match content.first() {
                    // The dictionary vocabulary: text shown only in
                    // a full reading (DSL's secondary text) is a
                    // node named `secondary` (it was named `span`
                    // with the kind `secondary`: the user's ruling
                    // of 2026-11-27, the name saying it).
                    _ if self.dict && ann.genoses.iter().any(|g| g == "secondary") => {
                        let idx = self.pending.len();
                        self.pending.push(Pending::Span {
                            kind: "secondary".to_string(),
                            lo: out.len() as u32,
                            hi: 0,
                            genoses: Vec::new(),
                            fields: Vec::new(),
                        });
                        self.open_spans.push(idx);
                        self.flatten_into(content, dial, out);
                        self.open_spans.pop();
                        let hi = out.trim_end().len() as u32;
                        if let Pending::Span { lo, hi: h, .. } = &mut self.pending[idx] {
                            while (*lo as usize) < hi as usize
                                && out.as_bytes()[*lo as usize] == b' '
                            {
                                *lo += 1;
                            }
                            *h = hi.max(*lo);
                        }
                    }
                    Some(Inline::Monosim { symbol, param, .. }) if symbol == PERIODOS => {
                        let lo = out.len() as u32;
                        self.flatten_into(content, dial, out);
                        let hi = out.trim_end().len() as u32;
                        self.pending.push(Pending::Periodos {
                            lo,
                            hi: hi.max(lo),
                            id: param.clone(),
                        });
                    }
                    // A cite monosim opening the diaphane annotates
                    // its span: one mark, the key as target, the
                    // span's text as the locator (`@@.@>[(key)ch.
                    // 15.@@`); the text stays in the prose, the key
                    // does not.
                    Some(Inline::Monosim { symbol, param, .. })
                        if sim_name(dial, symbol) == "cite" =>
                    {
                        let rest: Vec<Inline> = content.iter().skip(1).cloned().collect();
                        let mut text = String::new();
                        self.flatten_into(&rest, dial, &mut text);
                        let locator = Some(text.trim().to_string()).filter(|t| !t.is_empty());
                        out.push_str(&text);
                        self.pending.push(Pending::Cite(param.clone(), locator));
                    }
                    // An editorial pair (TEI's `<choice>`, at-aphanes'
                    // paradosis): the reading in the prose, the
                    // original as the `choice` span's field under the
                    // literary reading (atrep's parser has already
                    // decoded the parameter's escaped spaces).
                    Some(Inline::Monosim { symbol, param, .. })
                        if is_aphanes(symbol) && self.lit =>
                    {
                        let key = sim_name(dial, symbol);
                        let idx = self.pending.len();
                        self.pending.push(Pending::Span {
                            kind: "choice".to_string(),
                            lo: out.len() as u32,
                            hi: 0,
                            genoses: ann.genoses.clone(),
                            fields: vec![(key, param.clone())],
                        });
                        self.open_spans.push(idx);
                        let rest: Vec<Inline> = content.iter().skip(1).cloned().collect();
                        self.flatten_into(&rest, dial, out);
                        self.open_spans.pop();
                        let hi = out.trim_end().len() as u32;
                        if let Pending::Span { lo, hi: h, .. } = &mut self.pending[idx] {
                            while (*lo as usize) < hi as usize
                                && out.as_bytes()[*lo as usize] == b' '
                            {
                                *lo += 1;
                            }
                            *h = hi.max(*lo);
                        }
                    }
                    Some(Inline::Monosim { symbol, .. }) if is_pack(symbol) => {
                        let lo = out.len() as u32;
                        let parsings = parsings_of(content);
                        self.flatten_into(content, dial, out);
                        let hi = out.trim_end().len() as u32;
                        self.pending.push(Pending::Parsed {
                            lo,
                            hi: hi.max(lo),
                            onym: ann.onym.clone(),
                            parsings,
                        });
                    }
                    _ => self.flatten_into(content, dial, out),
                },
                // A pack monosim is analysis, never prose.
                Inline::Monosim { symbol, .. } if symbol == PERIODOS || is_pack(symbol) => {}
                Inline::VerbatimInline { content, .. } => push_norm(out, content),
                // An aphanes monosim (`@?:(polly)`) is unseen
                // metadata: never prose. On the literary reading
                // it is a field of the innermost open span, else
                // of the block itself.
                Inline::Monosim { symbol, param, .. } if is_aphanes(symbol) => {
                    if self.lit {
                        let key = sim_name(dial, symbol);
                        match self.open_spans.last() {
                            Some(&idx) => {
                                if let Pending::Span { fields, .. } = &mut self.pending[idx] {
                                    fields.push((key, param.clone()));
                                }
                            }
                            None => self.para_fields.push((key, param.clone())),
                        }
                    }
                }
                Inline::Monosim { symbol, param, .. } => {
                    // The ref family: the key stays in the prose
                    // (as before) and the mention becomes a ref
                    // node, internal by construction. `cite` keys
                    // are a namespace of their own (the
                    // bibliogramma) and stay prose until that
                    // story lands. Every other monosim is a marker
                    // (a chapter or verse number, a milestone the
                    // scheme option turns into a node): metadata,
                    // never prose.
                    match sim_name(dial, symbol).as_str() {
                        "ref" | "heading-ref" | "page-ref" | "line-ref" => {
                            push_norm(out, param);
                            self.pending.push(Pending::Ref(param.clone(), true));
                        }
                        // The citation namespace is its own: cite
                        // marks resolve against bib entries (an
                        // embedded bibliogramma's entries are the
                        // recorded follow-up).
                        "cite" => {
                            push_norm(out, param);
                            self.pending.push(Pending::Cite(param.clone(), None));
                        }
                        _ => {}
                    }
                }
                Inline::Deixis { symbol, onym, .. } => {
                    let family = match sim_name(dial, symbol).as_str() {
                        "footnote" => Some(NoteFamily::Footnote),
                        "endnote" | "chapter-endnote" => Some(NoteFamily::Endnote),
                        "aside" => Some(NoteFamily::Aside),
                        _ => None,
                    };
                    if let Some(family) = family {
                        // (the callout stands where the text read so
                        // far ends, as an inline-bodied note's does)
                        self.pending.push(Pending::Note(
                            onym.clone(),
                            family,
                            self.placed.then_some(out.len() as u32),
                        ));
                    }
                }
                Inline::OnymAnchor(o) => {
                    // A standalone anchor bears its onym at this
                    // position — the point style.
                    self.pending.push(Pending::Point(o.clone()));
                }
                // A milestone is a point in the prose (`@("page:12")`),
                // under every reading: it stands outside the tree
                // and points to the text (the user's ruling of
                // 2026-11-27; the text and koine levels dropped it).
                Inline::Milestone { scheme, value, ann } => {
                    let mut at = out.len();
                    if self.inline {
                        let label = if scheme.is_empty() {
                            "milestone"
                        } else {
                            scheme.as_str()
                        };
                        let chosen = self.inline_scheme.get_or_insert_with(|| label.to_string());
                        if chosen == label {
                            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                            if self.writing {
                                // (the milestone stands at its mark)
                                if !out.is_empty() && !out.ends_with(' ') {
                                    out.push(' ');
                                }
                                at = out.len();
                                out.push('[');
                                out.push_str(&value);
                                out.push(']');
                                self.written.push((self.pending.len(), at, out.len()));
                                out.push(' ');
                            } else {
                                self.carry.push(value);
                            }
                        }
                    }
                    // (what the source says of it beside its scheme,
                    // its unit: kept, where it was dropped)
                    self.pending.push(Pending::Milestone {
                        scheme: scheme.clone(),
                        value: value.clone(),
                        at: at as u32,
                        genoses: ann.genoses.clone(),
                    });
                }
                Inline::EndoAxioma { .. } | Inline::AxiomaRef { .. } => {}
            }
        }
    }

    /// Walk a block sequence, wrapping FLAT sibling item runs
    /// (at-markdown has no list containers) into a list. The
    /// list-container arm bypasses this — its items are already
    /// housed.
    fn seq(&mut self, blocks: &[ABlock], dial: &Dialektos) {
        let mut open: Option<&'static str> = None;
        for block in blocks {
            let flavor = flat_item_flavor(block, dial);
            if let Some(o) = open
                && flavor != Some(o)
            {
                self.out.push(Block::Close { hypograph: None });
                open = None;
            }
            if let Some(f) = flavor
                && open.is_none()
            {
                self.out.push(Block::Open {
                    kind: if f == "ordered" {
                        Container::OrderedList { start: 1 }
                    } else {
                        Container::UnorderedList
                    },
                    lemma: None,
                });
                open = Some(f);
            }
            self.block(block, dial);
        }
        if open.is_some() {
            self.out.push(Block::Close { hypograph: None });
        }
    }

    /// Mark the speaker's words among what a speech lowered to
    /// (`out[at..]`), under the literary reading: a paragraph that
    /// wears no sim of its own and a verse wear [`quarb_text::SPOKEN`],
    /// at the speech's own level and inside a quotation within it (a
    /// quotation read aloud is the speaker's). What is not the
    /// speaker's stays unmarked by construction: a block stage
    /// direction or a pause wears its own sim (the generic arm puts
    /// the `Wear` right after each paragraph it marks), a note's body
    /// opens a container that is no quotation. So the spoken words of
    /// a speech are asked for by what they are, `//speech/*<spoken>`,
    /// where they were asked for by a list of what to leave out
    /// (`paragraph<!stage-direction>`), which grows with every kind
    /// of block a source puts inside a speech. The user's idea of
    /// 2026-11-26; its extent as lang recommended it to him. List
    /// items are left unmarked until a play has one.
    fn mark_spoken(&mut self, at: usize) {
        if !self.lit {
            return;
        }
        let tail: Vec<Block> = self.out.drain(at..).collect();
        // the containers open inside the speech: whether each is a
        // quotation
        let mut inside: Vec<bool> = Vec::new();
        let mut blocks = tail.into_iter().peekable();
        while let Some(block) = blocks.next() {
            let spoken = match &block {
                Block::Open { kind, .. } => {
                    inside.push(matches!(kind, Container::Blockquote));
                    false
                }
                Block::Close { .. } => {
                    inside.pop();
                    false
                }
                Block::Paragraph { .. } => {
                    inside.iter().all(|quoted| *quoted)
                        && !matches!(blocks.peek(), Some(Block::Wear { .. }))
                }
                Block::Verse { .. } => inside.iter().all(|quoted| *quoted),
                _ => false,
            };
            self.out.push(block);
            if spoken {
                self.out.push(Block::Wear {
                    genoses: vec![quarb_text::SPOKEN.to_string()],
                });
            }
        }
    }

    /// Annotate the block just opened with the unseen metadata read
    /// since `held` fields were pending: what a block's own lemma
    /// carried (`@: @?:(hamlet)HAMLET`). The literary reading alone
    /// collects them.
    fn annotate_with_fields_since(&mut self, held: usize) {
        if self.para_fields.len() > held {
            let fields = self.para_fields.split_off(held);
            self.out.push(Block::Annotate { fields });
        }
    }

    fn drain_pending(&mut self) {
        self.drain_pending_only();
        for (onym, family, text) in std::mem::take(&mut self.note_bodies) {
            self.out.push(Block::Open {
                kind: Container::Note {
                    onym,
                    family,
                    margin: false,
                },
                lemma: None,
            });
            self.out.push(Block::Paragraph { text });
            self.out.push(Block::Close { hypograph: None });
        }
    }

    fn drain_pending_only(&mut self) {
        for p in std::mem::take(&mut self.pending) {
            match p {
                Pending::Note(onym, family, at) => self.out.push(Block::NoteRef {
                    onym,
                    family: Some(family),
                    margin: false,
                    at,
                }),
                Pending::Mark(term) => self.out.push(Block::IndexMark { term }),
                Pending::Ref(target, internal) => self.out.push(Block::Ref {
                    target,
                    text: None,
                    internal,
                    at: None,
                }),
                Pending::Point(onym) => self.out.push(Block::Anchor { onym }),
                Pending::Cite(target, locator) => self.out.push(Block::Cite { target, locator }),
                Pending::Span {
                    kind,
                    lo,
                    hi,
                    genoses,
                    fields,
                } => self.out.push(Block::Span {
                    kind,
                    lo,
                    hi,
                    genoses,
                    fields,
                }),
                Pending::Milestone {
                    scheme,
                    value,
                    at,
                    genoses,
                } => self.out.push(Block::Milestone {
                    scheme,
                    value,
                    at,
                    genoses,
                }),
                Pending::Hidden {
                    kind,
                    text,
                    genoses,
                    fields,
                } => self.out.push(Block::Hidden {
                    kind,
                    text,
                    genoses,
                    fields,
                }),
                Pending::Parsed {
                    lo,
                    hi,
                    onym,
                    parsings,
                } => self.out.push(Block::Parsed {
                    lo,
                    hi,
                    onym,
                    parsings,
                }),
                Pending::Periodos { lo, hi, id } => self.out.push(Block::Periodos { lo, hi, id }),
            }
        }
    }
}

/// A bare item para-simmere — a flat run member needing a
/// synthesized list around it.
fn flat_item_flavor(block: &ABlock, dial: &Dialektos) -> Option<&'static str> {
    if let ABlock::Para { symbol, .. } = block {
        match sim_name(dial, symbol).as_str() {
            "unordered-item" => Some("unordered"),
            "ordered-item" => Some("ordered"),
            _ => None,
        }
    } else {
        None
    }
}

fn sim_name(dial: &Dialektos, symbol: &str) -> String {
    dial.sims
        .get(symbol)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| symbol.to_string())
}

/// Plain inline flattening, apparatus-blind (lemmas of tables,
/// verse lines).
fn flat(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(t) => out.push_str(t),
            Inline::Endo { content, .. }
            | Inline::EndoDiaphane { content, .. }
            | Inline::EndoAxioma { content, .. } => out.push_str(&flat(content)),
            Inline::VerbatimInline { content, .. } => out.push_str(content),
            // An aphanes monosim is unseen metadata, never prose, here
            // as in the main flattening: a date's chronos stood in the
            // text before its wording ("1776-02-1717 February 1776",
            // a colophon's datum under atrep 0.3.12).
            Inline::Monosim { symbol, .. } if is_aphanes(symbol) => {}
            Inline::Monosim { param, .. } => out.push_str(param),
            _ => {}
        }
    }
    out
}

fn cells_of(line: &str) -> Vec<String> {
    line.split('|').map(|c| c.trim().to_string()).collect()
}

fn block_text(block: &ABlock) -> String {
    match block {
        ABlock::Paragraph(inlines) => flat(inlines),
        ABlock::Para {
            lemma,
            children,
            hypograph,
            ..
        } => {
            let mut parts = vec![flat(lemma)];
            parts.extend(children.iter().map(block_text));
            parts.push(flat(hypograph));
            parts.retain(|p| !p.is_empty());
            parts.join("\n")
        }
        ABlock::Stichoi { strophes, .. } => strophes
            .iter()
            .map(|s| s.0.iter().map(|l| flat(l)).collect::<Vec<_>>().join("\n"))
            .collect::<Vec<_>>()
            .join("\n\n"),
        ABlock::VerbatimBlock { content, .. } => content.clone(),
        _ => String::new(),
    }
}
