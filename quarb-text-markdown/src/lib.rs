//! Markdown adapter for the Quarb text level. Unlike the
//! DOM-level `quarb-markdown` (which renders to HTML and serves
//! `quarb-html`), this crate maps pulldown-cmark's event stream
//! onto the shared `quarb-text` vocabulary directly — heading
//! levels, list ordinals, and fence languages come from the
//! source, with no HTML round-trip.
//!
//! Adapter rules:
//!
//! - Headings arrive flat; `quarb-text` derives the enclosing
//!   section tree.
//! - Tight and loose lists differ as authored: a tight item's
//!   inline content becomes the item's own text, a loose item's
//!   paragraphs become child paragraphs.
//! - Fenced code becomes a verbatim block, language from the
//!   fence info string; pipe tables become [`Block::Table`]s
//!   (the syntactic header row as headers), denormalized to
//!   nested lists by `quarb-text`.
//! - Inline markup flattens to its text; image alt text and raw
//!   inline HTML are dropped; a footnote definition is a note
//!   body of the footnote family, its `[^name]` reference the
//!   callout that resolves to it.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use quarb_text::{Block, Container, HeadMeta, NoteFamily, TextModel};

/// Parse Markdown `text` and lower it to a text-level document.
///
/// A YAML header at the top (`---`, a mapping, `---` or `...`: a
/// note's front matter) is what the document declares about itself,
/// as an HTML head is: every key is a field of the document node's
/// record `::head` with its YAML type (`::head:year`; a header with
/// nothing in it is the empty record), and the curated core
/// as properties (`::title`, `::author`, `::tags`, `::published`),
/// the tags as traits too ([`HeadMeta::from_header`]). The header is
/// no part of the text: no rule, no heading, no paragraph.
pub fn parse(text: &str) -> TextModel {
    let Some((entries, body)) = quarb_yaml::front_matter(text) else {
        return TextModel::build(blocks(text));
    };
    // (the body's places count from the start of the text: the
    // header stands before it. Where the body is not the text's own
    // tail, no block knows its place.)
    let base = text.ends_with(body).then(|| text.len() - body.len());
    let mut model = TextModel::build(blocks_from(body, base));
    model.set_head_meta(HeadMeta::from_header(entries));
    model
}

/// Pandoc-style bracketed citations: every `@key` inside a
/// `[...]` group whose `@` sits at a citation boundary (the
/// group start, or after whitespace, `-`, `;`, or `(`) yields a
/// cit mark — `[@knuth84]`, `[see @a, p. 3; -@b]`. The bare
/// narrative `@key` is deliberately not read: outside pandoc's
/// own parser it is indistinguishable from emails and
/// @mentions, so the bracket is the unambiguous spelling. The
/// bracket text stays in the prose as authored. Each key comes
/// with its locator: the text after the key up to the next `;`
/// or the closing bracket (`[@key, I.1]` → `I.1`), a leading
/// comma dropped; pandoc's suffix, read as the pinpoint.
fn scan_citations(text: &str, cites: &mut Vec<(String, Option<String>)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '[' {
            i += 1;
            continue;
        }
        let Some(close) = chars[i + 1..].iter().position(|&c| c == ']') else {
            break;
        };
        let group = &chars[i + 1..i + 1 + close];
        let mut j = 0;
        while j < group.len() {
            if group[j] == '@'
                && (j == 0
                    || group[j - 1].is_whitespace()
                    || matches!(group[j - 1], '-' | ';' | '('))
                && let Some(key) = citation_key(&group[j + 1..])
            {
                let after = j + 1 + key.chars().count();
                let end = group[after..]
                    .iter()
                    .position(|&c| c == ';')
                    .map_or(group.len(), |e| after + e);
                let suffix: String = group[after..end].iter().collect();
                let locator = suffix.trim().trim_start_matches(',').trim().to_string();
                cites.push((key, Some(locator).filter(|l| !l.is_empty())));
                j = end;
                continue;
            }
            j += 1;
        }
        i += 1 + close + 1;
    }
}

/// A pandoc citation key: a letter, digit, or `_` first, then
/// alphanumerics with internal punctuation from the pandoc set —
/// each punctuation character must be followed by an
/// alphanumeric, so a trailing comma or period stays prose.
fn citation_key(rest: &[char]) -> Option<String> {
    let first = *rest.first()?;
    if !(first.is_alphanumeric() || first == '_') {
        return None;
    }
    let mut key = String::new();
    key.push(first);
    let mut i = 1;
    while i < rest.len() {
        let c = rest[i];
        if c.is_alphanumeric() || c == '_' {
            key.push(c);
            i += 1;
        } else if matches!(
            c,
            ':' | '.' | '#' | '$' | '%' | '&' | '-' | '+' | '?' | '<' | '>' | '~' | '/'
        ) && rest
            .get(i + 1)
            .is_some_and(|n| n.is_alphanumeric() || *n == '_')
        {
            key.push(c);
            i += 1;
        } else {
            break;
        }
    }
    Some(key)
}

/// Emit the block's citation marks after it, in source order.
fn drain_cites(cites: &mut Vec<(String, Option<String>)>, out: &mut Vec<Block>) {
    for (target, locator) in cites.drain(..) {
        out.push(Block::Cite { target, locator });
    }
}

/// Emit the block's mentions after it, in source order.
fn drain_refs(refs: &mut Vec<(String, String, bool, Option<u32>)>, out: &mut Vec<Block>) {
    for (target, text, internal, at) in refs.drain(..) {
        out.push(Block::Ref {
            target,
            text: Some(text).filter(|t| !t.is_empty()),
            internal,
            // where the link's text starts in its block's text
            at,
        });
    }
}

/// The event stream `parse` builds from — exposed for testing and
/// composition.
pub fn blocks(text: &str) -> Vec<Block> {
    blocks_from(text, Some(0))
}

/// [`blocks`], each block and each callout followed by where it
/// starts ([`Block::Source`]): the byte of `text` the parser read it
/// at, counted from `base`; none said where `base` is not known.
fn blocks_from(text: &str, base: Option<usize>) -> Vec<Block> {
    // (`:::offset`: the byte of the source the node starts at)
    let source = |out: &mut Vec<Block>, at: usize| {
        if let Some(base) = base {
            out.push(Block::Source {
                offset: (base + at) as u32,
            });
        }
    };
    let placed = |at: usize| base.map(|base| (base + at) as u32);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    let mut out = Vec::new();
    // Inline capture for the block being read (heading, paragraph,
    // code block, table cell) — these never nest in pulldown's
    // stream.
    let mut cap: Option<String> = None;
    // Uncaptured inline content (a tight list item's own text).
    let mut run = String::new();
    // Depth inside `Image` tags: alt text is not prose.
    let mut image = 0usize;
    let mut table: Option<TableState> = None;
    // Fence info of the open code block, taken at its end.
    let mut fence: Option<String> = None;
    // The marks met in the open block, emitted after it in source
    // order ([`Marks`]). `link_open` remembers where a link's text
    // began in the running capture.
    let mut marks = Marks::default();
    let mut link_open: Option<(String, usize)> = None;
    // The heading's `{#id}` attribute — the section's label.
    let mut heading_id: Option<String> = None;
    // The identifiers already given, for numbering a repeat.
    let mut slugs: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    // Where the block being captured began (a heading, a paragraph,
    // a code block, a table): said when the block is handed over.
    let mut began = 0usize;

    for (event, range) in Parser::new_ext(text, opts).into_offset_iter() {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { id, .. } => {
                    flush(&mut run, &mut marks, &mut out);
                    heading_id = id.map(|i| i.to_string());
                    cap = Some(String::new());
                    began = range.start;
                }
                Tag::Paragraph => {
                    flush(&mut run, &mut marks, &mut out);
                    cap = Some(String::new());
                    began = range.start;
                }
                Tag::Link { dest_url, .. } => {
                    let at = cap.as_ref().map_or(run.len(), String::len);
                    link_open = Some((dest_url.to_string(), at));
                }
                Tag::CodeBlock(kind) => {
                    flush(&mut run, &mut marks, &mut out);
                    fence = match kind {
                        CodeBlockKind::Fenced(info) => info
                            .split_whitespace()
                            .next()
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        CodeBlockKind::Indented => None,
                    };
                    cap = Some(String::new());
                    began = range.start;
                }
                Tag::BlockQuote(_) => {
                    flush(&mut run, &mut marks, &mut out);
                    out.push(Block::Open {
                        kind: Container::Blockquote,
                        lemma: None,
                    });
                    source(&mut out, range.start);
                }
                Tag::List(start) => {
                    flush(&mut run, &mut marks, &mut out);
                    let kind = match start {
                        Some(n) => Container::OrderedList { start: n as i64 },
                        None => Container::UnorderedList,
                    };
                    out.push(Block::Open { kind, lemma: None });
                    source(&mut out, range.start);
                }
                Tag::Item => {
                    flush(&mut run, &mut marks, &mut out);
                    out.push(Block::Open {
                        kind: Container::Item,
                        lemma: None,
                    });
                    source(&mut out, range.start);
                }
                Tag::Table(_) => {
                    flush(&mut run, &mut marks, &mut out);
                    table = Some(TableState {
                        began: range.start,
                        ..TableState::default()
                    });
                }
                Tag::TableHead => {
                    if let Some(t) = table.as_mut() {
                        t.in_head = true;
                        t.row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(t) = table.as_mut() {
                        t.row.clear();
                    }
                }
                Tag::TableCell => cap = Some(String::new()),
                Tag::Image { .. } => image += 1,
                // The footnote body: a note container of the
                // footnote family; its paragraphs flow inside.
                Tag::FootnoteDefinition(name) => {
                    flush(&mut run, &mut marks, &mut out);
                    out.push(Block::Open {
                        kind: Container::Note {
                            onym: name.to_string(),
                            family: NoteFamily::Footnote,
                            margin: false,
                        },
                        lemma: None,
                    });
                    source(&mut out, range.start);
                }
                // Emphasis, links, …: their inner text flows.
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(level) => {
                    let lemma = cap.take().unwrap_or_default();
                    scan_citations(&lemma, &mut marks.cites);
                    // The heading is a link's landing place: by its
                    // `{#id}` when it declares one, else by the
                    // identifier pandoc derives from its text.
                    let id = match heading_id.take() {
                        Some(id) => {
                            slugs.entry(id.clone()).or_insert(0);
                            id
                        }
                        None => {
                            let base = slug(&lemma);
                            match slugs.get_mut(&base) {
                                Some(n) => {
                                    *n += 1;
                                    format!("{base}-{n}")
                                }
                                None => {
                                    slugs.insert(base.clone(), 0);
                                    base
                                }
                            }
                        }
                    };
                    out.push(Block::Heading {
                        level: heading_level(level),
                        lemma,
                    });
                    source(&mut out, began);
                    out.push(Block::Label { onym: id });
                    marks.drain(&mut out);
                }
                TagEnd::Paragraph => {
                    let text = cap.take().unwrap_or_default();
                    scan_citations(&text, &mut marks.cites);
                    out.push(Block::Paragraph { text });
                    source(&mut out, began);
                    marks.drain(&mut out);
                }
                TagEnd::Link => {
                    if let Some((dest, at)) = link_open.take() {
                        let buf = cap.as_deref().unwrap_or(&run);
                        let text = buf.get(at..).unwrap_or_default().trim().to_string();
                        let internal = dest.starts_with('#');
                        // (a link that opens with white space starts
                        // after it)
                        let lead = buf.get(at..).map_or(0, |s| s.len() - s.trim_start().len());
                        marks
                            .refs
                            .push((dest, text, internal, Some((at + lead) as u32)));
                    }
                }
                TagEnd::CodeBlock => {
                    // Language recorded at Start; recover it from
                    // the pending fence info.
                    let text = cap.take().unwrap_or_default();
                    let lang = fence.take();
                    out.push(Block::Verbatim {
                        lang,
                        text: text.trim_end_matches('\n').to_string(),
                    });
                    source(&mut out, began);
                }
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => {
                    flush(&mut run, &mut marks, &mut out);
                    out.push(Block::Close { hypograph: None });
                }
                TagEnd::TableCell => {
                    if let Some(t) = table.as_mut() {
                        // the cell's marks are the cell's: a body
                        // row's by its number and the cell's place in
                        // it; a header cell is no node, and its marks
                        // are the table's, with no place (row 0)
                        let text = cap.take().unwrap_or_default();
                        // (a citation in the cell is a mark of the
                        // cell, as in a paragraph: text W4)
                        scan_citations(&text, &mut marks.cites);
                        if !marks.is_empty() {
                            let row = if t.in_head { 0 } else { t.rows.len() + 1 };
                            t.marks
                                .push((row, t.row.len() + 1, std::mem::take(&mut marks)));
                        }
                        t.row.push(text);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = table.as_mut() {
                        t.headers = Some(std::mem::take(&mut t.row));
                        t.in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = table.as_mut() {
                        let row = std::mem::take(&mut t.row);
                        t.rows.push(
                            row.into_iter()
                                .map(|text| quarb_text::Cell::new(None, text))
                                .collect(),
                        );
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = table.take() {
                        out.push(Block::Table {
                            lemma: None,
                            headers: t.headers,
                            rows: t.rows,
                        });
                        source(&mut out, t.began);
                        for (row, cell, mut met) in t.marks {
                            // A header cell is no node: its marks
                            // are the table's and have no place, and
                            // its code no text to mark. A body
                            // cell's reference answers its place in
                            // the cell's prose, as under the HTML
                            // reading (the user's ruling of
                            // 2026-12-08, AS157: the place was taken
                            // off every cell's reference here).
                            if row == 0 {
                                for c in met.callouts.iter_mut() {
                                    c.1 = None;
                                }
                                for r in met.refs.iter_mut() {
                                    r.3 = None;
                                }
                                met.codes.clear();
                            }
                            out.push(Block::AtCell { row, cell });
                            met.drain(&mut out);
                        }
                    }
                }
                TagEnd::Image => image = image.saturating_sub(1),
                TagEnd::FootnoteDefinition => {
                    flush(&mut run, &mut marks, &mut out);
                    out.push(Block::Close { hypograph: None });
                }
                _ => {}
            },
            Event::Text(t) => {
                if image == 0 {
                    sink(&mut cap, &mut run, &t);
                }
            }
            // Inline code, what stands between backticks: its words
            // flow in the block's text as before, and the stretch
            // they fill is a mark of the block (the user's ruling of
            // 2026-12-08, AS155: the Markdown reading keeps inline
            // code, as the HTML reading keeps `code`).
            Event::Code(t) => {
                if image == 0 {
                    let at = cap.as_ref().map_or(run.len(), String::len);
                    sink(&mut cap, &mut run, &t);
                    // (code that is white space alone marks no word
                    // of the block)
                    if !t.trim().is_empty() {
                        marks.codes.push((at as u32, (at + t.len()) as u32));
                    }
                }
            }
            Event::SoftBreak | Event::HardBreak => sink(&mut cap, &mut run, " "),
            Event::Rule => flush(&mut run, &mut marks, &mut out),
            // The callout: a footnote-family reference, no marker
            // text in the prose; its place is the length of the text
            // read so far in its block.
            Event::FootnoteReference(name) => {
                let at = cap.as_ref().map_or(run.len(), String::len);
                marks
                    .callouts
                    .push((name.to_string(), Some(at as u32), placed(range.start)));
            }
            // A line break written as markup in a table's cell,
            // `<br>`, `<br/>`, `<br />`: a space, as the Readings say
            // of a cell ("a line break and the break between two
            // blocks of a cell a space") and as the HTML reading
            // reads the same cell. (It was dropped with every other
            // raw element, and the words on its two sides read as
            // one: `The Iliad<br>The Odyssey` was "The IliadThe
            // Odyssey". Lang's finding of 2026-12-18, fix F41.)
            Event::InlineHtml(html) if table.is_some() && cap.is_some() && is_break(&html) => {
                sink(&mut cap, &mut run, " ")
            }
            // Raw HTML, task-list checkboxes, math: not prose.
            Event::Html(_)
            | Event::InlineHtml(_)
            | Event::TaskListMarker(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {}
        }
    }
    flush(&mut run, &mut marks, &mut out);
    // (marks with no text of their own block before the end)
    marks.drain(&mut out);
    out
}

#[derive(Default)]
struct TableState {
    /// Where the table begins in the text read.
    began: usize,
    in_head: bool,
    headers: Option<Vec<String>>,
    rows: Vec<Vec<quarb_text::Cell>>,
    row: Vec<String>,
    /// The marks met in a cell: its row among the body rows (0 for
    /// the header), its place in the row, both from one.
    marks: Vec<(usize, usize, Marks)>,
}

/// The marks met in the block being read, emitted after it in
/// source order: footnote callouts (`[^name]`, the footnote family
/// by the extension's own declaration) with the place each stood
/// at, in-prose links (target, text, internal) and pandoc-style
/// bracketed citations. A block is a paragraph, a heading, a tight
/// list item's own text or a table cell: each files its own. (The
/// marks of a tight item and of a cell were emitted after the next
/// paragraph or heading, whichever came: a link in a list of links
/// was filed on the paragraph after the list, and a callout in the
/// last item of a document on the paragraph of its own note.)
#[derive(Default)]
struct Marks {
    /// (onym, its place in the block's text, where it stands in the
    /// source)
    callouts: Vec<(String, Option<u32>, Option<u32>)>,
    /// (target, text, in-document, its place in the block's text)
    refs: Vec<(String, String, bool, Option<u32>)>,
    /// Inline code: where its words begin and end in the block's
    /// text as read.
    codes: Vec<(u32, u32)>,
    cites: Vec<(String, Option<String>)>,
}

impl Marks {
    fn is_empty(&self) -> bool {
        self.callouts.is_empty()
            && self.refs.is_empty()
            && self.codes.is_empty()
            && self.cites.is_empty()
    }

    fn drain(&mut self, out: &mut Vec<Block>) {
        drain_callouts(&mut self.callouts, out);
        drain_refs(&mut self.refs, out);
        out.extend(self.codes.drain(..).map(|(lo, hi)| Block::Code { lo, hi }));
        drain_cites(&mut self.cites, out);
    }
}

/// The identifier pandoc gives a heading without one
/// (`auto_identifiers`): lowercase; letters, digits, `_`, `-` and
/// `.` kept and everything else dropped; spaces to hyphens;
/// everything before the first letter removed; `section` when
/// nothing is left. A `[#the-river-books]` link lands on it.
fn slug(lemma: &str) -> String {
    let kept: String = lemma
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                Some(c.to_lowercase().to_string())
            } else if c.is_whitespace() {
                Some("-".to_string())
            } else {
                None
            }
        })
        .collect();
    let slug: String = kept.chars().skip_while(|c| !c.is_alphabetic()).collect();
    if slug.is_empty() {
        "section".to_string()
    } else {
        slug
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Inline content goes to the open capture if any, else to the
/// bare run (a tight item's own text).
/// Whether a raw inline element is the line break, `<br>`, with or
/// without the closing slash and whatever attributes it bears.
fn is_break(html: &str) -> bool {
    html.trim()
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .and_then(|inner| inner.split(|c: char| c.is_whitespace() || c == '/').next())
        .is_some_and(|name| name.eq_ignore_ascii_case("br"))
}

fn sink(cap: &mut Option<String>, run: &mut String, text: &str) {
    match cap {
        Some(c) => c.push_str(text),
        None => run.push_str(text),
    }
}

fn drain_callouts(callouts: &mut Vec<(String, Option<u32>, Option<u32>)>, out: &mut Vec<Block>) {
    for (onym, at, offset) in callouts.drain(..) {
        out.push(Block::NoteRef {
            onym,
            family: Some(NoteFamily::Footnote),
            margin: false,
            at,
        });
        if let Some(offset) = offset {
            out.push(Block::Source { offset });
        }
    }
}

/// Emit the bare run as its block, and after it the marks met in it.
fn flush(run: &mut String, marks: &mut Marks, out: &mut Vec<Block>) {
    if !run.trim().is_empty() {
        // A citation is a mark wherever it stands (the Readings,
        // Citations: "A `cit` node is the citation mark", with no
        // word on the block it stands in): in a tight item's run as
        // in a paragraph. (The paragraph and the heading alone were
        // scanned, so `- see [@homer, I.2]` had no `cit`. The review
        // of 2026-12-17, text W4.)
        scan_citations(run, &mut marks.cites);
        out.push(Block::Text { text: run.clone() });
    }
    // (marks with no text beside them, a list item that holds a
    // callout alone, are still the open block's: they waited for the
    // next text, and were filed on the item after)
    marks.drain(out);
    run.clear();
}
