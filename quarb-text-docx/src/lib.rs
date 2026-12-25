//! The Word text-level adapter: `.docx` bytes in, the
//! reader's model out — `text:report.docx` beside `text:page.html`.
//!
//! Everything derives from *declared* OOXML structure, never
//! heuristics (the docx design row in lang/TODO.md):
//!
//! - A paragraph is a heading iff it carries an outline level —
//!   directly (`w:pPr/w:outlineLvl`) or through its style chain
//!   (`styles.xml` `w:outlineLvl`, resolved along `w:basedOn`).
//!   Style *names* are never matched for headings; the level is
//!   the author's declaration, and `TextModel::build` derives the
//!   section tree from it exactly as it does for `h1/h2`.
//! - Lists come from declared numbering (`w:numPr`), their
//!   ordered/unordered flavor from `numbering.xml`'s `w:numFmt`
//!   (`bullet` = unordered; unresolvable numbering reads as
//!   unordered). Nesting follows `w:ilvl`.
//! - Block quotes are the one styleId-keyed mapping: a closed,
//!   cited set of the major adapters' own declared ids —
//!   Word's `Quote` / `IntenseQuote`, pandoc's `BlockText`,
//!   LibreOffice's `Quotations` — resolved through `basedOn`.
//!   Each id is fixed by its producing software; the set grows only by
//!   citation, never by guessing.
//! - Tables lower through the shared [`Block::Table`] rule; the
//!   header row is the declared `w:trPr/w:tblHeader`, positional
//!   otherwise none — no first-row guessing.
//! - Tracked changes read as the accepted view: `w:ins` content
//!   is text, `w:del` subtrees are skipped entirely.
//! - Footnotes are first class (the note model, the litogramma F5
//!   model): a `w:footnoteReference` becomes a `footnote`
//!   callout under its paragraph (`<deixis>`, `->footnote` to
//!   the body; the paragraph's text stays clean of markers),
//!   and `word/footnotes.xml` supplies the bodies (`<note>`,
//!   at the document end; the separator pseudo-notes skipped).
//!   `w:endnoteReference` / `word/endnotes.xml` read identically
//!   into the endnote family.
//! - Index marks: the `XE "term"` field instruction
//!   — Word's declared index mark — becomes an `index-mark` in
//!   its flow position, whether spelled as a `w:fldSimple` or a
//!   `w:instrText` run sequence. XE is the one instruction read
//!   as a fact; every other field keeps only its cached result
//!   text.
//! - Citations: Word's `CITATION tag \p 15` field (fldSimple or
//!   the fldChar run sequence) is a `cit` mark with `::target`
//!   the source tag and `::locator` the `\p` value; its cached
//!   result ("(Alighieri, 1791)") stays prose, as an atrep cite
//!   span's text does. The sources list — the `b:Sources` custom
//!   XML part Word keeps beside the body — lowers to one `bib`
//!   per `b:Source`, the tag as `::onym`, the campi under the
//!   bibliogramma's Latin canon (auctor, titulus, annus, …) and
//!   the genus from `b:SourceType`; `cit` resolves against them
//!   in-document (`->`, `<dangling>`, `//bib[!<-cit]`). The
//!   `BIBLIOGRAPHY` field's cached listing is generated from
//!   that list and is dropped from the prose. Reference
//!   managers' own fields (Zotero, Mendeley, EndNote) are a
//!   recorded follow-up.
//! - `docProps/core.xml` declares the identity (`dc:title`,
//!   `dc:creator`, `dc:description`, `dc:subject`, `cp:keywords`,
//!   `cp:category`, the dates) under the HTML head's keys, as the
//!   OpenDocument reader reads `meta.xml`.
//! - A text box (`w:txbxContent`) is blocks of its own after the
//!   paragraph it is anchored in, read once: the modern drawing is
//!   the reading, its VML fallback the same text again.
//! - Out of band in this version, recorded in the design row:
//!   headers/footers.
//!
//! The same file keeps its other readings untouched: plain
//! `report.docx` is the archive graft with the raw OOXML grafted
//! as XML — three readings of one file, the ruling-#31 pattern.

use std::collections::HashMap;
use std::io::Read;

use quarb::source::SourceDecoding;

use quarb_text::{Block, Cell, Container, HeadMeta, NoteFamily, TextModel};
use quick_xml::Reader;
use quick_xml::events::Event;

#[derive(Debug, thiserror::Error)]
pub enum DocxError {
    #[error("member {name}: {error}")]
    MemberText { name: String, error: String },
    #[error("not a docx (zip) container: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("reading {0}: {1}")]
    Member(&'static str, std::io::Error),
    #[error("word/document.xml is missing — not a Word document")]
    NoDocument,
    #[error("malformed OOXML in {0}: {1}")]
    Xml(&'static str, quick_xml::Error),
}

/// Parse `.docx` bytes into the text-level model, with what
/// `docProps/core.xml` declares as the head.
pub fn parse(bytes: &[u8]) -> Result<TextModel, DocxError> {
    parse_with_decoding(bytes, &SourceDecoding::default())
}

/// [`parse`] under a mount's source-boundary rule: every XML
/// member decodes by `?encoding=`, its byte-order mark, its XML
/// declaration, else strict UTF-8.
pub fn parse_with_decoding(
    bytes: &[u8],
    decoding: &SourceDecoding,
) -> Result<TextModel, DocxError> {
    let mut model = TextModel::build(blocks_with_decoding(bytes, decoding)?);
    model.set_head_meta(head_with_decoding(bytes, decoding)?);
    Ok(model)
}

/// What the document declares about itself: every property of
/// `docProps/core.xml` under the name the package writes
/// (`dc:title`, `dc:creator`, `dc:description`, `dc:subject`,
/// `cp:keywords`, `cp:category`, `dc:language`, `dcterms:created`,
/// `dcterms:modified`, `cp:lastModifiedBy`, `cp:revision`, …): the
/// record `::head`, verbatim (ruling 2026-11-14). The curated core
/// reads the conventions: the title, the creator as the author, the
/// description, the category (the subject where none is written),
/// the keywords as tags, the language, and the two dates as
/// `published` and `modified`.
pub fn head(bytes: &[u8]) -> Result<HeadMeta, DocxError> {
    head_with_decoding(bytes, &SourceDecoding::default())
}

/// [`head`] under a mount's source-boundary rule.
pub fn head_with_decoding(bytes: &[u8], decoding: &SourceDecoding) -> Result<HeadMeta, DocxError> {
    let mut h = HeadMeta::default();
    let mut zip = Members::new(zip::ZipArchive::new(std::io::Cursor::new(bytes))?, decoding);
    let Some(xml) = zip.get("docProps/core.xml")? else {
        return Ok(h);
    };
    let mut reader = Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut open: Option<String> = None;
    let mut text = String::new();
    let mut depth = 0usize;
    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match &ev {
            Event::Start(e) => {
                let name = e.name();
                let name = String::from_utf8_lossy(name.as_ref()).to_string();
                // every property the part holds: the children of
                // its root, each under the name the package writes
                depth += 1;
                if depth == 2 {
                    open = Some(name);
                    text.clear();
                }
            }
            Event::Text(t) if open.is_some() => {
                if let Ok(s) = t.decode() {
                    text.push_str(&s);
                }
            }
            Event::GeneralRef(r) if open.is_some() => {
                if let Some(c) = general_ref(r) {
                    text.push_str(&c);
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 1
                    && let Some(name) = open.take()
                {
                    let value = quarb_text::normalize_ws(&text);
                    if value.is_empty() {
                        continue;
                    }
                    // the record is verbatim (ruling 2026-11-14): the
                    // name the file writes; the curated core reads
                    // the Dublin Core and core-property conventions
                    h.declare(&name, &value);
                    match name.as_str() {
                        "dc:title" => h.title = Some(value),
                        "dc:creator" => h.author = Some(value),
                        "dc:description" => h.description = Some(value),
                        "dc:subject" => {
                            if h.category.is_none() {
                                h.category = Some(value);
                            }
                        }
                        "cp:category" => h.category = Some(value),
                        "cp:keywords" => {
                            for t in value.split([',', ';']) {
                                h.tag(t);
                            }
                        }
                        "dc:language" => h.lang = Some(value),
                        "dcterms:created" => h.published = HeadMeta::when(&value),
                        "dcterms:modified" => h.modified = HeadMeta::when(&value),
                        _ => {}
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(h)
}

/// Lower `.docx` bytes into the block event stream (the
/// [`TextModel::build`] input) — exposed for tests and tooling.
pub fn blocks(bytes: &[u8]) -> Result<Vec<Block>, DocxError> {
    blocks_with_decoding(bytes, &SourceDecoding::default())
}

/// [`blocks`] under a mount's source-boundary rule.
pub fn blocks_with_decoding(
    bytes: &[u8],
    decoding: &SourceDecoding,
) -> Result<Vec<Block>, DocxError> {
    let mut zip = Members::new(zip::ZipArchive::new(std::io::Cursor::new(bytes))?, decoding);
    let styles = zip
        .get("word/styles.xml")?
        .map(|xml| parse_styles(&xml))
        .unwrap_or_default();
    let numbering = zip
        .get("word/numbering.xml")?
        .map(|xml| parse_numbering(&xml))
        .unwrap_or_default();
    let footnotes = zip.get("word/footnotes.xml")?;
    let endnotes = zip.get("word/endnotes.xml")?;
    let rels = zip
        .get("word/_rels/document.xml.rels")?
        .map(|xml| parse_rels(&xml))
        .unwrap_or_default();
    let Some(document) = zip.get("word/document.xml")? else {
        return Err(DocxError::NoDocument);
    };
    // Word's sources list is a custom XML part with the
    // bibliography namespace's `b:Sources` root; the part's
    // number is not fixed, so every customXml item is tried.
    let sources: Vec<Block> = {
        let mut names: Vec<String> = zip
            .zip
            .file_names()
            .filter(|n| n.starts_with("customXml/item") && n.ends_with(".xml"))
            .map(str::to_string)
            .collect();
        names.sort();
        let mut blocks = Vec::new();
        for n in &names {
            if let Some(xml) = zip.get(n)?
                && xml.contains(BIB_NS)
            {
                blocks.extend(parse_sources(&xml));
            }
        }
        blocks
    };
    let mut out = lower(&document, &styles, &numbering, &rels)?;
    out.extend(sources);
    if let Some(xml) = footnotes {
        append_notes(
            &xml,
            "word/footnotes.xml",
            b"w:footnote",
            NoteFamily::Footnote,
            &mut out,
        )?;
    }
    if let Some(xml) = endnotes {
        append_notes(
            &xml,
            "word/endnotes.xml",
            b"w:endnote",
            NoteFamily::Endnote,
            &mut out,
        )?;
    }
    Ok(out)
}

/// The note bodies of one family, appended at the document end
/// (litogramma's canonical placement): one note container per
/// `w:footnote` / `w:endnote`, its paragraphs inside; the
/// separator pseudo-notes (`w:type` separator /
/// continuationSeparator) are presentation, not notes.
fn append_notes(
    xml: &str,
    part: &'static str,
    tag: &[u8],
    family: NoteFamily,
    out: &mut Vec<Block>,
) -> Result<(), DocxError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut current: Option<String> = None;
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| DocxError::Xml(part, e))?;
        match &ev {
            Event::Start(e) if e.name().as_ref() == tag => {
                let separator = attr(e, b"w:type").is_some_and(|t| t.ends_with("eparator"));
                let id = attr(e, b"w:id").unwrap_or_default();
                if separator || id.is_empty() {
                    current = None;
                } else {
                    current = Some(id.clone());
                    out.push(Block::Open {
                        kind: Container::Note {
                            onym: id,
                            family,
                            margin: false,
                        },
                        lemma: None,
                    });
                }
            }
            Event::End(e) if e.name().as_ref() == tag => {
                if current.take().is_some() {
                    out.push(Block::Close { hypograph: None });
                }
            }
            Event::Start(e) if e.name().as_ref() == b"w:p" && current.is_some() => {
                let para = read_para(&mut reader, &std::collections::HashMap::new(), &mut false)?;
                let text = quarb_text::normalize_ws(&para.text);
                if !text.is_empty() {
                    out.push(Block::Paragraph { text });
                    // the marks in a note's text (an index entry, a
                    // citation, a mention) stand on its paragraph,
                    // as in the body; they were dropped
                    emit_callouts(&para, out);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

/// The package's members, read under the mount's rule: a member
/// decodes by `?encoding=`, its byte-order mark, its XML
/// declaration, else strict UTF-8. A member that decodes under
/// none is an error naming it, never a part silently missing.
struct Members<'a> {
    zip: zip::ZipArchive<std::io::Cursor<&'a [u8]>>,
    explicit: Option<String>,
}

impl<'a> Members<'a> {
    fn new(zip: zip::ZipArchive<std::io::Cursor<&'a [u8]>>, decoding: &SourceDecoding) -> Self {
        Members {
            zip,
            explicit: decoding.explicit.clone(),
        }
    }

    /// `None` when the package has no such member.
    fn get(&mut self, name: &str) -> Result<Option<String>, DocxError> {
        let Ok(mut f) = self.zip.by_name(name) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)
            .map_err(|e| DocxError::MemberText {
                name: name.to_string(),
                error: e.to_string(),
            })?;
        let d = quarb::source::decode(
            &bytes,
            self.explicit.as_deref(),
            quarb::source::xml_declared_encoding,
        )
        .map_err(|e| DocxError::MemberText {
            name: name.to_string(),
            error: e.to_string(),
        })?;
        Ok(Some(d.text))
    }
}

// ---------------------------------------------------------------
// styles.xml — outline levels and the quote chain
// ---------------------------------------------------------------

/// The closed quote vocabulary, by adapter: Word's built-ins,
/// pandoc's, LibreOffice's. Grows only by citation.
const QUOTE_IDS: &[&str] = &["Quote", "IntenseQuote", "BlockText", "Quotations"];

/// The paragraph styles that declare a caption, by styleId: Word's
/// own `Caption`, which its Insert Caption writes, and the two
/// pandoc writes. They are the ones atrep's importer takes on the
/// `koine:` route, so that one file has one caption on both routes.
const CAPTION_IDS: &[&str] = &["Caption", "ImageCaption", "TableCaption"];

#[derive(Default, Clone)]
struct Style {
    outline: Option<u8>,
    based_on: Option<String>,
    /// Word's built-in quote vocabulary, by styleId.
    quote: bool,
    /// A caption style, by styleId ([`CAPTION_IDS`]).
    caption: bool,
    /// The list a paragraph of this style belongs to, where the
    /// style declares one (`w:pPr/w:numPr`: List Bullet, List
    /// Number): the numId, and the level when the style says it (a
    /// level named in numbering.xml by `w:pStyle` otherwise).
    num: Option<(String, Option<u8>)>,
}

type Styles = HashMap<String, Style>;

fn parse_styles(xml: &str) -> Styles {
    let mut out = Styles::new();
    let mut reader = Reader::from_str(xml);
    let mut current: Option<(String, Style)> = None;
    let mut buf = Vec::new();
    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match &ev {
            Event::Start(e) if e.name().as_ref() == b"w:style" => {
                let id = attr(e, b"w:styleId").unwrap_or_default();
                let quote = QUOTE_IDS.contains(&id.as_str());
                let caption = CAPTION_IDS.contains(&id.as_str());
                current = Some((
                    id,
                    Style {
                        quote,
                        caption,
                        ..Style::default()
                    },
                ));
            }
            // A childless style still names itself (Quote often
            // carries nothing but its id).
            Event::Empty(e) if e.name().as_ref() == b"w:style" && current.is_none() => {
                let id = attr(e, b"w:styleId").unwrap_or_default();
                let quote = QUOTE_IDS.contains(&id.as_str());
                let caption = CAPTION_IDS.contains(&id.as_str());
                out.insert(
                    id,
                    Style {
                        quote,
                        caption,
                        ..Style::default()
                    },
                );
            }
            Event::End(e) if e.name().as_ref() == b"w:style" => {
                if let Some((id, style)) = current.take() {
                    out.insert(id, style);
                }
            }
            Event::Start(e) | Event::Empty(e) if current.is_some() => {
                let (_, style) = current.as_mut().unwrap();
                match e.name().as_ref() {
                    b"w:basedOn" => style.based_on = attr(e, b"w:val"),
                    b"w:outlineLvl" => {
                        style.outline = attr(e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    b"w:numId" => {
                        if let Some(id) = attr(e, b"w:val") {
                            style.num.get_or_insert((String::new(), None)).0 = id;
                        }
                    }
                    b"w:ilvl" => {
                        let lvl = attr(e, b"w:val").and_then(|v| v.parse().ok());
                        style.num.get_or_insert((String::new(), None)).1 = lvl;
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// The list a style declares, through the basedOn chain: the numId
/// and the level, the level from the style itself or from the level
/// of that list which numbering.xml links to the declaring style. A
/// numId of "0" in the chain is the declaration that there is none.
fn style_list(styles: &Styles, numbering: &Numbering, id: &str) -> Option<(String, u8)> {
    let mut id = id.to_string();
    for _ in 0..16 {
        let style = styles.get(&id)?;
        if let Some((num_id, ilvl)) = &style.num
            && !num_id.is_empty()
        {
            if num_id == "0" {
                return None;
            }
            let ilvl = ilvl
                .or_else(|| numbering.level_of_style(num_id, &id))
                .unwrap_or(0);
            return Some((num_id.clone(), ilvl));
        }
        id = style.based_on.clone()?;
    }
    None
}

/// Resolve a property through the basedOn chain (cycle-capped).
fn chain<'a, T>(styles: &'a Styles, id: &str, pick: impl Fn(&'a Style) -> Option<T>) -> Option<T> {
    let mut id = id.to_string();
    for _ in 0..16 {
        let style = styles.get(&id)?;
        if let Some(v) = pick(style) {
            return Some(v);
        }
        id = style.based_on.clone()?;
    }
    None
}

// ---------------------------------------------------------------
// numbering.xml — ordered vs unordered per (numId, ilvl)
// ---------------------------------------------------------------

#[derive(Default)]
struct Numbering {
    /// numId -> abstractNumId
    nums: HashMap<String, String>,
    /// (abstractNumId, ilvl) -> numFmt
    fmts: HashMap<(String, u8), String>,
    /// (abstractNumId, styleId) -> ilvl: the level a paragraph
    /// style is linked to (`w:lvl/w:pStyle`).
    style_levels: HashMap<(String, String), u8>,
}

impl Numbering {
    /// `bullet` numFmt is an unordered list; anything else (or an
    /// unresolvable chain) reads as unordered too — the flavor is
    /// presentation, the membership is the declaration.
    fn ordered(&self, num_id: &str, ilvl: u8) -> bool {
        self.nums
            .get(num_id)
            .and_then(|a| self.fmts.get(&(a.clone(), ilvl)))
            .is_some_and(|f| f != "bullet" && f != "none")
    }

    /// The level of list `num_id` linked to paragraph style `style`.
    fn level_of_style(&self, num_id: &str, style: &str) -> Option<u8> {
        let a = self.nums.get(num_id)?;
        self.style_levels
            .get(&(a.clone(), style.to_string()))
            .copied()
    }
}

fn parse_numbering(xml: &str) -> Numbering {
    let mut out = Numbering::default();
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut abstract_id: Option<String> = None;
    let mut num_id: Option<String> = None;
    let mut lvl: Option<u8> = None;
    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                b"w:abstractNum" => abstract_id = attr(e, b"w:abstractNumId"),
                b"w:lvl" => lvl = attr(e, b"w:ilvl").and_then(|v| v.parse().ok()),
                b"w:numFmt" => {
                    if let (Some(a), Some(l), Some(f)) =
                        (abstract_id.clone(), lvl, attr(e, b"w:val"))
                    {
                        out.fmts.insert((a, l), f);
                    }
                }
                b"w:pStyle" => {
                    if let (Some(a), Some(l), Some(s)) =
                        (abstract_id.clone(), lvl, attr(e, b"w:val"))
                    {
                        out.style_levels.insert((a, s), l);
                    }
                }
                b"w:num" => num_id = attr(e, b"w:numId"),
                b"w:abstractNumId" => {
                    if let (Some(n), Some(a)) = (num_id.clone(), attr(e, b"w:val")) {
                        out.nums.insert(n, a);
                    }
                }
                _ => {}
            },
            Event::End(e) if e.name().as_ref() == b"w:abstractNum" => abstract_id = None,
            Event::End(e) if e.name().as_ref() == b"w:num" => num_id = None,
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

// ---------------------------------------------------------------
// document.xml — the body walk
// ---------------------------------------------------------------

/// `word/_rels/document.xml.rels`: relationship id → target,
/// resolving a `w:hyperlink r:id` to its URL.
fn parse_rels(xml: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match &ev {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"Relationship" => {
                if let (Some(id), Some(target)) = (attr(e, b"Id"), attr(e, b"Target")) {
                    out.insert(id, target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// A field instruction that references: `REF bm` / `PAGEREF bm`
/// (internal), `HYPERLINK "url"` (external), `HYPERLINK \l "bm"`
/// (internal) — as (target, internal).
fn field_ref(instr: &str) -> Option<(String, bool)> {
    let t = instr.trim();
    let word = t.split_whitespace().next()?;
    match word {
        "REF" | "PAGEREF" => {
            let bm = t[word.len()..].trim().split_whitespace().next()?;
            let bm = bm.trim_matches('"');
            (!bm.is_empty()).then(|| (bm.to_string(), true))
        }
        "HYPERLINK" => {
            let rest = t["HYPERLINK".len()..].trim();
            if let Some(rest) = rest.strip_prefix("\\l") {
                let bm = rest.trim().split_whitespace().next()?.trim_matches('"');
                (!bm.is_empty()).then(|| (bm.to_string(), true))
            } else {
                let url = rest
                    .split('"')
                    .nth(1)
                    .or_else(|| rest.split_whitespace().next())?;
                (!url.is_empty()).then(|| (url.to_string(), false))
            }
        }
        _ => None,
    }
}

/// Word's citation field: `CITATION tag \l 1033 \p 15` — the tag
/// of a `b:Source`, and the `\p` switch's value (quoted or bare)
/// as the locator. The other switches (`\l` locale, the
/// suppressions `\n` `\t` `\y`, `\v` volume) are presentation.
fn field_cite(instr: &str) -> Option<(String, Option<String>)> {
    let t = instr.trim();
    let rest = t.strip_prefix("CITATION")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut words = rest.split_whitespace();
    let tag = words.next()?.trim_matches('"').to_string();
    if tag.is_empty() {
        return None;
    }
    let mut locator = None;
    let mut want = false;
    for w in words {
        if want {
            locator = Some(w.trim_matches('"').to_string()).filter(|l| !l.is_empty());
            want = false;
        } else if w == "\\p" {
            want = true;
        }
    }
    // A quoted locator with spaces: take the quoted run whole.
    if let Some(q) = rest.find("\\p \"") {
        let after = &rest[q + 4..];
        if let Some(close) = after.find('"') {
            locator = Some(after[..close].to_string()).filter(|l| !l.is_empty());
        }
    }
    Some((tag, locator))
}

/// A field instruction's first word, for the BIBLIOGRAPHY test.
fn field_word(instr: &str) -> &str {
    instr.trim().split_whitespace().next().unwrap_or("")
}

/// One body paragraph, fully read.
#[derive(Default)]
struct Para {
    style: Option<String>,
    direct_outline: Option<u8>,
    num: Option<(String, u8)>,
    text: String,
    /// Inline apparatus in run order — note callouts
    /// (`w:footnoteReference` / `w:endnoteReference` ids), XE
    /// index marks, mentions, and mid-paragraph bookmarks —
    /// emitted after the paragraph's block.
    apparatus: Vec<Apparatus>,
    /// A bookmark opened before any run text: the block's own
    /// label (Word's heading cross-reference bookmarks), the
    /// attachment rule.
    label: Option<String>,
    /// The paragraph says it is in no list (`w:numId` 0): a list
    /// its style declares does not apply.
    unnumbered: bool,
    /// The text boxes anchored in the paragraph, in run order: each
    /// a run of blocks of its own, emitted after the paragraph's
    /// block.
    boxes: Vec<BoxItem>,
}

/// One block of a text box (`w:txbxContent`).
enum BoxItem {
    Para(Para),
    Table(ReadTable),
}

/// A table as read: the caption its properties declare
/// (`w:tblCaption`), its header, its rows, and the note callouts met
/// in its cells.
type ReadTable = (
    Option<String>,
    Option<Vec<String>>,
    Vec<Vec<Cell>>,
    Vec<CellNote>,
);

/// Whether a paragraph is a caption that may name a table: of a
/// caption style, itself or through `w:basedOn`, with words of its
/// own, and neither a heading nor an item of a list.
fn is_caption(para: &Para, styles: &Styles) -> bool {
    let Some(id) = para.style.as_deref() else {
        return false;
    };
    (CAPTION_IDS.contains(&id) || chain(styles, id, |s| s.caption.then_some(())).is_some())
        && para.direct_outline.is_none()
        && para.num.is_none()
        && !para.text.trim().is_empty()
}

/// One piece of inline apparatus met in a paragraph's runs.
enum Apparatus {
    /// A note reference run: id, family, and its place, the length
    /// of the paragraph's text where it was met.
    Note(String, NoteFamily, u32),
    Mark(String),
    /// A mention met in the runs: (target, text, internal) — a
    /// w:hyperlink, or a REF / PAGEREF / HYPERLINK field.
    Ref(String, String, bool),
    /// A mid-paragraph bookmark: a point anchor at this position.
    Point(String),
    /// A CITATION field: (source tag, `\p` locator).
    Cite(String, Option<String>),
}

fn lower(
    xml: &str,
    styles: &Styles,
    numbering: &Numbering,
    rels: &std::collections::HashMap<String, String>,
) -> Result<Vec<Block>, DocxError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    // Open-container state across body children: list frames
    // (each carrying its declared numId and an item-open flag)
    // and the quote run. A numId change at the same level is a
    // NEW list — the declaration names the list identity.
    let mut frames: Vec<Frame> = Vec::new();
    let mut quote_open = false;
    // Inside a BIBLIOGRAPHY field's result (it spans paragraphs):
    // the generated listing is not prose.
    let mut in_bibliography = false;
    // A bookmark opened at body level, between paragraphs (pandoc
    // writes a heading's this way): it names the block that
    // follows, as one opened before a paragraph's runs does.
    let mut pending_label: Option<String> = None;
    // Where a caption paragraph goes ([`Captions`]).
    let mut captions = Captions::default();
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| DocxError::Xml("word/document.xml", e))?;
        match &ev {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"w:bookmarkStart" => {
                if let Some(nm) = attr(e, b"w:name").filter(|n| n != "_GoBack") {
                    pending_label = Some(nm);
                }
            }
            Event::Start(e) if e.name().as_ref() == b"w:p" => {
                let mut para = read_para(&mut reader, rels, &mut in_bibliography)?;
                if para.label.is_none() {
                    para.label = pending_label.take();
                } else {
                    pending_label = None;
                }
                captions.paragraph(
                    para,
                    styles,
                    numbering,
                    &mut frames,
                    &mut quote_open,
                    &mut out,
                );
            }
            Event::Start(e) if e.name().as_ref() == b"w:tbl" => {
                close_lists(&mut frames, 0, &mut out);
                close_quote(&mut quote_open, &mut out);
                let table = read_table(&mut reader)?;
                let boxes = captions.table(table, &mut out);
                emit_boxes(
                    boxes,
                    styles,
                    numbering,
                    &mut frames,
                    &mut quote_open,
                    &mut out,
                );
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    captions.end(styles, numbering, &mut frames, &mut quote_open, &mut out);
    close_lists(&mut frames, 0, &mut out);
    close_quote(&mut quote_open, &mut out);
    Ok(out)
}

/// A note callout met in a table: id, family, the row among the
/// body rows and the cell's place in it, both from one, and its
/// place in the cell's text; row 0 for a header cell, which is no
/// node.
type CellNote = (String, NoteFamily, usize, usize, u32);

/// A table, and after it the note callouts met in its cells, each
/// filed on its cell at its place there, a header cell's on the
/// table. (They were filed on whatever flow block stood before the
/// table.)
///
/// Its lemma is the caption paragraph held for it ([`Captions`]), or
/// the caption its properties declare where none was. What that
/// paragraph held beside its words is the table's: a bookmark names
/// the table, and a callout or a mark is filed on it with no place,
/// as one met in a header cell is. The text boxes anchored in the
/// caption paragraph are handed back, to follow the table.
fn emit_table(table: ReadTable, caption: Option<Para>, out: &mut Vec<Block>) -> Vec<BoxItem> {
    let (declared, headers, rows, notes) = table;
    if rows.is_empty() && headers.is_none() {
        // (a table of nothing names nothing: its caption stays what
        // it was written as, a paragraph)
        if let Some(mut para) = caption {
            let boxes = std::mem::take(&mut para.boxes);
            let text = quarb_text::normalize_ws(&para.text);
            if !text.is_empty() {
                out.push(Block::Paragraph { text });
            }
            emit_callouts(&para, out);
            return boxes;
        }
        return Vec::new();
    }
    let said = caption
        .as_ref()
        .map(|para| quarb_text::normalize_ws(&para.text));
    let lemma = said.or(declared).filter(|l| !l.is_empty());
    out.push(Block::Table {
        lemma,
        headers,
        rows,
    });
    let mut boxes = Vec::new();
    if let Some(mut para) = caption {
        boxes = std::mem::take(&mut para.boxes);
        // (its words are the lemma: what was met in them has no
        // place in a text of the table's own)
        para.text.clear();
        if let Some(onym) = para.label.take() {
            out.push(Block::Label { onym });
        }
        if !para.apparatus.is_empty() {
            out.push(Block::AtCell { row: 0, cell: 0 });
            emit_callouts(&para, out);
        }
    }
    // (the table's own first: a cell's follow in reading order)
    let (of_the_table, of_the_cells): (Vec<CellNote>, Vec<CellNote>) =
        notes.into_iter().partition(|n| n.2 == 0);
    for (onym, family, row, cell, at) in of_the_table.into_iter().chain(of_the_cells) {
        out.push(Block::AtCell { row, cell });
        out.push(Block::NoteRef {
            onym,
            family: Some(family),
            margin: false,
            at: (row > 0).then_some(at),
        });
    }
    boxes
}

/// A paragraph with the text boxes anchored in it, each after it.
fn emit_whole(
    mut para: Para,
    styles: &Styles,
    numbering: &Numbering,
    frames: &mut Vec<Frame>,
    quote_open: &mut bool,
    out: &mut Vec<Block>,
) {
    let boxes = std::mem::take(&mut para.boxes);
    emit_para(para, styles, numbering, frames, quote_open, out);
    emit_boxes(boxes, styles, numbering, frames, quote_open, out);
}

/// The blocks of the text boxes anchored in a paragraph, after it:
/// a text box is a block of its own, never part of the sentence it
/// floats beside.
fn emit_boxes(
    boxes: Vec<BoxItem>,
    styles: &Styles,
    numbering: &Numbering,
    frames: &mut Vec<Frame>,
    quote_open: &mut bool,
    out: &mut Vec<Block>,
) {
    // (a caption paragraph among a box's blocks names a table of
    // the box, as in the body)
    let mut captions = Captions::default();
    for item in boxes {
        match item {
            BoxItem::Para(para) => {
                captions.paragraph(para, styles, numbering, frames, quote_open, out);
            }
            BoxItem::Table(table) => {
                close_lists(frames, 0, out);
                close_quote(quote_open, out);
                let inner = captions.table(table, out);
                emit_boxes(inner, styles, numbering, frames, quote_open, out);
            }
        }
    }
    captions.end(styles, numbering, frames, quote_open, out);
}

/// Where a caption paragraph goes, among the blocks of the body or
/// of one text box. Ruled on 2026-12-21, lang's L54 and L87: a
/// caption paragraph is the lemma of the table directly before it
/// where that table has no caption paragraph yet, and of the table
/// directly after it otherwise. One that no table takes stays a
/// paragraph, so no words are lost. The caption a table's own
/// properties declare is its lemma until a paragraph is. (The text
/// reading gave every caption as a paragraph and passed over the
/// property, so a table captioned in Word had no lemma.)
#[derive(Default)]
struct Captions {
    /// A caption paragraph that no table before it took: held for a
    /// table that follows it directly.
    held: Option<Para>,
    /// The table that is the last block made, by its place among
    /// the blocks, while no caption paragraph is its lemma.
    open: Option<usize>,
}

impl Captions {
    /// A paragraph of the flow: a caption goes to its table or is
    /// held, and anything else is emitted, with a caption held
    /// before it as the paragraph it is written as.
    fn paragraph(
        &mut self,
        para: Para,
        styles: &Styles,
        numbering: &Numbering,
        frames: &mut Vec<Frame>,
        quote_open: &mut bool,
        out: &mut Vec<Block>,
    ) {
        let open = self.open.take();
        if let Some(held) = self.held.take() {
            emit_whole(held, styles, numbering, frames, quote_open, out);
        }
        if !is_caption(&para, styles) {
            emit_whole(para, styles, numbering, frames, quote_open, out);
            return;
        }
        match open {
            Some(at) => {
                let boxes = caption_below(para, at, out);
                emit_boxes(boxes, styles, numbering, frames, quote_open, out);
            }
            None => self.held = Some(para),
        }
    }

    /// A table: it takes the caption held before it, and stands open
    /// to one below it where none was. The text boxes anchored in
    /// the caption are handed back.
    fn table(&mut self, table: ReadTable, out: &mut Vec<Block>) -> Vec<BoxItem> {
        let at = out.len();
        let held = self.held.take();
        let captioned = held.is_some();
        let boxes = emit_table(table, held, out);
        self.open = (!captioned && matches!(out.get(at), Some(Block::Table { .. }))).then_some(at);
        boxes
    }

    /// The end of the blocks: a caption still held is a paragraph.
    fn end(
        &mut self,
        styles: &Styles,
        numbering: &Numbering,
        frames: &mut Vec<Frame>,
        quote_open: &mut bool,
        out: &mut Vec<Block>,
    ) {
        self.open = None;
        if let Some(held) = self.held.take() {
            emit_whole(held, styles, numbering, frames, quote_open, out);
        }
    }
}

/// A caption paragraph that stands directly below the table at `at`
/// among the blocks, which has no caption paragraph: its words are
/// the table's lemma, a bookmark on it names the table, and what was
/// met in it is filed on the table with no place. The text boxes
/// anchored in it are handed back.
fn caption_below(mut para: Para, at: usize, out: &mut Vec<Block>) -> Vec<BoxItem> {
    let boxes = std::mem::take(&mut para.boxes);
    if let Some(Block::Table { lemma, .. }) = out.get_mut(at) {
        *lemma = Some(quarb_text::normalize_ws(&para.text));
    }
    para.text.clear();
    if let Some(onym) = para.label.take() {
        out.insert(at + 1, Block::Label { onym });
    }
    if !para.apparatus.is_empty() {
        out.push(Block::AtCell { row: 0, cell: 0 });
        emit_callouts(&para, out);
    }
    boxes
}

fn emit_para(
    para: Para,
    styles: &Styles,
    numbering: &Numbering,
    frames: &mut Vec<Frame>,
    quote_open: &mut bool,
    out: &mut Vec<Block>,
) {
    let text = quarb_text::normalize_ws(&para.text);
    // The declared outline level: direct formatting wins over the
    // style chain. 9 spells "body text" in OOXML — not a heading.
    let outline = para.direct_outline.or_else(|| {
        para.style
            .as_deref()
            .and_then(|id| chain(styles, id, |s| s.outline))
    });
    if let Some(level) = outline.filter(|l| *l < 9) {
        close_lists(frames, 0, out);
        close_quote(quote_open, out);
        if !text.is_empty() {
            out.push(Block::Heading {
                level: level + 1,
                lemma: text,
            });
        }
        emit_callouts(&para, out);
        return;
    }
    // The list: declared on the paragraph, else by its style (List
    // Bullet, List Number), unless the paragraph says it is in none.
    let num = para.num.clone().or_else(|| {
        if para.unnumbered {
            return None;
        }
        style_list(styles, numbering, para.style.as_deref()?)
    });
    if let Some((num_id, ilvl)) = &num {
        close_quote(quote_open, out);
        let depth = (*ilvl as usize) + 1;
        close_lists(frames, depth.min(frames.len()), out);
        // A different declared list at this level closes the open
        // one: numId is the list's identity.
        if frames.len() == depth && frames.last().is_some_and(|f| &f.num_id != num_id) {
            close_lists(frames, depth - 1, out);
        }
        while frames.len() < depth {
            let kind = if numbering.ordered(num_id, frames.len() as u8) {
                Container::OrderedList { start: 1 }
            } else {
                Container::UnorderedList
            };
            out.push(Block::Open { kind, lemma: None });
            frames.push(Frame {
                num_id: num_id.clone(),
                item_open: false,
            });
        }
        if let Some(frame) = frames.last_mut() {
            if frame.item_open {
                out.push(Block::Close { hypograph: None });
            }
            out.push(Block::Open {
                kind: Container::Item,
                lemma: None,
            });
            frame.item_open = true;
        }
        if !text.is_empty() {
            out.push(Block::Text { text });
        }
        emit_callouts(&para, out);
        return;
    }
    let quote = para
        .style
        .as_deref()
        .and_then(|id| chain(styles, id, |s| s.quote.then_some(())))
        .is_some();
    if quote {
        close_lists(frames, 0, out);
        if !*quote_open {
            out.push(Block::Open {
                kind: Container::Blockquote,
                lemma: None,
            });
            *quote_open = true;
        }
        if !text.is_empty() {
            out.push(Block::Text { text });
        }
        emit_callouts(&para, out);
        return;
    }
    close_lists(frames, 0, out);
    close_quote(quote_open, out);
    if !text.is_empty() {
        out.push(Block::Paragraph { text });
    }
    emit_callouts(&para, out);
}

fn emit_callouts(para: &Para, out: &mut Vec<Block>) {
    // A bookmark opened before the runs names the block just
    // emitted — Word's heading cross-reference bookmarks, the
    // attachment rule.
    if let Some(onym) = &para.label {
        out.push(Block::Label { onym: onym.clone() });
    }
    for a in &para.apparatus {
        match a {
            // (its place in the paragraph's text as it is handed
            // over, folded; none where the paragraph has no text)
            Apparatus::Note(onym, family, at) => out.push(Block::NoteRef {
                onym: onym.clone(),
                family: Some(*family),
                margin: false,
                at: (!para.text.trim().is_empty())
                    .then(|| quarb_text::normalized_offset(&para.text, *at as usize) as u32),
            }),
            Apparatus::Mark(term) => out.push(Block::IndexMark { term: term.clone() }),
            Apparatus::Ref(target, text, internal) => out.push(Block::Ref {
                target: target.clone(),
                text: Some(text.clone()).filter(|t| !t.is_empty()),
                internal: *internal,
                at: None,
            }),
            Apparatus::Point(onym) => out.push(Block::Anchor { onym: onym.clone() }),
            Apparatus::Cite(target, locator) => out.push(Block::Cite {
                target: target.clone(),
                locator: locator.clone(),
            }),
        }
    }
}

struct Frame {
    num_id: String,
    item_open: bool,
}

fn close_lists(frames: &mut Vec<Frame>, to: usize, out: &mut Vec<Block>) {
    while frames.len() > to {
        if frames.pop().is_some_and(|f| f.item_open) {
            out.push(Block::Close { hypograph: None });
        }
        out.push(Block::Close { hypograph: None });
    }
}

fn close_quote(quote_open: &mut bool, out: &mut Vec<Block>) {
    if *quote_open {
        out.push(Block::Close { hypograph: None });
        *quote_open = false;
    }
}

/// Read one `w:p` to its end tag: properties and the accepted-view
/// run text (`w:ins` included, `w:del` skipped). Field
/// instructions (`w:instrText`) are captured out of the flow and
/// scanned for `XE` index marks; the cached result text of any
/// field stays, as before.
fn read_para(
    reader: &mut Reader<&[u8]>,
    rels: &std::collections::HashMap<String, String>,
    in_bibliography: &mut bool,
) -> Result<Para, DocxError> {
    let mut para = Para::default();
    let mut buf = Vec::new();
    let mut depth = 1usize;
    let mut skip: usize = 0; // inside w:del subtrees
    let mut in_text = false;
    let mut in_instr = false;
    // An open w:hyperlink: (target, internal, where its text
    // began in the paragraph).
    let mut hl: Option<(String, bool, usize)> = None;
    // A referencing field past its `separate` (its visible result
    // text follows until `end`), same shape.
    let mut pending_field: Option<(String, bool, usize)> = None;
    // An open w:fldSimple that references, same shape.
    let mut fs: Option<(String, bool, usize)> = None;
    // The accumulated field instruction, XE-parsed at the field's
    // end or separate fldChar (instructions span several runs).
    let mut instr = String::new();
    // Open `mc:AlternateContent`s: what the paragraph held when the
    // choice began (text length, boxes, apparatus). A choice that
    // read something is the reading; its fallback says the same
    // again in an older vocabulary (a text box as VML) and is
    // skipped.
    let mut alternates: Vec<(usize, usize, usize)> = Vec::new();
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| DocxError::Xml("word/document.xml", e))?;
        match &ev {
            Event::Start(e) => {
                depth += 1;
                let name = e.name();
                let name = name.as_ref();
                let said_already = name == b"mc:Fallback"
                    && alternates.last().is_some_and(|&(text, boxes, marks)| {
                        para.text.len() > text
                            || para.boxes.len() > boxes
                            || para.apparatus.len() > marks
                    });
                if skip > 0 || said_already || matches!(name, b"w:del" | b"w:moveFrom") {
                    skip += 1;
                    buf.clear();
                    continue;
                }
                match name {
                    b"mc:AlternateContent" => {
                        alternates.push((para.text.len(), para.boxes.len(), para.apparatus.len()));
                    }
                    // A text box: its paragraphs and tables are
                    // blocks of their own, read to the box's end
                    // and emitted after this paragraph. They were
                    // merged into its text, and their properties
                    // overwrote its own.
                    b"w:txbxContent" => {
                        read_box(reader, rels, in_bibliography, &mut para.boxes)?;
                        depth -= 1;
                    }
                    b"w:t" => in_text = true,
                    b"w:instrText" => in_instr = true,
                    b"w:hyperlink" => {
                        // Internal (w:anchor names a bookmark) or
                        // external (r:id resolves in the rels).
                        hl = attr(e, b"w:anchor")
                            .filter(|a| !a.is_empty())
                            .map(|a| (a, true, para.text.len()))
                            .or_else(|| {
                                attr(e, b"r:id")
                                    .and_then(|id| rels.get(&id).cloned())
                                    .map(|url| (url, false, para.text.len()))
                            });
                    }
                    b"w:bookmarkStart" => {
                        if let Some(nm) = attr(e, b"w:name").filter(|n| n != "_GoBack") {
                            if para.text.trim().is_empty() && para.label.is_none() {
                                para.label = Some(nm);
                            } else {
                                para.apparatus.push(Apparatus::Point(nm));
                            }
                        }
                    }
                    b"w:fldSimple" => {
                        let instr = attr(e, b"w:instr").unwrap_or_default();
                        if let Some(term) = xe_term(&instr) {
                            para.apparatus.push(Apparatus::Mark(term));
                        }
                        if let Some((t, l)) = field_cite(&instr) {
                            para.apparatus.push(Apparatus::Cite(t, l));
                        }
                        if let Some((t, internal)) = field_ref(&instr) {
                            fs = Some((t, internal, para.text.len()));
                        }
                    }
                    b"w:pStyle" => para.style = attr(e, b"w:val"),
                    b"w:outlineLvl" => {
                        para.direct_outline = attr(e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    _ => {}
                }
            }
            Event::Empty(e) if skip == 0 => {
                let name = e.name();
                match name.as_ref() {
                    b"w:pStyle" => para.style = attr(e, b"w:val"),
                    b"w:outlineLvl" => {
                        para.direct_outline = attr(e, b"w:val").and_then(|v| v.parse().ok());
                    }
                    b"w:ilvl" => {
                        let lvl = attr(e, b"w:val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        para.num.get_or_insert((String::new(), 0)).1 = lvl;
                    }
                    b"w:numId" => {
                        if let Some(id) = attr(e, b"w:val") {
                            para.num.get_or_insert((String::new(), 0)).0 = id;
                        }
                    }
                    b"w:tab" | b"w:br" | b"w:cr" => para.text.push(' '),
                    b"w:footnoteReference" => {
                        if let Some(id) = attr(e, b"w:id") {
                            let at = para.text.len() as u32;
                            para.apparatus
                                .push(Apparatus::Note(id, NoteFamily::Footnote, at));
                        }
                    }
                    b"w:endnoteReference" => {
                        if let Some(id) = attr(e, b"w:id") {
                            let at = para.text.len() as u32;
                            para.apparatus
                                .push(Apparatus::Note(id, NoteFamily::Endnote, at));
                        }
                    }
                    b"w:bookmarkStart" => {
                        if let Some(nm) = attr(e, b"w:name").filter(|n| n != "_GoBack") {
                            if para.text.trim().is_empty() && para.label.is_none() {
                                para.label = Some(nm);
                            } else {
                                para.apparatus.push(Apparatus::Point(nm));
                            }
                        }
                    }
                    b"w:fldSimple" => {
                        let si = attr(e, b"w:instr").unwrap_or_default();
                        if let Some(term) = xe_term(&si) {
                            para.apparatus.push(Apparatus::Mark(term));
                        }
                        if let Some((t, l)) = field_cite(&si) {
                            para.apparatus.push(Apparatus::Cite(t, l));
                        }
                        if let Some((t, internal)) = field_ref(&si) {
                            // No result runs: a mention without
                            // visible text.
                            para.apparatus
                                .push(Apparatus::Ref(t, String::new(), internal));
                        }
                    }
                    b"w:fldChar" => {
                        // The instruction is complete at separate
                        // (the result follows) or at end.
                        let ty = attr(e, b"w:fldCharType").unwrap_or_default();
                        if ty == "separate" || ty == "end" {
                            if let Some(term) = xe_term(&instr) {
                                para.apparatus.push(Apparatus::Mark(term));
                            }
                            if let Some((t, l)) = field_cite(&instr) {
                                para.apparatus.push(Apparatus::Cite(t, l));
                            }
                            if field_word(&instr) == "BIBLIOGRAPHY" {
                                // The listing follows until the
                                // field's end, paragraphs away.
                                *in_bibliography = ty == "separate";
                            }
                            if let Some((t, internal)) = field_ref(&instr) {
                                if ty == "separate" {
                                    // The visible result follows.
                                    pending_field = Some((t, internal, para.text.len()));
                                } else {
                                    para.apparatus
                                        .push(Apparatus::Ref(t, String::new(), internal));
                                }
                            }
                            instr.clear();
                        }
                        // The listing ends: what the paragraph
                        // said before the field is its own text
                        // (it was emptied here).
                        if ty == "end" && *in_bibliography {
                            *in_bibliography = false;
                        }
                        if ty == "end"
                            && let Some((t, internal, at)) = pending_field.take()
                        {
                            let text = para.text.get(at..).unwrap_or_default().trim().to_string();
                            para.apparatus.push(Apparatus::Ref(t, text, internal));
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) if skip == 0 => {
                if in_instr {
                    if let Ok(s) = t.decode() {
                        instr.push_str(&s);
                    }
                } else if in_text
                    && !*in_bibliography
                    && let Ok(s) = t.decode()
                {
                    para.text.push_str(&s);
                }
            }
            Event::GeneralRef(r) if skip == 0 => {
                // `&amp;` and friends arrive as references.
                if let Some(c) = general_ref(r) {
                    if in_instr {
                        instr.push_str(&c);
                    } else if in_text && !*in_bibliography {
                        para.text.push_str(&c);
                    }
                }
            }
            Event::End(e) => {
                depth -= 1;
                if skip > 0 {
                    skip -= 1;
                } else {
                    match e.name().as_ref() {
                        b"w:t" => in_text = false,
                        b"w:instrText" => in_instr = false,
                        b"mc:AlternateContent" => {
                            alternates.pop();
                        }
                        b"w:hyperlink" => {
                            if let Some((t, internal, at)) = hl.take() {
                                let text =
                                    para.text.get(at..).unwrap_or_default().trim().to_string();
                                para.apparatus.push(Apparatus::Ref(t, text, internal));
                            }
                        }
                        b"w:fldSimple" => {
                            if let Some((t, internal, at)) = fs.take() {
                                let text =
                                    para.text.get(at..).unwrap_or_default().trim().to_string();
                                para.apparatus.push(Apparatus::Ref(t, text, internal));
                            }
                        }
                        _ => {}
                    }
                }
                if depth == 0 {
                    // A numId of "0" (or one never set) is the
                    // OOXML spelling of "not numbered"; the zero
                    // also takes the paragraph out of a list its
                    // style declares.
                    if para
                        .num
                        .as_ref()
                        .is_some_and(|(id, _)| id.is_empty() || id == "0")
                    {
                        para.unnumbered = para.num.as_ref().is_some_and(|(id, _)| id == "0");
                        para.num = None;
                    }
                    return Ok(para);
                }
            }
            Event::Eof => return Ok(para),
            _ => {}
        }
        buf.clear();
    }
}

/// Read a text box's content (`w:txbxContent`, its start tag just
/// read) to its end tag: each paragraph and table a block.
fn read_box(
    reader: &mut Reader<&[u8]>,
    rels: &std::collections::HashMap<String, String>,
    in_bibliography: &mut bool,
    out: &mut Vec<BoxItem>,
) -> Result<(), DocxError> {
    let mut buf = Vec::new();
    let mut depth = 1usize;
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| DocxError::Xml("word/document.xml", e))?;
        match &ev {
            Event::Start(e) if e.name().as_ref() == b"w:p" => {
                out.push(BoxItem::Para(read_para(reader, rels, in_bibliography)?));
            }
            Event::Start(e) if e.name().as_ref() == b"w:tbl" => {
                out.push(BoxItem::Table(read_table(reader)?));
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        buf.clear();
    }
}

/// Whether a table's `w:tblLook` has the option Header Row: the
/// attribute `w:firstRow` where the file writes the options one by
/// one, else the bit 0x0020 of the older `w:val`, a number in
/// hexadecimal.
fn look_first_row(e: &quick_xml::events::BytesStart) -> bool {
    match attr(e, b"w:firstRow") {
        Some(v) => !matches!(v.as_str(), "false" | "0" | "off"),
        None => attr(e, b"w:val")
            .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
            .is_some_and(|bits| bits & 0x0020 != 0),
    }
}

/// `w:val` of an on/off property: on unless it says otherwise.
fn on(e: &quick_xml::events::BytesStart) -> bool {
    !matches!(attr(e, b"w:val").as_deref(), Some("false" | "0" | "off"))
}

/// A cell's span as its properties declare it: `w:gridSpan`, the
/// columns it covers; `w:vMerge`, a row span it begins (`restart`)
/// or goes on with (bare, or `continue`); `w:hMerge`, the same of
/// the older column merge.
fn cell_span(
    e: &quick_xml::events::BytesStart,
    across: &mut u16,
    down: &mut Option<bool>,
    joined: &mut Option<bool>,
) {
    let val = attr(e, b"w:val");
    match e.name().as_ref() {
        b"w:gridSpan" => *across = val.and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        b"w:vMerge" => *down = Some(val.as_deref() == Some("restart")),
        b"w:hMerge" => *joined = Some(val.as_deref() == Some("restart")),
        _ => {}
    }
}

/// Read one `w:tbl` to its end tag. The declared `w:tblHeader` on
/// leading rows yields the header vector; nested tables flatten
/// into their cell's text. The third part is the note callouts met
/// in the cells, in order.
///
/// A cell that spans says so as the reading's cells do
/// (`Cell::colspan`, `Cell::rowspan`), and the table is laid out by
/// them: "a cell spanning rows or columns repeated across its span"
/// (Readings, Tables Denormalize into Lists). Word writes a column
/// span on its cell (`w:gridSpan`) and a row span as a cell in
/// every row it covers, the first marked `w:vMerge w:val="restart"`
/// and each one below a bare `w:vMerge`: those below are no cells
/// of their rows here, and the first is the taller by each. (The
/// spans were not read: a cell under a row span was an empty cell
/// of its row, and the cells after a column span stood a column to
/// the left.) The older `w:hMerge` joins a cell to the one before
/// it the same way.
#[allow(clippy::type_complexity)]
fn read_table(reader: &mut Reader<&[u8]>) -> Result<ReadTable, DocxError> {
    let mut buf = Vec::new();
    let mut depth = 1usize;
    let mut skip = 0usize;
    // the caption the table's own properties declare
    let mut declared: Option<String> = None;
    // the table's option "Header Row" (`w:tblLook`, its `firstRow`):
    // the header where no row carries the mark
    let mut first_row_is_header = false;
    let mut rows: Vec<(bool, Vec<Cell>)> = Vec::new();
    let mut row: Option<(bool, Vec<Cell>)> = None;
    let mut cell: Option<String> = None;
    let mut in_text = false;
    // The spans of the cell being read, and of the table so far:
    // the columns the cell covers, whether it begins a row span
    // (`Some(true)`) or goes on with the one above (`Some(false)`),
    // the same for the older column merge, the grid column the next
    // cell of the row stands in, and for each grid column the cell
    // a row span began at, as (row, cell) among `rows`. A table
    // inside a cell has spans of its own, which are not read.
    let mut across = 0u16;
    let mut down: Option<bool> = None;
    let mut joined: Option<bool> = None;
    let mut column = 0usize;
    let mut begun: Vec<Option<(usize, usize)>> = Vec::new();
    let mut nested = 0usize;
    // (a callout's row is counted among all the rows until the end,
    // where a header row leaves them; its place is in the cell's
    // text as read until the cell closes, where it is folded)
    let mut notes: Vec<CellNote> = Vec::new();
    let mut cell_notes_from = 0usize;
    // As in a paragraph: a fallback that repeats its choice (a text
    // box in a cell) is skipped. The mark is the cell's length when
    // the choice began.
    let mut alternates: Vec<usize> = Vec::new();
    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| DocxError::Xml("word/document.xml", e))?;
        match &ev {
            Event::Start(e) => {
                depth += 1;
                let name = e.name();
                let name = name.as_ref();
                let said_already = name == b"mc:Fallback"
                    && alternates
                        .last()
                        .is_some_and(|&mark| cell.as_ref().is_some_and(|c| c.len() > mark));
                if skip > 0
                    || said_already
                    || matches!(name, b"w:del" | b"w:moveFrom" | b"w:instrText")
                {
                    skip += 1;
                    buf.clear();
                    continue;
                }
                match name {
                    b"mc:AlternateContent" => {
                        alternates.push(cell.as_ref().map_or(0, String::len));
                    }
                    b"w:tblHeader" => {
                        if let Some((header, _)) = row.as_mut() {
                            *header = on(e);
                        }
                    }
                    b"w:tblCaption" if nested == 0 => declared = attr(e, b"w:val"),
                    b"w:tblLook" if nested == 0 => first_row_is_header = look_first_row(e),
                    b"w:tr" => {
                        row = Some((false, Vec::new()));
                        if nested == 0 {
                            column = 0;
                        }
                    }
                    b"w:tc" => {
                        cell = Some(String::new());
                        cell_notes_from = notes.len();
                        if nested == 0 {
                            (across, down, joined) = (0, None, None);
                        }
                    }
                    b"w:tbl" => nested += 1,
                    b"w:gridSpan" | b"w:vMerge" | b"w:hMerge" if nested == 0 => {
                        cell_span(e, &mut across, &mut down, &mut joined);
                    }
                    b"w:t" => in_text = true,
                    _ => {}
                }
            }
            Event::Empty(e) if skip == 0 => match e.name().as_ref() {
                b"w:gridSpan" | b"w:vMerge" | b"w:hMerge" if nested == 0 => {
                    cell_span(e, &mut across, &mut down, &mut joined);
                }
                // on unless it says otherwise: `w:val="false"`
                // made the row a header all the same
                b"w:tblHeader" => {
                    if let Some((header, _)) = row.as_mut() {
                        *header = on(e);
                    }
                }
                b"w:tblCaption" if nested == 0 => declared = attr(e, b"w:val"),
                b"w:tblLook" if nested == 0 => first_row_is_header = look_first_row(e),
                b"w:tab" | b"w:br" | b"w:cr" => {
                    if let Some(c) = cell.as_mut() {
                        c.push(' ');
                    }
                }
                // a callout in a cell: kept for after the table
                // (it was lost), with the row and the cell it
                // stands in and its place in the cell's text
                name @ (b"w:footnoteReference" | b"w:endnoteReference") => {
                    if let (Some(id), Some((_, cells)), Some(c)) =
                        (attr(e, b"w:id"), row.as_ref(), cell.as_ref())
                    {
                        let family = if name == b"w:footnoteReference" {
                            NoteFamily::Footnote
                        } else {
                            NoteFamily::Endnote
                        };
                        notes.push((id, family, rows.len() + 1, cells.len() + 1, c.len() as u32));
                    }
                }
                _ => {}
            },
            Event::Text(t) if in_text && skip == 0 => {
                if let (Some(c), Ok(s)) = (cell.as_mut(), t.decode()) {
                    c.push_str(&s);
                }
            }
            Event::GeneralRef(r) if in_text && skip == 0 => {
                if let (Some(c), Some(s)) = (cell.as_mut(), general_ref(r)) {
                    c.push_str(&s);
                }
            }
            Event::End(e) => {
                depth -= 1;
                let name = e.name();
                let name = name.as_ref();
                if skip > 0 {
                    skip -= 1;
                } else {
                    match name {
                        b"w:t" => in_text = false,
                        b"mc:AlternateContent" => {
                            alternates.pop();
                        }
                        b"w:tbl" => nested = nested.saturating_sub(1),
                        b"w:tc" => {
                            if let (Some((header, cells)), Some(text)) = (row.as_mut(), cell.take())
                            {
                                for n in notes.iter_mut().skip(cell_notes_from) {
                                    n.4 = quarb_text::normalized_offset(&text, n.4 as usize) as u32;
                                }
                                cell_notes_from = notes.len();
                                let (spans, goes_on, joins) = match nested {
                                    0 => (across, down == Some(false), joined == Some(false)),
                                    _ => (0, false, false),
                                };
                                let width = usize::from(spans.max(1));
                                let at = column;
                                if nested == 0 {
                                    column += width;
                                    if begun.len() < column {
                                        begun.resize(column, None);
                                    }
                                }
                                // The cell above that this one goes
                                // on with: of the same width, and on
                                // the same side of the header rows,
                                // which leave the table at its end.
                                let above = begun.get(at).copied().flatten().filter(|&(r, c)| {
                                    goes_on
                                        && rows.get(r).is_some_and(|(h, above)| {
                                            h == header
                                                && above.get(c).is_some_and(|cell| {
                                                    usize::from(cell.colspan.max(1)) == width
                                                })
                                        })
                                });
                                if let Some((r, c)) = above {
                                    let first = &mut rows[r].1[c];
                                    first.rowspan = first.rowspan.max(1).saturating_add(1);
                                } else if let (true, Some(before)) = (joins, cells.last_mut()) {
                                    // (the older column merge: the
                                    // cell before is the wider)
                                    before.colspan = before.colspan.max(1).saturating_add(1);
                                } else {
                                    cells.push(Cell {
                                        text: quarb_text::normalize_ws(&text),
                                        label: None,
                                        colspan: spans,
                                        ..Default::default()
                                    });
                                    if nested == 0 {
                                        for held in &mut begun[at..column] {
                                            *held = None;
                                        }
                                        if down == Some(true) {
                                            begun[at] = Some((rows.len(), cells.len() - 1));
                                        }
                                    }
                                }
                            }
                        }
                        b"w:tr" => {
                            if let Some(r) = row.take() {
                                rows.push(r);
                            }
                        }
                        // A paragraph boundary inside a cell is a
                        // word boundary in its flattened text.
                        b"w:p" => {
                            if let Some(c) = cell.as_mut() {
                                c.push(' ');
                            }
                        }
                        _ => {}
                    }
                }
                if depth == 0 {
                    // The header (ruled 2026-12-21, lang's L57, "(b)
                    // agreed"): the rows that carry the mark
                    // `w:tblHeader`, several where several lead the
                    // table, and where no row carries it the first
                    // row of a table whose `w:tblLook` has the option
                    // Header Row. (The mark alone was read, and it
                    // is set only where an author asked for rows to
                    // repeat on every page: a table written in Word,
                    // which has the option from the start, read
                    // without a header.) The last of the header rows
                    // names the columns.
                    let marked = rows.iter().take_while(|(h, _)| *h).count();
                    let head = match marked {
                        0 if first_row_is_header && !rows.is_empty() => 1,
                        n => n,
                    };
                    let headers = if head > 0 {
                        // (the header rows leave the rows: their
                        // callouts are the table's, and every other
                        // row is as many earlier)
                        for n in notes.iter_mut() {
                            n.2 = n.2.saturating_sub(head);
                        }
                        // (a header cell that spans columns names
                        // each of them)
                        let last = rows.drain(..head).last().expect("one at least").1;
                        let named = last.into_iter().flat_map(|c| {
                            let across = usize::from(c.colspan.max(1));
                            std::iter::repeat_n(c.text, across)
                        });
                        Some(named.collect())
                    } else {
                        None
                    };
                    return Ok((
                        declared,
                        headers,
                        rows.into_iter().map(|(_, r)| r).collect(),
                        notes,
                    ));
                }
            }
            Event::Eof => return Ok((declared, None, Vec::new(), notes)),
            _ => {}
        }
        buf.clear();
    }
}

fn attr(e: &quick_xml::events::BytesStart, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.unescape_value().ok().map(|v| v.to_string()))
}

/// The one field instruction read as a fact: an
/// ` XE "term" ` instruction declares an index mark. The term is
/// the first quoted string after the XE token; the switches
/// (`\b`, `\i`, …) are presentation and drop. Any other
/// instruction yields nothing.
fn xe_term(instr: &str) -> Option<String> {
    let rest = instr.trim_start().strip_prefix("XE")?;
    // A complete token, not the prefix of another instruction.
    if !rest.starts_with([' ', '\t', '"']) {
        return None;
    }
    let open = rest.find('"')?;
    let rest = &rest[open + 1..];
    let close = rest.find('"')?;
    Some(rest[..close].to_string())
}

// ---------------------------------------------------------------
// customXml/item*.xml — Word's sources list (b:Sources)
// ---------------------------------------------------------------

/// The bibliography part's namespace.
const BIB_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";

/// Word's `b:SourceType` → the bibliogramma genus.
fn source_genus(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "Book" => "liber",
        "BookSection" => "membrum",
        "JournalArticle" | "ArticleInAPeriodical" => "commentarius",
        "ConferenceProceedings" => "acta",
        "Report" => "renuntiatio",
        "InternetSite" | "DocumentFromInternetSite" | "ElectronicSource" => "interretialis",
        "Patent" => "diploma",
        "Misc" | "Film" | "SoundRecording" | "Performance" | "Art" | "Interview" | "Case" => {
            "miscellanea"
        }
        _ => return None,
    })
}

/// Word's `b:Source` child element → the bibliogramma campus
/// (the Latin canon the alias census maps `::author`, `::title`
/// … onto).
fn source_campus(el: &str) -> Option<&'static str> {
    Some(match el {
        "Title" => "titulus",
        "ShortTitle" => "titulus-brevis",
        "Year" => "annus",
        "Month" => "mensis",
        "City" => "locus",
        "Publisher" => "officina",
        "JournalName" | "PeriodicalTitle" => "ephemeris",
        "BookTitle" => "titulus-libri",
        "Volume" => "volumen",
        "Issue" => "numerus",
        "Pages" => "paginae",
        "Edition" => "editio",
        "URL" => "url",
        "DOI" => "doi",
        "StandardNumber" => "isbn",
        "Comments" => "nota",
        "Institution" => "institutum",
        "ConferenceName" => "titulus-eventus",
        "Medium" => "modus",
        _ => return None,
    })
}

/// One `bib` per `b:Source`: the tag is the key, the simple
/// children the campi, the authors joined "Last, First" per
/// person (a corporate author by its name); the plain text is
/// the authors, title and year in that order.
fn parse_sources(xml: &str) -> Vec<Block> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    // The element path inside the current source, unprefixed.
    let mut path: Vec<String> = Vec::new();
    let mut tag = String::new();
    let mut genus: Option<String> = None;
    let mut fields: Vec<(String, String)> = Vec::new();
    // Persons under the current name list: (last, first); the
    // list's role (Author, Editor, Translator) is its parent.
    let mut persons: Vec<(String, String)> = Vec::new();
    let mut corporate = String::new();
    let mut cur = String::new();
    let mut in_source = false;
    let local = |name: &[u8]| -> String {
        let n = String::from_utf8_lossy(name);
        n.rsplit(':').next().unwrap_or(&n).to_string()
    };
    let push_names = |role: &str,
                      persons: &mut Vec<(String, String)>,
                      corporate: &mut String,
                      fields: &mut Vec<(String, String)>| {
        let campus = match role {
            "Editor" => "editor",
            "Translator" => "interpres",
            _ => "auctor",
        };
        let mut names: Vec<String> = persons
            .drain(..)
            .map(|(last, first)| match (last.is_empty(), first.is_empty()) {
                (false, false) => format!("{last}, {first}"),
                (false, true) => last,
                _ => first,
            })
            .collect();
        if !corporate.trim().is_empty() {
            names.push(corporate.trim().to_string());
            corporate.clear();
        }
        if !names.is_empty() {
            fields.push((campus.to_string(), names.join("; ")));
        }
    };
    loop {
        let Ok(ev) = reader.read_event_into(&mut buf) else {
            break;
        };
        match &ev {
            Event::Start(e) => {
                let l = local(e.name().as_ref());
                if l == "Source" && !in_source {
                    in_source = true;
                    tag.clear();
                    genus = None;
                    fields.clear();
                    persons.clear();
                    corporate.clear();
                    path.clear();
                } else if in_source {
                    if l == "Person" {
                        persons.push((String::new(), String::new()));
                    }
                    path.push(l);
                }
            }
            Event::Text(t) if in_source => {
                // An element's text may arrive in pieces (around
                // an entity); it is read whole at the end tag.
                if let Ok(text) = t.decode() {
                    cur.push_str(&text);
                }
            }
            Event::GeneralRef(r) if in_source => {
                if let Some(c) = general_ref(r) {
                    cur.push_str(&c);
                }
            }
            Event::End(e) => {
                let l = local(e.name().as_ref());
                if !in_source {
                    continue;
                }
                let text = std::mem::take(&mut cur).trim().to_string();
                if !text.is_empty() {
                    let leaf = path.last().map(String::as_str).unwrap_or("");
                    match (path.len(), leaf) {
                        (1, "Tag") => tag = text,
                        (1, "SourceType") => genus = source_genus(&text).map(str::to_string),
                        (1, el) => {
                            if let Some(c) = source_campus(el) {
                                fields.push((c.to_string(), text));
                            }
                        }
                        (_, "Last") => {
                            if let Some(p) = persons.last_mut() {
                                p.0 = text;
                            }
                        }
                        (_, "First" | "Middle") => {
                            if let Some(p) = persons.last_mut() {
                                if !p.1.is_empty() {
                                    p.1.push(' ');
                                }
                                p.1.push_str(&text);
                            }
                        }
                        (_, "Corporate") => corporate = text,
                        _ => {}
                    }
                }
                if l == "Source" && path.is_empty() {
                    in_source = false;
                    if tag.is_empty() {
                        continue;
                    }
                    let pick =
                        |c: &str| fields.iter().find(|(k, _)| k == c).map(|(_, v)| v.clone());
                    let text = [pick("auctor"), pick("titulus"), pick("annus")]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(". ");
                    out.push(Block::Bib {
                        key: std::mem::take(&mut tag),
                        text,
                        fields: std::mem::take(&mut fields),
                        genus: genus.take(),
                    });
                    continue;
                }
                // A name list closes under its role element
                // (b:Author/b:Author, b:Author/b:Editor, …).
                if path.len() == 2
                    && path[0] == "Author"
                    && matches!(l.as_str(), "Author" | "Editor" | "Translator")
                {
                    push_names(&l, &mut persons, &mut corporate, &mut fields);
                }
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// A general entity reference's text: the five XML entities and
/// numeric character references.
fn general_ref(r: &quick_xml::events::BytesRef) -> Option<String> {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return Some(c.to_string());
    }
    let name = r.decode().ok()?;
    Some(
        match name.as_ref() {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            _ => return None,
        }
        .to_string(),
    )
}
