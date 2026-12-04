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

use quarb_text::{Block, Container, HeadMeta, NoteFamily, TextModel};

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
const SKIP_ENVS: &[&str] = &[
    "tikzpicture",
    "titlepage",
    "comment",
    "tabular",
    "figure",
    "table",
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

struct Lower<'a> {
    src: &'a [u8],
    pos: usize,
    /// The scanner reads the file itself, and its positions are the
    /// file's (`:::offset`); the mini-lowering of an argument does
    /// not, and what it makes knows no place.
    of_file: bool,
    /// Where the command being read begins (its backslash).
    cmd_at: usize,
    /// Where the open paragraph's text began.
    para_at: usize,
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
    /// The auto-number for \footnote and bare \footnotemark, and
    /// the endnote family's own.
    counter: usize,
    e_counter: usize,
    /// Bare \footnotetext / \endnotetext bodies pair with these.
    text_counter: usize,
    e_text_counter: usize,
    /// Anchored asides (\marginpar / \marginnote) number here.
    a_counter: usize,
    /// Open list/quote environments, innermost last: the kind
    /// and whether an \item is open in THAT frame (per-frame,
    /// not shared — a nested list must not eat the outer
    /// item's close).
    envs: Vec<(&'static str, bool)>,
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
            of_file: false,
            cmd_at: 0,
            para_at: 0,
            bib_at: 0,
            out: Vec::new(),
            head: HeadMeta::default(),
            para: String::new(),
            inline: Vec::new(),
            notes: Vec::new(),
            bib_key: None,
            counter: 0,
            e_counter: 0,
            text_counter: 0,
            e_text_counter: 0,
            a_counter: 0,
            envs: Vec::new(),
        }
    }

    fn run(mut self) -> (Vec<Block>, HeadMeta) {
        self.of_file = true;
        while self.pos < self.src.len() {
            // (a paragraph begins at what first writes into it)
            if self.para.trim().is_empty() {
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
            let counters = [
                self.counter,
                self.e_counter,
                self.text_counter,
                self.e_text_counter,
                self.a_counter,
            ];
            let mut sub = scan_inline(&lemma, counters);
            [
                self.counter,
                self.e_counter,
                self.text_counter,
                self.e_text_counter,
                self.a_counter,
            ] = [
                sub.counter,
                sub.e_counter,
                sub.text_counter,
                sub.e_text_counter,
                sub.a_counter,
            ];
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
                self.a_counter += 1;
                let onym = self.a_counter.to_string();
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
            "label" => {
                // The promotion rule: a \label attached to a
                // sectioning command — nothing of the following
                // paragraph written yet — names the section as a
                // whole; mid-flow it is a point anchor at this
                // position.
                if let Some(key) = self.braced() {
                    // (past what the heading says of itself: where
                    // it stands, the callouts written in it)
                    let before = self
                        .out
                        .iter()
                        .rev()
                        .find(|b| !matches!(b, Block::Source { .. } | Block::NoteRef { .. }));
                    if self.para.trim().is_empty()
                        && matches!(before, Some(Block::Heading { .. } | Block::Label { .. }))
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
                    let text = quarb_text::normalize_ws(&strip_inline(&t));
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
                // macros); a command with no argument vanishes.
                let _ = self.optional();
                if let Some(content) = self.braced() {
                    self.para.push_str(&strip_inline(&content));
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
                // verse block. Auto-numbered marks inside verse
                // need explicit [n] — the sub-scan's counters are
                // isolated.
                let mut strophes: Vec<Vec<String>> = Vec::new();
                // the callouts of each line that is kept, by the
                // line's number as the lowering counts them
                let mut of_the_lines: Vec<(usize, Vec<Inline>)> = Vec::new();
                let mut line_no = 0usize;
                for chunk in body.split("\n\n") {
                    let mut lines = Vec::new();
                    for line in chunk.split("\\\\") {
                        let mut sub = Lower::new(line);
                        while sub.pos < sub.src.len() {
                            match sub.src[sub.pos] {
                                b'%' => sub.skip_comment(),
                                b'\\' => sub.command(),
                                b'{' | b'}' => sub.pos += 1,
                                b'~' => {
                                    sub.para.push(' ');
                                    sub.pos += 1;
                                }
                                _ => {
                                    let start = sub.pos;
                                    while sub.pos < sub.src.len()
                                        && !matches!(
                                            sub.src[sub.pos],
                                            b'%' | b'\\' | b'{' | b'}' | b'~'
                                        )
                                    {
                                        sub.pos += 1;
                                    }
                                    sub.para.push_str(&String::from_utf8_lossy(
                                        &sub.src[start..sub.pos],
                                    ));
                                }
                            }
                        }
                        self.notes.append(&mut sub.notes);
                        let text = quarb_text::normalize_ws(&sub.para);
                        let (callouts, rest): (Vec<Inline>, Vec<Inline>) =
                            std::mem::take(&mut sub.inline)
                                .into_iter()
                                .partition(|ev| matches!(ev, Inline::Note(..)));
                        self.inline.extend(rest);
                        if text.is_empty() {
                            // (a line of nothing is no line: its
                            // callouts are the block's, placeless)
                            self.inline.extend(callouts.into_iter().map(placeless));
                        } else {
                            line_no += 1;
                            if !callouts.is_empty() {
                                let placed = callouts
                                    .into_iter()
                                    .map(|ev| folded(ev, &sub.para))
                                    .collect();
                                of_the_lines.push((line_no, placed));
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
                for (line, callouts) in of_the_lines {
                    self.out.push(Block::AtLine { line });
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
            _ => {}
        }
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
            NoteFamily::Footnote => &mut self.counter,
            NoteFamily::Endnote => &mut self.e_counter,
            NoteFamily::Aside => &mut self.a_counter,
        }
    }

    fn body_counter(&mut self, family: NoteFamily) -> &mut usize {
        match family {
            NoteFamily::Footnote => &mut self.text_counter,
            NoteFamily::Endnote => &mut self.e_text_counter,
            NoteFamily::Aside => &mut self.a_counter,
        }
    }

    /// Flush the open paragraph as flow (Text inside containers,
    /// Paragraph otherwise), then its inline apparatus — callouts
    /// and index marks — in source order.
    fn flush_para(&mut self) {
        let handed = std::mem::take(&mut self.para);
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
        let counters = [
            self.counter,
            self.e_counter,
            self.text_counter,
            self.e_text_counter,
            self.a_counter,
        ];
        let mut sub = scan_inline(raw, counters);
        [
            self.counter,
            self.e_counter,
            self.text_counter,
            self.e_text_counter,
            self.a_counter,
        ] = [
            sub.counter,
            sub.e_counter,
            sub.text_counter,
            sub.e_text_counter,
            sub.a_counter,
        ];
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

/// `side*` commands are footnotes in the margin — family
/// footnote, `:::form` carries the spelling.
fn family_of(command: &str) -> NoteFamily {
    if command.starts_with("end") {
        NoteFamily::Endnote
    } else {
        NoteFamily::Footnote
    }
}

/// Strip inline markup from an argument's raw text: a recursive
/// mini-lowering that unwraps commands and drops the metadata ones
/// (a heading lemma or footnote body may itself carry \emph and
/// \label).
fn strip_inline(raw: &str) -> String {
    quarb_text::normalize_ws(&scan_inline(raw, [0; 5]).para)
}

/// The mini-lowering of an argument's raw text: the scanner after
/// it, its prose in `para`, the callouts it met in `inline` (each
/// with its place in that prose) and their bodies in `notes`. The
/// note counters start from `counters` (footnote, endnote, their
/// text counters, aside), so a caller that keeps what the argument
/// holds numbers it with the document's own.
fn scan_inline(raw: &str, counters: [usize; 5]) -> Lower<'_> {
    let mut lower = Lower::new(raw);
    [
        lower.counter,
        lower.e_counter,
        lower.text_counter,
        lower.e_text_counter,
        lower.a_counter,
    ] = counters;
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
