//! HTML adapter for the Quarb text level: reduces a page to what
//! it *says* — headings, paragraphs, quotes, lists, verbatim
//! blocks, tables — and drops the markup soup. The DOM-faithful
//! view is `quarb-html`; this crate lowers the same substrate into
//! the shared `quarb-text` vocabulary, so `//section[::lemma ...]`
//! and `//paragraph` read the same over a page as over any other
//! text substrate.
//!
//! Adapter rules (the HTML-specific knowledge lives here):
//!
//! - `h1`–`h6` become flat [`Block::Heading`]s; `quarb-text`
//!   derives the enclosing section tree.
//! - Soup is dropped: `script`, `style`, `nav`, `header`,
//!   `footer`, `aside`, `form`, media elements, the whole
//!   `head` — and, whatever the element, ARIA chrome (landmark
//!   roles like `navigation`/`banner`, or `aria-hidden="true"`).
//! - Structural wrappers (`div`, `section`, `article`, `main`, …)
//!   are transparent: their flow content is walked, the wrapper
//!   itself leaves no node.
//! - A `blockquote`'s trailing `cite`/`footer` child — or the
//!   `figcaption` of a `figure`-wrapped quote — becomes the
//!   quote's hypograph (attribution).
//! - `pre` becomes a verbatim block, language from a
//!   `language-*` class; `table` becomes a [`Block::Table`]
//!   (caption from `<caption>`, headers from `thead`/`th` cells),
//!   denormalized to nested lists by `quarb-text`.
//! - Inline markup flattens to its text, and two things in it are
//!   kept beside the text: a link (`a` with an `href`) wherever it
//!   stands, in a paragraph, a heading, a list item's or a
//!   definition's bare text, a table's cell and a term, and what
//!   the page sets as code (`code`), a span of its block.

use ego_tree::NodeRef;
use quarb_text::{Block, Cell, Container, HeadMeta, NoteFamily, Part, TextModel};
use scraper::{ElementRef, Html, Node as DomNode, Selector};

/// Parse `html` and lower it to a text-level document, carrying
/// what the page declares about itself (see [`head_meta`]).
pub fn parse(html: &str) -> TextModel {
    let document = Html::parse_document(html);
    let mut model = TextModel::build(blocks_of(&document));
    let head = head_meta(&document);
    if let Some(url) = head.declared_value("canonical")
        && let quarb::Value::Str(u) = url
    {
        model.set_document_url(&u);
    }
    // `<base href>`: the base relative targets join against, itself
    // relative to the document's URL when written so (Parsoid
    // writes `//host/wiki/`).
    if let Some(b) = base_href(&document) {
        let joined = match head.declared_value("canonical") {
            Some(quarb::Value::Str(u)) => url::Url::parse(&u)
                .ok()
                .and_then(|u| u.join(&b).ok())
                .map(|u| u.to_string()),
            _ => None,
        };
        model.set_link_base(joined.as_deref().unwrap_or(&b));
    }
    model.set_head_meta(head);
    model
}

/// The document's `<base href>`, if it declares one.
pub fn base_href(document: &Html) -> Option<String> {
    let sel = Selector::parse("head base[href]").ok()?;
    let b = document.select(&sel).next()?.value().attr("href")?.trim();
    (!b.is_empty()).then(|| b.to_string())
}

/// The page's declared identity, from the standard vocabularies a
/// head carries — read, never guessed:
///
/// - every `<meta name=… content=…>` / `<meta property=… content=…>`
///   verbatim, plus `title`, the root's `lang`, and the canonical
///   link: the fields of the record `::head` (`::head:description`,
///   `::head:"og:type"`; a name declared more than once a list);
/// - a JSON-LD block as it is written, one nested record under the
///   field `ld` (`::head:ld:author:name`, `::head:ld:"@type"`);
///   several blocks, the list of them;
/// - the curated core: tags from `keywords` (comma-split),
///   `article:tag`, `rel="tag"` links, and JSON-LD `keywords`;
///   the category from `article:section` else JSON-LD
///   `articleSection`; `description` (`description`, `og:description`,
///   JSON-LD); `author` (`author`, `DC.creator`, `article:author`,
///   JSON-LD `author.name`); `published` / `modified` as instants
///   from `article:published_time` / `article:modified_time`,
///   `DC.date`, and JSON-LD `datePublished` / `dateModified`.
pub fn head_meta(document: &Html) -> HeadMeta {
    use scraper::Selector;
    let sel = |s: &str| Selector::parse(s).expect("static selector");
    let mut h = HeadMeta {
        // a page has a head, whatever stands in it
        present: true,
        ..HeadMeta::default()
    };
    if let Some(t) = document.select(&sel("head > title")).next() {
        let t = quarb_text::normalize_ws(&t.text().collect::<String>());
        if !t.is_empty() {
            h.declare("title", &t);
            h.title = Some(t);
        }
    }
    if let Some(lang) = document.root_element().value().attr("lang") {
        h.declare("lang", lang);
        h.lang = Some(quarb_text::normalize_ws(lang)).filter(|l| !l.is_empty());
    }
    if let Some(c) = document
        .select(&sel(r#"link[rel="canonical"]"#))
        .find_map(|l| l.value().attr("href"))
    {
        h.declare("canonical", c);
    }
    // meta name= / property=, verbatim, in document order.
    for m in document.select(&sel("meta[content]")) {
        let v = m.value();
        let Some(content) = v.attr("content") else {
            continue;
        };
        let Some(name) = v.attr("name").or_else(|| v.attr("property")) else {
            continue;
        };
        h.declare(name, content);
    }
    for a in document.select(&sel(r#"a[rel~="tag"]"#)) {
        let t = quarb_text::normalize_ws(&a.text().collect::<String>());
        if !t.is_empty() {
            h.declare("rel:tag", &t);
        }
    }
    // JSON-LD: the block as written, a nested record under `ld`;
    // the curated core reads its top level and one level down.
    let mut ld: Vec<serde_json::Value> = Vec::new();
    for script in document.select(&sel(r#"script[type="application/ld+json"]"#)) {
        let text = script.text().collect::<String>();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        match v {
            serde_json::Value::Array(items) => ld.extend(items),
            other => ld.push(other),
        }
    }
    // what the blocks say, flat, for the curated core alone
    let mut said = HeadMeta::default();
    for item in &ld {
        let Some(obj) = item.as_object() else {
            continue;
        };
        for (k, v) in obj {
            if k == "@context" {
                continue;
            }
            declare_ld(&mut said, &format!("schema:{k}"), v);
        }
    }
    // the record's order is the head's: the declarations as they
    // stand, the block after them
    let record = match ld.len() {
        0 => None,
        1 => Some(ld_value(&ld[0])),
        _ => Some(quarb::Value::list(ld.iter().map(ld_value).collect())),
    };
    if let Some(block) = record {
        let names: Vec<String> = h.declared.iter().map(|(k, _)| k.clone()).collect();
        for name in names {
            if let Some(v) = h.declared_value(&name) {
                h.typed.push((name, v));
            }
        }
        h.typed.push(("ld".to_string(), block));
    }
    // The curated core.
    let first = |h: &HeadMeta, names: &[&str]| -> Option<String> {
        names.iter().find_map(|n| {
            h.declared
                .iter()
                .chain(said.declared.iter())
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .and_then(|(_, vs)| vs.first().cloned())
        })
    };
    let all = |h: &HeadMeta, name: &str| -> Vec<String> {
        h.declared
            .iter()
            .chain(said.declared.iter())
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .flat_map(|(_, vs)| vs.iter().cloned())
            .collect()
    };
    let mut tags: Vec<String> = Vec::new();
    for kw in all(&h, "keywords")
        .iter()
        .chain(all(&h, "schema:keywords").iter())
    {
        tags.extend(kw.split(',').map(str::to_string));
    }
    tags.extend(all(&h, "article:tag"));
    tags.extend(all(&h, "rel:tag"));
    for t in tags {
        h.tag(&t);
    }
    h.category = first(&h, &["article:section", "schema:articleSection"]);
    h.description = first(&h, &["description", "og:description", "schema:description"]);
    h.author = first(
        &h,
        &[
            "author",
            "DC.creator",
            "dc.creator",
            "article:author",
            "schema:author.name",
            "schema:author",
        ],
    );
    h.published = first(
        &h,
        &[
            "article:published_time",
            "DC.date",
            "dc.date",
            "schema:datePublished",
        ],
    )
    .and_then(|s| instant(&s));
    h.modified =
        first(&h, &["article:modified_time", "schema:dateModified"]).and_then(|s| instant(&s));
    if h.title.is_none() {
        h.title = first(&h, &["og:title", "schema:headline", "schema:name"]);
    }
    h
}

/// A JSON-LD value as a value of the record: an object a record
/// with its members as written, an array a list.
fn ld_value(v: &serde_json::Value) -> quarb::Value {
    use quarb::Value;
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => n.as_f64().map_or(Value::Null, Value::Float),
        },
        serde_json::Value::String(s) => Value::Str(s.clone()),
        serde_json::Value::Array(items) => Value::list(items.iter().map(ld_value).collect()),
        serde_json::Value::Object(obj) => {
            Value::record(obj.iter().map(|(k, v)| (k.clone(), ld_value(v))).collect())
        }
    }
}

/// Flatten a JSON-LD value one level: scalars and arrays of
/// scalars declare under `name`, an object's scalar members under
/// `name.member`.
fn declare_ld(h: &mut HeadMeta, name: &str, v: &serde_json::Value) {
    match v {
        serde_json::Value::String(s) => h.declare(name, s),
        serde_json::Value::Number(n) => h.declare(name, &n.to_string()),
        serde_json::Value::Bool(b) => h.declare(name, if *b { "true" } else { "false" }),
        serde_json::Value::Array(items) => {
            for item in items {
                declare_ld(h, name, item);
            }
        }
        serde_json::Value::Object(obj) => {
            for (k, inner) in obj {
                if !inner.is_object() && !inner.is_array() {
                    declare_ld(h, &format!("{name}.{k}"), inner);
                }
            }
        }
        serde_json::Value::Null => {}
    }
}

/// When a page's declared date says: an ISO-8601 timestamp or a bare
/// date the instant (a publication date is a moment on the timeline,
/// not a name), a year or a year and month the calendar period
/// ([`HeadMeta::when`]).
pub fn instant(s: &str) -> Option<quarb::Value> {
    HeadMeta::when(s)
}

/// The event stream `parse` builds from — exposed for testing and
/// composition.
pub fn blocks(html: &str) -> Vec<Block> {
    blocks_of(&Html::parse_document(html))
}

fn blocks_of(document: &Html) -> Vec<Block> {
    let mut out = Vec::new();
    let mut run = String::new();
    // What was met in the run, each with its place in it, a
    // callout, a link, a stretch of code: emitted after the run's
    // block ([`flush`]).
    let mut met: Vec<Met> = Vec::new();
    // Synthetic pairing onyms for id-less marginalia asides.
    let mut aside_seq = 0usize;

    // Explicit work stack (children pushed reversed, popped in
    // document order) so pathologically deep markup cannot
    // overflow the call stack.
    let mut stack: Vec<Work> = vec![Work::El(document.root_element())];
    while let Some(work) = stack.pop() {
        match work {
            Work::Text(text) => run.push_str(&text),
            Work::Flush => flush(&mut run, &mut met, &mut out),
            Work::Open { kind, lemma, marks } => {
                flush(&mut run, &mut met, &mut out);
                out.push(Block::Open { kind, lemma });
                // the links and the code of the term, each at its
                // place in the lemma
                if !marks.is_empty() {
                    out.push(Block::AtPart { part: Part::Lemma });
                    emit_notes(marks, true, &mut out, &mut aside_seq);
                }
            }
            Work::Close { hypograph } => {
                flush(&mut run, &mut met, &mut out);
                out.push(Block::Close { hypograph });
            }
            Work::El(el) => element(el, &mut run, &mut met, &mut out, &mut stack, &mut aside_seq),
        }
    }
    flush(&mut run, &mut met, &mut out);
    out
}

enum Work<'a> {
    El(ElementRef<'a>),
    Text(String),
    Flush,
    Open {
        kind: Container,
        lemma: Option<String>,
        /// The links and the code met in the lemma, placed in it.
        marks: Vec<Note>,
    },
    Close {
        hypograph: Option<String>,
    },
}

/// What a run of bare text met beside its text, with its place in
/// the run: a callout's onym, a link's (target, text), a stretch of
/// code's two ends.
enum Met {
    Callout(String, u32),
    Link(String, String, u32),
    Code(u32, u32),
}

/// Elements whose entire subtree is soup at the text level.
const SKIP: &[&str] = &[
    "head", "script", "style", "noscript", "template", "nav", "header", "footer", "aside", "form",
    "button", "select", "input", "textarea", "label", "iframe", "svg", "math", "img", "picture",
    "video", "audio", "canvas", "object", "map", "colgroup", "col",
];

/// ARIA landmark roles that mark chrome, whatever the element —
/// the standards-level equivalent of the SKIP tags.
const CHROME_ROLES: &[&str] = &[
    "navigation",
    "banner",
    "contentinfo",
    "search",
    "complementary",
    "menu",
    "menubar",
    "toolbar",
    "presentation",
    "none",
];

/// Ruling #35 — the declared note vocabularies: EPUB's
/// `epub:type` (noteref / footnote / endnote / rearnote, plus
/// marginalia for the aside family) and W3C DPUB-ARIA's `role`
/// (doc-noteref / doc-footnote / doc-endnote). All are cited,
/// standards-declared vocabularies — never a guess from markup
/// shape (Tufte-style sidenote CLASSES are exactly the
/// guessing this rules out).
enum NoteKind {
    /// An in-text callout; the onym is the target fragment. The
    /// vocabulary declares no family on the callout — the model
    /// settles it from the body the reference reaches.
    Ref(String),
    /// A note body; the onym is the element's own id, the family
    /// the one its vocabulary word names.
    Body(String, NoteFamily),
}

fn note_kind(el: ElementRef) -> Option<NoteKind> {
    let has = |attr: &str, words: &[&str]| {
        el.value()
            .attr(attr)
            .is_some_and(|v| v.split_whitespace().any(|w| words.contains(&w)))
    };
    if has("epub:type", &["noteref"]) || has("role", &["doc-noteref"]) {
        let onym = el
            .value()
            .attr("href")
            .and_then(|h| h.split('#').nth(1))
            .map(str::to_string)
            .unwrap_or_default();
        return Some(NoteKind::Ref(onym));
    }
    if has(
        "epub:type",
        &["footnote", "endnote", "rearnote", "marginalia"],
    ) || has("role", &["doc-footnote", "doc-endnote"])
    {
        let onym = el.value().attr("id").unwrap_or_default().to_string();
        // endnote and rearnote (EPUB) / doc-endnote (DPUB-ARIA)
        // name the endnote family; marginalia the aside family
        // (anchored content, not apparatus); footnote words the
        // rest.
        let family = if has("epub:type", &["marginalia"]) {
            NoteFamily::Aside
        } else if has("epub:type", &["endnote", "rearnote"]) || has("role", &["doc-endnote"]) {
            NoteFamily::Endnote
        } else {
            NoteFamily::Footnote
        };
        return Some(NoteKind::Body(onym, family));
    }
    None
}

/// Whether an element is chrome by its ARIA surface: a chrome
/// landmark role, or hidden from assistive readers outright.
fn aria_chrome(el: ElementRef) -> bool {
    if el.value().attr("aria-hidden") == Some("true") {
        return true;
    }
    el.value()
        .attr("role")
        .is_some_and(|r| CHROME_ROLES.contains(&r))
}

/// Structural wrappers walked transparently: their flow content is
/// kept, the wrapper leaves no node. A wrapper boundary breaks an
/// inline run.
const TRANSPARENT: &[&str] = &[
    "html", "body", "div", "section", "article", "main", "hgroup", "details", "dialog", "address",
    "fieldset", "center", "tbody", "thead", "tfoot", "tr", "td", "th",
];

/// Block elements read as plain paragraphs.
const P_LIKE: &[&str] = &[
    "p",
    "figcaption",
    "dt",
    "dd",
    "summary",
    "legend",
    "caption",
];

fn element<'a>(
    el: ElementRef<'a>,
    run: &mut String,
    met: &mut Vec<Met>,
    out: &mut Vec<Block>,
    stack: &mut Vec<Work<'a>>,
    aside_seq: &mut usize,
) {
    let tag = el.value().name();
    if let Some(kind) = note_kind(el) {
        match kind {
            // A callout in a run of bare text stands in the run, at
            // the place the text read so far ends, and is emitted
            // after the run's block. (It closed the run where it
            // stood: `<div>word<a role="doc-noteref">1</a>, more</div>`
            // read as two paragraphs, `word` and `, more`.)
            NoteKind::Ref(onym) => met.push(Met::Callout(onym, run.len() as u32)),
            NoteKind::Body(mut onym, family) => {
                flush(run, met, out);
                // An aside's flow position IS its anchor: emit
                // the insertion-point deixis here, the body goes
                // to the document end like every family's
                // (litogramma's construction). An id-less body
                // gets a synthetic pairing onym.
                if family == NoteFamily::Aside {
                    if onym.is_empty() {
                        *aside_seq += 1;
                        onym = format!("m{aside_seq}");
                    }
                    out.push(Block::NoteRef {
                        onym: onym.clone(),
                        family: Some(NoteFamily::Aside),
                        margin: false,
                        at: None,
                    });
                }
                out.push(Block::Open {
                    kind: Container::Note {
                        onym,
                        family,
                        margin: false,
                    },
                    lemma: None,
                });
                stack.push(Work::Close { hypograph: None });
                push_children(el.children().rev().collect(), stack);
            }
        }
        return;
    }
    match tag {
        _ if SKIP.contains(&tag) || aria_chrome(el) => {}
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            flush(run, met, out);
            let mut notes = Vec::new();
            // (handed as read: the lowering folds its white space,
            // and a callout's place with it)
            let lemma = text_and_notes_raw(el, &mut notes);
            let placed = !lemma.trim().is_empty();
            out.push(Block::Heading {
                level: tag[1..].parse().unwrap(),
                lemma,
            });
            // A heading's id labels the section it opens — the
            // block-style bearer.
            emit_label(el, out);
            emit_notes(notes, placed, out, aside_seq);
        }
        _ if P_LIKE.contains(&tag) => {
            flush(run, met, out);
            let mut notes = Vec::new();
            let text = text_and_notes_raw(el, &mut notes);
            let placed = !text.trim().is_empty();
            out.push(Block::Paragraph { text });
            // A block element's own id names the block — the
            // html-id / attached-\label parity rule.
            emit_label(el, out);
            emit_notes(notes, placed, out, aside_seq);
        }
        "blockquote" => {
            flush(run, met, out);
            out.push(Block::Open {
                kind: Container::Blockquote,
                lemma: None,
            });
            emit_label(el, out);
            let (children, hypograph) = quote_content(el);
            stack.push(Work::Close { hypograph });
            push_children(children, stack);
        }
        "figure" => {
            flush(run, met, out);
            let quote = child_by_tag(el, "blockquote");
            let caption = child_by_tag(el, "figcaption");
            match (quote, caption) {
                (Some(quote), Some(caption)) => {
                    // A figure-wrapped quotation: the figcaption is
                    // the attribution.
                    out.push(Block::Open {
                        kind: Container::Blockquote,
                        lemma: None,
                    });
                    let (children, inner) = quote_content(quote);
                    stack.push(Work::Close {
                        hypograph: inner.or(Some(text_of(caption))),
                    });
                    push_children(children, stack);
                }
                _ => {
                    stack.push(Work::Flush);
                    push_children(el.children().collect(), stack);
                }
            }
        }
        "ul" => open_list(el, Container::UnorderedList, stack, run, met, out),
        "ol" => {
            let start = el
                .value()
                .attr("start")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            open_list(el, Container::OrderedList { start }, stack, run, met, out);
        }
        "dl" => {
            flush(run, met, out);
            out.push(Block::Open {
                kind: Container::UnorderedList,
                lemma: None,
            });
            stack.push(Work::Close { hypograph: None });
            for (terms, marks, dds) in dl_groups(el).into_iter().rev() {
                stack.push(Work::Close { hypograph: None });
                for dd in dds.into_iter().rev() {
                    push_children(dd, stack);
                    stack.push(Work::Flush);
                }
                stack.push(Work::Open {
                    kind: Container::Item,
                    lemma: Some(terms),
                    marks,
                });
            }
        }
        "li" => {
            flush(run, met, out);
            out.push(Block::Open {
                kind: Container::Item,
                lemma: None,
            });
            stack.push(Work::Close { hypograph: None });
            push_children(el.children().collect(), stack);
        }
        "pre" => {
            flush(run, met, out);
            // (a note marked in the block is the block's, with no
            // place: it was dropped with the markup)
            let mut notes = Vec::new();
            let text = text_and_notes_raw(el, &mut notes);
            let notes = callouts_of(notes, &text);
            out.push(Block::Verbatim {
                lang: verbatim_lang(el),
                text,
            });
            emit_notes(notes, false, out, aside_seq);
            emit_label(el, out);
        }
        "table" => {
            flush(run, met, out);
            let (table, noted) = table_block(el);
            out.push(table);
            // the callouts of its cells, each filed on its cell (row 0:
            // on the table, where the cell is no node)
            for (row, cell, notes) in noted {
                out.push(Block::AtCell { row, cell });
                emit_notes(notes, row > 0, out, aside_seq);
            }
        }
        "hr" => flush(run, met, out),
        "br" => run.push(' '),
        _ if TRANSPARENT.contains(&tag) => {
            stack.push(Work::Flush);
            push_children(el.children().collect(), stack);
        }
        // Everything else is inline: flatten to text, and keep the
        // links and the code met in it, each at its place in the
        // run (the user's ruling of 2026-12-08, AS152: "the HTML
        // text reading keeps inline code and links wherever they
        // stand"). A list item's or a definition's bare text is
        // such a run, and its links were dropped with the markup:
        // a list of links read as a list of words.
        _ => {
            let base = run.len() as u32;
            let mut notes = Vec::new();
            let text = text_and_notes_raw(el, &mut notes);
            // (the element itself, where it is the link or the code:
            // the walk above reads what stands inside it)
            if tag == "a"
                && let Some(href) = el.value().attr("href")
                && !href.trim().is_empty()
            {
                met.push(Met::Link(href.trim().to_string(), text.clone(), base));
            }
            if tag == "code" {
                met.push(Met::Code(base, base + text.len() as u32));
            }
            for note in notes {
                match note {
                    Note::Link(target, words, at) => met.push(Met::Link(target, words, base + at)),
                    Note::Code(lo, hi) => met.push(Met::Code(base + lo, base + hi)),
                    // (a callout or an id inside inline markup of a
                    // bare run is not read, as before)
                    Note::Ref(..) | Note::Body(..) | Note::Point(..) => {}
                }
            }
            run.push_str(&text);
        }
    }
}

/// Push DOM children (elements and text nodes) reversed, so they
/// pop in document order.
fn push_children<'a>(children: Vec<NodeRef<'a, DomNode>>, stack: &mut Vec<Work<'a>>) {
    for child in children.into_iter().rev() {
        if let Some(el) = ElementRef::wrap(child) {
            stack.push(Work::El(el));
        } else if let DomNode::Text(text) = child.value() {
            stack.push(Work::Text(text.to_string()));
        }
    }
}

/// A `dl`'s term groups: each run of `dt`s (terms joined with
/// `, `) paired with its following `dd`s' content children, one
/// batch per `dd` — HTML's serialization of "items with lemmas",
/// regrouped.
type DdBatches<'a> = Vec<Vec<NodeRef<'a, DomNode>>>;
fn dl_groups<'a>(el: ElementRef<'a>) -> Vec<(String, Vec<Note>, DdBatches<'a>)> {
    let mut groups: Vec<(String, Vec<Note>, DdBatches<'a>)> = Vec::new();
    // the terms of the group being read, each with the links and the
    // code met in it, placed in the term's own text as folded
    let mut terms: Vec<(String, Vec<Note>)> = Vec::new();
    // A term: its text, and its links and code with their places.
    fn term(dt: ElementRef) -> (String, Vec<Note>) {
        let mut notes = Vec::new();
        let read = text_and_notes_raw(dt, &mut notes);
        let marks = marks_of(notes, &read);
        (quarb_text::normalize_ws(&read), marks)
    }
    // The lemma the terms make, joined, and their marks moved to
    // their places in it.
    fn joined(terms: &mut Vec<(String, Vec<Note>)>) -> (String, Vec<Note>) {
        let mut lemma = String::new();
        let mut marks = Vec::new();
        for (text, notes) in terms.drain(..) {
            if !lemma.is_empty() {
                lemma.push_str(", ");
            }
            let base = lemma.len() as u32;
            lemma.push_str(&text);
            marks.extend(notes.into_iter().map(|n| match n {
                Note::Link(target, words, at) => Note::Link(target, words, base + at),
                Note::Code(lo, hi) => Note::Code(base + lo, base + hi),
                other => other,
            }));
        }
        (lemma, marks)
    }
    let close = |terms: &mut Vec<(String, Vec<Note>)>,
                 groups: &mut Vec<(String, Vec<Note>, DdBatches<'a>)>| {
        if !terms.is_empty() {
            let (lemma, marks) = joined(terms);
            groups.push((lemma, marks, Vec::new()));
        }
    };
    for child in el.children() {
        let Some(cel) = ElementRef::wrap(child) else {
            continue;
        };
        match cel.value().name() {
            "dt" => terms.push(term(cel)),
            "dd" => {
                close(&mut terms, &mut groups);
                if let Some((_, _, dds)) = groups.last_mut() {
                    dds.push(cel.children().collect());
                }
            }
            // div wrappers around dt/dd groups are legal HTML
            "div" => {
                for inner in cel.children() {
                    if let Some(iel) = ElementRef::wrap(inner) {
                        match iel.value().name() {
                            "dt" => terms.push(term(iel)),
                            "dd" => {
                                close(&mut terms, &mut groups);
                                if let Some((_, _, dds)) = groups.last_mut() {
                                    dds.push(iel.children().collect());
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    close(&mut terms, &mut groups);
    groups
}

/// The first direct child element with `tag`, if any.
fn child_by_tag<'a>(el: ElementRef<'a>, tag: &str) -> Option<ElementRef<'a>> {
    el.children()
        .filter_map(ElementRef::wrap)
        .find(|c| c.value().name() == tag)
}

/// A blockquote's content children and its attribution: the last
/// direct `cite`/`footer` child, removed from the content.
fn quote_content<'a>(el: ElementRef<'a>) -> (Vec<NodeRef<'a, DomNode>>, Option<String>) {
    let mut hypograph = None;
    let mut attribution_id = None;
    for child in el.children() {
        if let Some(c) = ElementRef::wrap(child)
            && matches!(c.value().name(), "cite" | "footer")
        {
            hypograph = Some(text_of(c));
            attribution_id = Some(child.id());
        }
    }
    let children = el
        .children()
        .filter(|c| Some(c.id()) != attribution_id)
        .collect();
    (children, hypograph)
}

fn open_list<'a>(
    el: ElementRef<'a>,
    kind: Container,
    stack: &mut Vec<Work<'a>>,
    run: &mut String,
    met: &mut Vec<Met>,
    out: &mut Vec<Block>,
) {
    flush(run, met, out);
    out.push(Block::Open { kind, lemma: None });
    stack.push(Work::Close { hypograph: None });
    push_children(el.children().collect(), stack);
}

/// The language of a `pre` block, from a `language-*` class on the
/// `pre` itself or a direct `code` child.
fn verbatim_lang(el: ElementRef) -> Option<String> {
    let mut candidates = vec![el];
    candidates.extend(el.children().filter_map(ElementRef::wrap));
    for c in candidates {
        if let Some(class) = c.value().attr("class") {
            for word in class.split_whitespace() {
                if let Some(lang) = word.strip_prefix("language-")
                    && !lang.is_empty()
                {
                    return Some(lang.to_string());
                }
            }
        }
    }
    None
}

/// Lower a `table` element: caption, a header row (from `thead` or
/// a leading all-`th` row of two or more cells), and the data
/// rows. Two shapes beyond the plain grid are recognized:
///
/// - a **leading single-`th` row** is the table's title (a
///   Wikipedia-infobox convention): it becomes the lemma when no
///   `<caption>` claimed it;
/// - a **row-label row** (`th` first, then `td`s) carries its
///   label onto the first value — `Date: 2 November 1932` — the
///   row-wise mirror of the column-header prefix; a lone mid-table
///   `th` stays a bare line (a subheading within the table).
///
/// Cell text is flattened; the nested-list denormalization is
/// `quarb-text`'s.
fn table_block(el: ElementRef) -> (Block, Vec<(usize, usize, Vec<Note>)>) {
    let mut lemma = None;
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    // The notes met in a cell (a callout, an inline body: a cell's
    // links and ids are not read), by the cell's row among the rows
    // handed over and its place in the row, both from one; row 0
    // where the cell is no node, a header's or the title's. (They
    // were dropped with the cell's markup: the note stood cited by
    // nothing.)
    let mut met: Vec<(usize, usize, Vec<Note>)> = Vec::new();

    let mut table_rows: Vec<(ElementRef, bool)> = Vec::new();
    for child in el.children().filter_map(ElementRef::wrap) {
        match child.value().name() {
            // (the title's notes are the table's, with no place:
            // they were dropped with its markup)
            "caption" => {
                let mut notes = Vec::new();
                let read = text_and_notes_raw(child, &mut notes);
                let notes = callouts_of(notes, &read);
                if !notes.is_empty() {
                    met.push((0, 0, notes));
                }
                lemma = Some(quarb_text::normalize_ws(&read));
            }
            "tr" => table_rows.push((child, false)),
            "thead" | "tbody" | "tfoot" => {
                let in_head = child.value().name() == "thead";
                for tr in child.children().filter_map(ElementRef::wrap) {
                    if tr.value().name() == "tr" {
                        table_rows.push((tr, in_head));
                    }
                }
            }
            _ => {}
        }
    }

    // A cell's spans, clamped as the HTML standard clamps them.
    let span = |cell: ElementRef, name: &str, max: u32| -> u16 {
        cell.value()
            .attr(name)
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(1, |n| n.clamp(1, max) as u16)
    };
    // The header rows, laid out by their spans as the table lays its
    // rows out: the last of them names the columns (a two-row header
    // whose first row spans, `Traffic` over `2022` and `2023`, names
    // them by the second). `covered[j]` is the rows a span from a
    // row above still fills in column `j`, with its text.
    let mut header_grid: Vec<Vec<String>> = Vec::new();
    let mut covered: Vec<(u16, String)> = Vec::new();
    fn take_covered(line: &mut Vec<String>, covered: &mut [(u16, String)]) {
        while line.len() < covered.len() && covered[line.len()].0 > 0 {
            let j = line.len();
            covered[j].0 -= 1;
            line.push(covered[j].1.clone());
        }
    }

    let mut first = true;
    for (tr, in_head) in table_rows {
        // (is_th, text, colspan, rowspan) per cell, in order, and
        // each cell's notes, their places moved to the text as
        // folded.
        let mut noted: Vec<Vec<Note>> = Vec::new();
        let cells: Vec<(bool, String, u16, u16)> = tr
            .children()
            .filter_map(ElementRef::wrap)
            .filter_map(|cell| {
                let th = match cell.value().name() {
                    "th" => true,
                    "td" => false,
                    _ => return None,
                };
                let mut notes = Vec::new();
                let read = cell_text_and_notes(cell, &mut notes);
                noted.push(cell_notes(notes, &read));
                Some((
                    th,
                    quarb_text::normalize_ws(&read),
                    span(cell, "colspan", 1000),
                    span(cell, "rowspan", 65534),
                ))
            })
            .collect();
        if cells.is_empty() {
            continue;
        }
        // file a cell's notes: on the cell at `place` of the row just
        // handed over, or on the table
        let file = |met: &mut Vec<(usize, usize, Vec<Note>)>,
                    row: usize,
                    place: usize,
                    notes: Vec<Note>| {
            if !notes.is_empty() {
                met.push((row, place, notes));
            }
        };
        let all_th = cells.iter().all(|(th, ..)| *th);
        // A leading lone th is the table's title.
        if first && all_th && cells.len() == 1 {
            let notes = noted.pop().unwrap_or_default();
            if lemma.is_none() {
                lemma = Some(cells[0].1.clone());
                file(&mut met, 0, 0, notes);
            } else {
                rows.push(vec![Cell::new(None, cells[0].1.clone())]);
                file(&mut met, rows.len(), 1, notes);
            }
            first = false;
            continue;
        }
        first = false;
        // The th rows of two or more cells, and the rows of a thead,
        // before any data row are the header rows.
        if (all_th && cells.len() > 1 || in_head) && rows.is_empty() {
            let mut line: Vec<String> = Vec::new();
            for (_, text, across, down) in &cells {
                take_covered(&mut line, &mut covered);
                for _ in 0..*across {
                    let j = line.len();
                    line.push(text.clone());
                    if covered.len() <= j {
                        covered.resize(j + 1, (0, String::new()));
                    }
                    covered[j] = (down - 1, text.clone());
                }
            }
            take_covered(&mut line, &mut covered);
            header_grid.push(line);
            for notes in noted {
                file(&mut met, 0, 0, notes);
            }
            continue;
        }
        // A row-label row of a table with no header row: th first, td
        // values follow, and each value is named by the label (an
        // infobox's `Date: 2 November 1932`). Every cell of the row
        // carries the label, an empty one too, which keeps its place
        // among the label's values. A label whose cells are all
        // empty stands as bare text, a head cell. In a table that has a header
        // row the th is a cell of its own, the row's header, under
        // the first column: it was taken for the label there too,
        // and the cells after it for the columns one to their left.
        // (An empty header cell is no label: its row is handed over
        // as it is written, a plain row.)
        if header_grid.is_empty()
            && cells.len() > 1
            && cells[0].0
            && !cells[0].1.is_empty()
            && cells[1..].iter().all(|(th, ..)| !th)
        {
            let label = &cells[0].1;
            let mut out = Vec::new();
            let mut noted = noted.into_iter();
            // (the label's notes: the first cell's where the label
            // stands as its text, the table's where it is its lemma)
            let of_the_label = noted.next().unwrap_or_default();
            let mut label_is_text = false;
            // A label whose cells are all empty: the label, a head
            // cell, and its cells after it, as the row is written.
            // (The label stood in the first cell's place, and a
            // table of such rows lost a column.) Whatever marks its
            // empty cells hold are the label's cell's.
            let alone = !label.is_empty() && cells[1..].iter().all(|(_, t, ..)| t.is_empty());
            if alone {
                label_is_text = true;
                out.push(Cell {
                    head: true,
                    ..Cell::new(None, label.clone())
                });
            }
            for (_, t, across, down) in cells[1..].iter() {
                out.push(Cell {
                    label: (!alone).then(|| label.clone()),
                    text: t.clone(),
                    colspan: *across,
                    rowspan: *down,
                    head: false,
                });
            }
            rows.push(out);
            if label_is_text {
                file(&mut met, rows.len(), 1, of_the_label);
            } else {
                file(&mut met, 0, 0, of_the_label);
            }
            for (i, notes) in noted.enumerate() {
                file(&mut met, rows.len(), if alone { 1 } else { i + 1 }, notes);
            }
            continue;
        }
        rows.push(
            cells
                .into_iter()
                .map(|(th, t, across, down)| Cell {
                    label: None,
                    text: t,
                    colspan: across,
                    rowspan: down,
                    head: th,
                })
                .collect(),
        );
        for (i, notes) in noted.into_iter().enumerate() {
            file(&mut met, rows.len(), i + 1, notes);
        }
    }
    let headers = header_grid.pop();

    // the table's own first, then each cell's in reading order
    met.sort_by_key(|(row, _, _)| *row != 0);
    (
        Block::Table {
            lemma,
            headers,
            rows,
        },
        met,
    )
}

/// The notes of a table cell that are read: its callouts and inline
/// note bodies, its links and the code set in it, each place moved
/// from the cell's text as read to the text as folded
/// ([`quarb_text::normalized_offset`]), which is what a cell hands
/// over. (A cell's links were not read until 0.78: a table of links
/// read as a table of words.) An id met in a cell is not read.
fn cell_notes(notes: Vec<Note>, read: &str) -> Vec<Note> {
    let folded = |at: u32| quarb_text::normalized_offset(read, at as usize) as u32;
    notes
        .into_iter()
        .filter_map(|n| match n {
            Note::Ref(onym, at) => Some(Note::Ref(onym, folded(at))),
            Note::Body(onym, family, text, at) => Some(Note::Body(onym, family, text, folded(at))),
            Note::Link(target, text, at) => Some(Note::Link(target, text, folded(at))),
            Note::Code(lo, hi) => Some(Note::Code(folded(lo), folded(hi))),
            Note::Point(..) => None,
        })
        .collect()
}

/// The callouts and inline note bodies among `notes`, placed as
/// [`cell_notes`] places them: what is read of a verbatim block and
/// of a table's title, whose links and code are not.
fn callouts_of(notes: Vec<Note>, read: &str) -> Vec<Note> {
    cell_notes(notes, read)
        .into_iter()
        .filter(|n| matches!(n, Note::Ref(..) | Note::Body(..)))
        .collect()
}

/// The links and the code among `notes`, placed as [`cell_notes`]
/// places them: what is read of a term.
fn marks_of(notes: Vec<Note>, read: &str) -> Vec<Note> {
    cell_notes(notes, read)
        .into_iter()
        .filter(|n| matches!(n, Note::Link(..) | Note::Code(..)))
        .collect()
}

/// Subtree text, whitespace-normalized.
fn text_of(el: ElementRef) -> String {
    quarb_text::normalize_ws(&text_of_raw(el))
}

/// Subtree text as authored (verbatim blocks, inline runs — runs
/// are normalized at flush). Unlike `ElementRef::text`, text under
/// soup descendants is excluded — an inline `<style>` inside a
/// wrapper, an `aria-hidden` tooltip — so flattened prose carries
/// only what the reader sees.
fn text_of_raw(el: ElementRef) -> String {
    text_and_notes_raw(el, &mut Vec::new())
}

/// Like [`text_of_raw`], collecting the declared notes met in the
/// flow: a noteref contributes its onym and NO marker
/// text; an inline note body contributes (onym, its text) and is
/// excluded from the flow it interrupts.
fn text_and_notes_raw(el: ElementRef, notes: &mut Vec<Note>) -> String {
    text_and_notes_in(el, notes, false)
}

/// The text of a table cell with its notes: [`text_and_notes_raw`],
/// and the break between two blocks of the cell, and a line break, a
/// space (the Readings, "the blocks of one cell, two paragraphs, are
/// one text with a space between them"; `<p>sailor</p><p>narrator
/// </p>` read "sailornarrator").
fn cell_text_and_notes(el: ElementRef, notes: &mut Vec<Note>) -> String {
    text_and_notes_in(el, notes, true)
}

/// The elements whose edges break a cell's text.
const CELL_BLOCKS: &[&str] = &[
    "p",
    "div",
    "li",
    "ul",
    "ol",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "pre",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "figure",
    "figcaption",
    "address",
    "hr",
    "table",
    "tr",
];

fn text_and_notes_in(el: ElementRef, notes: &mut Vec<Note>, breaks: bool) -> String {
    // What is left to read: a node, the closing edge of a block
    // element, or the end of a `code` element that began where it
    // says.
    enum Next<'a> {
        Node(NodeRef<'a, DomNode>),
        BlockEnd,
        CodeEnd(u32),
    }
    let mut out = String::new();
    let mut stack: Vec<Next> = el.children().rev().map(Next::Node).collect();
    while let Some(next) = stack.pop() {
        let node = match next {
            Next::Node(node) => node,
            Next::BlockEnd => {
                out.push(' ');
                continue;
            }
            // what the page sets as code, the stretch of the text
            // read between its two tags
            Next::CodeEnd(from) => {
                if out.len() as u32 > from {
                    notes.push(Note::Code(from, out.len() as u32));
                }
                continue;
            }
        };
        if let Some(child) = ElementRef::wrap(node) {
            match note_kind(child) {
                Some(NoteKind::Ref(onym)) => {
                    notes.push(Note::Ref(onym, out.len() as u32));
                    continue;
                }
                Some(NoteKind::Body(onym, family)) => {
                    let text = text_of_raw(child);
                    notes.push(Note::Body(onym, family, text, out.len() as u32));
                    continue;
                }
                None => {}
            }
            if SKIP.contains(&child.value().name()) || aria_chrome(child) {
                continue;
            }
            // The reference vocabulary, met in flow: an inline id
            // bears a point anchor at this position; an anchor's
            // href is a mention (its text stays in the prose — a
            // link is prose that also points).
            if let Some(id) = child.value().attr("id")
                && !id.trim().is_empty()
            {
                notes.push(Note::Point(id.trim().to_string()));
            }
            if child.value().name() == "a"
                && let Some(href) = child.value().attr("href")
                && !href.trim().is_empty()
            {
                notes.push(Note::Link(
                    href.trim().to_string(),
                    text_of_raw(child),
                    out.len() as u32,
                ));
            }
            let name = child.value().name();
            if breaks && name == "br" {
                out.push(' ');
                continue;
            }
            if breaks && CELL_BLOCKS.contains(&name) {
                out.push(' ');
                stack.push(Next::BlockEnd);
            }
            if name == "code" {
                stack.push(Next::CodeEnd(out.len() as u32));
            }
            for c in child.children().rev() {
                stack.push(Next::Node(c));
            }
        } else if let DomNode::Text(text) = node.value() {
            out.push_str(text);
        }
    }
    out
}

/// A note met inside flow text, for the caller to emit after its
/// block: a callout's onym, or an inline body's (onym, text),
/// each with its place, the length of the flow text read before
/// it — plus the reference vocabulary met the same way: an
/// in-prose link's (href, text) and an inline id's point anchor.
enum Note {
    Ref(String, u32),
    Body(String, NoteFamily, String, u32),
    /// (href, text, the length of the flow text read before it)
    Link(String, String, u32),
    Point(String),
    /// What a `code` element holds: where its text begins and ends
    /// in the flow text read.
    Code(u32, u32),
}

/// A block element's own `id` labels the block just emitted —
/// the html-id / attached-\label parity rule.
fn emit_label(el: ElementRef, out: &mut Vec<Block>) {
    if let Some(id) = el.value().attr("id")
        && !id.trim().is_empty()
    {
        out.push(Block::Label {
            onym: id.trim().to_string(),
        });
    }
}

/// Emit what was met inside a block's flow text, after the block:
/// the marks first, in source order, each callout at its place where
/// the block has text of its own (`placed`), then the bodies of the
/// inline notes. (A body opens its note at the document end, and what
/// follows a body in the stream is filed on it: a callout met after
/// an inline body in one paragraph was the body's.)
fn emit_notes(notes: Vec<Note>, placed: bool, out: &mut Vec<Block>, aside_seq: &mut usize) {
    let mut bodies: Vec<(String, NoteFamily, String)> = Vec::new();
    for note in notes {
        match note {
            Note::Ref(onym, at) => out.push(Block::NoteRef {
                onym,
                family: None,
                margin: false,
                at: placed.then_some(at),
            }),
            Note::Link(target, text, at) => {
                let internal = target.starts_with('#');
                out.push(Block::Ref {
                    target,
                    text: Some(quarb_text::normalize_ws(&text)).filter(|t| !t.is_empty()),
                    internal,
                    // its place, where the block has text of its own
                    at: placed.then_some(at),
                });
            }
            Note::Point(onym) => out.push(Block::Anchor { onym }),
            // (a stretch of the block's own text: none where the
            // block has no text to mark)
            Note::Code(lo, hi) => {
                if placed {
                    out.push(Block::Code { lo, hi });
                }
            }
            Note::Body(mut onym, family, text, at) => {
                // Inline aside bodies anchor where they stood —
                // same synthesis as the element path.
                if family == NoteFamily::Aside {
                    if onym.is_empty() {
                        *aside_seq += 1;
                        onym = format!("m{aside_seq}");
                    }
                    out.push(Block::NoteRef {
                        onym: onym.clone(),
                        family: Some(NoteFamily::Aside),
                        margin: false,
                        at: placed.then_some(at),
                    });
                }
                bodies.push((onym, family, text));
            }
        }
    }
    for (onym, family, text) in bodies {
        out.push(Block::Open {
            kind: Container::Note {
                onym,
                family,
                margin: false,
            },
            lemma: None,
        });
        let text = quarb_text::normalize_ws(&text);
        if !text.is_empty() {
            out.push(Block::Text { text });
        }
        out.push(Block::Close { hypograph: None });
    }
}

/// Emit the run of bare text as its block, and after it what was met
/// in it, in the order met, each at its place: a callout, a link, a
/// stretch of code. A run of no text has no block: a callout met in
/// it is a block by itself, and the run is handed over empty to say
/// so (the lowering reads the callout as closing the block before
/// it, or as the container's where one has just opened). A link
/// with no text before or after it is a run of its own words, and
/// one with no word at all in a run of none, a linked picture alone
/// in its item, is not read: it has no block to be the link of.
fn flush(run: &mut String, met: &mut Vec<Met>, out: &mut Vec<Block>) {
    let text = !run.trim().is_empty();
    if text {
        out.push(Block::Text { text: run.clone() });
    } else if met.iter().any(|m| matches!(m, Met::Callout(..))) {
        out.push(Block::Text {
            text: String::new(),
        });
    }
    for mark in met.drain(..) {
        match mark {
            Met::Callout(onym, at) => out.push(Block::NoteRef {
                onym,
                family: None,
                margin: false,
                at: text.then_some(at),
            }),
            Met::Link(target, words, at) => {
                if !text {
                    continue;
                }
                let internal = target.starts_with('#');
                out.push(Block::Ref {
                    target,
                    text: Some(quarb_text::normalize_ws(&words)).filter(|t| !t.is_empty()),
                    internal,
                    at: Some(at),
                });
            }
            Met::Code(lo, hi) => {
                if text {
                    out.push(Block::Code { lo, hi });
                }
            }
        }
    }
    run.clear();
}
