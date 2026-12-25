//! The LaTeX text-level adapter: `text:paper.tex` — the
//! structural subset a `.tex` source declares, read from its
//! own commands (the ruling-#35 amendment in lang/TODO.md).
//!
//! - **Sections** from the sectioning commands' own fixed
//!   hierarchy: `\part` (1), `\chapter` (2), `\section` (3),
//!   `\subsection` (4), `\subsubsection` (5) — starred forms
//!   included; nesting is relative, so an article without
//!   chapters nests exactly as written.
//! - **Footnotes are the third convention** (the body declared AT
//!   the callout, vs litogramma's document end and docx's
//!   separate part): `\footnote{...}` yields a callout in its
//!   paragraph and the body at the document end (the model's
//!   canonical placement); onyms are the print order ("1", "2",
//!   …) since LaTeX declares none. `\footnotemark[n]` /
//!   `\footnotetext[n]{...}` pair by their explicit number; the
//!   bare forms pair sequentially. The endnotes package's
//!   `\endnote` / `\endnotemark` / `\endnotetext` read
//!   identically into the endnote family, on their own counter;
//!   `\theendnotes` vanishes — the model already holds the notes.
//!   Tufte-style `\sidenote` / `\sidenotemark` /
//!   `\sidenotetext` are footnotes whose renderer puts them in
//!   the margin — placement is presentation, so they join the
//!   footnote family (sharing its counters and namespace) and
//!   carry `:::form = "margin"` on both ends.
//! - **Margin content** — `\marginpar` / `\marginnote`, the
//!   unnumbered anchored forms — is litogramma's aside family:
//!   an `aside` deixis at the flow point, the body at the
//!   document end, an `->aside` edge between them. Content, not
//!   apparatus: no `<note>` on the body.
//! - **Index marks**: `\index{term}` becomes an
//!   `index-mark` in its flow position, the term as written (`!`
//!   subentries kept; `|...` directives stripped by the model).
//!   `\makeindex` / `\printindex` vanish — the back-of-book
//!   listing is a query over the marks, never a stored structure.
//! - **Quotes** from `quote`/`quotation` environments, **lists**
//!   from `itemize`/`enumerate` with `\item`, **verbatim** from
//!   the `verbatim` environment, kept as authored; the `verse`
//!   environment lowers to the verse vocabulary (litogramma's stichoi model —
//!   `\\` breaks lines, a blank line breaks strophes).
//! - **Tables** from `tabular`, `tabular*`, `tabularx`, `tabulary`
//!   and `longtable`, through the shared [`Block::Table`] rule. The
//!   header is what the source declares: the rows a mark names (a
//!   `longtable`'s `\endfirsthead` or `\endhead`, tagpdf's
//!   `table/header-rows`), or the rows above the first full rule
//!   that stands between two rows; with neither the table is
//!   headerless. A `table` float is read through, its `\caption`
//!   the lemma of each table in it and its `\label` the name of
//!   the first, and where it holds no table its caption is a
//!   paragraph;
//!   `\multicolumn` and `\multirow` are cells that span, and a
//!   note marked in a cell is that cell's. A `figure` is skipped.
//! - Prose reads with a drop list, not a guess list: known
//!   metadata commands vanish (`\label`, spacing,
//!   `\documentclass`, `\usepackage`, `\includegraphics`, …),
//!   `\ref` is a `ref` to its label and `\cite` (the natbib and
//!   biblatex family too) a citation mark with its locator, both
//!   resolved against the document; every *other* one-argument
//!   command unwraps to
//!   its content — the house corpus wraps prose in custom macros,
//!   and dropping their arguments would eat the text. Comments
//!   (`%` to end of line) vanish; math is kept as authored,
//!   without its `$` fences.
//! - `\input`/`\include` are skipped — a stated limit:
//!   one file, one reading (a multi-file document reads file by
//!   file, or through its built PDF's outline).

use quarb_text::{Block, Cell, Container, HeadMeta, NoteFamily, TextModel};

/// Parse LaTeX source into the text-level model. What the source
/// declares about itself (`\title`, `\author`, `\date`) is the
/// document node's `::head`, and no part of the text.
pub fn parse(source: &str) -> TextModel {
    let (blocks, head) = Lower::new(source).run();
    let mut model = TextModel::build(blocks);
    model.set_head_meta(head);
    model
}

/// What the source declares about itself, read alone.
pub fn head(source: &str) -> HeadMeta {
    Lower::new(source).run().1
}

const SECTIONING: &[(&str, u8)] = &[
    ("part", 1),
    ("chapter", 2),
    ("section", 3),
    ("subsection", 4),
    ("subsubsection", 5),
];

/// Commands whose argument is metadata, not prose: the command and
/// its braced argument both vanish.
const DROP: &[&str] = &[
    "documentclass",
    "usepackage",
    "input",
    "include",
    "includegraphics",
    "bibliography",
    "bibliographystyle",
    "vspace",
    "hspace",
    "pagestyle",
    "thispagestyle",
    "newcommand",
    "renewcommand",
    "providecommand",
    "newenvironment",
    "renewenvironment",
    "newtheorem",
    "setlength",
    "definecolor",
    "hypersetup",
];

/// Environments whose entire content is out of the prose.
const SKIP_ENVS: &[&str] = &["tikzpicture", "titlepage", "comment", "figure"];

/// The environments that hold a table's rows (Readings, Tables
/// Denormalize into Lists: "a LaTeX tabular" among the substrates
/// that mark a table). Each was skipped whole with its cells, as the
/// float around it was. (The review of 2026-12-17, text B16; a
/// table reader was agreed on 2026-11-27.)
const TABULARS: &[&str] = &[
    "tabular",
    "tabular*",
    "tabularx",
    "tabulary",
    "longtable",
    "xltabular",
];

/// Lower LaTeX source into the block event stream.
pub fn blocks(source: &str) -> Vec<Block> {
    Lower::new(source).run().0
}

/// How many bytes the UTF-8 character starting with `lead` takes
/// (the source is a `&str`, so a lead byte is always a boundary).
fn char_width(lead: u8) -> usize {
    match lead {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// The numbers of a document's notes: one value, handed to the
/// scanner of an argument and taken back from it
/// ([`Lower::held_scan`]), so a note written inside another
/// command's braces is numbered with the document's own. (They were
/// five fields that each caller copied out and in by hand: the
/// heading and the note's body did, the line of verse and the
/// argument of any other command did not. The review of 2026-12-17,
/// text B4 and B7.)
#[derive(Clone, Copy, Default)]
struct Counters {
    /// The auto-number for \footnote and bare \footnotemark, and
    /// the endnote family's own.
    note: usize,
    endnote: usize,
    /// Bare \footnotetext / \endnotetext bodies pair with these.
    note_text: usize,
    endnote_text: usize,
    /// Anchored asides (\marginpar / \marginnote) number here.
    aside: usize,
}

struct Lower<'a> {
    src: &'a [u8],
    pos: usize,
    /// How many arguments deep this scanner reads: 0 for the file,
    /// one more for each argument lowered inside another
    /// ([`MAX_DEPTH`]).
    depth: usize,
    /// The scanner reads the file itself, and its positions are the
    /// file's (`:::offset`); the mini-lowering of an argument does
    /// not, and what it makes knows no place.
    of_file: bool,
    /// Where the command being read begins (its backslash).
    cmd_at: usize,
    /// Where the open paragraph's text began.
    para_at: usize,
    /// How much of `para`, from its start, is known to be white
    /// space alone, and `None` once it holds a text
    /// ([`para_blank`](Self::para_blank)).
    blank_to: Option<usize>,
    /// Where the open bibliography entry began.
    bib_at: usize,
    out: Vec<Block>,
    /// What the source declares: `\title`, `\author`, `\date`.
    head: HeadMeta,
    /// The open flow paragraph, accumulating prose.
    para: String,
    /// Callouts and index marks for the open paragraph, in order.
    inline: Vec<Inline>,
    /// Note bodies collected for the document end: (onym, family,
    /// margin-form, text, the marks met in the text, where the note
    /// is written in the file).
    notes: Vec<(String, NoteFamily, bool, String, Vec<Inline>, Option<u32>)>,
    /// The open \bibitem key: flush_para closes the entry as a
    /// bib block instead of a paragraph.
    bib_key: Option<String>,
    /// The numbers the notes read so far have taken.
    counters: Counters,
    /// Open list/quote environments, innermost last: the kind
    /// and whether an \item is open in THAT frame (per-frame,
    /// not shared — a nested list must not eat the outer
    /// item's close).
    envs: Vec<(&'static str, bool)>,
    /// Whether a `table` float is being read: its `\caption` and its
    /// `\label` are its table's and no prose.
    in_float: bool,
    /// A `table` float that holds no table is being read: its
    /// caption stands as a paragraph.
    float_bare: bool,
    /// The caption of the `table` float being read: the lemma of
    /// each table inside it.
    caption: Option<String>,
    /// The float's `\label`, its table's name.
    float_label: Option<String>,
    /// A `\captionof{table}` written before its table, outside a
    /// float, with the number of blocks made when it was read: the
    /// lemma of a table that opens before any other block.
    loose_caption: Option<(String, usize)>,
    /// `\tagpdfsetup{table/header-rows=N}`: the rows of the tables
    /// that follow it which are their head.
    header_rows: Option<usize>,
}

/// Inline apparatus captured mid-paragraph, emitted after the
/// paragraph's block in source order.
enum Inline {
    /// A callout: onym, family, the margin spelling, its place, the
    /// length of the open paragraph's text where it was met, and the
    /// byte of the file its command stands at, where the scanner
    /// reads the file itself.
    Note(String, NoteFamily, bool, Option<u32>, Option<u32>),
    Mark(String),
    /// A mention met in flow: (target, authored text, internal).
    Ref(String, Option<String>, bool),
    /// A mid-flow \label: a point anchor at this position.
    Point(String),
    /// A citation mark: the authored key, resolved against the
    /// bib namespace, and its locator (`\cite[I.1]{key}`; of two
    /// optionals the second, natbib's postnote) if any.
    Cite(String, Option<String>),
}

/// A callout whose place was taken in `written`, moved to the text
/// as it is handed over, folded ([`quarb_text::normalized_offset`]).
fn folded(ev: Inline, written: &str) -> Inline {
    match ev {
        Inline::Note(onym, family, margin, Some(at), source) => Inline::Note(
            onym,
            family,
            margin,
            Some(quarb_text::normalized_offset(written, at as usize) as u32),
            source,
        ),
        other => other,
    }
}

/// The stanzas of a verse environment's body: the runs of lines
/// between the lines that hold white space alone, a run as one text.
fn stanzas(body: &str) -> Vec<String> {
    let mut runs = vec![String::new()];
    for line in body.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim().is_empty() {
            if !runs.last().is_some_and(String::is_empty) {
                runs.push(String::new());
            }
        } else if let Some(run) = runs.last_mut() {
            if !run.is_empty() {
                run.push('\n');
            }
            run.push_str(line);
        }
    }
    runs
}

/// A callout with no text of its own block to stand in.
fn placeless(ev: Inline) -> Inline {
    match ev {
        Inline::Note(onym, family, margin, _, source) => {
            Inline::Note(onym, family, margin, None, source)
        }
        other => other,
    }
}

impl<'a> Lower<'a> {
    fn new(source: &'a str) -> Self {
        Lower {
            src: source.as_bytes(),
            pos: 0,
            depth: 0,
            of_file: false,
            cmd_at: 0,
            para_at: 0,
            blank_to: Some(0),
            bib_at: 0,
            out: Vec::new(),
            head: HeadMeta::default(),
            para: String::new(),
            inline: Vec::new(),
            notes: Vec::new(),
            bib_key: None,
            counters: Counters::default(),
            envs: Vec::new(),
            in_float: false,
            float_bare: false,
            caption: None,
            float_label: None,
            loose_caption: None,
            header_rows: None,
        }
    }

    fn run(mut self) -> (Vec<Block>, HeadMeta) {
        self.of_file = true;
        while self.pos < self.src.len() {
            // (a paragraph begins at what first writes into it)
            if self.para_blank() {
                self.para_at = self.pos;
            }
            match self.src[self.pos] {
                b'%' => self.skip_comment(),
                b'\\' => self.command(),
                b'\n' => {
                    // A blank line ends the paragraph.
                    let mut look = self.pos + 1;
                    while look < self.src.len()
                        && (self.src[look] == b' ' || self.src[look] == b'\t')
                    {
                        look += 1;
                    }
                    if look < self.src.len() && self.src[look] == b'\n' {
                        self.flush_para();
                        self.pos = look + 1;
                    } else {
                        self.para.push(' ');
                        self.pos += 1;
                    }
                }
                b'$' => {
                    // Math, kept as authored without its fences.
                    self.pos += 1;
                    let display = self.eat(b'$');
                    let start = self.pos;
                    while self.pos < self.src.len() && self.src[self.pos] != b'$' {
                        // An escaped character (\$, \\, …) cannot
                        // close the math — skip it whole.
                        if self.src[self.pos] == b'\\' && self.pos + 1 < self.src.len() {
                            self.pos += 1;
                        }
                        self.pos += 1;
                    }
                    self.para
                        .push_str(&String::from_utf8_lossy(&self.src[start..self.pos]));
                    self.pos += 1;
                    if display {
                        self.eat(b'$');
                    }
                }
                b'{' | b'}' | b'~' => {
                    if self.src[self.pos] == b'~' {
                        self.para.push(' ');
                    }
                    self.pos += 1;
                }
                _ => {
                    // A maximal plain run, pushed as UTF-8 — byte
                    // -wise char pushes mangled multibyte text.
                    let start = self.pos;
                    while self.pos < self.src.len()
                        && !matches!(
                            self.src[self.pos],
                            b'%' | b'\\' | b'\n' | b'$' | b'{' | b'}' | b'~'
                        )
                    {
                        self.pos += 1;
                    }
                    self.para
                        .push_str(&String::from_utf8_lossy(&self.src[start..self.pos]));
                }
            }
        }
        self.flush_para();
        self.close_lists_to(0);
        // The bodies, at the document end — the model's canonical
        // placement, whatever LaTeX's own at-callout convention.
        for (onym, family, margin, text, marks, source) in std::mem::take(&mut self.notes) {
            self.out.push(Block::Open {
                kind: Container::Note {
                    onym,
                    family,
                    margin,
                },
                lemma: None,
            });
            if let Some(offset) = source {
                self.out.push(Block::Source { offset });
            }
            self.out.push(Block::Paragraph { text });
            // (what the note's text holds is the note's)
            for ev in marks {
                self.emit(ev);
            }
            self.out.push(Block::Close { hypograph: None });
        }
        (self.out, self.head)
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.pos < self.src.len() && self.src[self.pos] == b {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn skip_comment(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
            self.pos += 1;
        }
        self.pos += 1; // the newline is consumed with the comment
    }

    /// Where byte `at` of this scanner's text stands in the file,
    /// for a scanner that reads the file.
    fn in_file(&self, at: usize) -> Option<u32> {
        self.of_file.then_some(at as u32)
    }

    /// Say where the block just handed over starts ([`Block::Source`]).
    fn source(&mut self, at: usize) {
        if let Some(offset) = self.in_file(at) {
            self.out.push(Block::Source { offset });
        }
    }

    /// A control sequence at `pos` (on the backslash).
    fn command(&mut self) {
        self.cmd_at = self.pos;
        self.pos += 1;
        // An escaped symbol: \%, \&, \$, \_, \#, \{, \}, \\ …
        if self.pos < self.src.len() && !self.src[self.pos].is_ascii_alphabetic() {
            let c = self.src[self.pos];
            if !c.is_ascii() {
                // `\` before a multibyte character: the character,
                // whole (a byte-wise push would split it).
                let w = char_width(c);
                if let Some(ch) = std::str::from_utf8(&self.src[self.pos..self.pos + w])
                    .ok()
                    .and_then(|s| s.chars().next())
                {
                    self.para.push(ch);
                }
                self.pos += w;
                return;
            }
            self.pos += 1;
            match c {
                b'\\' => self.para.push(' '),
                _ => self.para.push(c as char),
            }
            return;
        }
        let start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_alphabetic() {
            self.pos += 1;
        }
        let name = String::from_utf8_lossy(&self.src[start..self.pos]).to_string();
        let starred = self.eat(b'*');
        let _ = starred;
        if name == "verb" {
            // \verb<delim>...<delim>: inline verbatim with an
            // arbitrary delimiter — copied as authored, so a $,
            // %, or \ inside cannot derail the scan.
            if self.pos < self.src.len() {
                // The delimiter is one character, however many
                // bytes it takes.
                let w = char_width(self.src[self.pos]);
                let delim = self.src[self.pos..self.pos + w].to_vec();
                self.pos += w;
                let start = self.pos;
                while self.pos < self.src.len() && !self.src[self.pos..].starts_with(&delim) {
                    self.pos += 1;
                }
                self.para
                    .push_str(&String::from_utf8_lossy(&self.src[start..self.pos]));
                self.pos += w;
            }
            return;
        }
        if let Some((_, level)) = SECTIONING.iter().find(|(n, _)| *n == name) {
            let _ = self.optional();
            let lemma = self.braced().unwrap_or_default();
            self.flush_para();
            self.close_lists_to(0);
            // A note written in the heading is the heading's: its
            // callout stands in the heading at its place, its body
            // goes to the document end with the others, numbered
            // with them. (The heading was stripped of its markup
            // and the note with it: `\section{Catalogue\footnote{…}
            // of ships}` had no note at all.) The other marks of a
            // heading are dropped as before.
            let mut sub = self.held_scan(&lemma);
            let text = quarb_text::normalize_ws(&sub.para);
            let no_text = text.is_empty();
            self.out.push(Block::Heading {
                level: *level,
                lemma: text,
            });
            self.source(self.cmd_at);
            for ev in std::mem::take(&mut sub.inline) {
                if matches!(ev, Inline::Note(..)) {
                    let ev = if no_text {
                        placeless(ev)
                    } else {
                        folded(ev, &sub.para)
                    };
                    self.emit(ev);
                }
            }
            self.notes.append(&mut sub.notes);
            return;
        }
        match name.as_str() {
            "footnote" | "endnote" | "sidenote" => {
                let family = family_of(&name);
                let margin = name == "sidenote";
                let _ = self.optional();
                let body = self.braced().unwrap_or_default();
                let c = self.auto_counter(family);
                *c += 1;
                let onym = c.to_string();
                let at = Some(self.para.len() as u32);
                let source = self.in_file(self.cmd_at);
                self.inline
                    .push(Inline::Note(onym.clone(), family, margin, at, source));
                self.note_body(onym, family, margin, &body);
            }
            "footnotemark" | "endnotemark" | "sidenotemark" => {
                let family = family_of(&name);
                let onym = match self.optional() {
                    Some(n) => n,
                    None => {
                        let c = self.auto_counter(family);
                        *c += 1;
                        c.to_string()
                    }
                };
                let at = Some(self.para.len() as u32);
                let source = self.in_file(self.cmd_at);
                self.inline.push(Inline::Note(
                    onym,
                    family,
                    name == "sidenotemark",
                    at,
                    source,
                ));
            }
            "footnotetext" | "endnotetext" | "sidenotetext" => {
                let family = family_of(&name);
                let onym = match self.optional() {
                    Some(n) => n,
                    None => {
                        let c = self.body_counter(family);
                        *c += 1;
                        c.to_string()
                    }
                };
                let body = self.braced().unwrap_or_default();
                self.note_body(onym, family, name == "sidenotetext", &body);
            }
            "marginpar" | "marginnote" => {
                // Unnumbered anchored content — the aside family.
                // \marginpar takes its optional before the body,
                // \marginnote after; consume both sides.
                let _ = self.optional();
                let body = self.braced().unwrap_or_default();
                let _ = self.optional();
                self.counters.aside += 1;
                let onym = self.counters.aside.to_string();
                let at = Some(self.para.len() as u32);
                let source = self.in_file(self.cmd_at);
                self.inline.push(Inline::Note(
                    onym.clone(),
                    NoteFamily::Aside,
                    false,
                    at,
                    source,
                ));
                self.note_body(onym, NoteFamily::Aside, false, &body);
            }
            "index" => {
                // An index mark: the term as written;
                // the model strips `|...` directives.
                if let Some(term) = self.braced() {
                    self.inline.push(Inline::Mark(term));
                }
            }
            "begin" => {
                let env = self.braced().unwrap_or_default();
                self.environment(&env);
            }
            "end" => {
                let env = self.braced().unwrap_or_default();
                self.end_environment(&env);
            }
            "item" => {
                let _ = self.optional();
                self.flush_para();
                if let Some(top) = self.envs.last_mut() {
                    if top.1 {
                        self.out.push(Block::Close { hypograph: None });
                    }
                    top.1 = true;
                    self.out.push(Block::Open {
                        kind: Container::Item,
                        lemma: None,
                    });
                    self.source(self.cmd_at);
                }
            }
            "ref" | "cref" | "Cref" | "eqref" | "pageref" => {
                // The reader sees a mark; the key is what is
                // declared, kept as written in the prose — and the
                // mention becomes a ref node, internal by
                // construction (\ref points at a \label).
                if let Some(key) = self.braced() {
                    self.para.push_str(&key);
                    self.inline.push(Inline::Ref(key, None, true));
                }
            }
            "cite" | "citep" | "citet" | "citealt" | "citealp" | "Citep" | "Citet" | "Citealt"
            | "Citealp" | "citeauthor" | "citeyear" | "citeyearpar" | "nocite" | "parencite"
            | "Parencite" | "textcite" | "Textcite" | "autocite" | "Autocite" | "footcite"
            | "smartcite" | "supercite" => {
                // The keys stay in the prose (as before), and each
                // becomes a citation mark — \cite{a,b} is two. One
                // optional is the locator (`\cite[I.1]{k}`); of two
                // (natbib's `[pre][post]`) the second is, the first
                // being prose.
                let first = self.optional();
                let second = first.as_ref().and_then(|_| self.optional());
                let locator = second
                    .or(first)
                    .map(|l| l.replace('~', " "))
                    .filter(|l| !l.trim().is_empty());
                if let Some(keys) = self.braced() {
                    self.para.push_str(&keys);
                    for key in keys.split(',') {
                        let key = key.trim();
                        if !key.is_empty() {
                            self.inline
                                .push(Inline::Cite(key.to_string(), locator.clone()));
                        }
                    }
                }
            }
            "bibitem" => {
                // Close the previous entry (flush_para sees the
                // open key), then open this one.
                self.flush_para();
                if let Some(key) = self.braced() {
                    self.bib_key = Some(key);
                    self.bib_at = self.cmd_at;
                }
            }
            "label" if !self.in_float => {
                // The promotion rule: a \label attached to a
                // sectioning command — nothing of the following
                // paragraph written yet — names the section as a
                // whole; mid-flow it is a point anchor at this
                // position.
                if let Some(key) = self.braced() {
                    // A label right after a table, its caption
                    // between them or none, names the table.
                    if self.names_the_table_just_read(&key) {
                        return;
                    }
                    // (past what the heading says of itself: where
                    // it stands, the callouts written in it)
                    let blank = self.para_blank();
                    let before = self
                        .out
                        .iter()
                        .rev()
                        .find(|b| !matches!(b, Block::Source { .. } | Block::NoteRef { .. }));
                    if blank && matches!(before, Some(Block::Heading { .. } | Block::Label { .. }))
                    {
                        self.out.push(Block::Label { onym: key });
                    } else {
                        self.inline.push(Inline::Point(key));
                    }
                }
            }
            "href" => {
                // \href{url}{text}: the text is prose that also
                // points — an external mention.
                let url = self.braced();
                let text = self.braced();
                if let (Some(url), Some(text)) = (url, text) {
                    self.para.push_str(&text);
                    self.inline.push(Inline::Ref(url, Some(text), false));
                }
            }
            "url" => {
                if let Some(u) = self.braced() {
                    self.para.push_str(&u);
                    self.inline.push(Inline::Ref(u.clone(), Some(u), false));
                }
            }
            "par" => self.flush_para(),
            // A float's caption is its table's lemma and its label
            // the table's name, both read where the float opens:
            // here they are passed over. (Outside a float a caption
            // is prose and a label a point, as they were.)
            "caption" | "label" if self.in_float => {
                while self.optional().is_some() {}
                let _ = self.braced();
            }
            "captionof" => self.caption_outside_a_float(),
            "caption" if self.float_bare => self.caption_paragraph(),
            "tagpdfsetup" | "DocumentMetadata" => self.table_setup(&name),
            "maketitle" | "tableofcontents" | "makeindex" | "printindex" | "theendnotes"
            | "newpage" | "clearpage" | "noindent" | "centering" | "raggedright" | "small"
            | "large" | "Large" | "footnotesize" | "scriptsize" | "ldots" | "dots" => {
                if name == "ldots" || name == "dots" {
                    self.para.push_str("...");
                }
            }
            "title" | "author" | "date" => {
                // What the source declares about itself (ruling
                // 2026-11-14): the document node's `::head`, each
                // under the command's name, and no part of the
                // text. The title read as a paragraph of front
                // matter; the author and the date were dropped.
                while self.optional().is_some() {}
                if let Some(t) = self.braced() {
                    let text = quarb_text::normalize_ws(&self.strip_inline(&t));
                    // `\date{}` and `\date{\today}` declare no date
                    if !text.is_empty() && !t.contains("\\today") {
                        self.head.declare(&name, &text);
                        match name.as_str() {
                            "title" => self.head.title = Some(text),
                            "author" => self.head.author = Some(text),
                            _ => self.head.published = HeadMeta::when(&text),
                        }
                    }
                }
            }
            _ if DROP.contains(&name.as_str()) => {
                // A definition's argument train interleaves
                // [defaults] with {bodies}: \newcommand{\x}[1]{...}
                // puts the [1] BETWEEN the braced groups, so
                // optionals are consumed before every group —
                // otherwise the macro body survives as prose and
                // its \index marks fire (the spec.tex leak).
                let extra = match name.as_str() {
                    "newcommand" | "renewcommand" | "providecommand" | "newtheorem"
                    | "setlength" => 1,
                    "newenvironment" | "renewenvironment" => 2,
                    _ => 0,
                };
                while self.optional().is_some() {}
                let _ = self.braced();
                for _ in 0..extra {
                    while self.optional().is_some() {}
                    let _ = self.braced();
                }
                // \newtheorem{x}{T}[within] — the trailing scope.
                if name == "newtheorem" {
                    while self.optional().is_some() {}
                }
            }
            _ => {
                // Any other command unwraps: its braced content is
                // prose (the house corpus wraps text in custom
                // macros), with the marks written in it; a command
                // with no argument vanishes.
                let _ = self.optional();
                if let Some(content) = self.braced() {
                    self.unwrapped(&content);
                }
            }
        }
    }

    fn environment(&mut self, env: &str) {
        match env {
            "thebibliography" => {
                self.flush_para();
                // The widest-label argument is presentation.
                let _ = self.braced();
                self.envs.push(("thebibliography", false));
            }
            "quote" | "quotation" => {
                self.flush_para();
                self.out.push(Block::Open {
                    kind: Container::Blockquote,
                    lemma: None,
                });
                self.source(self.cmd_at);
                self.envs.push(("quote", false));
            }
            "itemize" | "enumerate" => {
                self.flush_para();
                self.out.push(Block::Open {
                    kind: if env == "enumerate" {
                        Container::OrderedList { start: 1 }
                    } else {
                        Container::UnorderedList
                    },
                    lemma: None,
                });
                self.source(self.cmd_at);
                self.envs.push(("list", false));
            }
            "verse" => {
                // The verse vocabulary: `\\\\` breaks
                // lines, a blank line breaks strophes; inline
                // markup unwraps per line.
                self.flush_para();
                let end = b"\\end{verse}";
                let rest = &self.src[self.pos..];
                let stop = rest
                    .windows(end.len())
                    .position(|w| w == end)
                    .unwrap_or(rest.len());
                let body = String::from_utf8_lossy(&rest[..stop]).to_string();
                self.pos += stop + end.len().min(rest.len() - stop);
                // Each line lowers through a sub-scan whose
                // apparatus is harvested: a \footnote or
                // \endnotemark inside a verse line is the line's,
                // at its place in it; the other marks anchor at the
                // verse block. A note there is numbered with the
                // document's. (Every line was read by a scanner of
                // its own that counted from one: the first note of
                // each line was note 1, so its edge led to the
                // document's first note and its own body, numbered 1
                // again, was a second note of that name that nothing
                // cited. The review of 2026-12-17, text B7.)
                let mut strophes: Vec<Vec<String>> = Vec::new();
                // the callouts of each line that is kept, by the
                // line's number as the lowering counts them, and
                // whether they stand in the line or close it
                let mut of_the_lines: Vec<(usize, bool, Vec<Inline>)> = Vec::new();
                let mut line_no = 0usize;
                // A stanza ends at a line that holds white space
                // alone. (The break was the two bytes of a doubled
                // line feed: a file with CRLF line ends had none, nor
                // had a blank line that held a space, and the lines
                // beside the break read as one line. The review of
                // 2026-12-17.)
                for chunk in stanzas(&body) {
                    let mut lines = Vec::new();
                    for line in chunk.split("\\\\") {
                        let mut sub = self.held_scan(line);
                        self.notes.append(&mut sub.notes);
                        let text = quarb_text::normalize_ws(&sub.para);
                        let (callouts, rest): (Vec<Inline>, Vec<Inline>) =
                            std::mem::take(&mut sub.inline)
                                .into_iter()
                                .partition(|ev| matches!(ev, Inline::Note(..)));
                        self.inline.extend(rest);
                        if text.is_empty() {
                            // A line of nothing is no line, and a
                            // callout alone in it is read as one
                            // that is a block by itself (the
                            // Readings: "it closes the line before
                            // it, through a stanza's end as well,
                            // and where no line precedes it the edge
                            // leaves the block itself and carries no
                            // `at`"). (Every such callout was the
                            // block's, with no place.)
                            let alone: Vec<Inline> = callouts.into_iter().map(placeless).collect();
                            if line_no == 0 {
                                self.inline.extend(alone);
                            } else if !alone.is_empty() {
                                of_the_lines.push((line_no, true, alone));
                            }
                        } else {
                            line_no += 1;
                            if !callouts.is_empty() {
                                let placed = callouts
                                    .into_iter()
                                    .map(|ev| folded(ev, &sub.para))
                                    .collect();
                                of_the_lines.push((line_no, false, placed));
                            }
                            lines.push(text);
                        }
                    }
                    if !lines.is_empty() {
                        strophes.push(lines);
                    }
                }
                self.out.push(Block::Verse {
                    lemma: None,
                    strophes,
                    hypograph: None,
                });
                for ev in std::mem::take(&mut self.inline) {
                    self.emit(ev);
                }
                for (line, closes, callouts) in of_the_lines {
                    self.out.push(Block::AtLine { line });
                    // (a run handed over empty says that what follows
                    // is a block by itself, and the lowering reads a
                    // callout there as closing the block the stream
                    // stands in)
                    if closes {
                        self.out.push(Block::Text {
                            text: String::new(),
                        });
                    }
                    for ev in callouts {
                        self.emit(ev);
                    }
                }
            }
            "verbatim" => {
                self.flush_para();
                let end = b"\\end{verbatim}";
                let rest = &self.src[self.pos..];
                let stop = rest
                    .windows(end.len())
                    .position(|w| w == end)
                    .unwrap_or(rest.len());
                let text = String::from_utf8_lossy(&rest[..stop])
                    .trim_matches('\n')
                    .to_string();
                self.out.push(Block::Verbatim { lang: None, text });
                self.source(self.cmd_at);
                self.pos += stop + end.len().min(rest.len() - stop);
            }
            // A table float is read through: the table inside it is
            // the block, and the float's caption that table's lemma
            // ("the caption stays the node's lemma"), wherever in the
            // float it is written.
            "table" | "table*" => self.open_float(env),
            e if TABULARS.contains(&e) => self.table_environment(e),
            e if SKIP_ENVS.contains(&e) => {
                // Skip to the matching \end{e} (non-nested scan —
                // these environments do not nest themselves).
                let end = format!("\\end{{{e}}}");
                let end = end.as_bytes();
                let rest = &self.src[self.pos..];
                let stop = rest
                    .windows(end.len())
                    .position(|w| w == end)
                    .map(|p| p + end.len())
                    .unwrap_or(rest.len());
                self.pos += stop;
            }
            _ => {
                // Unknown environments are transparent: their flow
                // content is kept, the wrapper leaves no node.
            }
        }
    }

    fn end_environment(&mut self, env: &str) {
        match env {
            "thebibliography" => {
                self.flush_para();
                if self.envs.last().is_some_and(|f| f.0 == "thebibliography") {
                    self.envs.pop();
                }
            }
            "quote" | "quotation" => {
                self.flush_para();
                if self.envs.last().is_some_and(|f| f.0 == "quote") {
                    self.close_frame();
                }
            }
            "itemize" | "enumerate" => {
                self.flush_para();
                if self.envs.last().is_some_and(|f| f.0 == "list") {
                    self.close_frame();
                }
            }
            // (a float with no table in it: its caption is no lemma
            // of a table that follows)
            "table" | "table*" => {
                self.flush_para();
                self.in_float = false;
                self.float_bare = false;
                self.caption = None;
                self.float_label = None;
            }
            _ => {}
        }
    }

    /// A `table` float opens. It is read through: a table inside it
    /// is a block, the float's caption the lemma of each table in it
    /// (the Readings: "the caption of the float that holds the
    /// tabular is its lemma") and its label the name of the first, a
    /// name being one node's, wherever in the float they are
    /// written. (The bodies of
    /// the table arms are functions of their own: the scanner goes
    /// down through [`Lower::command`] and [`Lower::environment`] at
    /// every level, and what they keep on the stack is counted
    /// [`MAX_DEPTH`] times.)
    #[inline(never)]
    fn open_float(&mut self, env: &str) {
        self.flush_para();
        // its place on the page
        let _ = self.optional();
        let rest = String::from_utf8_lossy(&self.src[self.pos..]).into_owned();
        let float = match rest.find(&format!("\\end{{{env}}}")) {
            Some(end) => &rest[..end],
            None => rest.as_str(),
        };
        // A float that holds no table is read through with nothing
        // of it dropped: its caption stands as a paragraph, as the
        // caption of an HTML figure does, and its label is a point.
        if !TABULARS
            .iter()
            .any(|env| float.contains(&format!("\\begin{{{env}}}")))
        {
            self.float_bare = true;
            return;
        }
        self.in_float = true;
        self.caption = caption_of(float).map(|c| self.strip_inline(&c));
        // (the float's own label: one written among a
        // table's rows is read with them)
        self.float_label = label_of(&outside_tabulars(float));
    }

    /// A tabular opens: the table it writes is the block.
    #[inline(never)]
    fn table_environment(&mut self, e: &str) {
        self.flush_para();
        // the arguments before the rows: a place, a width
        // for the three that take one, the columns
        let _ = self.optional();
        if matches!(e, "tabular*" | "tabularx" | "tabulary" | "xltabular") {
            let _ = self.braced();
        }
        let _ = self.optional();
        let _ = self.braced();
        let body = self.environment_body(e);
        let (caption, label, headers, rows, met) = self.tabular(&body);
        // A table in a cell, or in a note: the text model
        // has no table there, and its words are the text's,
        // cell by cell.
        if self.depth > 0 {
            for cell in headers.iter().flatten() {
                self.para.push_str(cell);
                self.para.push(' ');
            }
            for cell in rows.iter().flatten() {
                self.para.push_str(&cell.text);
                self.para.push(' ');
            }
            return;
        }
        let loose = self
            .loose_caption
            .take()
            .filter(|(_, made)| *made == self.out.len())
            .map(|(text, _)| text);
        // (the float's caption is every table's in it, and stays
        // until the float closes)
        let lemma = self.caption.clone().or(caption).or(loose);
        let onym = self.float_label.take().or(label);
        self.out.push(Block::Table {
            lemma,
            headers,
            rows,
        });
        self.source(self.cmd_at);
        // (a label of the float or among the rows names the
        // table, as an HTML table's id does)
        if let Some(onym) = onym {
            self.out.push(Block::Label { onym });
        }
        // What its cells hold beside their words, a note's
        // callout among it, each filed on its cell: the cell
        // of a body row by its row and its place in it, and
        // on the table where the cell is no node, a header's.
        for (row, cell, marks) in met {
            self.out.push(Block::AtCell { row, cell });
            for ev in marks {
                self.emit(if row == 0 { placeless(ev) } else { ev });
            }
        }
    }

    /// A caption written outside a float (the caption
    /// package's `\captionof{table}{…}`) is the lemma of the
    /// table it stands with: the one just read where that has
    /// none, or the one that opens next.
    #[inline(never)]
    fn caption_outside_a_float(&mut self) {
        let kind = self.braced().unwrap_or_default();
        while self.optional().is_some() {}
        let text = self.braced().unwrap_or_default();
        if kind.trim() != "table" {
            self.unwrapped(&text);
            return;
        }
        self.flush_para();
        let text = self.strip_inline(&text);
        // the table just read, where it has no lemma yet
        if let Some(at) = self.table_just_read()
            && let Block::Table { lemma, .. } = &mut self.out[at]
            && lemma.is_none()
        {
            *lemma = Some(text);
            return;
        }
        // or the table that opens next, with no block between them
        self.loose_caption = Some((text, self.out.len()));
    }

    /// tagpdf's declaration of the rows that are a table's head, the
    /// one setting read of `\tagpdfsetup`. The key is
    /// `table/header-rows`, or `table-header-rows`, and it holds a
    /// comma list of row numbers (`.clist_set:N` in the tagging
    /// code's table module). The rows it names in a run from the
    /// first are the head. A number counted from the table's end
    /// names no head row here. Nothing of either command is prose.
    #[inline(never)]
    fn table_setup(&mut self, name: &str) {
        if let Some(setup) = self.braced()
            && name == "tagpdfsetup"
            && let Some(at) = setup
                .find("table/header-rows")
                .or_else(|| setup.find("table-header-rows"))
        {
            let value = setup[at + "table/header-rows".len()..].trim_start();
            let value = value.strip_prefix('=').unwrap_or(value).trim_start();
            let listed: Vec<usize> = match value.strip_prefix('{') {
                Some(list) => list.split('}').next().unwrap_or_default(),
                None => value.split(',').next().unwrap_or_default(),
            }
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
            let mut head = 0;
            while listed.contains(&(head + 1)) {
                head += 1;
            }
            self.header_rows = (head > 0).then_some(head);
        }
    }

    /// The caption of a float that holds no table: a paragraph of
    /// its own, its short form passed over.
    #[inline(never)]
    fn caption_paragraph(&mut self) {
        while self.optional().is_some() {}
        let text = self.braced().unwrap_or_default();
        self.flush_para();
        self.unwrapped(&text);
        self.flush_para();
    }

    /// A label right after a table, its caption between them or
    /// none, names the table: whether `key` was taken so.
    #[inline(never)]
    fn names_the_table_just_read(&mut self, key: &str) -> bool {
        if !self.para_blank() {
            return false;
        }
        let Some(at) = self.table_just_read() else {
            return false;
        };
        let named = matches!(self.out.get(at + 2), Some(Block::Label { .. }))
            || matches!(self.out.get(at + 1), Some(Block::Label { .. }));
        if named {
            return false;
        }
        // (after the table and where it stands, before what its
        // cells hold)
        let after = match self.out.get(at + 1) {
            Some(Block::Source { .. }) => at + 2,
            _ => at + 1,
        };
        self.out.insert(
            after,
            Block::Label {
                onym: key.to_string(),
            },
        );
        true
    }

    /// The table that is the last block made, what it says of
    /// itself and what its cells hold passed over: its place among
    /// the blocks.
    fn table_just_read(&self) -> Option<usize> {
        let at = self.out.iter().rposition(|b| {
            !matches!(
                b,
                Block::Source { .. }
                    | Block::NoteRef { .. }
                    | Block::AtCell { .. }
                    | Block::Label { .. }
                    | Block::LabelAt { .. }
            )
        })?;
        matches!(self.out[at], Block::Table { .. }).then_some(at)
    }

    /// The raw text of the environment `env` the cursor stands in,
    /// up to its own `\end`, one of the same name inside it counted;
    /// the cursor is left after that `\end`.
    fn environment_body(&mut self, env: &str) -> String {
        let rest = String::from_utf8_lossy(&self.src[self.pos..]).into_owned();
        let (open, close) = (format!("\\begin{{{env}}}"), format!("\\end{{{env}}}"));
        let (mut depth, mut at) = (1usize, 0usize);
        let end = loop {
            let next_close = rest[at..].find(&close).map(|i| at + i);
            let next_open = rest[at..].find(&open).map(|i| at + i);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    at = o + open.len();
                }
                (_, Some(c)) => {
                    depth -= 1;
                    if depth == 0 {
                        break Some(c);
                    }
                    at = c + close.len();
                }
                (_, None) => break None,
            }
        };
        match end {
            Some(c) => {
                self.pos += c + close.len();
                rest[..c].to_string()
            }
            None => {
                self.pos = self.src.len();
                rest
            }
        }
    }

    /// A tabular's body as the table it writes: the caption a
    /// `longtable` writes among its rows, the header where the source
    /// declares one, and the rows, each cell its text with the cells
    /// it spans.
    ///
    /// The header, as the Readings have it (Tables Denormalize into
    /// Lists): the rows a mark declares, read before any rule, which
    /// are a `longtable`'s rows closed by `\endfirsthead`, or by
    /// `\endhead` where it has no first head, and the rows
    /// `\tagpdfsetup{table/header-rows=…}` names before the table;
    /// with no mark, "the rows above the first full rule that stands
    /// between two rows". The rule at the very top and the one after
    /// the last row are the frame; a partial rule (`\cline`,
    /// `\cmidrule`) sets no row apart; and where a rule stands
    /// between every two rows none is set apart, unless the top rows
    /// stand above a doubled one. The last of the head's rows names
    /// the columns.
    ///
    /// A `longtable`'s second head, closed by `\endhead` where
    /// `\endfirsthead` stands, is the page's repetition and no row,
    /// and so is the block `\endfoot` closes beside `\endlastfoot`.
    /// The foot block that is left is the table's foot rows, which
    /// the text model has among the body's, last.
    ///
    /// A place under a `\multirow` is written as an empty cell and
    /// is the span's: it is no cell of its row.
    #[allow(clippy::type_complexity)]
    fn tabular(
        &mut self,
        body: &str,
    ) -> (
        Option<String>,
        Option<String>,
        Option<Vec<String>>,
        Vec<Vec<Cell>>,
        Vec<(usize, usize, Vec<Inline>)>,
    ) {
        let mut caption = None;
        let mut label = None;
        // each cell with what was met in it
        let mut rows: Vec<Vec<(Cell, Vec<Inline>)>> = Vec::new();
        // the full rules that stand right after each row
        let mut ruled: Vec<u8> = Vec::new();
        // a longtable's blocks, each the rows before its mark
        let (mut first_head, mut head, mut foot, mut last_foot) = (None, None, None, None);
        // per column, the rows a `\multirow` from above still covers
        let mut covered: Vec<u16> = Vec::new();
        for line in table_rows(body) {
            let mut rest = line.trim();
            // what stands between two rows and is no cell
            loop {
                let Some((command, after)) = leading_command(rest) else {
                    break;
                };
                match command {
                    "hline" | "toprule" | "midrule" | "bottomrule" | "specialrule" | "hhline" => {
                        if let Some(last) = ruled.last_mut() {
                            *last = last.saturating_add(1);
                        }
                    }
                    // a partial rule sets no row apart
                    "cline" | "cmidrule" => {}
                    "endfirsthead" | "endhead" | "endfoot" | "endlastfoot" => {
                        let block = std::mem::take(&mut rows);
                        ruled.clear();
                        covered.clear();
                        match command {
                            "endfirsthead" => first_head = Some(block),
                            "endhead" => head = Some(block),
                            "endfoot" => foot = Some(block),
                            _ => last_foot = Some(block),
                        }
                    }
                    "caption" => {
                        if let Some(c) = caption_of(rest) {
                            caption.get_or_insert(self.strip_inline(&c));
                        }
                    }
                    "label" => {
                        if let Some(l) = label_of(rest) {
                            label.get_or_insert(l);
                        }
                    }
                    "addlinespace" | "noalign" | "centering" | "small" | "footnotesize"
                    | "rowcolor" | "arrayrulecolor" | "nopagebreak" | "pagebreak" | "newpage"
                    | "kill" => {}
                    _ => break,
                }
                rest = after.trim_start();
            }
            if rest.is_empty() {
                continue;
            }
            let mut cells: Vec<(Cell, Vec<Inline>)> = Vec::new();
            let mut column = 0usize;
            for written in table_cells(rest) {
                let (cell, marks) = self.table_cell(written);
                let across = cell.colspan.max(1) as usize;
                if covered.len() < column + across {
                    covered.resize(column + across, 0);
                }
                // a place a span from above covers: the span's, where
                // the source wrote nothing there
                if covered[column] > 0
                    && cell.text.is_empty()
                    && cell.rowspan <= 1
                    && marks.is_empty()
                {
                    for left in &mut covered[column..column + across] {
                        *left = left.saturating_sub(1);
                    }
                    column += across;
                    continue;
                }
                for left in &mut covered[column..column + across] {
                    *left = cell.rowspan.saturating_sub(1);
                }
                column += across;
                cells.push((cell, marks));
            }
            rows.push(cells);
            ruled.push(0);
        }
        // the marks met in a head's cells are the table's, with no
        // place: a header is no node
        let mut met: Vec<(usize, usize, Vec<Inline>)> = Vec::new();
        // the head a mark declares, or the rows above the rule that
        // sets them apart
        let marked = first_head.or(head);
        let mut names_of = |head: Vec<Vec<(Cell, Vec<Inline>)>>| -> Option<Vec<String>> {
            let mut names = None;
            for row in head {
                let mut line = Vec::new();
                for (cell, marks) in row {
                    if !marks.is_empty() {
                        met.push((0, 0, marks));
                    }
                    for _ in 0..cell.colspan.max(1) {
                        line.push(cell.text.clone());
                    }
                }
                names = Some(line);
            }
            names
        };
        let headers = match marked {
            Some(block) => names_of(block),
            None => {
                let n = rows.len();
                let by_mark = self.header_rows.filter(|h| *h >= 1 && *h <= n);
                let by_rule = || -> Option<usize> {
                    // the rules between two rows: the frame's are none
                    let between = &ruled[..n.saturating_sub(1)];
                    let first = between.iter().position(|r| *r >= 1)?;
                    if n >= 3 && between.iter().all(|r| *r >= 1) {
                        // a rule between every two rows: the top rows
                        // above a doubled one alone
                        return between.iter().position(|r| *r >= 2).map(|at| at + 1);
                    }
                    Some(first + 1)
                };
                by_mark
                    .or_else(by_rule)
                    .and_then(|h| names_of(rows.drain(..h).collect()))
            }
        };
        // the foot rows, the body's last
        if let Some(block) = last_foot.or(foot) {
            rows.extend(block);
        }
        // the body's cells, and the marks of each by its row and its
        // place in the row, both from one
        let mut body_rows: Vec<Vec<Cell>> = Vec::with_capacity(rows.len());
        for (i, row) in rows.into_iter().enumerate() {
            let mut cells = Vec::with_capacity(row.len());
            for (j, (cell, marks)) in row.into_iter().enumerate() {
                if !marks.is_empty() {
                    met.push((i + 1, j + 1, marks));
                }
                cells.push(cell);
            }
            body_rows.push(cells);
        }
        (caption, label, headers, body_rows, met)
    }

    /// One cell as written: its text, the columns and rows it spans
    /// where `\multicolumn` or `\multirow` says, and what was met in
    /// it, a note's callout at its place in the cell's text (the
    /// note's body goes with the document's others).
    fn table_cell(&mut self, raw: &str) -> (Cell, Vec<Inline>) {
        let mut text = raw.trim().to_string();
        let (mut across, mut down) = (1u16, 1u16);
        for _ in 0..2 {
            match leading_command(&text) {
                Some(("multicolumn", after)) => {
                    let (n, after) = braced_at(after);
                    let (_, after) = braced_at(after);
                    let (inner, _) = braced_at(after);
                    across = n.trim().parse().unwrap_or(1).max(1);
                    text = inner.trim().to_string();
                }
                Some(("multirow", after)) => {
                    let after = after.trim_start();
                    // an optional vertical place before the count
                    let after = match after.strip_prefix('[') {
                        Some(a) => a.split_once(']').map_or(after, |(_, rest)| rest),
                        None => after,
                    };
                    let (n, after) = braced_at(after);
                    let (_, after) = braced_at(after);
                    let (inner, _) = braced_at(after);
                    down = n.trim().parse().unwrap_or(1).max(1);
                    text = inner.trim().to_string();
                }
                _ => break,
            }
        }
        let mut sub = self.held_scan(&text);
        let marks: Vec<Inline> = std::mem::take(&mut sub.inline)
            .into_iter()
            .map(|ev| folded(ev, &sub.para))
            .collect();
        let words = quarb_text::normalize_ws(&sub.para);
        self.notes.append(&mut sub.notes);
        (
            Cell {
                colspan: across,
                rowspan: down,
                ..Cell::new(None, words)
            },
            marks,
        )
    }

    fn close_lists_to(&mut self, to: usize) {
        while self.envs.len() > to {
            self.close_frame();
        }
    }

    /// Close the innermost frame: its open item first, then the
    /// container itself.
    fn close_frame(&mut self) {
        if let Some((_, item_open)) = self.envs.pop() {
            if item_open {
                self.out.push(Block::Close { hypograph: None });
            }
            self.out.push(Block::Close { hypograph: None });
        }
    }

    fn auto_counter(&mut self, family: NoteFamily) -> &mut usize {
        match family {
            NoteFamily::Footnote => &mut self.counters.note,
            NoteFamily::Endnote => &mut self.counters.endnote,
            NoteFamily::Aside => &mut self.counters.aside,
        }
    }

    fn body_counter(&mut self, family: NoteFamily) -> &mut usize {
        match family {
            NoteFamily::Footnote => &mut self.counters.note_text,
            NoteFamily::Endnote => &mut self.counters.endnote_text,
            NoteFamily::Aside => &mut self.counters.aside,
        }
    }

    /// Flush the open paragraph as flow (Text inside containers,
    /// Paragraph otherwise), then its inline apparatus — callouts
    /// and index marks — in source order.
    /// Whether the open paragraph holds white space alone. Only what
    /// was written since the last look is read: the paragraph grows
    /// until it is handed on, so what was white space stays so and a
    /// text once met stays met. (The whole of it was read at every
    /// step of the scan, and a line's end writes a space there: a run
    /// of commands that write nothing, 30,000 stray `\end{verse}`,
    /// cost the square of its length, 15.7 s on a debug build. The
    /// review of 2026-12-17, fix F37.)
    fn para_blank(&mut self) -> bool {
        let Some(seen) = self.blank_to else {
            return false;
        };
        if self.para[seen..].trim_start().is_empty() {
            self.blank_to = Some(self.para.len());
            true
        } else {
            self.blank_to = None;
            false
        }
    }

    fn flush_para(&mut self) {
        let handed = std::mem::take(&mut self.para);
        self.blank_to = Some(0);
        let text = quarb_text::normalize_ws(&handed);
        let no_text = text.is_empty();
        if let Some(key) = self.bib_key.take() {
            // The open bibliography entry closes here — its full
            // reference text, however styled, is the block.
            if !text.is_empty() {
                self.out.push(Block::Bib {
                    key,
                    text,
                    fields: Vec::new(),
                    genus: None,
                });
                self.source(self.bib_at);
            }
        } else if !text.is_empty() {
            if self.envs.is_empty() {
                self.out.push(Block::Paragraph { text });
                self.source(self.para_at);
            } else {
                // (text of the open item or quotation: its
                // container said where it stands)
                self.out.push(Block::Text { text });
            }
        } else if self.inline.iter().any(|ev| matches!(ev, Inline::Note(..))) {
            // A note written as a block by itself, between two blank
            // lines: the paragraph that holds nothing else is handed
            // over as it is, and the lowering reads the callout as
            // closing the block before it.
            self.out.push(if self.envs.is_empty() {
                Block::Paragraph {
                    text: String::new(),
                }
            } else {
                Block::Text {
                    text: String::new(),
                }
            });
        }
        // (a callout's place was the length of the paragraph as
        // written; the text is handed folded, and the place with it)
        for ev in std::mem::take(&mut self.inline) {
            let ev = if no_text {
                placeless(ev)
            } else {
                folded(ev, &handed)
            };
            self.emit(ev);
        }
    }

    /// Keep a note's body for the document end, with what its text
    /// holds: a citation, a reference, an index mark, a label, a
    /// note of its own. (The body was stripped of its markup, and a
    /// `\cite` written in a `\footnote` was no citation at all: its
    /// entry read as cited by nothing. On 0.74.0 too.) A note written
    /// inside is numbered with the document's others, after the note
    /// that holds it, and its body follows that note's.
    fn note_body(&mut self, onym: String, family: NoteFamily, margin: bool, raw: &str) {
        let mut sub = self.held_scan(raw);
        let text = quarb_text::normalize_ws(&sub.para);
        let marks = std::mem::take(&mut sub.inline)
            .into_iter()
            .map(|ev| {
                if text.is_empty() {
                    placeless(ev)
                } else {
                    folded(ev, &sub.para)
                }
            })
            .collect();
        let source = self.in_file(self.cmd_at);
        self.notes.push((onym, family, margin, text, marks, source));
        self.notes.append(&mut sub.notes);
    }

    /// Emit one inline event after its block.
    fn emit(&mut self, ev: Inline) {
        match ev {
            Inline::Note(onym, family, margin, at, source) => {
                self.out.push(Block::NoteRef {
                    onym,
                    family: Some(family),
                    margin,
                    at,
                });
                if let Some(offset) = source {
                    self.out.push(Block::Source { offset });
                }
            }
            Inline::Mark(term) => self.out.push(Block::IndexMark { term }),
            Inline::Ref(target, text, internal) => {
                self.out.push(Block::Ref {
                    target,
                    text,
                    internal,
                    at: None,
                });
            }
            Inline::Point(onym) => self.out.push(Block::Anchor { onym }),
            Inline::Cite(target, locator) => self.out.push(Block::Cite { target, locator }),
        }
    }

    /// The mini-lowering of an argument whose marks the caller
    /// keeps, one level below this scanner ([`scan_inline`]): its
    /// notes are numbered on from the document's, and the document's
    /// numbers go on from its own.
    fn held_scan<'r>(&mut self, raw: &'r str) -> Lower<'r> {
        let sub = scan_inline(raw, self.counters, self.depth + 1);
        self.counters = sub.counters;
        sub
    }

    /// What the braces of a command hold, read in place: its prose
    /// goes on the open paragraph, and what it met is the
    /// paragraph's, a callout at its place there and its body with
    /// the document's others. (The prose alone was kept: a `\cite`
    /// in `\emph{…}` was no citation and its entry read as cited by
    /// nothing, a `\footnote` there was no note. The review of
    /// 2026-12-17, text B4.)
    fn unwrapped(&mut self, raw: &str) {
        let mut sub = self.held_scan(raw);
        let base = self.para.len();
        // (the prose is handed on folded, as it was, and a callout's
        // place moves with it)
        let marks =
            std::mem::take(&mut sub.inline)
                .into_iter()
                .map(|ev| match folded(ev, &sub.para) {
                    Inline::Note(onym, family, margin, Some(at), source) => {
                        Inline::Note(onym, family, margin, Some(base as u32 + at), source)
                    }
                    other => other,
                });
        self.inline.extend(marks);
        self.para.push_str(&quarb_text::normalize_ws(&sub.para));
        self.notes.append(&mut sub.notes);
    }

    /// The prose of an argument that is no part of the text (a
    /// title, an author, a date), its markup unwrapped and what it
    /// met let go.
    fn strip_inline(&self, raw: &str) -> String {
        quarb_text::normalize_ws(&scan_inline(raw, Counters::default(), self.depth + 1).para)
    }

    /// A `[...]` optional argument, if present.
    fn optional(&mut self) -> Option<String> {
        self.skip_ws();
        if self.pos >= self.src.len() || self.src[self.pos] != b'[' {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos] != b']' {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.src[start..self.pos]).to_string();
        self.pos += 1;
        Some(s)
    }

    /// A balanced `{...}` argument, if present, raw.
    fn braced(&mut self) -> Option<String> {
        self.skip_ws();
        if self.pos >= self.src.len() || self.src[self.pos] != b'{' {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        while self.pos < self.src.len() {
            match self.src[self.pos] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                b'\\' if self.pos + 1 < self.src.len() => self.pos += 1,
                _ => {}
            }
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.src[start..self.pos]).to_string();
        self.pos += 1;
        Some(s)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len()
            && (self.src[self.pos] == b' ' || self.src[self.pos] == b'\t')
        {
            self.pos += 1;
        }
    }
}

/// The argument of the first `\caption` in `raw`, its optional
/// short form passed over.
fn caption_of(raw: &str) -> Option<String> {
    let at = raw.find("\\caption")?;
    let after = raw[at + "\\caption".len()..].trim_start();
    let after = after.strip_prefix('*').unwrap_or(after).trim_start();
    let after = match after.strip_prefix('[') {
        Some(a) => a.split_once(']').map_or(after, |(_, rest)| rest),
        None => after,
    };
    let (text, _) = braced_at(after);
    (!text.trim().is_empty()).then_some(text)
}

/// The key of the first `\label` in `raw`.
fn label_of(raw: &str) -> Option<String> {
    let at = raw.find("\\label")?;
    let (key, _) = braced_at(&raw[at + "\\label".len()..]);
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_string())
}

/// A float's text without the tables in it, each from its
/// `\begin` to its `\end`.
fn outside_tabulars(float: &str) -> String {
    let mut out = String::with_capacity(float.len());
    let mut rest = float;
    loop {
        let opened = TABULARS
            .iter()
            .filter_map(|env| {
                let at = rest.find(&format!("\\begin{{{env}}}"))?;
                Some((at, *env))
            })
            .min();
        let Some((at, env)) = opened else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        let close = format!("\\end{{{env}}}");
        match rest[at..].rfind(&close) {
            Some(end) => rest = &rest[at + end + close.len()..],
            None => return out,
        }
    }
}

/// The command a text opens with, by its name, and what follows it
/// and its arguments: `\hline rest`, `\cmidrule(lr){2-3} rest`. For
/// `\multicolumn` and `\multirow` what follows is the arguments
/// themselves, which the cell's reader takes.
fn leading_command(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix('\\')?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let (name, mut after) = rest.split_at(end);
    if name.is_empty() {
        return None;
    }
    if matches!(name, "multicolumn" | "multirow") {
        return Some((name, after));
    }
    if name == "caption" {
        // (its argument is read by `caption_of`: pass it over)
        let a = after.trim_start();
        let a = a.strip_prefix('*').unwrap_or(a).trim_start();
        let a = match a.strip_prefix('[') {
            Some(x) => x.split_once(']').map_or(a, |(_, rest)| rest),
            None => a,
        };
        return Some((name, braced_at(a).1));
    }
    // the arguments of a rule or a spacing command: `(lr)`, `[2pt]`,
    // `{2-3}`, in any number
    loop {
        let a = after.trim_start();
        if let Some(x) = a.strip_prefix('(') {
            after = x.split_once(')').map_or("", |(_, rest)| rest);
        } else if let Some(x) = a.strip_prefix('[') {
            after = x.split_once(']').map_or("", |(_, rest)| rest);
        } else if a.starts_with('{')
            && matches!(
                name,
                "cline"
                    | "cmidrule"
                    | "specialrule"
                    | "hhline"
                    | "addlinespace"
                    | "noalign"
                    | "label"
                    | "rowcolor"
                    | "arrayrulecolor"
            )
        {
            after = braced_at(a).1;
        } else {
            after = a;
            break;
        }
    }
    Some((name, after))
}

/// A `{…}` argument at the start of `text`, balanced, and what
/// follows it; the empty text where none stands there.
fn braced_at(text: &str) -> (String, &str) {
    let t = text.trim_start();
    if !t.starts_with('{') {
        return (String::new(), t);
    }
    let bytes = t.as_bytes();
    let (mut depth, mut i) = (0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return (t[1..i].to_string(), &t[i + 1..]);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (t[1..].to_string(), "")
}

/// The pieces of `text` between the places `at` finds outside every
/// brace and every environment: a table's rows at their ends, a
/// row's cells at `&`. An escaped character is no such place
/// (`\&`), and a table written in a cell keeps its own.
fn split_outside<'t>(text: &'t str, at: impl Fn(&[u8], usize) -> Option<usize>) -> Vec<&'t str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut inside, mut start, mut i) = (0usize, 0usize, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b'\\' if bytes[i + 1..].starts_with(b"begin{") => inside += 1,
            b'\\' if bytes[i + 1..].starts_with(b"end{") => inside = inside.saturating_sub(1),
            _ => {}
        }
        if depth == 0
            && inside == 0
            && let Some(len) = at(bytes, i)
        {
            out.push(&text[start..i]);
            i += len;
            start = i;
            continue;
        }
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
        }
        i += 1;
    }
    out.push(&text[start..]);
    out
}

/// A tabular's body as its rows, each the text between two row
/// ends, comments taken out first.
fn table_rows(body: &str) -> Vec<String> {
    // (a comment runs to the end of its line; `\%` is a percent sign)
    let mut clean = String::with_capacity(body.len());
    for line in body.lines() {
        let bytes = line.as_bytes();
        let mut cut = line.len();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 1,
                b'%' => {
                    cut = i;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        clean.push_str(&line[..cut]);
        clean.push('\n');
    }
    let ends = |bytes: &[u8], i: usize| -> Option<usize> {
        if bytes[i] != b'\\' {
            return None;
        }
        if bytes.get(i + 1) == Some(&b'\\') {
            // the row's end, with its star and its space where written
            let mut len = 2;
            if bytes.get(i + len) == Some(&b'*') {
                len += 1;
            }
            if bytes.get(i + len) == Some(&b'[')
                && let Some(close) = bytes[i + len..].iter().position(|b| *b == b']')
            {
                len += close + 1;
            }
            return Some(len);
        }
        let word = b"tabularnewline";
        (bytes[i + 1..].starts_with(word)
            && !bytes
                .get(i + 1 + word.len())
                .is_some_and(u8::is_ascii_alphabetic))
        .then_some(1 + word.len())
    };
    split_outside(&clean, ends)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// A row's cells, the text between two `&`.
fn table_cells(row: &str) -> Vec<&str> {
    split_outside(row, |bytes, i| (bytes[i] == b'&').then_some(1))
}

/// `side*` commands are footnotes in the margin — family
/// footnote, `:::form` carries the spelling.
fn family_of(command: &str) -> NoteFamily {
    if command.starts_with("end") {
        NoteFamily::Endnote
    } else {
        NoteFamily::Footnote
    }
}

/// Arguments nested deeper than this read as flattened prose and
/// are lowered no further: the text model's own guard against
/// pathological depth, the one its writers keep (`MAX_DEPTH` in
/// the engine's `graph/koine.rs`). An argument is lowered by a
/// scanner of its own, a level of recursion and a copy of its text
/// for each level. (The reader had no bound: 30,000 nested
/// `\footnote{`, or `\emph{`, in a file of a few hundred kilobytes
/// ended the process on a stack overflow.)
const MAX_DEPTH: usize = 128;

/// An argument's text as flattened prose: no command, no brace, no
/// comment, and nothing of what a command would have made of it. In
/// one pass and with no descent, for what is nested past
/// [`MAX_DEPTH`].
fn flat_prose(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut at = 0;
    while at < b.len() {
        match b[at] {
            b'%' => {
                while at < b.len() && b[at] != b'\n' {
                    at += 1;
                }
            }
            b'\\' => {
                at += 1;
                if at < b.len() && b[at].is_ascii_alphabetic() {
                    // a command's name leaves the space it stood in
                    while at < b.len() && (b[at].is_ascii_alphabetic() || b[at] == b'*') {
                        at += 1;
                    }
                    out.push(b' ');
                } else if at < b.len() {
                    // an escaped sign is itself (`\%`, `\&`), and
                    // `\\` ends a line
                    out.push(if b[at] == b'\\' { b' ' } else { b[at] });
                    at += 1;
                }
            }
            b'{' | b'}' => at += 1,
            b'~' => {
                out.push(b' ');
                at += 1;
            }
            c => {
                out.push(c);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The mini-lowering of an argument's raw text: the scanner after
/// it, its prose in `para`, the callouts it met in `inline` (each
/// with its place in that prose) and their bodies in `notes`. The
/// note counters start from `counters`, so a caller that keeps what
/// the argument holds numbers it with the document's own
/// ([`Lower::held_scan`]).
fn scan_inline(raw: &str, counters: Counters, depth: usize) -> Lower<'_> {
    let mut lower = Lower::new(raw);
    lower.depth = depth;
    lower.counters = counters;
    if depth > MAX_DEPTH {
        lower.para = flat_prose(raw);
        return lower;
    }
    while lower.pos < lower.src.len() {
        match lower.src[lower.pos] {
            b'%' => lower.skip_comment(),
            b'\\' => lower.command(),
            b'{' | b'}' => lower.pos += 1,
            b'~' => {
                lower.para.push(' ');
                lower.pos += 1;
            }
            _ => {
                let start = lower.pos;
                while lower.pos < lower.src.len()
                    && !matches!(lower.src[lower.pos], b'%' | b'\\' | b'{' | b'}' | b'~')
                {
                    lower.pos += 1;
                }
                lower
                    .para
                    .push_str(&String::from_utf8_lossy(&lower.src[start..lower.pos]));
            }
        }
    }
    lower
}
