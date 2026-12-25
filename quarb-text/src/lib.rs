//! The text level: a shared, source-independent semantics for
//! written documents — sections, paragraphs, quotes, lists, and
//! verbatim blocks — produced by format crates and served by this
//! crate's single adapter.
//!
//! The block model follows the atrep markup language (litogramma's
//! koine core): every block is `(kind, taxis?, lemma?, body,
//! hypograph?)` — the lemma is the head or title, the hypograph the
//! footer or attribution, and a paragraph is the degenerate
//! lemma-less, hypograph-less block. The format adapters (`quarb-text-html`,
//! `quarb-text-markdown`, the built-in plain-text reader) lower
//! their format into the [`Block`] event stream; this crate derives
//! the section tree and implements the adapter once, so
//! `//section[::lemma ...]`, `//paragraph`, and `//blockquote` read
//! identically over any text substrate — including an atrep
//! document mounted by `quarb-atrep`.
//!
//! - Node names are the structural kinds: `section`, `paragraph`,
//!   `blockquote`, `unordered-list`, `ordered-list`,
//!   `unordered-item`, `ordered-item`, `verbatim` — plus the
//!   apparatus: `footnote` and `endnote` (a note is one node, its
//!   body, and stands outside the tree: its callout is the edge
//!   that leads to it, under the family's name, and the universal
//!   search reaches it), `aside` (litogramma's fourth
//!   deixis-attached family — anchored content, not apparatus),
//!   `index-mark`, and the verse vocabulary: `poetry` holding
//!   `stanza`s holding `line`s, the line's `::taxis` the citation
//!   coordinate (`strophe` and `stichos` through 0.74).
//! - `::lemma`, `::hypograph`, and `::taxis` are properties; bare
//!   `::` (and `::text`) is the flattened prose of the subtree,
//!   lemma first, hypograph last.
//! - `:::level` on a section is the source heading level;
//!   `:::lang` on a verbatim block is its declared language.
//! - Sections are derived from the flat heading stream by the
//!   outline rule: a heading closes every open section at its
//!   level or deeper, then opens a section under the nearest
//!   shallower one. Content before the first heading belongs to
//!   the document root. A heading inside an open container
//!   (blockquote, list) is decorative, not sectioning: it lowers
//!   to a paragraph of its text.
//! - Every kind admits `::lemma`, `::taxis`, and `::hypograph` —
//!   the atrep model, where these are universal affordances of a
//!   block rather than privileges of particular kinds.
//! - Tables denormalize into nested lists: an `ordered-list`
//!   carrying the `<tabula>` trait (`::lemma` = the caption), one
//!   `ordered-item` per row (`::taxis` = row number, `<row>`
//!   trait), one `unordered-item` per cell (`<cell>` trait) whose
//!   `::lemma` is the column name — from the header row in grids,
//!   from the row's `th` label otherwise; headerless cells carry
//!   no lemma. A lemma'd item flattens as `lemma: prose`, so a
//!   row exists, the bare cell text otherwise. Empty cells are
//!   skipped.

use quarb::{ArborAdapter, NodeId, Value};

mod ann;
pub mod render;
mod tier;
pub use render::{Render, render_node, render_nodes};

/// A block-level event in the text-level vocabulary — what a format
/// adapter emits. Headings arrive flat; the section tree is
/// derived here, once, for every adapter.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A flat heading: `level` is the source level (`h2` → 2, a
    /// LaTeX `\section` → its depth), `lemma` its text.
    Heading { level: u8, lemma: String },
    /// A plain paragraph — the implicit, lemma-less block.
    Paragraph { text: String },
    /// The literary reading (`lit:`): a prose block that is a
    /// speech — litogramma's `dialogue-line` (at-drama `@:-`),
    /// TEI's whole-paragraph `<said>` — with the unseen metadata
    /// its aphanes monosims carry (`prosopon`, the speaker) as
    /// fields and its genoses as traits.
    DialogueLine {
        text: String,
        genoses: Vec<String>,
        fields: Vec<(String, String)>,
    },
    /// The literary reading: an inline span of the preceding flow
    /// block — a quotation, an annotation (a name), an emphasis, a
    /// stage direction — named by its litogramma sim, at byte
    /// offsets into the block's normalized text, with its genoses
    /// as traits and its aphanes monosims as fields. Spans nest by
    /// containment of offsets: a name inside a speech is the
    /// speech's child.
    Span {
        kind: String,
        lo: u32,
        hi: u32,
        genoses: Vec<String>,
        fields: Vec<(String, String)>,
    },
    /// Inline code of the preceding flow block (the Readings, The
    /// Vocabulary: "Inline code is kept as a span"): HTML's `code`
    /// element and Markdown's backticks. The stretch of the block's
    /// text it marks, at byte offsets into the text AS HANDED, which
    /// the lowering folds with the text's white space as it folds a
    /// reference's place. It makes a span named `code`, which wears
    /// `<span>` and stands outside the tree; the block's prose is as
    /// it was, the code's words standing in it. (The user's rulings
    /// of 2026-12-08, AS152 and AS155. Until 0.78 no reading kept
    /// what the source set as code.)
    Code { lo: u32, hi: u32 },
    /// An inline node of the preceding flow block with text of its
    /// own that is NOT in the prose — the dictionary vocabulary's
    /// `inflection`, a lookup key the print never displays: named
    /// by `kind`, `<hidden>` beside its genoses, its fields as
    /// properties, standing at the end of the block.
    Hidden {
        kind: String,
        text: String,
        genoses: Vec<String>,
        fields: Vec<(String, String)>,
    },
    /// The literary reading: a milestone (`@("page:12")`) at an
    /// offset into the preceding flow block — `::scheme`,
    /// `::value`. Its `genoses` are what the source says of it
    /// beside its scheme: its unit, where a TEI milestone names both
    /// (`unit="page" resp="Stephanus"`), which it wears as a trait.
    Milestone {
        scheme: String,
        value: String,
        at: u32,
        genoses: Vec<String>,
    },
    /// The literary reading: unseen metadata on the preceding
    /// block itself (a paragraph's `eidos`).
    Annotate { fields: Vec<(String, String)> },
    /// The parsing pack: a token the source itself
    /// parsed — litogramma's at-epimerismos diaphane, which TEI's
    /// `w`/`pc`, the Russian National Corpus, OpenCorpora and
    /// PROIEL import to — at byte offsets into the preceding flow
    /// block, with its parsings (the first is the reading's; the
    /// rest are alternatives) and the onym a head may point at.
    Parsed {
        lo: u32,
        hi: u32,
        onym: Option<String>,
        parsings: Vec<Parsing>,
    },
    /// The parsing pack: a sentence the source declared (the
    /// periodos diaphane, TEI's `s`), at byte offsets into the
    /// preceding flow block, with the source's id.
    Periodos { lo: u32, hi: u32, id: String },
    /// The literary reading: a cast entry the source declares
    /// (at-drama's `@:!! name … !!:@(id)`, a dramatis-persona
    /// line, TEI's cast list) — the name, the id when the source
    /// gives one, the description as the node's text.
    Character {
        lemma: String,
        onym: Option<String>,
        text: String,
        genoses: Vec<String>,
    },
    /// The literary reading: genoses the preceding block wears as
    /// traits — the sim of a paragraph-level simmere that has no
    /// reading of its own (a block stage direction's paragraphs
    /// read `paragraph<stage-direction>`).
    Wear { genoses: Vec<String> },
    /// Inline content belonging directly to the open container (a
    /// list item's own text, a bare-text blockquote). With no open
    /// container it is read as a paragraph.
    Text { text: String },
    /// Open a nesting container. Items take their `unordered-` /
    /// `ordered-` flavor (and taxis) from the enclosing list.
    Open {
        kind: Container,
        lemma: Option<String>,
    },
    /// Close the innermost open container, optionally with its
    /// hypograph (footer or attribution).
    Close { hypograph: Option<String> },
    /// A verbatim block — code or other preformatted lines, kept
    /// as authored.
    Verbatim { lang: Option<String>, text: String },
    /// An in-text note callout (the deixis): `onym`
    /// names the body it cites within its family. Emitted after
    /// the flow block it sits in, whose own text stays clean of
    /// markers. It becomes the edge to its note (`->footnote`,
    /// `->endnote`, `->aside`), from the token it follows under a
    /// reading that holds tokens and from that block otherwise;
    /// one whose body is missing stays a node, the block's child.
    /// `family: None` means the source declares none (an HTML
    /// noteref): the callout takes its resolved body's family,
    /// and a dangling one defaults to footnote.
    NoteRef {
        onym: String,
        family: Option<NoteFamily>,
        /// The declared spelling placed this pair in the margin
        /// (a Tufte-style sidenote): surfaced as `:::form =
        /// "margin"` on both ends — the family stays footnote,
        /// placement is presentation.
        margin: bool,
        /// The callout's place: its byte offset in the text the
        /// producer handed over for the flow block it stands in
        /// (the paragraph's, the heading's, the `Text` chunk's, the
        /// verse line's or the cell's), AS HANDED. The lowering
        /// folds white space in that text and moves the offset
        /// with it ([`normalized_offset`]), so a producer reports
        /// the length of its buffer where it met the callout and
        /// nothing more. `None` where it cannot know. It is the
        /// citation in force at the note, and the node answers it
        /// as `:::at`, in characters of the block's prose
        /// ([`TextModel::chars_at`]).
        at: Option<u32>,
    },
    /// An index mark: an invisible anchor declaring
    /// this place concerns `term`. The back-of-book index is a
    /// query over these, never a stored structure.
    IndexMark { term: String },
    /// A reference mark — the text-level mention (html's in-prose
    /// `<a href>`, markdown's `[text](url)`, LaTeX's `\ref`):
    /// `target` is the identifier as written, `text` the authored
    /// link text (LaTeX `\ref` has none), and `internal` is the
    /// producer's declaration that the target names a label in
    /// *this* document (`#fragment`, a `\ref` key) rather than
    /// another document. A mention, not an attachment: refs do
    /// not carry `<deixis>`. `at` is where the link's text starts in
    /// the text of the flow block it stands in, counted as a
    /// callout's place is ([`Block::NoteRef`]): the length of the
    /// producer's buffer where it met the link. `None` where the
    /// producer does not know. The node answers it as `:::at`, in
    /// characters of the block's prose, and a serializer writes the
    /// link there (the user's ruling of 2026-12-03).
    Ref {
        target: String,
        text: Option<String>,
        internal: bool,
        at: Option<u32>,
    },
    /// A point anchor — an invisible in-flow node bearing an
    /// `onym` at this position (LaTeX's mid-flow `\label`, an
    /// inline html `id=`). The IndexMark construction: child of
    /// its flow block, document order.
    Anchor { onym: String },
    /// A citation mark — the bibliography's mention (LaTeX's
    /// `\cite`, koine's cite monosim): `target` is the authored
    /// key, resolved against the `bib` bearers — a namespace of
    /// its own, separate from labels (LaTeX precedent). The
    /// `locator` is the mark's own pinpoint (`\cite[I.1]{key}`,
    /// `[@key, I.1]`), kept as written.
    Cite {
        target: String,
        locator: Option<String>,
    },
    /// One bibliographic entry: a block bearing its authored
    /// `key`. Unstructured sources (\bibitem) carry the full
    /// reference as `text`; structured ones (bibliogramma,
    /// BibTeX/BibLaTeX through it) carry `fields` — canonical
    /// campus name → value, Latin per the bibliogramma
    /// vocabulary — and the entry's `genus` (liber,
    /// commentarius, …).
    Bib {
        key: String,
        text: String,
        fields: Vec<(String, String)>,
        genus: Option<String>,
    },
    /// A block label: the innermost open section takes `onym` as
    /// the name it bears (a heading's `id`; a `\label` attached
    /// to a sectioning command — the promotion rule). With no
    /// open section it degrades to a point [`Block::Anchor`].
    Label { onym: String },
    /// A verse block (litogramma's stichoi model): strophes of
    /// lines, denormalized like [`Block::Table`]; a strophe
    /// lowers to a `stanza` node, a line to a `line`. Lines
    /// arrive flattened by the adapter and are kept as authored;
    /// the line's `::taxis` numbers lines 1-based, CONTINUOUSLY
    /// across stanzas — the citation coordinate.
    Verse {
        lemma: Option<String>,
        strophes: Vec<Vec<String>>,
        hypograph: Option<String>,
    },
    /// The marks that follow stand in line `line` of the verse block
    /// before them (1-based, the lines that are kept, as the line's
    /// `::taxis` numbers them): their offsets are that line's. Until
    /// the next flow block, a mark is filed on the line.
    AtLine { line: usize },
    /// The marks that follow stand in a cell of the table before
    /// them: row `row` of its body rows and cell `cell` of that row
    /// as handed over, both 1-based. Until the next flow block a mark
    /// is filed on the cell, its offset the cell's. A cell that is
    /// empty has no node, and the marks stay where they were. Row 0
    /// is the table itself: a mark met in its header or its caption,
    /// which are no nodes, is the table's and has no place.
    AtCell { row: usize, cell: usize },
    /// A name borne by a part of the table before it, addressed as
    /// [`Block::AtCell`] addresses it: the cell `cell` of the body
    /// row `row`, both 1-based; cell 0 is the row, row 0 the table (a
    /// header's name, a caption's, which are no nodes). A cell that
    /// is empty has no node, and its name is its row's. Where the
    /// part bears a name already, the name is a point in it. (The
    /// Readings: "any block element's id names its block", and a row
    /// and a cell are items of the reading; the ids of a table's
    /// rows and cells named nothing, and a link to one landed
    /// nowhere.)
    LabelAt {
        row: usize,
        cell: usize,
        onym: String,
    },
    /// Where the node just made stands in the source: the block the
    /// event before this one made, or the callout just handed over,
    /// starts at byte `offset` of the text the producer read
    /// (`:::offset` on a node, `$-::offset` on a callout's edge; the
    /// user's words of 2026-11-27: "We should have adapters provide
    /// ::offset where possible, if not, ::offset is null", "both have
    /// their place, $-::offset and //node:::offset"). A producer that
    /// does not know says nothing, and the node answers null.
    Source { offset: u32 },
    /// The marks that follow stand in the lemma of the block just
    /// opened, or in the hypograph of the container just closed (a
    /// verse block is both), each at its place in that text as
    /// handed over: until the next block, a mark is filed on that
    /// block. (A mark met in a container's lemma was filed on
    /// whatever flow block stood before the container.)
    AtPart { part: Part },
    /// A table, denormalized here into nested lists (rows =
    /// ordered items with the `<row>` trait, cells = unordered
    /// items with the `<cell>` trait and the column name as
    /// `::lemma`). Header *detection* is the adapter's job; the
    /// lowering rule lives here. A cell's own `label` (a row's
    /// `th`) wins over the positional `headers` entry.
    Table {
        lemma: Option<String>,
        headers: Option<Vec<String>>,
        rows: Vec<Vec<Cell>>,
    },
}

/// One table cell as an adapter hands it over: the text, plus the
/// label a row-shaped dialect attaches directly (an infobox row's
/// `th`). Grid dialects leave `label` empty and let the lowering
/// zip the header row on by ordinal.
///
/// A cell that spans columns or rows says so (`colspan`, `rowspan`;
/// 0 and 1 both mean the cell's own place), and the lowering lays
/// the table out by them: a cell is named by the column it stands
/// in. A header cell that stands as a cell of a body row, a row's
/// header in a table that has a header row too, is `head`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cell {
    pub label: Option<String>,
    pub text: String,
    pub colspan: u16,
    pub rowspan: u16,
    pub head: bool,
}

impl Cell {
    /// A cell of one column and one row: its text, and the label a
    /// row-shaped dialect attaches to it.
    pub fn new(label: Option<String>, text: impl Into<String>) -> Cell {
        Cell {
            label,
            text: text.into(),
            ..Cell::default()
        }
    }
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Cell::new(None, text)
    }
}

/// A table as its producer handed it, kept on the table's node at
/// the lowering: the header row, and every row's cells, each with
/// its spans and the node it was lowered to. The grid `| #` and the
/// writers read ([`quarb::adapter::TABLE_GRID`]) is laid out from it
/// when one of them asks ([`TableSource::laid_out`]), and held
/// nowhere: a document pays for its tables' grids where a query
/// reads them. (The grid was laid out at the lowering and kept, a
/// copy of a cell's text for every place of its span: a page of
/// nine kilobytes, one cell spanning a thousand columns of a
/// thousand rows, took a gigabyte to mount for a query that counted
/// its paragraphs. The review of 2026-12-17, text B3.)
#[derive(Debug, Clone, PartialEq, Eq)]
struct TableSource {
    /// The header row's texts by column, white space folded, where
    /// the table has one.
    headers: Option<Vec<String>>,
    /// The rows' cells in the order handed.
    rows: Vec<Vec<SourceCell>>,
}

/// One cell of a [`TableSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceCell {
    /// The label a row-shaped dialect attached, as handed.
    label: Option<String>,
    /// The cell's text, white space folded: the grid's text of every
    /// place the cell fills, whatever a later pass makes of its node.
    text: String,
    colspan: u16,
    rowspan: u16,
    head: bool,
    /// The node the cell was lowered to; none for an empty cell.
    node: Option<NodeId>,
}

/// What stands at a place of a table's grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// An empty cell, or no cell at all.
    Nothing,
    /// A cell, by its row and its place in the row as handed: the
    /// place itself, or one its span covers.
    Cell(u32, u32),
    /// The label of a labeled row, by the row, where it stands first
    /// in a grid without a header.
    Label(u32),
}

/// A table's grid laid out ([`TableSource::laid_out`]): what `| #`
/// reads (spec: The Table, the constructor on a node).
struct Laid {
    /// The header row's texts by column, or the labels of a table of
    /// labeled rows; none for a table that has neither.
    header: Option<Vec<String>>,
    /// Every body row opens with a header cell: the table's index.
    index: bool,
    /// What stands at each place, by row and column: a spanning cell
    /// at every place of its span.
    rows: Vec<Vec<Place>>,
    /// The label of each row as handed that is a labeled row, white
    /// space folded.
    labels: Vec<Option<String>>,
}

impl TableSource {
    /// The table laid out as its spans say (the HTML table model): a
    /// cell stands in the first column of its row that no span from
    /// a row above still covers, and covers `colspan` columns there
    /// and `rowspan` rows down. A table of labeled rows (an infobox)
    /// is turned: its labels are the columns, and each column of
    /// cells a row. [`lower_table`] walks the same columns to name
    /// each cell by the header it stands under.
    fn laid_out(&self) -> Laid {
        let labeled_row = |r: &[SourceCell]| !r.is_empty() && r.iter().all(|c| c.label.is_some());
        let valued = |r: &[SourceCell]| r.iter().any(|c| !c.text.is_empty());
        let labeled = self.labeled();
        let labels: Vec<Option<String>> = self
            .rows
            .iter()
            .map(|row| {
                (self.headers.is_none() && labeled_row(row))
                    .then(|| normalize_ws(row[0].label.as_deref().unwrap_or("")))
            })
            .collect();
        // what a span from a row above still fills, with whether it
        // is a header cell
        let mut covered: Covered<(Place, bool)> = Covered::default();
        let mut grid: Vec<Vec<(Place, bool)>> = Vec::with_capacity(self.rows.len());
        // the labels in the order first met, each with the row that
        // first bore it and the cells under it
        let mut by_label: Vec<(usize, Vec<Place>)> = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            let mut line: Vec<(Place, bool)> = Vec::new();
            // the row's label, where it is a labeled row: a column
            // of the table of labeled rows (a row with no value adds
            // nothing to it), and the first cell of a grid's row
            let row_label = labels[i].as_deref();
            let row_valued = valued(row);
            if !labeled && row_label.is_some() {
                line.push((Place::Label(i as u32), true));
            }
            for (k, cell) in row.iter().enumerate() {
                covered.pass(line.len(), |columns, filled| {
                    line.extend(std::iter::repeat_n(filled, columns))
                });
                let column = line.len();
                let across = usize::from(cell.colspan.max(1));
                let place = if cell.text.is_empty() {
                    Place::Nothing
                } else {
                    Place::Cell(i as u32, k as u32)
                };
                line.extend(std::iter::repeat_n((place, cell.head), across));
                covered.fill(
                    column..column + across,
                    cell.rowspan.max(1) - 1,
                    (place, cell.head),
                );
                // (an empty cell keeps its place in its label's column)
                if labeled
                    && row_valued
                    && let Some(l) = row_label
                {
                    match by_label
                        .iter_mut()
                        .find(|(first, _)| labels[*first].as_deref() == Some(l))
                    {
                        Some((_, cells)) => cells.push(place),
                        None => by_label.push((i, vec![place])),
                    }
                }
            }
            covered.pass(line.len(), |columns, filled| {
                line.extend(std::iter::repeat_n(filled, columns))
            });
            grid.push(line);
        }
        if labeled {
            // the labels are the columns, and each column of cells a
            // row: an infobox is one row
            let depth = by_label.iter().map(|(_, c)| c.len()).max().unwrap_or(0);
            return Laid {
                header: Some(
                    by_label
                        .iter()
                        .map(|(first, _)| labels[*first].clone().unwrap_or_default())
                        .collect(),
                ),
                index: false,
                rows: (0..depth)
                    .map(|k| {
                        by_label
                            .iter()
                            .map(|(_, c)| c.get(k).copied().unwrap_or(Place::Nothing))
                            .collect()
                    })
                    .collect(),
                labels,
            };
        }
        let width = grid
            .iter()
            .map(Vec::len)
            .chain(self.headers.iter().map(Vec::len))
            .max()
            .unwrap_or(0);
        let header = self.headers.clone().map(|mut h| {
            h.resize(width, String::new());
            h
        });
        Laid {
            index: header.is_some()
                && width > 1
                && !grid.is_empty()
                && grid
                    .iter()
                    .all(|r| r.first().is_some_and(|(_, head)| *head)),
            header,
            rows: grid
                .into_iter()
                .map(|r| {
                    let mut places: Vec<Place> = r.into_iter().map(|(place, _)| place).collect();
                    places.resize(width, Place::Nothing);
                    places
                })
                .collect(),
            labels,
        }
    }

    /// A table of labeled rows (an infobox): no header row, and
    /// every row of two or more cells is a label and its cells, at
    /// least one of them with a value in it. The producer hands a
    /// labeled row over as its cells, each carrying the label, and a
    /// label whose cells are all empty as the label alone, a head
    /// cell. One plain row of several cells and the table is a grid
    /// without a header, where a labeled row reads with its label
    /// standing first. The format's own tree is read by the same
    /// test (`tabula`), so `| #` answers one table on both levels.
    fn labeled(&self) -> bool {
        let labeled_row = |r: &[SourceCell]| !r.is_empty() && r.iter().all(|c| c.label.is_some());
        let label_alone = |r: &[SourceCell]| {
            r.first().is_some_and(|c| c.head && c.label.is_none())
                && r[1..]
                    .iter()
                    .all(|c| !c.head && c.label.is_none() && c.text.is_empty())
        };
        let valued = |r: &[SourceCell]| r.iter().any(|c| !c.text.is_empty());
        self.headers.is_none()
            && self.rows.iter().any(|r| labeled_row(r) && valued(r))
            && !self
                .rows
                .iter()
                .any(|r| r.len() >= 2 && !labeled_row(r) && !label_alone(r))
    }

    /// The text at a place of the grid `laid` is of this table.
    fn text<'a>(&'a self, laid: &'a Laid, place: Place) -> &'a str {
        match place {
            Place::Nothing => "",
            Place::Cell(i, k) => &self.rows[i as usize][k as usize].text,
            Place::Label(i) => laid.labels[i as usize].as_deref().unwrap_or(""),
        }
    }
}

/// The columns of a table that spans from the rows above still
/// fill, as runs: the columns from `from` up to `to`, for `left` rows
/// more, with what fills them. A run, and no entry for each column:
/// a cell that spans a thousand columns costs what a cell of one
/// does, at the lowering and at every row its span covers.
#[derive(Debug)]
struct Covered<T> {
    /// By the first column: (the column past the last, the rows
    /// left, what fills them). No two overlap, none has no row left.
    runs: std::collections::BTreeMap<usize, (usize, u16, T)>,
}

impl<T> Default for Covered<T> {
    fn default() -> Self {
        Covered {
            runs: Default::default(),
        }
    }
}

impl<T: Copy> Covered<T> {
    /// The columns from `column` on that spans from above fill
    /// without a gap, in the row now read: each run met is told to
    /// `each`, the count of its columns and what fills them, and has
    /// one row fewer left. Answers the column after them, where the
    /// row's next cell stands. (A run may be entered past its first
    /// column, where a row's label stands before it: the columns
    /// before keep their rows.)
    fn pass(&mut self, mut column: usize, mut each: impl FnMut(usize, T)) -> usize {
        while let Some((&from, &(to, left, of))) = self.runs.range(..=column).next_back()
            && to > column
        {
            each(to - column, of);
            if from < column {
                self.runs.insert(from, (column, left, of));
            } else {
                self.runs.remove(&from);
            }
            if left > 1 {
                self.runs.insert(column, (to, left - 1, of));
            }
            column = to;
        }
        column
    }

    /// A cell stands in `columns` and fills them for `left` rows
    /// more: what a span from above filled there is the cell's from
    /// this row on.
    fn fill(&mut self, columns: std::ops::Range<usize>, left: u16, of: T) {
        if let Some((&from, &(to, rows, was))) = self.runs.range(..columns.start).next_back()
            && to > columns.start
        {
            self.runs.insert(from, (columns.start, rows, was));
            if to > columns.end {
                self.runs.insert(columns.end, (to, rows, was));
            }
        }
        let inside: Vec<usize> = self
            .runs
            .range(columns.clone())
            .map(|(&from, _)| from)
            .collect();
        for from in inside {
            if let Some((to, rows, was)) = self.runs.remove(&from)
                && to > columns.end
            {
                self.runs.insert(columns.end, (to, rows, was));
            }
        }
        if left > 0 && !columns.is_empty() {
            self.runs.insert(columns.start, (columns.end, left, of));
        }
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Cell::new(None, text)
    }
}

/// The name of a drama speech's node, in every reading (the user's
/// ruling of 2026-11-26: "speech and <spoken> it is"; a speech may
/// be a monologue, so the block is no `dialogue`). Litogramma's sim
/// was `dialogue`, and both names are read.
pub const SPEECH: &str = "speech";
// (The names these kinds bore through 0.74, `dialogue`, `verse`,
// `strophe`, `stichos` and the trait `dangling`, were told to a step
// that asked for one, KIND_RENAMED, by the user's ruling of
// 2026-11-26: "The note stays through 0.76 and then goes". They went
// in 0.80; a bare atrep document keeps the words that are
// litogramma's own, in the `quarb-atrep` adapter.)
/// The block of verse and its parts: a `poetry` holds `stanza`s and
/// a stanza its `line`s (the user's rulings of 2026-11-27: "stanza
/// and line in 0.75", and of the block, which was `verse`, "Agreed
/// with poetry > stanza > line.").
pub const POETRY: &str = "poetry";
/// See [`POETRY`].
pub const STANZA: &str = "stanza";
/// See [`STANZA`].
pub const LINE: &str = "line";

/// What a milestone is, the name of its edge under every scheme, and
/// the scheme of a source that names none.
pub const MILESTONE: &str = "milestone";
/// The edges of a span's two ends (the user's words of 2026-11-27:
/// "the span as a pair of milestones (start, end)"): each a position,
/// told by the token that follows it, so `start` leads to the span's
/// first token and `end` to the token after its last.
pub const START: &str = "start";
/// See [`START`].
pub const END: &str = "end";
/// What stands before a trait of reference on a reference that
/// resolves to nothing (`<undef-ref>`, `<undef-noteref>`,
/// `<undef-siglum>`; the user's ruling of 2026-11-27).
pub const UNDEF: &str = "undef-";

/// The trait of a block that is the speaker's words, under the
/// literary reading: a paragraph of a speech that wears no sim of
/// its own, its verse, a prose dialogue line; not a stage direction
/// that stands inside the speech.
pub const SPOKEN: &str = "spoken";

/// The nesting containers an adapter opens and closes explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Container {
    Blockquote,
    UnorderedList,
    /// `start` is the first item's ordinal (Markdown's `3.` lists).
    OrderedList {
        start: i64,
    },
    /// A list item; flavor and taxis come from the enclosing list.
    Item,
    /// A note body (the noted): opens a note node of
    /// its family at the document root — litogramma's canonical
    /// document-end placement — holding its own blocks. `margin`
    /// as on [`Block::NoteRef`].
    Note {
        onym: String,
        family: NoteFamily,
        margin: bool,
    },
    /// The dictionary vocabulary: an entry, the open's lemma its
    /// headword (which registers as its onym unless one is
    /// given), the taxis its homograph number.
    Entry {
        taxis: Option<i64>,
        onym: Option<String>,
    },
    /// A sense under an entry: the taxis its number at its depth,
    /// the open's lemma a gloss-title when the source gives one.
    Sense {
        taxis: Option<i64>,
    },
    /// A drama speech (litogramma's `@: Speaker … :@` and its verse
    /// variant; TEI's `<sp>`): a node named [`SPEECH`]
    /// that holds its paragraphs, its verse and the block stage
    /// directions inside it, the open's lemma its speech prefix
    /// (`::lemma`, never prose). The user's ruling of 2026-11-26:
    /// litogramma's structure mapped as it is, "the current mapping
    /// is clearly wrong". (The speech was its first paragraph
    /// relabelled, and what followed in the same speech were plain
    /// siblings that knew no speaker: 53 paragraphs of Hamlet.)
    Speech,
}

/// The deixis-attached families litogramma's canon names
///: each family's callout and body
/// share its name. `Aside` rides the same construction —
/// koine's `aside` sim, an anchored body whose insertion point
/// is a deixis — but is content, not apparatus: its bodies do
/// not carry `<note>`.
/// A part of a block that is not its own text: the lemma it opens
/// with, the hypograph it closes with ([`Block::AtPart`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Lemma,
    Hypograph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoteFamily {
    Footnote,
    Endnote,
    Aside,
}

impl NoteFamily {
    fn kind(self) -> Kind {
        match self {
            NoteFamily::Footnote => Kind::Footnote,
            NoteFamily::Endnote => Kind::Endnote,
            NoteFamily::Aside => Kind::Aside,
        }
    }
}

/// One parsing of a source-parsed token, in the
/// pack's own vocabulary: the lexeme's lemma, the part of speech
/// (`UPOS` or `UPOS/XPOS`), the accidents (features, in the
/// source's spelling), a semantic class, the head's onym and the
/// dependency relation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsing {
    pub lexema: Option<String>,
    pub meros: Option<String>,
    pub parepomena: Option<String>,
    pub semasia: Option<String>,
    pub kephale: Option<String>,
    pub schesis: Option<String>,
}

/// A source-parsed token waiting for the tokenizer: its byte
/// range in the block's prose, its onym, its parsings.
#[derive(Debug, Clone)]
struct DeclaredToken {
    lo: u32,
    hi: u32,
    onym: Option<String>,
    parsings: Vec<Parsing>,
}

/// A row of a cast table: the character's id (the
/// `prosopon` a mention answers), its name, the pattern a word
/// token must match to be its mention, and the table's other
/// columns as the character's fields.
#[derive(Debug, Clone)]
pub struct CastRow {
    pub id: String,
    pub name: String,
    pub pattern: Option<regex::Regex>,
    /// How many word tokens the pattern spans (a `mention` or
    /// `stem` of several words matches a run of tokens).
    pub words: usize,
    pub fields: Vec<(String, String)>,
}

impl CastRow {
    /// Read a cast table from a CSV file: an `id` column (required),
    /// a `name`, and the pattern a word token must match to be the
    /// character's mention — `pattern` as a regex, `stem` (or
    /// `prefix`) as a prefix, or `mention` / `form` as the whole
    /// word — with every
    /// other column kept as the character's fields.
    pub fn read_csv(path: &str) -> Result<Vec<CastRow>, String> {
        Self::read(csv::Reader::from_path(path).map_err(|e| e.to_string())?)
    }

    /// The same table from its text: a host that holds the file's
    /// contents and no path (a browser).
    pub fn read_csv_text(text: &str) -> Result<Vec<CastRow>, String> {
        Self::read(csv::Reader::from_reader(text.as_bytes()))
    }

    fn read<R: std::io::Read>(mut reader: csv::Reader<R>) -> Result<Vec<CastRow>, String> {
        let headers: Vec<String> = reader
            .headers()
            .map_err(|e| e.to_string())?
            .iter()
            .map(str::to_string)
            .collect();
        if !headers.iter().any(|h| h == "id") {
            return Err(format!(
                "a cast table needs an id column (found: {})",
                headers.join(", ")
            ));
        }
        let mut rows = Vec::new();
        for record in reader.records() {
            let record = record.map_err(|e| e.to_string())?;
            let get = |k: &str| {
                headers
                    .iter()
                    .position(|h| h == k)
                    .and_then(|i| record.get(i))
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
            };
            let Some(id) = get("id") else { continue };
            let (pattern, words) = if let Some(p) = get("pattern") {
                let re = regex::Regex::new(p).map_err(|e| format!("cast pattern for {id}: {e}"))?;
                // A pattern of several words matches a run of that
                // many tokens, as a stem or a mention does.
                (Some(re), p.split_whitespace().count().max(1))
            } else if let Some(stem) = get("stem").or_else(|| get("prefix")) {
                let re = regex::Regex::new(&format!("^{}", regex::escape(stem))).unwrap();
                (Some(re), stem.split_whitespace().count())
            } else if let Some(form) = get("mention").or_else(|| get("form")) {
                let re = regex::Regex::new(&format!("^{}$", regex::escape(form))).unwrap();
                (Some(re), form.split_whitespace().count())
            } else {
                (None, 0)
            };
            let fields: Vec<(String, String)> = headers
                .iter()
                .zip(record.iter())
                .filter(|(h, v)| h.as_str() != "id" && !v.trim().is_empty())
                .map(|(h, v)| (h.clone(), v.trim().to_string()))
                .collect();
            rows.push(CastRow {
                id: id.to_string(),
                name: get("name").unwrap_or(id).to_string(),
                pattern,
                words,
                fields,
            });
        }
        Ok(rows)
    }
}

/// The structural kind of a node — also its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Document,
    Section,
    /// The literary reading's cast entry: a character
    /// declared by the source or by a cast table, `::lemma` its
    /// name, `::onym` its id, `<-character` its mentions.
    Character,
    /// The literary reading's gazetteer entry: a place
    /// declared by a places table, `::lemma` its name, `::onym` its
    /// id, `<-place` its mentions.
    Place,
    Paragraph,
    Blockquote,
    UnorderedList,
    OrderedList,
    UnorderedItem,
    OrderedItem,
    Verbatim,
    /// A note, its body. (The callout's record shares the kind by
    /// construction, litogramma F5: it names the edge.)
    Footnote,
    /// The second note family, same construction.
    Endnote,
    /// The anchored-content family, same construction
    /// (litogramma's aside): body + insertion-point deixis. Content, not
    /// apparatus — no `<note>` on its bodies.
    Aside,
    /// The notes of a family mounted in the tree (`?notes=mounted`):
    /// a node at the root that holds them.
    Footnotes,
    /// See [`Kind::Footnotes`].
    Endnotes,
    /// An index mark: `::term`, in flow position.
    IndexMark,
    /// A reference mark: `::target`, `-->` resolves it.
    Ref,
    /// A citation mark: `::target` the authored key, resolved
    /// against the `bib` namespace.
    Cit,
    /// One bibliographic entry: `::onym` the key it bears, its
    /// projection the full reference text.
    Bib,
    /// A point anchor: `::onym`, an invisible in-flow bearer.
    Anchor,
    /// The verse vocabulary: the stichoi container…
    Verse,
    /// …its stanzas (the model's strophes)…
    Stanza,
    /// …and their lines (its stichos), `::taxis` the citation
    /// coordinate.
    Line,
    /// The corpus reading: one token of a prose
    /// block — a UAX #29 word segment — with `::` its form,
    /// `::lower` the case-folded form, `<word>` / `<number>` /
    /// `<punct>` its class, `:::n` its position in the document
    /// and `:::sentence` the UAX #29 sentence it falls in. The
    /// tokens sit under the block's derived `sentence` nodes
    /// — the sentence tier — and a treebank's
    /// A treebank's sentence: in a standalone CoNLL-U
    /// document the file's blank-line blocks are declared
    /// structure that nothing re-segments, so each is a prose
    /// block — `::` its text (`# text`, else the forms joined per
    /// `SpaceAfter`), `::id` its `# sent_id`, every other `# key =
    /// value` comment a property — and under `corpus:` its tokens
    /// are its children. Over prose, a sidecar's sentence stays an
    /// annotation on the token.
    Sentence,
    /// The literary reading's prose block that is one line of
    /// dialogue: litogramma's `dialogue-line`.
    DialogueLine,
    /// A drama speech (`@: Speaker`, its verse variant `@:~`, TEI's
    /// `<sp>`), in every reading: a block that holds its paragraphs,
    /// its verse and the block stage directions inside it; the lemma
    /// is the printed speech prefix, never prose. Its node's name is
    /// [`SPEECH`].
    Speech,
    /// The literary reading's inline span, named by its sim
    /// (`quotation`, `annotation`, `emphasis`, …).
    Span,
    /// The literary reading's milestone, a point in the prose.
    Milestone,
    /// A scheme a document's milestones count in: a node outside
    /// the tree, named as the scheme, whose children are that
    /// scheme's milestones in the order of the text
    /// (`*//stephanus/30e`).
    Scheme,
    /// The dictionary vocabulary: a record named by its headword.
    Entry,
    /// A sense under an entry, nested as the dictionary subdivides.
    Sense,
}

impl Kind {
    fn name(self) -> Option<&'static str> {
        Some(match self {
            Kind::Document => return None,
            Kind::Section => "section",
            Kind::Paragraph => "paragraph",
            Kind::Blockquote => "blockquote",
            Kind::Footnote => "footnote",
            Kind::Endnote => "endnote",
            Kind::Aside => "aside",
            Kind::Footnotes => "footnotes",
            Kind::Endnotes => "endnotes",
            Kind::IndexMark => "index-mark",
            Kind::Ref => "ref",
            Kind::Cit => "cit",
            Kind::Bib => "bib",
            Kind::Anchor => "anchor",
            Kind::Verse => POETRY,
            Kind::Stanza => STANZA,
            Kind::Line => LINE,
            Kind::UnorderedList => "unordered-list",
            Kind::OrderedList => "ordered-list",
            Kind::UnorderedItem => "unordered-item",
            Kind::OrderedItem => "ordered-item",
            Kind::Verbatim => "verbatim",
            Kind::Sentence => "sentence",
            Kind::DialogueLine => "dialogue-line",
            Kind::Character => "character",
            Kind::Place => "place",
            Kind::Speech => SPEECH,
            // The adapter answers the sim name kept on the node.
            Kind::Span => "span",
            Kind::Milestone => MILESTONE,
            Kind::Scheme => "scheme",
            Kind::Entry => "entry",
            Kind::Sense => "sense",
        })
    }
}

struct Node {
    kind: Kind,
    /// Shared: a table's cells bear their column's header, one text
    /// for the column and no copy a cell (the review of 2026-12-17,
    /// fix F4).
    lemma: Option<std::sync::Arc<str>>,
    hypograph: Option<String>,
    taxis: Option<i64>,
    /// Source heading level, on sections.
    level: Option<u8>,
    /// Declared language, on verbatim blocks.
    lang: Option<String>,
    /// First ordinal of an ordered list (not exposed; feeds the
    /// items' taxis).
    start: i64,
    /// The node's own (direct) text, before subtree flattening.
    text: String,
    /// The flattened prose of the subtree — the `::` projection.
    prose: String,
    /// The node heads a denormalized table (`<table>` trait).
    table: bool,
    /// The table as handed, on the node that heads it: `| #` and the
    /// writers read the grid laid out from it.
    grid: Option<Box<TableSource>>,
    /// The node is a denormalized table row (`<row>` trait).
    row: bool,
    /// The node is a denormalized table cell (`<cell>` trait).
    cell: bool,
    /// The apparatus: the note name as written —
    /// and, on an index mark, the term.
    onym: Option<String>,
    /// A callout's record rather than a body: the row of the edge
    /// to its note, and a node of the tree only where it dangles.
    deixis: bool,
    /// A callout whose body is missing (`<dangling>`).
    dangling: bool,
    /// A callout whose source declared no family: resolution may
    /// re-kind it from the body it reaches.
    family_open: bool,
    /// The declared spelling was a margin form (`:::form`).
    margin: bool,
    /// Callout -> body edge, once resolved.
    note_edge: Option<NodeId>,
    /// Body <- callouts (the reverse index).
    cites: Vec<NodeId>,
    /// A ref's target identifier, as written.
    target: Option<String>,
    /// A cit's locator (page, chapter, line), as written.
    locator: Option<String>,
    /// The producer declared the target in-document.
    internal: bool,
    /// A structured bib entry's fields (campus → value) and its
    /// genus, per the bibliogramma vocabulary.
    fields: Vec<(String, String)>,
    genus: Option<String>,
    /// Ref -> bearer edge, once resolved (in-document).
    ref_edge: Option<NodeId>,
    /// Bearer <- refs (the reverse index).
    ref_cites: Vec<NodeId>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// A sentence the corpus reading derived at mount (ruling
    /// #64) — from the segmentation in force, never declared by
    /// the source — as against a treebank's declared one.
    derived: bool,
    /// The literary reading: the genoses a simmere wore (its
    /// traits), the sim name of a span, its byte range in the
    /// flow block's text, and the tokens it covers.
    genoses: Vec<String>,
    span_kind: Option<String>,
    at: Option<(u32, u32)>,
    /// The range was measured in the host's lemma, not its text:
    /// a span met in an entry's headword line.
    at_in_lemma: bool,
    /// …or in its hypograph ([`Block::AtPart`]).
    at_in_hypograph: bool,
    /// A callout that is a block by itself and closes the block it
    /// is filed on: it stands after that block's last word.
    closes: bool,
    /// Where the node starts in the text its producer read, in
    /// bytes, where the producer said ([`Block::Source`]).
    source: Option<u32>,
    span_tokens: Vec<NodeId>,
    /// On a milestone, the scheme node that holds it
    /// ([`gather_schemes`]): its parent, as the adapter answers.
    holder: Option<NodeId>,
    /// A span that stands outside the tree ([`mark_outside_spans`]):
    /// every span but the dictionary vocabulary's inline apparatus.
    outside: bool,
    /// The character a mention resolves to (`->character`), and on
    /// a character the mentions that resolve to it (`<-character`).
    character: Option<NodeId>,
    mentions: Vec<NodeId>,
    /// The place a mention resolves to (`->place`); a place keeps
    /// its mentions in `mentions` too.
    place: Option<NodeId>,
    /// The parsing pack's tokens and sentences declared on this
    /// flow block, consumed by the tokenizer.
    declared_tokens: Vec<DeclaredToken>,
    declared_sentences: Vec<(u32, u32, String)>,
}

/// A token's class — the trait it wears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenClass {
    /// Carries a letter.
    Word,
    /// Carries a digit and no letter.
    Number,
    /// Everything else that is not whitespace.
    Punct,
}

impl TokenClass {
    fn name(self) -> &'static str {
        match self {
            TokenClass::Word => "word",
            TokenClass::Number => "number",
            TokenClass::Punct => "punct",
        }
    }
}

/// A mention: a span of tokens an annotation marks as
/// a named entity or a coreference mention — the sentence pattern
/// again, an annotation on the tokens, never a container. Decoded
/// at mount from a `ner` key in MISC (BIO and BIOES tags) and from
/// CorefUD's `Entity=` bracket notation.
#[derive(Debug, Clone)]
struct Mention {
    tokens: Vec<NodeId>,
    /// The entity type (PERSON, GPE, …), when the source names one.
    etype: Option<String>,
    /// The coreference cluster id, when the source declares one.
    cluster: Option<String>,
}

/// The bracket entries of a CorefUD `Entity=` value, which may
/// run together (`(e4-object-5-(e3-person-3-`, `e3)(e5-x-1)`) or
/// be `|`-separated: an opening entry runs from its `(` to the
/// next bracket, a closing one ends at its `)`.
fn entity_entries(spec: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in spec.split('|') {
        let mut cur = String::new();
        for ch in piece.chars() {
            if ch == '(' && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
            if ch == ')' {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// `Key=Value|Key=Value` (FEATS, MISC) as pairs; an entry without
/// `=` keeps its text as the key with an empty value; `_` is none.
fn key_values(column: &str) -> Vec<(String, String)> {
    if column == "_" || column.is_empty() {
        return Vec::new();
    }
    column
        .split('|')
        .filter(|e| !e.is_empty())
        .map(|e| match e.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (e.to_string(), String::new()),
        })
        .collect()
}

/// The UAX #29 sentence spans of a block's prose — with the
/// sentence bonds applied when a `.desm` set is in force (the
/// `syndesmos` crate: abbreviations a sentence may end in without
/// ending, and patterns whose match straddles a break).
fn sentence_spans(prose: &str, bonds: Option<&syndesmos::Syndesmos>) -> Vec<(usize, usize)> {
    let raw: Vec<(usize, &str)> = match bonds {
        Some(b) => b.split_sentence_bound_indices(prose),
        None => {
            use unicode_segmentation::UnicodeSegmentation;
            prose.split_sentence_bound_indices().collect()
        }
    };
    raw.into_iter()
        .filter(|(_, seg)| !seg.trim().is_empty())
        .map(|(at, seg)| (at, at + seg.len()))
        .collect()
}

/// The ten standard CoNLL-U columns, in order.
const CONLLU_COLUMNS: [&str; 10] = [
    "ID", "FORM", "LEMMA", "UPOS", "XPOS", "FEATS", "HEAD", "DEPREL", "DEPS", "MISC",
];

/// One token line of a CoNLL-U sentence, as read.
#[derive(Debug, Clone, Default)]
struct ConlluToken {
    id: String,
    /// A multiword range `a-b`, parsed.
    range: Option<(u32, u32)>,
    /// The numeric id of a word, or an empty node's integer part.
    ord: u32,
    /// An empty node (`8.1`).
    empty: bool,
    form: String,
    lemma: String,
    upos: String,
    xpos: String,
    feats: String,
    head: String,
    deprel: String,
    deps: String,
    misc: String,
    /// CoNLL-U Plus columns beyond the ten, under their declared
    /// names with `:` read as `-`.
    extra: Vec<(String, String)>,
}

/// One sentence block of a CoNLL-U file.
#[derive(Debug, Clone, Default)]
struct ConlluSentence {
    /// `# key = value` comments, in order (`sent_id`, `text`, …).
    comments: Vec<(String, String)>,
    /// `# newdoc [id = X]` opened a document before this sentence.
    newdoc: Option<Option<String>>,
    /// `# newpar [id = X]` opened a paragraph before this sentence.
    newpar: Option<Option<String>>,
    tokens: Vec<ConlluToken>,
}

/// A CoNLL-U file: its sentences and its file-level declarations
/// (`# global.columns`, `# global.Entity`).
#[derive(Debug, Clone, Default)]
struct ConlluDoc {
    sentences: Vec<ConlluSentence>,
    globals: Vec<(String, String)>,
}

/// Whether `text` reads as CoNLL-U: its first line that is neither
/// blank nor a `#` comment is a tab-separated token line whose id
/// is a word (`3`), a range (`3-4`) or an empty node (`3.1`), with
/// the ten columns (or, under a `# global.columns` header, that
/// header's count). The sniff for an extensionless input or a
/// pipe, where no `.conllu` names the reading.
pub fn looks_like_conllu(text: &str) -> bool {
    let mut columns = CONLLU_COLUMNS.len();
    for line in text.lines().take(200) {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if let Some(c) = line.strip_prefix('#') {
            if let Some((k, v)) = c.split_once('=')
                && k.trim() == "global.columns"
            {
                columns = v.split_whitespace().count().max(2);
            }
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != columns {
            return false;
        }
        let id = fields[0];
        let (a, b) = match id.split_once(['-', '.']) {
            Some((a, b)) => (a, Some(b)),
            None => (id, None),
        };
        return a.parse::<u32>().is_ok() && b.is_none_or(|b| b.parse::<u32>().is_ok());
    }
    false
}

/// The treebank files of a directory, for the set readings: every
/// `.conllu` / `.conllup` beneath `dir` (a UD treebank's train /
/// dev / test, a release's languages), named by their path
/// relative to `dir`, in path order. Hidden entries are skipped.
/// An empty set is an error: the directory holds no treebank.
pub fn read_conllu_dir(dir: &std::path::Path) -> Result<Vec<(String, String)>, String> {
    read_conllu_dir_with(dir, &quarb::source::SourceDecoding::default())
}

/// [`read_conllu_dir`] under a mount's source-boundary rule: each
/// file decodes by `?encoding=`, a byte-order mark, else strict
/// UTF-8 — refused naming the file otherwise.
pub fn read_conllu_dir_with(
    dir: &std::path::Path,
    decoding: &quarb::source::SourceDecoding,
) -> Result<Vec<(String, String)>, String> {
    fn walk(
        dir: &std::path::Path,
        base: &std::path::Path,
        decoding: &quarb::source::SourceDecoding,
        out: &mut Vec<(String, String)>,
    ) -> Result<(), String> {
        let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| format!("reading {}: {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                !p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
            })
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, base, decoding, out)?;
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("conllu") || e.eq_ignore_ascii_case("conllup")
            }) {
                let bytes =
                    std::fs::read(&p).map_err(|e| format!("reading {}: {e}", p.display()))?;
                let text = decoding
                    .decode(&p.display().to_string(), &bytes)
                    .map_err(|e| format!("reading {}: {e}", p.display()))?
                    .text;
                let text = text
                    .strip_prefix('\u{feff}')
                    .map(str::to_owned)
                    .unwrap_or(text);
                let name = p
                    .strip_prefix(base)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .into_owned();
                out.push((name, text));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, decoding, &mut out)?;
    if out.is_empty() {
        return Err(format!("{} holds no .conllu file", dir.display()));
    }
    Ok(out)
}

/// The sentences of a CoNLL-U text: token lines split on tabs,
/// sentences separated by blank lines, comments read (`# key =
/// value` kept on the sentence, `# newdoc` / `# newpar` as
/// structure, `# global.*` on the file), empty nodes (`1.1`) kept,
/// multiword ranges (`1-2`) kept as the unit that aligns to the
/// text. A `# global.columns` line (CoNLL-U Plus) reorders the
/// columns and names extra ones.
fn parse_conllu(text: &str) -> Result<ConlluDoc, String> {
    let mut doc = ConlluDoc::default();
    let mut current = ConlluSentence::default();
    let mut columns: Vec<String> = CONLLU_COLUMNS.iter().map(|c| c.to_string()).collect();
    let trimmed = |s: &str| s.trim().to_string();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            if !current.tokens.is_empty() {
                doc.sentences.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            let comment = comment.trim();
            if let Some(rest) = comment.strip_prefix("newdoc") {
                let id = rest
                    .trim()
                    .strip_prefix("id")
                    .and_then(|r| r.trim().strip_prefix('='));
                current.newdoc = Some(id.map(trimmed));
            } else if let Some(rest) = comment.strip_prefix("newpar") {
                let id = rest
                    .trim()
                    .strip_prefix("id")
                    .and_then(|r| r.trim().strip_prefix('='));
                current.newpar = Some(id.map(trimmed));
            } else if let Some((k, v)) = comment.split_once('=') {
                let (k, v) = (k.trim(), v.trim());
                if let Some(g) = k.strip_prefix("global.") {
                    if g == "columns" {
                        columns = v.split_whitespace().map(|c| c.to_string()).collect();
                    }
                    doc.globals.push((g.to_string(), v.to_string()));
                } else {
                    current.comments.push((k.to_string(), v.to_string()));
                }
            }
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 2 {
            return Err(format!(
                "CoNLL-U line {}: expected tab-separated columns",
                i + 1
            ));
        }
        let mut tok = ConlluToken::default();
        for (k, name) in columns.iter().enumerate() {
            let v = f.get(k).copied().unwrap_or("_");
            match name.to_ascii_uppercase().as_str() {
                "ID" => tok.id = v.to_string(),
                "FORM" => tok.form = v.to_string(),
                "LEMMA" => tok.lemma = v.to_string(),
                "UPOS" => tok.upos = v.to_string(),
                "XPOS" => tok.xpos = v.to_string(),
                "FEATS" => tok.feats = v.to_string(),
                "HEAD" => tok.head = v.to_string(),
                "DEPREL" => tok.deprel = v.to_string(),
                "DEPS" => tok.deps = v.to_string(),
                "MISC" => tok.misc = v.to_string(),
                _ => {
                    if v != "_" && !v.is_empty() {
                        tok.extra.push((name.replace(':', "-"), v.to_string()));
                    }
                }
            }
        }
        if tok.id.is_empty() {
            return Err(format!("CoNLL-U line {}: no token id", i + 1));
        }
        if let Some((a, b)) = tok.id.split_once('-') {
            match (a.parse::<u32>(), b.parse::<u32>()) {
                (Ok(a), Ok(b)) if a <= b => {
                    tok.range = Some((a, b));
                    tok.ord = a;
                }
                _ => {
                    return Err(format!(
                        "CoNLL-U line {}: malformed multiword range {:?}",
                        i + 1,
                        tok.id
                    ));
                }
            }
        } else if let Some((a, _)) = tok.id.split_once('.') {
            tok.empty = true;
            tok.ord = a.parse().map_err(|_| {
                format!(
                    "CoNLL-U line {}: malformed empty-node id {:?}",
                    i + 1,
                    tok.id
                )
            })?;
        } else {
            tok.ord = tok
                .id
                .parse()
                .map_err(|_| format!("CoNLL-U line {}: malformed token id {:?}", i + 1, tok.id))?;
        }
        current.tokens.push(tok);
    }
    if !current.tokens.is_empty() {
        doc.sentences.push(current);
    }
    Ok(doc)
}

/// The sentence's surface text from its tokens: forms in order, a
/// multiword range standing for its words, a space after each
/// unless `SpaceAfter=No`; empty nodes are not in the text.
fn conllu_surface(tokens: &[ConlluToken]) -> String {
    let mut out = String::new();
    let mut covered: u32 = 0; // the last word id a range covers
    for t in tokens {
        if t.empty || (t.range.is_none() && t.ord <= covered) {
            continue;
        }
        if let Some((_, b)) = t.range {
            covered = b;
        }
        out.push_str(&t.form);
        let no_space = key_values(&t.misc)
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("SpaceAfter") && v == "No");
        if !no_space {
            out.push(' ');
        }
    }
    out.trim_end().to_string()
}

fn class_of(seg: &str) -> TokenClass {
    if seg.chars().any(char::is_alphabetic) {
        TokenClass::Word
    } else if seg.chars().any(char::is_numeric) {
        TokenClass::Number
    } else {
        TokenClass::Punct
    }
}

/// The class an annotation declares: UPOS `PUNCT` is
/// punctuation and `NUM` a number whatever the form's letters say
/// (`3rd`, a tagger's `PUNCT` on a lettered token); every other
/// tag, or none, leaves the form to decide.
fn class_of_annotated(form: &str, upos: &str) -> TokenClass {
    match upos {
        "PUNCT" => TokenClass::Punct,
        "NUM" => TokenClass::Number,
        _ => class_of(form),
    }
}

/// Whether a token's form is a quotation mark: every
/// character one of Unicode's initial and final quotation
/// punctuation, the ASCII quotes, the guillemets, or the CJK
/// corner brackets. Such a token wears `<quote>` beside `<punct>`.
fn is_quote(form: &str) -> bool {
    !form.is_empty()
        && form.chars().all(|c| {
            matches!(
                c,
                '"' | '\'' | '`'
                    | '\u{AB}' | '\u{BB}'
                    | '\u{2018}'..='\u{201F}'
                    | '\u{2039}' | '\u{203A}'
                    | '\u{300C}'..='\u{300F}'
                    | '\u{301D}'..='\u{301F}'
                    | '\u{FF02}' | '\u{FF07}'
            )
        })
}

impl Node {
    fn new(kind: Kind, parent: Option<NodeId>) -> Self {
        Node {
            kind,
            derived: false,
            lemma: None,
            hypograph: None,
            taxis: None,
            level: None,
            lang: None,
            start: 1,
            text: String::new(),
            prose: String::new(),
            table: false,
            grid: None,
            row: false,
            cell: false,
            onym: None,
            deixis: false,
            dangling: false,
            family_open: false,
            margin: false,
            note_edge: None,
            cites: Vec::new(),
            target: None,
            locator: None,
            internal: false,
            fields: Vec::new(),
            genus: None,
            ref_edge: None,
            ref_cites: Vec::new(),
            parent,
            children: Vec::new(),
            genoses: Vec::new(),
            span_kind: None,
            at: None,
            at_in_lemma: false,
            at_in_hypograph: false,
            closes: false,
            source: None,
            span_tokens: Vec::new(),
            holder: None,
            outside: false,
            character: None,
            place: None,
            mentions: Vec::new(),
            declared_tokens: Vec::new(),
            declared_sentences: Vec::new(),
        }
    }
}

/// The reverse of the spans' edges ([`TextModel::span_backlinks`]).
#[derive(Default)]
struct SpanBack {
    /// The spans that cover each token.
    covering: std::collections::HashMap<NodeId, Vec<NodeId>>,
    /// The spans that begin or end at a node, a token or a block,
    /// with which end it is.
    ends: std::collections::HashMap<NodeId, Vec<(&'static str, NodeId)>>,
    /// Where each span's two ends lead.
    of: std::collections::HashMap<NodeId, (NodeId, NodeId)>,
}

/// Where the lowering stood in the text's flow when a note's body
/// opened: put back when the note closes.
struct Resumed {
    last_flow: Option<NodeId>,
    flow_raw: Option<(usize, String)>,
    stray: Option<NodeId>,
    whole: Option<NodeId>,
    last_block: Option<NodeId>,
}

/// Where an inline node met while flattening lands: the last flow
/// block, or — the dictionary vocabulary — the entry or sense
/// opened after it (the node was met in the headword line, whose
/// text is the lemma; the flag says so).
fn inline_host(
    nodes: &[Node],
    containers: &[NodeId],
    last_flow: Option<NodeId>,
) -> Option<(NodeId, bool)> {
    let container = containers
        .last()
        .copied()
        .filter(|c| matches!(nodes[c.0 as usize].kind, Kind::Entry | Kind::Sense));
    match (container, last_flow) {
        (Some(c), Some(f)) if c.0 > f.0 => Some((c, true)),
        (Some(c), None) => Some((c, true)),
        (_, Some(f)) => Some((f, false)),
        (None, None) => None,
    }
}

/// The reference pass: collect every borne name (block labels
/// and point anchors — deixis callouts pair within their own
/// families and stay out of this namespace), then land each
/// internal ref on its bearer, `<dangling>` when nothing bears
/// the name. External refs resolve at query time, through the
/// engine's reference machinery.
fn resolve_refs(nodes: &mut [Node]) -> std::collections::HashMap<String, NodeId> {
    let mut onyms: std::collections::HashMap<String, NodeId> = std::collections::HashMap::new();
    // Citation keys are a namespace of their own, separate from
    // labels (LaTeX's \bibcite vs \newlabel precedent): `cit`
    // resolves against `bib` bearers only.
    let mut bibs: std::collections::HashMap<String, NodeId> = std::collections::HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.deixis || matches!(n.kind, Kind::IndexMark | Kind::Ref | Kind::Cit) {
            continue;
        }
        if n.kind == Kind::Bib {
            if let Some(k) = &n.onym {
                bibs.entry(k.clone()).or_insert(NodeId(i as u64));
            }
            continue;
        }
        let bearer = n.kind == Kind::Anchor
            || (!matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside)
                && n.onym.is_some());
        if bearer && let Some(o) = &n.onym {
            onyms.entry(o.clone()).or_insert(NodeId(i as u64));
        }
    }
    for i in 0..nodes.len() {
        let (map, key) = match nodes[i].kind {
            Kind::Ref if nodes[i].internal => (
                &onyms,
                nodes[i]
                    .target
                    .as_deref()
                    .map(|t| t.trim_start_matches('#').to_string())
                    .unwrap_or_default(),
            ),
            Kind::Cit => (&bibs, nodes[i].target.clone().unwrap_or_default()),
            _ => continue,
        };
        match map.get(&key) {
            Some(&bearer) => {
                nodes[i].ref_edge = Some(bearer);
                let me = NodeId(i as u64);
                nodes[bearer.0 as usize].ref_cites.push(me);
            }
            None => nodes[i].dangling = true,
        }
    }
    onyms
}

/// Collapse whitespace runs to single spaces and trim — the prose
/// normalization adapters apply to inline content. Verbatim text
/// is the exception: it is kept as authored.
pub fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a place in a text stands once the text is normalized
/// ([`normalize_ws`]): the byte offset in `normalize_ws(handed)` of
/// the place the byte offset `at` names in `handed`. White space
/// before the place folds as it does in the whole: a run that
/// stands between two words is one space and the place is after it,
/// a run that leads or trails the text is nothing. An offset past
/// the text, or inside a character, names the place before it.
///
/// A producer that normalizes its text before it hands it over
/// moves a callout's place with this; one that hands the text as it
/// read it leaves the move to the lowering ([`Block::NoteRef`]).
pub fn normalized_offset(handed: &str, at: usize) -> usize {
    let mut at = at.min(handed.len());
    while !handed.is_char_boundary(at) {
        at -= 1;
    }
    let (before, after) = handed.split_at(at);
    let words: usize = before.split_whitespace().map(str::len).sum::<usize>()
        + before.split_whitespace().count().saturating_sub(1);
    let spaced = words > 0
        && before.ends_with(char::is_whitespace)
        && after.chars().any(|c| !c.is_whitespace());
    words + usize::from(spaced)
}

/// A place taken in `text`, as a place in `text.trim()`: what a
/// producer that trims its paragraph before it hands it over owes a
/// callout it placed in the paragraph as read.
pub fn trimmed_offset(text: &str, at: usize) -> usize {
    let lead = text.len() - text.trim_start().len();
    at.saturating_sub(lead).min(text.trim().len())
}

/// What a document declares about itself, in a standard
/// vocabulary its format provides — HTML's `<head>` (the `meta`
/// name/property pairs, `title`, the `lang` attribute, the
/// canonical link, `rel="tag"` links) and a schema.org JSON-LD
/// block. Two layers: every declaration is a field of the record
/// `::head` under the name it was declared with
/// (`::head:description`, `::head:"og:type"`,
/// `::head:"article:section"`, `::head:ld`), so nothing a page
/// says is lost; and the standard vocabularies feed a curated
/// core — the tags (`keywords`, `article:tag`, `rel=tag`, JSON-LD
/// `keywords`) become traits on the document and `::tags`, the
/// one classification (`article:section` / `articleSection`)
/// becomes `::category` and a trait too, `description`, `author`,
/// and the `published` / `modified` instants. Declared identity
/// only: a format adapter reads a cited vocabulary, never a class
/// name or a layout.
#[derive(Debug, Clone, Default)]
pub struct HeadMeta {
    /// Every declaration, name → values, in document order; a
    /// repeated name accumulates.
    pub declared: Vec<(String, Vec<String>)>,
    /// The declarations of a source whose values have types (a
    /// Markdown note's YAML header): name → value as declared, a
    /// number a number, a list a list, a mapping a record. Answered
    /// before `declared` under the same name.
    pub typed: Vec<(String, Value)>,
    /// The document has a place where it declares things (a YAML
    /// header, a `<head>`), whether or not anything stands in it:
    /// `::head` is then a record, the empty one where nothing is
    /// declared. Without such a place, and with no declaration,
    /// `::head` is null.
    pub present: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    /// The document's declared language, as written (`en`,
    /// `ru-RU`): the curated `::lang`, read by each reader from the
    /// name its format has for it (ruling 2026-11-14).
    pub lang: Option<String>,
    /// The one classification (a section of the site, a category).
    pub category: Option<String>,
    /// The tags, as written, first appearance wins.
    pub tags: Vec<String>,
    pub published: Option<Value>,
    pub modified: Option<Value>,
}

impl HeadMeta {
    /// Record a declaration verbatim (the lossless layer).
    pub fn declare(&mut self, name: &str, value: &str) {
        let value = normalize_ws(value);
        if name.is_empty() || value.is_empty() {
            return;
        }
        match self.declared.iter_mut().find(|(k, _)| k == name) {
            Some((_, vs)) => vs.push(value),
            None => self.declared.push((name.to_string(), vec![value])),
        }
    }

    /// Add a tag unless already present (case-insensitively).
    pub fn tag(&mut self, tag: &str) {
        let tag = normalize_ws(tag);
        if tag.is_empty() || self.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            return;
        }
        self.tags.push(tag);
    }

    /// What a YAML header declares (a Markdown note's front matter),
    /// in the two layers an HTML head has. The lossless layer is
    /// every key under its own name with its value as written, types
    /// kept. The curated core reads the keys the static-site and
    /// note-taking conventions share:
    ///
    /// - `title`, `description`, `author` (a list of authors joined
    ///   with commas), each a text; `lang`, also `language`;
    /// - `tags`, also `keywords`: a list, or one text split at
    ///   commas; each tag is a trait of the document too;
    /// - `category`, or `categories` when it holds exactly one;
    /// - `published` from `date`, `published` or `created`, and
    ///   `modified` from `modified`, `updated`, `lastmod` or
    ///   `last_modified_at`: the first of them that reads as an ISO
    ///   date or timestamp (so Jekyll's `published: false` is no
    ///   date and stays a boolean of the lossless layer).
    pub fn from_header(entries: Vec<(String, Value)>) -> HeadMeta {
        fn text(v: &Value) -> Option<String> {
            let s = match v {
                Value::Str(s) => normalize_ws(s),
                Value::Int(_) | Value::Float(_) => v.to_string(),
                _ => return None,
            };
            (!s.is_empty()).then_some(s)
        }
        fn texts(v: &Value) -> Vec<String> {
            match v {
                Value::List(items) => items.iter().filter_map(text).collect(),
                Value::Str(s) => s
                    .split(',')
                    .map(normalize_ws)
                    .filter(|t| !t.is_empty())
                    .collect(),
                _ => Vec::new(),
            }
        }
        fn instant(v: &Value) -> Option<Value> {
            match v {
                Value::Str(s) => HeadMeta::when(s),
                // `date: 1776`: YAML reads the bare year as a number
                Value::Int(y) if (1000..=9999).contains(y) => HeadMeta::when(&y.to_string()),
                _ => None,
            }
        }
        let mut h = HeadMeta::default();
        let get = |name: &str| entries.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        h.title = get("title").and_then(text);
        h.lang = get("lang").or_else(|| get("language")).and_then(text);
        h.description = get("description").and_then(text);
        h.author = get("author").and_then(|v| match v {
            Value::List(_) => {
                let all = texts(v);
                (!all.is_empty()).then(|| all.join(", "))
            }
            other => text(other),
        });
        for key in ["tags", "keywords"] {
            for t in get(key).map(texts).unwrap_or_default() {
                h.tag(&t);
            }
        }
        h.category = get("category").and_then(text).or_else(|| {
            match get("categories").map(texts)?.as_slice() {
                [one] => Some(one.clone()),
                _ => None,
            }
        });
        h.published = ["date", "published", "created"]
            .iter()
            .find_map(|k| get(k).and_then(instant));
        h.modified = ["modified", "updated", "lastmod", "last_modified_at"]
            .iter()
            .find_map(|k| get(k).and_then(instant));
        h.typed = entries;
        h.present = true;
        h
    }

    /// `::head` on the document node (ruling 2026-11-14): the record
    /// of everything the document declares about itself, each field
    /// under the name it was declared with and with the value its
    /// format gives it (a YAML header's types; a page's texts, a
    /// name declared more than once a list). The curated core
    /// (`::title`, `::tags`, …) reads the same declarations by the
    /// conventions; this is all of them, as written. Null where the
    /// document has no place for declarations and declares nothing.
    pub fn record(&self) -> Option<Value> {
        if !self.present && self.declared.is_empty() && self.typed.is_empty() {
            return None;
        }
        let mut fields: Vec<(String, Value)> = self.typed.clone();
        for (name, _) in &self.declared {
            if !fields.iter().any(|(k, _)| k == name)
                && let Some(v) = self.declared_value(name)
            {
                fields.push((name.clone(), v));
            }
        }
        Some(Value::record(fields))
    }

    /// When a declared date says: the instant of a full ISO date or
    /// timestamp, and the calendar period of an ISO date at reduced
    /// precision, a year (`1776`) or a year and month (`1776-02`),
    /// which prints as it is written. What `::published` and
    /// `::modified` answer, in every format (the user, 2026-11-16:
    /// "Try not to return null for ::published if you have data.
    /// Why not just return the calendar period"; such a date answered
    /// null). Wording that is no ISO date ("17 February 1776") says
    /// none.
    pub fn when(text: &str) -> Option<Value> {
        Value::declared_when(text)
    }

    /// A text that reads as an ISO date or timestamp, as an instant.
    pub fn instant(text: &str) -> Option<Value> {
        quarb::temporal::parse_iso(text.trim()).map(|(secs, nanos, offset_min)| Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        })
    }

    /// What a publication date's value answers as `::published`
    /// where the source gives the date a value of its own (a
    /// colophon's, read from a TEI date's `when`, or `from` and `to`).
    /// One date is what [`HeadMeta::when`] reads: a full ISO date or
    /// timestamp the instant, a year or a year and month the period.
    /// An interval (`2015/2022`) is the list of its two ends (the
    /// user, 2026-11-16: "how about returning a list ::published ->
    /// @(2015; 2022)"), each read the same way, an open end null in
    /// its place.
    pub fn published_of(value: &str) -> Option<Value> {
        let Some((from, to)) = value.split_once('/') else {
            return Self::when(value);
        };
        let end = |text: &str| -> Value {
            if text.trim().is_empty() {
                return Value::Null;
            }
            Self::when(text).unwrap_or(Value::Null)
        };
        let (from, to) = (end(from), end(to));
        (!matches!((&from, &to), (Value::Null, Value::Null))).then(|| Value::list(vec![from, to]))
    }

    /// A declaration's value: as declared where the source has
    /// types; else the string when declared once, the list when
    /// repeated.
    pub fn declared_value(&self, name: &str) -> Option<Value> {
        if let Some((_, v)) = self.typed.iter().find(|(k, _)| k == name) {
            return Some(v.clone());
        }
        let (_, vs) = self.declared.iter().find(|(k, _)| k == name)?;
        Some(match vs.as_slice() {
            [one] => Value::Str(one.clone()),
            many => Value::list(many.iter().cloned().map(Value::Str).collect()),
        })
    }

    /// The trait spelling of a tag or category: as declared, case
    /// kept, with runs of anything a name cannot carry (spaces,
    /// slashes, parentheses) collapsed to one dash — `Execution
    /// Model` is `<tag:Execution-Model>`, `now()` is `<tag:now>`.
    pub fn trait_name(s: &str) -> String {
        let mut out = String::new();
        let mut dash = false;
        for c in s.chars() {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+') {
                out.push(c);
                dash = c == '-';
            } else if !dash && !out.is_empty() {
                out.push('-');
                dash = true;
            }
        }
        while out.ends_with('-') {
            out.pop();
        }
        out
    }
}

/// Where the callouts' edges leave (the user's rulings of
/// 2026-11-27: "Agreed, one rule for verse and prose", "token under
/// lit: and corpus:, block otherwise", and of a callout that opens
/// its block, "Agreed, option 1", its first token). A callout is no
/// node of the tree: it is the edge from this source to its note,
/// and the record kept of it is the edge's row.
#[derive(Default)]
struct CalloutSources {
    /// A resolved callout's source: a token, or its block.
    of: std::collections::HashMap<NodeId, NodeId>,
    /// A source's callouts, in the order they stand.
    from: std::collections::HashMap<NodeId, Vec<NodeId>>,
    /// The callouts that reach no body, by the place each stands
    /// at, found as a source is.
    undefined: std::collections::HashMap<NodeId, Vec<NodeId>>,
}

/// One scheme's milestones in document order: (flow block, offset,
/// milestone).
type MilestoneTable = Vec<(NodeId, u32, NodeId)>;

/// Where the milestones' edges lead (the user's ruling of
/// 2026-11-27: a milestone is "living outside of the tree ... and
/// pointing to the text"; "next block's first token"): each
/// milestone to the token at whose start it stands.
#[derive(Default)]
struct MilestoneEdges {
    /// A milestone's target: a token, or a block.
    to: std::collections::HashMap<NodeId, NodeId>,
    /// A target's milestones, in the order they stand.
    from: std::collections::HashMap<NodeId, Vec<NodeId>>,
}

/// What the model derives from its nodes once and keeps while
/// they do not change: the milestone tables, the set of prose
/// blocks and each note body's callout. Every mutating method
/// drops it (see `mutated`).
#[derive(Default)]
struct Caches {
    /// Every scheme's milestones, the schemes in the order they are
    /// first met ([`TextModel::milestone_tables`]).
    milestone_tables: Vec<(String, MilestoneTable)>,
    /// Which of them `::milestone` reads: the scheme the mount's
    /// `?scheme=` names, else the first met.
    read: Option<usize>,
    prose_set: std::collections::HashSet<NodeId>,
    callout_of_body: std::collections::HashMap<NodeId, NodeId>,
}

/// A Quarb adapter over a text-level document.
pub struct TextModel {
    nodes: Vec<Node>,
    root: NodeId,
    caches: std::cell::OnceCell<Caches>,
    /// Every borne name → its bearer (block labels and point
    /// anchors, one namespace, first bearer in document order
    /// wins) — the landing map for `-->` and for a sibling
    /// document's `#fragment`.
    onyms: std::collections::HashMap<String, NodeId>,
    /// The document's own URL, when the mount knows it.
    document_url: Option<url::Url>,
    /// The base relative reference targets join against when the
    /// document declares one (html's `<base href>`); else the
    /// document's own URL.
    link_base: Option<url::Url>,
    /// Where the document is served from when no absolute URL is
    /// known — the mount's path, an archive member's path — the
    /// base `::href` links against.
    document_path: Option<String>,
    /// The citation scheme `::cite` answers under when the
    /// document carries several (`?scheme=`); else the first
    /// milestone's.
    cite_scheme: Option<String>,
    /// The corpus reading leaves the note bodies untokenized
    /// (`?notes=hidden`): the author's words alone, for work over an
    /// annotated edition. By default a note is part of the text.
    notes_omitted: bool,
    /// Where the text the producer read starts in the source FILE,
    /// in bytes: 0 as a rule, 3 past a byte-order mark the reader
    /// was not shown. `None` where the text handed over is not the
    /// file's bytes (decoded from another encoding): no node knows
    /// its place in the file then, and `:::offset` is null.
    source_base: Option<u32>,
    /// The spelling table the corpus reading folds through
    /// (`?modernize=`): `::lower` and `::modern` read
    /// the modern spelling of a historical edition's tokens; `::`
    /// stays the edition's own.
    orthography: Option<String>,
    /// Alias → canonical campus, for bib field lookup: the
    /// bibliogramma vocabulary's census (BibLaTeX's field names
    /// are its English rows), so `::author` answers as
    /// `::auctor` — in any covered language. Set by the koine
    /// route, which holds the dialektos.
    bib_aliases: std::collections::HashMap<String, String>,
    /// What the document declares about itself (see [`HeadMeta`]);
    /// answered on the document node.
    head: HeadMeta,
    /// The corpus reading's positional index: case-folded form →
    /// the tokens bearing it, in document order. Built on first
    /// use, once the tokens exist; answers `//token[::lower = "x"]`
    /// through `descendants_where` without a walk.
    token_index: std::sync::OnceLock<std::collections::HashMap<String, Vec<NodeId>>>,
    /// The mentions an annotation marked, in document
    /// order of their first token; tokens point in by ordinal.
    mentions: Vec<Mention>,
    /// The corpus reading is on and the tier is virtual
    /// ([`tier`]): no block declared its tokens, so sentences and
    /// tokens are computed per block on first reach.
    tiered: bool,
    /// Where each callout's edge leaves, built on first use
    /// ([`TextModel::callout_sources`]).
    callout_sources: std::cell::OnceCell<CalloutSources>,
    /// Where each milestone's edge leads, built on the first read of
    /// an edge ([`TextModel::milestone_edges`]).
    milestone_edges: std::cell::OnceCell<MilestoneEdges>,
    /// The spans that cover each token and the spans that begin or
    /// end at a node, the reverse of a span's edges, built on the
    /// first read of one ([`TextModel::span_backlinks`]).
    span_backlinks: std::cell::OnceCell<SpanBack>,
    /// The names only the roots outside the tree bear
    /// ([`TextModel::rootless_names`]).
    rootless_names: std::cell::OnceCell<std::collections::HashSet<String>>,
    /// The notes nothing connects to the text
    /// ([`TextModel::dropped_notes`]).
    dropped_notes: std::cell::OnceCell<std::collections::HashSet<NodeId>>,
    /// The sentence bonds the virtual tier segments with.
    bonds: Option<syndesmos::Syndesmos>,
    /// The blocks' tier tables, built on first reach.
    tiers: std::cell::RefCell<std::collections::HashMap<usize, std::rc::Rc<tier::Tier>>>,
    /// A given segmentation (`?sentences=`): each block's sentence
    /// spans, aligned from the file.
    given: std::collections::HashMap<usize, Vec<(u32, u32)>>,
    /// Document-wide ordinals per prose block (tokens and
    /// sentences before it), built on first demand.
    ords: std::cell::OnceCell<std::collections::HashMap<usize, (u32, u32)>>,
    /// A cast or places table's annotation on a virtual token.
    virt_fields: std::collections::HashMap<NodeId, Vec<(String, String)>>,
    /// `->character` / `->place` from a virtual token.
    virt_character: std::collections::HashMap<NodeId, NodeId>,
    virt_place: std::collections::HashMap<NodeId, NodeId>,
    /// The annotated tokens, as rows ([`ann`]); their strings
    /// interned once per document; the rows of each sentence node.
    ann: Vec<ann::AnnRow>,
    ann_names: quarb::names::Names,
    ann_of: std::collections::HashMap<usize, Vec<u32>>,
    ann_deps: std::cell::OnceCell<std::collections::HashMap<u32, Vec<u32>>>,
    ann_edeps: std::cell::OnceCell<std::collections::HashMap<u32, Vec<(u32, u32)>>>,
}

/// Where the stream of blocks stands while a text is lowered
/// ([`TextModel::build`]): the tree made so far, what is open in it,
/// and the block a mark met next is filed on, with the part of it
/// the mark stands in and the text its place is read in.
///
/// One home for those. A mark's place is moved from the text as
/// handed to the text as folded by [`Lowering::fold`], and the text
/// it is measured in is [`Lowering::measured`]'s to say, for every
/// kind of mark. (They were locals of one function of 800 lines,
/// each arm reading them for itself: the move was written three
/// times, the choice of the text twice and left out of a third arm,
/// and an event that named a cell which is no node moved nothing.
/// The review of 2026-12-17, text R1, with B9 and B10.)
struct Lowering {
    nodes: Vec<Node>,
    root: NodeId,
    /// Innermost-last stack of open *sections* (outline-derived).
    sections: Vec<NodeId>,
    /// Innermost-last stack of open explicit containers.
    containers: Vec<NodeId>,
    /// The block a NoteRef callout attaches to: the last flow
    /// node created or appended to.
    last_flow: Option<NodeId>,
    /// The text the last flow block was handed as, before its
    /// white space was folded, and where that text starts in the
    /// block's own: a callout's place is given in it. `None`
    /// where the text is kept as handed (a verse line).
    flow_raw: Option<(usize, String)>,
    /// the lines of the verse block last lowered ([`Block::AtLine`])
    verse_lines: Vec<NodeId>,
    /// the cells of the table last lowered, by row ([`Block::AtCell`])
    table_cells: Vec<Vec<Option<(NodeId, String)>>>,
    table_node: Option<NodeId>,
    /// the part of the block the marks now met stand in, where it
    /// is not the block's own text ([`Block::AtPart`]): dropped at
    /// the next block that is no mark
    flow_part: Option<Part>,
    /// the container last closed, whose hypograph a mark may
    /// stand in ([`Block::AtPart`])
    last_closed: Option<NodeId>,
    /// the marks now met followed a paragraph that holds nothing
    /// but them, which is not made: they are filed on the block
    /// before and have no place in it
    blockless: bool,
    /// The block last made, where it holds no flow text of its
    /// own for a mark to stand in: a code block, a table, a cast
    /// entry, a bibliography entry, a container just opened. A
    /// callout met next is that block's, with no place (the
    /// user's word of 2026-11-27, "Perhaps that should be a
    /// general rule", written by lang as: "the edge leaves the
    /// node the callout stands in, or a token of it, and never a
    /// neighbouring block"). It was filed on the flow block
    /// before: a note on a bibliography entry left the paragraph
    /// before the bibliography.
    stray: Option<NodeId>,
    /// The last block made that is whole in itself and holds no
    /// flow text (a code block, a table, a cast entry, a
    /// bibliography entry), until a flow block follows it: the
    /// block a callout alone after it closes.
    whole: Option<NodeId>,
    /// for [`Block::Source`]: where the nodes of the block event
    /// now read begin, and the callout last made
    first_new: usize,
    last_callout: Option<NodeId>,
    /// The block a Label names: the most recently opened block
    /// of any kind — a heading's section, a paragraph, a
    /// container, a verbatim — the html-id / attached-\label
    /// parity rule.
    last_block: Option<NodeId>,
    /// A note's body is an aside in the stream: where the text's
    /// flow stood when the note opened, it stands again when the
    /// note closes (the open notes, each with the flow before it).
    /// It was not put back: what followed a note's body was filed
    /// in the note. A chapter marker between two paragraphs, a
    /// block of its own that stands at the end of the block before
    /// it, stood at the end of the footnote of the paragraph
    /// before, and its edge led into the note (four of the 900
    /// milestones of a gospel).
    asides: Vec<(NodeId, Resumed)>,
    /// The milestones met before any block of the text (a
    /// dialogue's first page and its first section, written before
    /// its first paragraph): each stands at the start of the first
    /// block that follows, by the rule of a position ("the
    /// milestone points to the token following the position it
    /// designates"). They were dropped, having no block to be
    /// filed on: lang's finding of 2026-11-27 on the Crito, 69
    /// milestones where the file holds 71, once the header's
    /// editor paragraph no longer stood before them (362c6225).
    early: Vec<(String, String, Vec<String>)>,
}

impl Lowering {
    fn new() -> Self {
        Lowering {
            nodes: vec![Node::new(Kind::Document, None)],
            root: NodeId(0),
            sections: Vec::new(),
            containers: Vec::new(),
            last_flow: None,
            flow_raw: None,
            verse_lines: Vec::new(),
            table_cells: Vec::new(),
            table_node: None,
            flow_part: None,
            last_closed: None,
            blockless: false,
            stray: None,
            whole: None,
            first_new: 0,
            last_callout: None,
            last_block: None,
            asides: Vec::new(),
            early: Vec::new(),
        }
    }

    /// A place taken in the text the block was handed as, moved to
    /// the block's text as folded. A block whose text is kept as
    /// handed (a line of verse) keeps the place.
    fn fold(&self, at: u32) -> u32 {
        match &self.flow_raw {
            Some((base, handed)) => (*base + normalized_offset(handed, at as usize)) as u32,
            None => at,
        }
    }

    /// The text of `host` that a mark met now is measured in: the
    /// part the producer named ([`Block::AtPart`]), a section's
    /// heading, which is its lemma, else the block's own text.
    fn measured(&self, host: NodeId) -> &str {
        let host = &self.nodes[host.0 as usize];
        match self.flow_part {
            Some(Part::Lemma) => host.lemma.as_deref().unwrap_or(""),
            Some(Part::Hypograph) => host.hypograph.as_deref().unwrap_or(""),
            _ if host.kind == Kind::Section => host.lemma.as_deref().unwrap_or(""),
            _ => host.text.as_str(),
        }
    }

    /// File the milestones that wait for the text's first block on
    /// the block just made, where it bears prose.
    fn file_early(&mut self) {
        if !self.early.is_empty()
            && let Some(flow) = self.last_flow
            && bears_prose(&self.nodes[flow.0 as usize])
        {
            for (scheme, value, genoses) in self.early.drain(..) {
                file_milestone(&mut self.nodes, flow, 0, scheme, value, genoses);
            }
        }
    }

    /// Lower one event of the stream.
    fn block(&mut self, block: Block) {
        // (filed the moment that block is made, before anything
        // met after it, so that its scheme lists them first)
        self.file_early();
        let resumed = matches!(
            &block,
            Block::Open {
                kind: Container::Note { .. },
                ..
            }
        )
        .then(|| Resumed {
            last_flow: self.last_flow,
            flow_raw: self.flow_raw.clone(),
            stray: self.stray,
            whole: self.whole,
            last_block: self.last_block,
        });
        if !matches!(
            block,
            Block::NoteRef { .. }
                | Block::AtPart { .. }
                | Block::Ref { .. }
                | Block::Code { .. }
                | Block::Cite { .. }
                | Block::IndexMark { .. }
                | Block::Anchor { .. }
                | Block::Label { .. }
                | Block::LabelAt { .. }
                | Block::Annotate { .. }
                | Block::Wear { .. }
                | Block::Source { .. }
        ) {
            self.flow_part = None;
            self.blockless = false;
            self.first_new = self.nodes.len();
            self.last_callout = None;
            // (a paragraph that holds nothing is not made, and
            // changes nothing of where the stream stands: the
            // container just opened is still the one a callout
            // alone in it is filed on, the block just made still
            // the one a callout alone after it closes; and a
            // table's cells are parts of it)
            let nothing = match &block {
                Block::Paragraph { text } | Block::Text { text } => text.trim().is_empty(),
                _ => false,
            };
            if !nothing {
                self.stray = None;
                if !matches!(block, Block::AtCell { .. } | Block::AtLine { .. }) {
                    self.whole = None;
                }
            }
        }
        match block {
            Block::Heading { level, lemma } => {
                let handed = lemma;
                let lemma = normalize_ws(&handed);
                if !self.containers.is_empty() {
                    // Decorative heading inside a container:
                    // not sectioning — lower to a paragraph. It
                    // is the block its marks stand in, as any
                    // paragraph is (it was not: a callout in a
                    // heading inside a quotation was filed on the
                    // block before the quotation, its place read
                    // there, and the heading's label named a
                    // block before it).
                    if lemma.is_empty() {
                        self.blockless = true;
                    } else {
                        let parent = *self.containers.last().unwrap();
                        let id = push(&mut self.nodes, Kind::Paragraph, parent);
                        self.nodes[id.0 as usize].text = lemma;
                        self.last_flow = Some(id);
                        self.flow_raw = Some((0, handed));
                        self.last_block = Some(id);
                    }
                    return;
                }
                while let Some(&open) = self.sections.last() {
                    if self.nodes[open.0 as usize].level >= Some(level) {
                        self.sections.pop();
                    } else {
                        break;
                    }
                }
                let parent = self.sections.last().copied().unwrap_or(self.root);
                let id = push(&mut self.nodes, Kind::Section, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.lemma = Some(lemma.into());
                n.level = Some(level);
                self.sections.push(id);
                self.last_flow = Some(id);
                self.flow_raw = Some((0, handed));
                self.last_block = Some(id);
            }
            Block::Paragraph { text: handed } => {
                let text = normalize_ws(&handed);
                if text.is_empty() {
                    self.blockless = true;
                    return;
                }
                let parent = cursor(&self.sections, &self.containers, self.root);
                let id = push(&mut self.nodes, Kind::Paragraph, parent);
                self.nodes[id.0 as usize].text = text;
                self.last_flow = Some(id);
                self.flow_raw = Some((0, handed));
                self.last_block = Some(id);
            }
            // The literary reading's speech block.
            Block::DialogueLine {
                text: handed,
                genoses,
                fields,
            } => {
                let text = normalize_ws(&handed);
                if text.is_empty() {
                    return;
                }
                let parent = cursor(&self.sections, &self.containers, self.root);
                let id = push(&mut self.nodes, Kind::DialogueLine, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.text = text;
                n.genoses = genoses;
                n.fields = fields;
                self.last_flow = Some(id);
                self.flow_raw = Some((0, handed));
                self.last_block = Some(id);
            }
            // An inline span of the last flow block, nested
            // under the innermost earlier span that contains it.
            Block::Span {
                kind,
                lo,
                hi,
                genoses,
                fields,
            } => {
                // The host: the last flow block — or the entry
                // or sense just opened, when the span was met
                // in its headword line (the dictionary
                // vocabulary: a variant beside the headword),
                // whose text is then the lemma.
                let Some((flow, in_lemma)) =
                    inline_host(&self.nodes, &self.containers, self.last_flow)
                else {
                    return;
                };
                // (A span met in a heading was cut from the
                // section's own text, which is none, and answered
                // the empty text at `::` beside its right ends:
                // the arm read the text for itself, and had not
                // the case the arms for code and for a reference
                // had. The review of 2026-12-17, text B10.)
                let source = if in_lemma {
                    self.nodes[flow.0 as usize].lemma.as_deref().unwrap_or("")
                } else {
                    self.measured(flow)
                };
                let text = source
                    .get(lo as usize..hi as usize)
                    .unwrap_or("")
                    .to_string();
                let parent = enclosing_span(&self.nodes, flow, lo, hi).unwrap_or(flow);
                let id = push(&mut self.nodes, Kind::Span, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.span_kind = Some(kind);
                n.at = Some((lo, hi));
                n.at_in_lemma = in_lemma;
                n.text = text;
                n.genoses = genoses;
                n.fields = fields;
            }
            // Inline code: a `code` span of the block its marks
            // stand in, its two ends moved from the text as
            // handed to the text as folded, as a reference's
            // place is, and measured in the part the marks stand
            // in (a heading's text is its section's lemma). Kept
            // where the block's text holds that stretch: a
            // paragraph that is not made and a table's header
            // cell, which is no node, have none to mark.
            Block::Code { lo, hi } => {
                if self.blockless {
                    return;
                }
                let Some(flow) = self.last_flow else {
                    return;
                };
                let (lo, hi) = (self.fold(lo), self.fold(hi));
                let Some(marked) = self.measured(flow).get(lo as usize..hi as usize) else {
                    return;
                };
                // (white space at the stretch's ends is the
                // prose's, not the code's)
                let lead = marked.len() - marked.trim_start().len();
                let text = marked.trim().to_string();
                if text.is_empty() {
                    return;
                }
                let lo = lo + lead as u32;
                let hi = lo + text.len() as u32;
                let id = push(&mut self.nodes, Kind::Span, flow);
                let n = &mut self.nodes[id.0 as usize];
                n.span_kind = Some("code".to_string());
                n.at = Some((lo, hi));
                n.at_in_lemma = self.flow_part == Some(Part::Lemma);
                n.at_in_hypograph = self.flow_part == Some(Part::Hypograph);
                n.text = text;
            }
            Block::Hidden {
                kind,
                text,
                mut genoses,
                fields,
            } => {
                let Some((flow, in_lemma)) =
                    inline_host(&self.nodes, &self.containers, self.last_flow)
                else {
                    return;
                };
                let end = if in_lemma {
                    self.nodes[flow.0 as usize]
                        .lemma
                        .as_deref()
                        .map_or(0, str::len)
                } else {
                    self.measured(flow).len()
                } as u32;
                let id = push(&mut self.nodes, Kind::Span, flow);
                if !genoses.iter().any(|g| g == "hidden") {
                    genoses.push("hidden".to_string());
                }
                let n = &mut self.nodes[id.0 as usize];
                n.span_kind = Some(kind);
                n.at = Some((end, end));
                n.at_in_lemma = in_lemma;
                n.text = normalize_ws(&text);
                n.genoses = genoses;
                n.fields = fields;
            }
            Block::Character {
                lemma,
                onym,
                text,
                genoses,
            } => {
                let parent = cursor(&self.sections, &self.containers, self.root);
                let id = push(&mut self.nodes, Kind::Character, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.lemma = Some(normalize_ws(&lemma))
                    .filter(|l| !l.is_empty())
                    .map(Into::into);
                n.onym = onym;
                n.text = normalize_ws(&text);
                n.genoses = genoses;
                self.last_block = Some(id);
                self.stray = Some(id);
                self.whole = Some(id);
            }
            Block::Parsed {
                lo,
                hi,
                onym,
                parsings,
            } => {
                let Some(flow) = self.last_flow else { return };
                self.nodes[flow.0 as usize]
                    .declared_tokens
                    .push(DeclaredToken {
                        lo,
                        hi,
                        onym,
                        parsings,
                    });
            }
            Block::Periodos { lo, hi, id } => {
                let Some(flow) = self.last_flow else { return };
                self.nodes[flow.0 as usize]
                    .declared_sentences
                    .push((lo, hi, id));
            }
            Block::Milestone {
                scheme,
                value,
                at,
                genoses,
            } => {
                let Some(flow) = self.last_flow else {
                    self.early.push((scheme, value, genoses));
                    return;
                };
                // `u32::MAX`: the milestone stood in a block with
                // no prose of its own — the end of the flow
                // block before it. A section's own text is its
                // heading: a milestone right after a heading
                // stands at the heading's END (it stood at 0
                // there, the heading's start: its edge led to the
                // heading's own first word, which read the
                // milestone as its own, where it leads to the
                // first word after the heading).
                let at = if at == u32::MAX {
                    self.measured(flow).len() as u32
                } else {
                    at
                };
                file_milestone(&mut self.nodes, flow, at, scheme, value, genoses);
            }
            Block::Annotate { fields } => {
                if let Some(b) = self.last_block {
                    self.nodes[b.0 as usize].fields.extend(fields);
                }
            }
            Block::Wear { genoses } => {
                if let Some(b) = self.last_block {
                    let own = &mut self.nodes[b.0 as usize].genoses;
                    for g in genoses {
                        if !own.contains(&g) {
                            own.push(g);
                        }
                    }
                }
            }
            Block::Text { text: handed } => {
                let text = normalize_ws(&handed);
                if text.is_empty() {
                    self.blockless = true;
                    return;
                }
                match self.containers.last() {
                    Some(&open) => {
                        let own = &mut self.nodes[open.0 as usize].text;
                        if !own.is_empty() {
                            own.push(' ');
                        }
                        // (the chunk starts here in the block's text)
                        self.flow_raw = Some((own.len(), handed));
                        own.push_str(&text);
                        self.last_flow = Some(open);
                    }
                    None => {
                        let parent = self.sections.last().copied().unwrap_or(self.root);
                        let id = push(&mut self.nodes, Kind::Paragraph, parent);
                        self.nodes[id.0 as usize].text = text;
                        self.last_flow = Some(id);
                        self.flow_raw = Some((0, handed));
                    }
                }
            }
            Block::Open { kind, lemma } => {
                // A note body opens at the document root —
                // litogramma's canonical document-end
                // placement — whatever else is open.
                let kind = match kind {
                    Container::Note {
                        onym,
                        family,
                        margin,
                    } => {
                        let id = push(&mut self.nodes, family.kind(), self.root);
                        let n = &mut self.nodes[id.0 as usize];
                        n.onym = Some(onym.trim().to_string()).filter(|o| !o.is_empty());
                        n.margin = margin;
                        self.containers.push(id);
                        if let Some(before) = resumed {
                            self.asides.push((id, before));
                        }
                        self.last_flow = Some(id);
                        self.flow_raw = None;
                        return;
                    }
                    other => other,
                };
                let parent = cursor(&self.sections, &self.containers, self.root);
                let (taxis, onym) = match &kind {
                    Container::Entry { taxis, onym } => (*taxis, onym.clone()),
                    Container::Sense { taxis } => (*taxis, None),
                    _ => (None, None),
                };
                let (nkind, start) = match kind {
                    Container::Blockquote => (Kind::Blockquote, None),
                    Container::Speech => (Kind::Speech, None),
                    Container::UnorderedList => (Kind::UnorderedList, None),
                    Container::OrderedList { start } => (Kind::OrderedList, Some(start)),
                    Container::Entry { .. } => (Kind::Entry, None),
                    Container::Sense { .. } => (Kind::Sense, None),
                    Container::Item => (
                        match self.nodes[parent.0 as usize].kind {
                            Kind::OrderedList => Kind::OrderedItem,
                            _ => Kind::UnorderedItem,
                        },
                        None,
                    ),
                    Container::Note { .. } => unreachable!("handled above"),
                };
                let id = push(&mut self.nodes, nkind, parent);
                self.last_block = Some(id);
                self.stray = Some(id);
                self.nodes[id.0 as usize].lemma = lemma
                    .map(|l| normalize_ws(&l))
                    .filter(|l| !l.is_empty())
                    .map(Into::into);
                if let Some(start) = start {
                    self.nodes[id.0 as usize].start = start;
                }
                if taxis.is_some() {
                    self.nodes[id.0 as usize].taxis = taxis;
                }
                // An entry is autonym: the headword registers
                // as the onym a ref (`See Liberalism`) lands on,
                // the first bearer winning among homographs.
                if nkind == Kind::Entry {
                    let n = &mut self.nodes[id.0 as usize];
                    n.onym = onym
                        .map(|o| normalize_ws(&o))
                        .filter(|o| !o.is_empty())
                        .or_else(|| n.lemma.as_deref().map(str::to_string));
                }
                if nkind == Kind::OrderedItem {
                    // `push` already appended this item, so the
                    // count includes it.
                    let nth = self.nodes[parent.0 as usize]
                        .children
                        .iter()
                        .filter(|&&c| self.nodes[c.0 as usize].kind == Kind::OrderedItem)
                        .count() as i64;
                    let start = self.nodes[parent.0 as usize].start;
                    // (a number past the integer's range is no
                    // taxis: the sum wrapped, `start` at the top of
                    // the range numbering its second item with the
                    // lowest integer, and a build that checks
                    // overflow ended there. The review of
                    // 2026-12-17, text B17.)
                    self.nodes[id.0 as usize].taxis = start.checked_add(nth - 1);
                }
                self.containers.push(id);
            }
            Block::Close { hypograph } => {
                if let Some(open) = self.containers.pop() {
                    self.nodes[open.0 as usize].hypograph = hypograph
                        .map(|h| normalize_ws(&h))
                        .filter(|h| !h.is_empty());
                    self.last_closed = Some(open);
                    if self.asides.last().is_some_and(|(note, _)| *note == open) {
                        let (_, before) = self.asides.pop().unwrap();
                        self.last_flow = before.last_flow;
                        self.flow_raw = before.flow_raw;
                        self.stray = before.stray;
                        self.whole = before.whole;
                        self.last_block = before.last_block;
                    }
                }
            }
            // The callout: recorded under the flow block it sits
            // in; the edge to its body resolves after the stream,
            // and takes it out of the tree.
            Block::NoteRef {
                onym,
                family,
                margin,
                at,
            } => {
                // A callout that is a block by itself, a
                // paragraph that holds nothing else, stands in
                // none (the user's ruling of 2026-11-27, the
                // Readings: "it is read as closing the block
                // before it, so its edge leaves that block's last
                // token, or the block where the reading holds no
                // tokens, and its at is the length of the block's
                // prose. Where no block precedes it, the edge
                // leaves the document."). Alone in a container
                // just opened it is the container's, with no
                // place: nothing of the container stands before
                // it. (The place it was handed is one in the
                // paragraph that is not made.)
                let just_opened = self.stray.filter(|s| Some(*s) != self.whole);
                let (parent, at, closes) = match (self.blockless, just_opened, self.stray) {
                    (true, Some(container), _) => (container, None, false),
                    (true, None, _) => match self.whole.or(self.last_flow) {
                        Some(before) => (before, None, true),
                        None => (self.root, None, false),
                    },
                    (false, _, Some(block)) => (block, None, false),
                    (false, _, None) => (self.last_flow.unwrap_or(self.root), at, false),
                };
                // (the place in the text as handed, moved to the
                // text as folded)
                let at = at.map(|a| self.fold(a));
                // A declared family names the callout now; an
                // undeclared one is settled at resolution from
                // the body it reaches (footnote when dangling).
                let kind = family.map(NoteFamily::kind).unwrap_or(Kind::Footnote);
                let id = push(&mut self.nodes, kind, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.deixis = true;
                n.closes = closes;
                n.family_open = family.is_none();
                n.margin = margin;
                n.at = at.map(|a| (a, a));
                n.at_in_lemma = self.flow_part == Some(Part::Lemma);
                n.at_in_hypograph = self.flow_part == Some(Part::Hypograph);
                n.onym = Some(onym.trim().to_string()).filter(|o| !o.is_empty());
                self.last_callout = Some(id);
            }
            // The callout just made, else the block the event
            // before made (its first node: the section, the
            // paragraph, the container, the table), stands there.
            Block::Source { offset } => {
                let made =
                    (self.nodes.len() > self.first_new).then_some(NodeId(self.first_new as u64));
                if let Some(n) = self.last_callout.take().or(made) {
                    self.nodes[n.0 as usize].source = Some(offset);
                }
            }
            Block::Ref {
                target,
                text,
                internal,
                at,
            } => {
                let parent = self.last_flow.unwrap_or(self.root);
                let id = push(&mut self.nodes, Kind::Ref, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.internal = internal;
                n.target = Some(target.trim().to_string()).filter(|t| !t.is_empty());
                n.text = text.map(|t| normalize_ws(&t)).unwrap_or_default();
                // (the place in the text as handed, moved to the
                // text as folded, as a callout's is; kept only
                // where the block's text has the link's words
                // there, so `:::at` is never a guess)
                if self.last_flow.is_some()
                    && let Some(a) = at
                {
                    let lo = self.fold(a);
                    let words = self.nodes[id.0 as usize].text.clone();
                    let in_part = self.measured(parent);
                    // a link that opens with white space starts
                    // after it in the folded text
                    let found = [lo, lo + 1].into_iter().find(|&s| {
                        !words.is_empty()
                            && in_part
                                .get(s as usize..)
                                .is_some_and(|rest| rest.starts_with(words.as_str()))
                    });
                    if let Some(s) = found {
                        let n = &mut self.nodes[id.0 as usize];
                        n.at = Some((s, s + words.len() as u32));
                        n.at_in_lemma = self.flow_part == Some(Part::Lemma);
                        n.at_in_hypograph = self.flow_part == Some(Part::Hypograph);
                    }
                }
            }
            Block::Cite { target, locator } => {
                let parent = self.last_flow.unwrap_or(self.root);
                let id = push(&mut self.nodes, Kind::Cit, parent);
                let n = &mut self.nodes[id.0 as usize];
                n.internal = true;
                n.target = Some(target.trim().to_string()).filter(|t| !t.is_empty());
                n.locator = locator
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty());
            }
            Block::Bib {
                key,
                text,
                fields,
                genus,
            } => {
                let parent = cursor(&self.sections, &self.containers, self.root);
                let id = push(&mut self.nodes, Kind::Bib, parent);
                self.last_block = Some(id);
                self.stray = Some(id);
                self.whole = Some(id);
                let n = &mut self.nodes[id.0 as usize];
                n.onym = Some(key.trim().to_string()).filter(|k| !k.is_empty());
                n.text = normalize_ws(&text);
                n.fields = fields
                    .into_iter()
                    .map(|(k, v)| (k.trim().to_string(), normalize_ws(&v)))
                    .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                    .collect();
                n.genus = genus
                    .map(|g| g.trim().to_string())
                    .filter(|g| !g.is_empty());
            }
            Block::Anchor { onym } => {
                let parent = self.last_flow.unwrap_or(self.root);
                let id = push(&mut self.nodes, Kind::Anchor, parent);
                self.nodes[id.0 as usize].onym =
                    Some(onym.trim().to_string()).filter(|o| !o.is_empty());
            }
            Block::Label { onym } => {
                let onym = onym.trim().to_string();
                if onym.is_empty() {
                    return;
                }
                // The most recently opened block bears the
                // name — a heading's section, a paragraph, a
                // blockquote: the html-id / attached-\label
                // parity rule. A label before any block, or on
                // a block already named, degrades to a point.
                let free = self
                    .last_block
                    .map(|b| self.nodes[b.0 as usize].onym.is_none())
                    .unwrap_or(false);
                match (self.last_block, free) {
                    (Some(b), true) => {
                        self.nodes[b.0 as usize].onym = Some(onym);
                    }
                    _ => {
                        let parent = self.last_flow.unwrap_or(self.root);
                        let id = push(&mut self.nodes, Kind::Anchor, parent);
                        self.nodes[id.0 as usize].onym = Some(onym);
                    }
                }
            }
            Block::LabelAt { row, cell, onym } => {
                let onym = onym.trim().to_string();
                if onym.is_empty() {
                    return;
                }
                let Some(table) = self.table_node else {
                    return;
                };
                let of_row = row
                    .checked_sub(1)
                    .and_then(|r| self.nodes[table.0 as usize].children.get(r).copied());
                let of_cell = row
                    .checked_sub(1)
                    .and_then(|r| self.table_cells.get(r))
                    .and_then(|r| cell.checked_sub(1).and_then(|c| r.get(c)))
                    .and_then(|c| c.as_ref().map(|(id, _)| *id));
                // (the cell, its row where it is no node, the table
                // where the row is none)
                let host = of_cell.or(of_row).unwrap_or(table);
                if self.nodes[host.0 as usize].onym.is_none() {
                    self.nodes[host.0 as usize].onym = Some(onym);
                } else {
                    let id = push(&mut self.nodes, Kind::Anchor, host);
                    self.nodes[id.0 as usize].onym = Some(onym);
                }
            }
            Block::IndexMark { term } => {
                let parent = self.last_flow.unwrap_or(self.root);
                let id = push(&mut self.nodes, Kind::IndexMark, parent);
                self.nodes[id.0 as usize].onym = Some(quarb_term(&term)).filter(|t| !t.is_empty());
            }
            Block::Verbatim { lang, text } => {
                let parent = cursor(&self.sections, &self.containers, self.root);
                let id = push(&mut self.nodes, Kind::Verbatim, parent);
                self.last_block = Some(id);
                self.stray = Some(id);
                self.whole = Some(id);
                let n = &mut self.nodes[id.0 as usize];
                n.lang = lang.filter(|l| !l.is_empty());
                n.text = text;
            }
            Block::Table {
                lemma,
                headers,
                rows,
            } => {
                let parent = cursor(&self.sections, &self.containers, self.root);
                let (table, cells) = lower_table(&mut self.nodes, parent, lemma, headers, rows);
                self.table_node = Some(table);
                self.table_cells = cells;
                self.stray = Some(table);
                self.whole = Some(table);
                // (a label after it names the table, as it names any
                // block before it: it named the block before the
                // table, or stood as a point)
                self.last_block = Some(table);
            }
            Block::Verse {
                lemma,
                strophes,
                hypograph,
            } => {
                let parent = cursor(&self.sections, &self.containers, self.root);
                let (id, lines) = lower_verse(&mut self.nodes, parent, lemma, strophes, hypograph);
                self.verse_lines = lines;
                self.last_flow = Some(id);
                self.flow_raw = None;
                self.last_block = Some(id);
                // (a verse block opens and closes at once)
                self.last_closed = Some(id);
            }
            // A mark inside a line of the verse is the line's: a
            // milestone there governs from that line on. (The
            // marks of every line were filed on the verse block,
            // each with the offset it had in its own line: a
            // verse marker at the head of the third line stood
            // at offset 0 of the block, and all five lines of
            // Mark 1:2 to 3 were cited `mrk.1.3`. The articles'
            // review of 2026-11-26, D6.)
            Block::AtLine { line } => {
                if let Some(&id) = line.checked_sub(1).and_then(|at| self.verse_lines.get(at)) {
                    self.last_flow = Some(id);
                    self.flow_raw = None;
                }
            }
            // A mark inside a cell of the table is the cell's. (A
            // callout met in a cell was filed on whatever flow
            // block stood before the table, or after it.)
            // A mark in a block's lemma or hypograph is the
            // block's, at its place in that part.
            Block::AtPart { part } => {
                // (the lemma is the block's just opened, the
                // hypograph the container's just closed)
                let of = match part {
                    Part::Lemma => self.last_block,
                    Part::Hypograph => self.last_closed,
                };
                if let Some(b) = of {
                    self.last_flow = Some(b);
                    self.flow_raw = None;
                    self.flow_part = Some(part);
                    // (the producer says where the marks stand)
                    self.stray = None;
                }
            }
            Block::AtCell { row: 0, .. } => {
                if let Some(table) = self.table_node {
                    self.last_flow = Some(table);
                    self.flow_raw = None;
                }
            }
            Block::AtCell { row, cell } => {
                let found = row
                    .checked_sub(1)
                    .and_then(|r| self.table_cells.get(r))
                    .and_then(|r| cell.checked_sub(1).and_then(|c| r.get(c)))
                    .and_then(|c| c.clone());
                match found {
                    Some((id, handed)) => {
                        self.last_flow = Some(id);
                        self.flow_raw = Some((0, handed));
                    }
                    // A cell that holds no text is no node, and
                    // what stands in it is its row's,
                    // with no place. (The marks stayed where the
                    // stream stood: a callout alone in a cell
                    // left the paragraph before the table, at 0,
                    // where "the edge leaves the node the callout
                    // stands in, or a token of it, and never a
                    // neighbouring block". The review of
                    // 2026-12-17, text B9.)
                    None => {
                        let host = self.table_node.and_then(|table| {
                            row.checked_sub(1)
                                .and_then(|r| self.nodes[table.0 as usize].children.get(r).copied())
                        });
                        if let Some(host) = host {
                            self.last_flow = Some(host);
                            self.flow_raw = None;
                            self.stray = Some(host);
                        }
                    }
                }
            }
        }
    }

    /// The tree and its root, the stream read to its end.
    fn finish(mut self) -> (Vec<Node>, NodeId) {
        // (the first block of the text was the last thing handed)
        self.file_early();
        (self.nodes, self.root)
    }
}

impl TextModel {
    /// Assemble the document tree from a adapter's event stream.
    ///
    /// Iterative throughout (the stream is flat; prose flattening
    /// runs over indices), so pathological nesting cannot overflow
    /// the call stack. Lenient on malformed streams: a stray
    /// `Close` is ignored, unclosed containers close at the end.
    pub fn build(blocks: Vec<Block>) -> Self {
        let mut lowering = Lowering::new();
        for block in blocks {
            lowering.block(block);
        }
        let (mut nodes, root) = lowering.finish();
        resolve_notes(&mut nodes);
        detach_notes(&mut nodes, root);
        detach_milestones(&mut nodes);
        gather_schemes(&mut nodes);
        mark_outside_spans(&mut nodes);
        let onyms = resolve_refs(&mut nodes);
        flatten_prose(&mut nodes);
        let mut model = TextModel {
            nodes,
            root,
            caches: Default::default(),
            onyms,
            document_url: None,
            link_base: None,
            document_path: None,
            cite_scheme: None,
            notes_omitted: false,
            source_base: Some(0),
            orthography: None,
            bib_aliases: Default::default(),
            head: HeadMeta::default(),
            token_index: Default::default(),
            mentions: Vec::new(),
            tiered: false,
            callout_sources: Default::default(),
            milestone_edges: Default::default(),
            span_backlinks: Default::default(),
            rootless_names: Default::default(),
            dropped_notes: Default::default(),
            bonds: None,
            tiers: Default::default(),
            given: Default::default(),
            ords: Default::default(),
            virt_fields: Default::default(),
            virt_character: Default::default(),
            virt_place: Default::default(),
            ann: Vec::new(),
            ann_names: Default::default(),
            ann_of: Default::default(),
            ann_deps: Default::default(),
            ann_edeps: Default::default(),
        };
        model.link_characters();
        model
    }

    /// Register the bib-field alias census (alias → canonical
    /// campus), lowercased keys — the friction remover: a field
    /// authored or queried under any covered name answers.
    pub fn set_bib_aliases(&mut self, map: std::collections::HashMap<String, String>) {
        self.mutated();
        self.bib_aliases = map;
    }

    /// Declare the document's own URL — the base a relative ref
    /// target joins against when `-->` reaches across documents.
    pub fn set_document_url(&mut self, url: &str) {
        self.mutated();
        self.document_url = url::Url::parse(url).ok();
    }

    /// Declare the base relative reference targets join against
    /// — html's `<base href>` — when it differs from the
    /// document's own URL.
    pub fn set_link_base(&mut self, url: &str) {
        self.mutated();
        self.link_base = url::Url::parse(url).ok();
    }

    /// Declare where the document is served from when it declares
    /// no absolute URL of its own: the base `::href` links against
    /// (a mount path, an archive member's path).
    pub fn set_document_path(&mut self, path: &str) {
        self.mutated();
        self.document_path = Some(path.to_string());
    }

    /// The scheme `::cite` reads: the mount's
    /// `?scheme=`.
    /// The text the producer read starts at byte `base` of the file
    /// (a byte-order mark stands before it): the offsets count from
    /// the file's first byte.
    pub fn set_source_base(&mut self, base: u32) {
        self.source_base = Some(base);
    }

    /// The text the producer read is not the file's bytes (it was
    /// decoded from another encoding, or its lines were rewritten):
    /// no node knows its place in the file, and `:::offset` answers
    /// null rather than a number that points elsewhere.
    pub fn forget_source_offsets(&mut self) {
        self.source_base = None;
    }

    /// `:::offset` on a node and `$-::offset` on a callout's edge:
    /// the byte of the source file it starts at, where its producer
    /// said and the file's bytes are what was read.
    fn source_offset(&self, node: NodeId) -> Option<Value> {
        let base = self.source_base?;
        let at = self.nodes[node.0 as usize].source?;
        Some(Value::Int(base as i64 + at as i64))
    }

    /// Leave the note bodies out of the corpus reading's tier
    /// (`?notes=hidden`); set before tokenizing.
    pub fn omit_notes(&mut self, omit: bool) {
        self.mutated();
        self.notes_omitted = omit;
    }

    /// Mount the notes in the tree (`?notes=mounted`; the user's
    /// words of 2026-11-27: "That would mount them at /footnotes,
    /// /endnotes etc."): each family's notes under a node of their
    /// own at the root, `footnotes`, `endnotes`, where `//footnote`
    /// and `//token` reach them, their tokens counted after the
    /// flow's. A family with no note gets no node. Set before
    /// tokenizing.
    pub fn mount_notes(&mut self) {
        self.mutated();
        for (family, holder) in [
            (Kind::Footnote, Kind::Footnotes),
            (Kind::Endnote, Kind::Endnotes),
        ] {
            let notes: Vec<NodeId> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, n)| {
                    n.kind == family
                        && !n.deixis
                        && n.parent.is_none()
                        && *i != self.root.0 as usize
                })
                .map(|(i, _)| NodeId(i as u64))
                .collect();
            if notes.is_empty() {
                continue;
            }
            let id = NodeId(self.nodes.len() as u64);
            self.nodes.push(Node::new(holder, Some(self.root)));
            self.nodes[self.root.0 as usize].children.push(id);
            for &n in &notes {
                self.nodes[n.0 as usize].parent = Some(id);
            }
            self.nodes[id.0 as usize].children = notes;
            flatten_node(&mut self.nodes, id.0 as usize);
        }
        // (the document's prose holds its notes' again, after the
        // text's)
        flatten_node(&mut self.nodes, self.root.0 as usize);
    }

    /// Lower the reference list a document carries as prose
    /// (`?references=STANDARD`): every paragraph that reads as a
    /// reference under the standard becomes a `bib` node — its
    /// text the projection, the fields under the canonical campi,
    /// the genus as trait and `:::genus`, `::onym` the list's
    /// number or else the responsible party and year — and the
    /// citations in the remaining prose become `cit` nodes
    /// (bracketed numbers and ranges with their pinpoint, author-
    /// year parentheses) resolved against them. A paragraph that
    /// does not parse stays prose; no heading is matched. Returns
    /// the number of entries lowered; an unknown standard is an
    /// error naming the known ones.
    pub fn lower_references(&mut self, standard: &str) -> Result<usize, String> {
        self.mutated();
        if !quarb::bibref::STANDARDS.contains(&standard) {
            return Err(format!(
                "unknown standard {standard:?} for references= — this build reads {}",
                quarb::bibref::STANDARDS.join(", ")
            ));
        }
        // The entries: (node, parsed) in document order.
        let mut entries: Vec<(NodeId, quarb::bibref::Reference)> = Vec::new();
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            // A paragraph, or a list item carrying its text itself
            // (a numbered reference list is one).
            if !matches!(
                n.kind,
                Kind::Paragraph | Kind::OrderedItem | Kind::UnorderedItem
            ) || n.deixis
                || self.note_body_of(NodeId(i as u64)).is_some()
            {
                continue;
            }
            // A loose list's item carries its paragraph's text
            // itself: the item is the entry, the paragraph inside
            // it is not a second one.
            if n.kind == Kind::Paragraph
                && n.parent.is_some_and(|p| {
                    matches!(
                        self.nodes[p.0 as usize].kind,
                        Kind::OrderedItem | Kind::UnorderedItem
                    )
                })
            {
                continue;
            }
            let text = n.prose.clone();
            if text.chars().filter(|c| c.is_alphabetic()).count() < 8 {
                continue;
            }
            if let Ok(Some(r)) = quarb::bibref::parse(standard, &text) {
                // A reference has a title at least, and either a
                // year or a party: prose seldom carries both.
                let dated = r.get("year").is_some() || r.get("author").is_some();
                if r.get("title").is_some() && dated {
                    entries.push((NodeId(i as u64), r));
                }
            }
        }
        if entries.is_empty() {
            return Ok(0);
        }
        // Lower each entry in place: the node's kind, onym, fields
        // and genus; its text stays as it was.
        let mut census: Vec<(String, Option<String>, Option<String>)> = Vec::new();
        for (id, r) in &entries {
            // The entry's number: written in the text, or the
            // ordinal of the list item that carries it (a
            // numbered list's numbering is the format's).
            let item = if self.nodes[id.0 as usize].kind == Kind::OrderedItem {
                Some(*id)
            } else {
                self.nodes[id.0 as usize]
                    .parent
                    .filter(|p| self.nodes[p.0 as usize].kind == Kind::OrderedItem)
            };
            let ordinal = item.and_then(|p| {
                let list = self.nodes[p.0 as usize].parent?;
                let siblings = &self.nodes[list.0 as usize].children;
                let pos = siblings.iter().position(|c| *c == p)?;
                Some((self.nodes[list.0 as usize].start + pos as i64).to_string())
            });
            let onym = r.label.clone().or(ordinal).unwrap_or_else(|| {
                let party = r
                    .get("author")
                    .map(|a| a.split([',', ' ']).next().unwrap_or(a).to_string())
                    .unwrap_or_default();
                format!("{}{}", party, r.get("year").unwrap_or(""))
            });
            let n = &mut self.nodes[id.0 as usize];
            n.kind = Kind::Bib;
            n.onym = Some(onym.clone());
            n.fields = r.campi();
            n.genus = r.genus.map(str::to_string);
            n.text = n.prose.clone();
            census.push((
                onym,
                r.get("author").map(str::to_string),
                r.get("year").map(str::to_string),
            ));
        }
        // The citations in the prose that remains.
        let entry_ids: std::collections::HashSet<u64> =
            entries.iter().map(|(id, _)| id.0).collect();
        let mut new_cits: Vec<(NodeId, String, Option<String>)> = Vec::new();
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            if entry_ids.contains(&(i as u64)) || n.deixis {
                continue;
            }
            if !matches!(
                n.kind,
                Kind::Paragraph
                    | Kind::UnorderedItem
                    | Kind::OrderedItem
                    | Kind::Footnote
                    | Kind::Endnote
            ) || n.prose.is_empty()
            {
                continue;
            }
            for c in quarb::bibref::citations(&n.prose) {
                let target = match &c.key {
                    quarb::bibref::CitationKey::Number(k) => Some(k.clone()),
                    quarb::bibref::CitationKey::AuthorYear { party, year } => {
                        quarb::bibref::resolve_author_year(party, year, &census).map(str::to_string)
                    }
                };
                let Some(target) = target else { continue };
                new_cits.push((NodeId(i as u64), target, c.locator.clone()));
            }
        }
        for (parent, target, locator) in new_cits {
            let id = push(&mut self.nodes, Kind::Cit, parent);
            let n = &mut self.nodes[id.0 as usize];
            n.internal = true;
            n.target = Some(target);
            n.locator = locator;
        }
        // Resolve anew: the new bearers and the new referrers.
        for n in self.nodes.iter_mut() {
            if n.kind == Kind::Cit {
                n.ref_edge = None;
                n.dangling = false;
            }
            n.ref_cites.clear();
        }
        let onyms = resolve_refs(&mut self.nodes);
        self.onyms = onyms;
        // `::author` beside `::auctor`: the English names the
        // census maps, when no vocabulary census is attached.
        if self.bib_aliases.is_empty() {
            self.bib_aliases = quarb::bibref::alias_map()
                .into_iter()
                .map(|(canon, en)| (en.to_string(), canon.to_string()))
                .collect();
        }
        Ok(entries.len())
    }

    pub fn set_cite_scheme(&mut self, scheme: &str) {
        self.mutated();
        self.cite_scheme = Some(scheme.to_string());
    }

    /// The spelling table the tokens fold through:
    /// the mount's `?modernize=`. An unknown table is an error.
    pub fn set_orthography(&mut self, table: &str) -> Result<(), String> {
        self.mutated();
        quarb::translit::modernize("", table)?;
        self.orthography = Some(table.to_string());
        Ok(())
    }

    /// A token's modern spelling: the form through the mount's
    /// spelling table, else the form itself.
    fn modern(&self, form: &str) -> String {
        match &self.orthography {
            Some(t) => quarb::translit::modernize(form, t).unwrap_or_else(|_| form.to_string()),
            None => form.to_string(),
        }
    }

    /// A token's `::lower`: the modern spelling, case-folded.
    fn lower(&self, form: &str) -> String {
        self.modern(form).to_lowercase()
    }

    /// The document's milestones by scheme, the schemes in the order
    /// they are first met, each scheme's in document order. A
    /// milestone whose source names no scheme stands under
    /// `milestone` ([`TextModel::scheme_of`]).
    fn milestone_tables(&self) -> Vec<(String, MilestoneTable)> {
        let mut out: Vec<(String, MilestoneTable)> = Vec::new();
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            if n.kind != Kind::Milestone {
                continue;
            }
            let at = n.at.map(|(a, _)| a).unwrap_or(0);
            let id = NodeId(i as u64);
            if self.is_dropped(id) {
                continue;
            }
            let this = self.scheme_of(id).to_string();
            let entry = (self.milestone_block(id), at, id);
            match out.iter_mut().find(|(scheme, _)| *scheme == this) {
                Some((_, table)) => table.push(entry),
                None => out.push((this, vec![entry])),
            }
        }
        for (_, table) in &mut out {
            table.sort_by_key(|(b, at, _)| (b.0, *at));
        }
        out
    }

    /// The flow block a milestone marks a place in: the block it was
    /// met in, past the spans around it.
    fn milestone_block(&self, milestone: NodeId) -> NodeId {
        let mut block = milestone;
        while matches!(
            self.nodes[block.0 as usize].kind,
            Kind::Span | Kind::Milestone
        ) {
            match self.nodes[block.0 as usize].parent {
                Some(p) => block = p,
                None => break,
            }
        }
        block
    }

    /// The nodes changed: whatever was derived from them is stale.
    fn mutated(&mut self) {
        self.caches = Default::default();
        self.callout_sources = Default::default();
        self.milestone_edges = Default::default();
        self.span_backlinks = Default::default();
        self.rootless_names = Default::default();
        self.dropped_notes = Default::default();
        self.ords = Default::default();
        self.ann_deps = Default::default();
        self.ann_edeps = Default::default();
    }

    /// The derived tables, built on first use.
    fn caches(&self) -> &Caches {
        self.caches.get_or_init(|| {
            let mut callout_of_body = std::collections::HashMap::new();
            for (i, n) in self.nodes.iter().enumerate() {
                if n.deixis
                    && let Some(body) = n.note_edge
                {
                    callout_of_body.entry(body).or_insert(NodeId(i as u64));
                }
            }
            let milestone_tables = self.milestone_tables();
            let read = match &self.cite_scheme {
                Some(scheme) => milestone_tables.iter().position(|(s, _)| s == scheme),
                None => (!milestone_tables.is_empty()).then_some(0),
            };
            Caches {
                milestone_tables,
                read,
                prose_set: self.prose_blocks().into_iter().collect(),
                callout_of_body,
            }
        })
    }

    /// The table `::milestone` reads: the first scheme met, unless
    /// the mount's `?scheme=` names another.
    fn table_read(&self) -> &[(NodeId, u32, NodeId)] {
        let caches = self.caches();
        match caches.read {
            Some(k) => &caches.milestone_tables[k].1,
            None => &[],
        }
    }

    /// `::milestone` (the user's ruling of 2026-11-27: "We could
    /// provide the milestone as a convenience using ::milestone"):
    /// the value of the last milestone of the scheme it reads at or
    /// before the node's point in the document, one identifier,
    /// never taken apart. Null where no milestone governs. It is
    /// what `::cite` answered under a scheme through pin 43.
    fn milestone(&self, node: NodeId) -> Option<String> {
        self.milestone_under(self.table_read(), node)
    }

    /// `::milestones` ("a record ::milestones for several"): every
    /// scheme of the document with its milestone in force at the
    /// node, null under a scheme none of whose milestones governs
    /// yet. Null in a document that holds no milestone.
    fn milestones(
        &self,
        read: impl Fn(&[(NodeId, u32, NodeId)]) -> Option<String>,
    ) -> Option<Value> {
        let tables = &self.caches().milestone_tables;
        if tables.is_empty() {
            return None;
        }
        Some(Value::record(
            tables
                .iter()
                .map(|(scheme, table)| {
                    (
                        scheme.clone(),
                        read(table).map(Value::Str).unwrap_or(Value::Null),
                    )
                })
                .collect(),
        ))
    }

    /// The milestone of one scheme's table in force at a node: a
    /// token's or a span's offset in its block, a sentence's first
    /// token, a flow block's start; a container (a section, the
    /// document) reads the first milestone inside it; a note body,
    /// and everything in it, reads as the first place the note is
    /// cited from.
    fn milestone_under(&self, table: &[(NodeId, u32, NodeId)], node: NodeId) -> Option<String> {
        if table.is_empty() {
            return None;
        }
        let caches = self.caches();
        let n = &self.nodes[node.0 as usize];
        // (a scheme is no place in the text)
        if n.kind == Kind::Scheme {
            return None;
        }
        // Containers: the first milestone beneath.
        let container = matches!(n.kind, Kind::Document | Kind::Section)
            || (n.kind != Kind::Span
                && n.kind != Kind::Milestone
                && n.kind != Kind::Sentence
                && !caches.prose_set.contains(&node)
                && !n.children.is_empty()
                && n.prose.is_empty());
        if container {
            let inside = |mut b: NodeId| {
                loop {
                    if b == node {
                        return true;
                    }
                    match self.nodes[b.0 as usize].parent {
                        Some(p) => b = p,
                        None => return false,
                    }
                }
            };
            return table
                .iter()
                .find(|(b, _, _)| inside(*b))
                .and_then(|(_, _, m)| self.milestone_value(*m));
        }
        // A note body, and everything in it, reads as its callout.
        let body = if matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside) && !n.deixis {
            Some(node)
        } else {
            self.note_body_of(node)
        };
        if let Some(body) = body {
            let callout = caches.callout_of_body.get(&body).copied();
            return callout.and_then(|c| self.milestone_under(table, c));
        }
        // A milestone answers "the coordinate in force at its own
        // place, so where two stand at one token, a page and its
        // first section, both answer the later of the two"
        // (Readings, Citation coordinates). Its place is where its
        // edge leads: the token it stands at, the next block's first
        // token where it closes its own, a block under a reading
        // that holds no tokens. It read the table at its own byte,
        // so a mark kept at the end of the block before answered
        // itself: a chapter's `jhn.1` beside the verse's `jhn.1.1`,
        // both at the token `In`. (The review of 2026-12-17, text
        // W10.) One that nothing follows, and one that stands inside
        // its block where the reading holds no tokens, reads its own
        // byte, as before.
        if n.kind == Kind::Milestone
            && let Some(&target) = self.milestone_edges().to.get(&node)
            && target != self.milestone_block(node)
        {
            return match tier::virt(target) {
                Some(v) => {
                    let (block, at) = self.v_point(v)?;
                    self.milestone_in_block(table, block, at)
                }
                None => self.milestone_under(table, target),
            };
        }
        // Everything else: its point in the document.
        let (block, at) = match n.kind {
            _ if n.deixis && n.at.is_some() => {
                (n.parent.unwrap_or(node), n.at.map(|(a, _)| a).unwrap_or(0))
            }
            // (a span's place is its first token's, its own start
            // where it covers none)
            Kind::Span => (
                self.milestone_block(node),
                n.span_tokens
                    .first()
                    .and_then(|&t| self.token_at(t))
                    .or(n.at.map(|(a, _)| a))
                    .unwrap_or(0),
            ),
            Kind::Milestone => (
                self.milestone_block(node),
                n.at.map(|(a, _)| a).unwrap_or(0),
            ),
            Kind::Sentence if n.derived => {
                let at = self
                    .ann_of
                    .get(&(node.0 as usize))
                    .and_then(|rows| rows.first())
                    .map(|&r| self.ann[r as usize].at)
                    .unwrap_or(0);
                (n.parent.unwrap_or(node), at)
            }
            // (a block that holds blocks starts where its first
            // block does: a speech reads as its first paragraph and
            // its first word do. It read its own place among the
            // nodes, before that paragraph: null where a text's first
            // milestones stand at the start of its first block, and
            // the section before where a speech opens on a new one.)
            _ => (self.first_block_under(node, &caches.prose_set), 0),
        };
        self.milestone_at(table, block, at)
    }

    /// The first prose block at or beneath `node`, in the order of
    /// the text: where a block that holds blocks begins. The node
    /// itself where it is a prose block, or holds none.
    fn first_block_under(&self, node: NodeId, prose: &std::collections::HashSet<NodeId>) -> NodeId {
        let mut cur = node;
        while !prose.contains(&cur) {
            let next = self.nodes[cur.0 as usize]
                .children
                .iter()
                .copied()
                .find(|c| {
                    let c = &self.nodes[c.0 as usize];
                    !c.deixis
                        && !matches!(
                            c.kind,
                            Kind::Ref
                                | Kind::Cit
                                | Kind::Anchor
                                | Kind::Span
                                | Kind::Milestone
                                | Kind::IndexMark
                        )
                });
            match next {
                Some(c) => cur = c,
                None => return node,
            }
        }
        cur
    }

    /// A milestone's `::value`.
    fn milestone_value(&self, milestone: NodeId) -> Option<String> {
        self.nodes[milestone.0 as usize]
            .fields
            .iter()
            .find(|(k, _)| k == "value")
            .map(|(_, v)| v.clone())
    }

    /// The milestone of `table` in force at byte `at` of `block`:
    /// the last at or before it. The table is in document order, and
    /// the place is found by bisection (it was walked backward from
    /// its end, a read near the start of a long text passing nearly
    /// every milestone).
    fn milestone_at(
        &self,
        table: &[(NodeId, u32, NodeId)],
        block: NodeId,
        at: u32,
    ) -> Option<String> {
        let after = table.partition_point(|(b, a, _)| (b.0, *a) <= (block.0, at));
        let (_, _, milestone) = table.get(after.checked_sub(1)?)?;
        self.milestone_value(*milestone)
    }

    /// `::cite`: the hierarchy alone (the user's rulings of
    /// 2026-11-27: "I don't think ::cite should include the
    /// milestone, only the hierarchy"; "what I was talking about was
    /// a list of hierarchical nodes"): the titles of the sections
    /// that enclose the node, from the outermost in, a list; a
    /// section's own title closes its own. A section with no title
    /// adds no item. The empty list where no section encloses the
    /// node, and null outside the tree ("Note's own ::cite is null",
    /// and that of what it holds): a note no section encloses, a
    /// milestone. Through pin 43 it was the milestone in force under
    /// a scheme, and the titles joined by " / " without one.
    fn cite(&self, node: NodeId) -> Option<Value> {
        if self.nodes[node.0 as usize].kind == Kind::Milestone || self.outside_top(node).is_some() {
            return None;
        }
        let mut names: Vec<Value> = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            let node = &self.nodes[n.0 as usize];
            if node.kind == Kind::Section
                && let Some(l) = &node.lemma
                && !l.is_empty()
            {
                names.push(Value::Str(l.to_string()));
            }
            cur = node.parent;
        }
        names.reverse();
        Some(Value::list(names))
    }

    /// The base `::href` links against: the document's URL, else
    /// its declared path.
    fn href_base(&self) -> Option<String> {
        if let Some(u) = &self.document_url {
            return Some(u.to_string());
        }
        self.document_path.clone()
    }

    /// The nearest bearer of a name, the node itself first, then
    /// its ancestors — the anchor a link into this node lands on.
    /// `exact` says the node bears it itself.
    fn nearest_onym(&self, node: NodeId) -> Option<(String, bool)> {
        let mut cur = Some(node);
        let mut exact = true;
        while let Some(id) = cur {
            let n = &self.nodes[id.0 as usize];
            if n.kind != Kind::Document
                && !n.deixis
                && let Some(o) = &n.onym
            {
                return Some((o.clone(), exact));
            }
            exact = false;
            cur = n.parent;
        }
        None
    }

    /// A link into `node`, as far as the served form can narrow
    /// it. The base is the document's URL (its canonical link,
    /// else the mount's path). An HTML page — a base ending in
    /// `.html` / `.htm` / `/` or without an extension — narrows
    /// with the nearest anchor and, for a block below the anchored
    /// one, a text fragment (`#:~:text=start,end`) built from the
    /// node's own prose. A PDF narrows to nothing yet; any other
    /// form links the document alone, since no browser takes a
    /// fragment into it. The narrowing stays available as data
    /// beside the link (`::anchor`, the prose) for a client that
    /// renders the document itself.
    fn href(&self, node: NodeId) -> Option<String> {
        let base = self.href_base()?;
        let n = &self.nodes[node.0 as usize];
        if n.kind == Kind::Document {
            return Some(base);
        }
        let served = base.split(['?', '#']).next().unwrap_or(&base);
        let last = served.rsplit('/').next().unwrap_or(served);
        let html = served.ends_with('/')
            || !last.contains('.')
            || last.ends_with(".html")
            || last.ends_with(".htm");
        if !html {
            return Some(base);
        }
        let mut out = base;
        let (anchor, exact) = match self.nearest_onym(node) {
            Some((a, exact)) => (Some(a), exact),
            None => (None, false),
        };
        if let Some(a) = &anchor {
            out.push('#');
            out.push_str(a);
        }
        if !exact {
            let words: Vec<&str> = n.prose.split_whitespace().collect();
            if !words.is_empty() {
                use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
                let enc =
                    |ws: &[&str]| utf8_percent_encode(&ws.join(" "), NON_ALPHANUMERIC).to_string();
                if anchor.is_none() {
                    out.push('#');
                }
                out.push_str(":~:text=");
                if words.len() <= 12 {
                    out.push_str(&enc(&words));
                } else {
                    out.push_str(&enc(&words[..6]));
                    out.push(',');
                    out.push_str(&enc(&words[words.len() - 6..]));
                }
            }
        }
        Some(out)
    }

    /// The document's title for a link: what its head declares,
    /// else its first top-level section's lemma.
    fn document_title(&self) -> Option<String> {
        if let Some(t) = &self.head.title {
            return Some(t.clone());
        }
        self.nodes[self.root.0 as usize]
            .children
            .iter()
            .map(|c| &self.nodes[c.0 as usize])
            .find(|n| n.kind == Kind::Section)
            .and_then(|n| n.lemma.as_deref().map(str::to_string))
    }

    /// Attach what the document declares about itself; the format
    /// adapter reads it from the source's own metadata vocabulary.
    pub fn set_head_meta(&mut self, head: HeadMeta) {
        self.mutated();
        self.head = head;
    }

    /// What the document declares about itself.
    pub fn head_meta(&self) -> &HeadMeta {
        &self.head
    }

    /// The document's text as one string: every section's lemma
    /// and every block's prose, one per line, in document order —
    /// the lowering a substrate stores beside the document so a
    /// substring predicate inside the graft can be prefiltered on
    /// it. The invariant a prefilter relies on: every grafted
    /// node's prose (and every lemma) is a substring of this.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            let n = &self.nodes[id.0 as usize];
            if let Some(l) = &n.lemma
                && !l.is_empty()
            {
                out.push_str(l);
                out.push('\n');
            }
            // Every node's own prose, leaf or not: a paragraph that
            // holds a ref or an anchor still has prose of its own,
            // and the invariant covers it too.
            if !n.prose.is_empty() && n.kind != Kind::Document {
                out.push_str(&n.prose);
                out.push('\n');
            }
            for c in n.children.iter().rev() {
                stack.push(*c);
            }
        }
        out
    }

    /// How many nodes the document holds (the root included) — the
    /// bound a host needs to pack this document's node ids into a
    /// wider id space.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Read plain text: blank-line-separated paragraphs, each
    /// collapsed to one line — the atramento paragraph rule. No
    /// headings, no markup.
    pub fn parse_plain(text: &str) -> Self {
        let mut blocks = Vec::new();
        let mut para: Vec<&str> = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                if !para.is_empty() {
                    blocks.push(Block::Paragraph {
                        text: para.join(" "),
                    });
                    para.clear();
                }
            } else {
                para.push(line);
            }
        }
        if !para.is_empty() {
            blocks.push(Block::Paragraph {
                text: para.join(" "),
            });
        }
        Self::build(blocks)
    }

    /// A locator path to `node`, like `/section[2]/paragraph[3]`,
    /// for rendering. A `[n]` index is added only to disambiguate
    /// same-name siblings.
    pub fn locator(&self, node: NodeId) -> String {
        if let Some(v) = tier::virt(node) {
            return self.v_locator(v);
        }
        let mut segments = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let n = &self.nodes[id.0 as usize];
            // (a span by its own name, as its kind is told: a
            // dictionary's part printed `span`)
            let name = match (n.kind, n.span_kind.as_deref()) {
                (Kind::Span, Some(own)) => Some(own),
                _ => n.kind.name(),
            };
            if let Some(name) = name {
                segments.push(self.segment(id, name));
            }
            cur = n.parent;
        }
        segments.reverse();
        format!("/{}", segments.join("/"))
    }

    fn segment(&self, node: NodeId, name: &str) -> String {
        let Some(parent) = self.nodes[node.0 as usize].parent else {
            return name.to_string();
        };
        let siblings = &self.nodes[parent.0 as usize].children;
        let same_name: Vec<NodeId> = siblings
            .iter()
            .copied()
            .filter(|&s| {
                let (a, b) = (&self.nodes[s.0 as usize], &self.nodes[node.0 as usize]);
                a.kind == b.kind && (a.kind != Kind::Span || a.span_kind == b.span_kind)
            })
            .collect();
        if same_name.len() > 1 {
            let n = same_name.iter().position(|&s| s == node).unwrap() + 1;
            format!("{name}[{n}]")
        } else {
            name.to_string()
        }
    }
}

/// Where the next block lands: the innermost open container, else
/// the innermost open section, else the root.
/// Ruling #35: wire each callout to its body by (family, onym) —
/// first body wins on a duplicate — build the reverse index, and
/// mark the undefined. A callout that reaches its body is the
/// edge to it; one that reaches none is no edge; neither is a
/// node of the tree (rulings 2026-11-27).
fn resolve_notes(nodes: &mut [Node]) {
    let mut bodies: std::collections::HashMap<(Kind, String), NodeId> = Default::default();
    for (i, n) in nodes.iter().enumerate() {
        if matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside)
            && !n.deixis
            && let Some(o) = &n.onym
        {
            bodies
                .entry((n.kind, o.clone()))
                .or_insert(NodeId(i as u64));
        }
    }
    for i in 0..nodes.len() {
        if !matches!(nodes[i].kind, Kind::Footnote | Kind::Endnote | Kind::Aside)
            || !nodes[i].deixis
        {
            continue;
        }
        // A callout that reaches no body is no node either (ruling
        // 2026-11-27: "I don't see the point in representing a ref
        // with no edge"): its record stays, and its place wears the
        // `undef-` traits ([`TextModel::source_traits`]).
        let undefined = |nodes: &mut [Node]| {
            nodes[i].dangling = true;
            let callout = NodeId(i as u64);
            if let Some(host) = nodes[i].parent {
                nodes[host.0 as usize].children.retain(|c| *c != callout);
            }
        };
        let Some(onym) = nodes[i].onym.clone() else {
            undefined(nodes);
            continue;
        };
        let hit = if nodes[i].family_open {
            // No declared family (an HTML noteref): the body's
            // family is the callout's; footnote when dangling.
            [Kind::Footnote, Kind::Endnote, Kind::Aside]
                .into_iter()
                .find_map(|k| bodies.get(&(k, onym.clone())).map(|b| (k, *b)))
        } else {
            bodies
                .get(&(nodes[i].kind, onym))
                .map(|b| (nodes[i].kind, *b))
        };
        match hit {
            Some((family, body)) => {
                nodes[i].kind = family;
                nodes[i].note_edge = Some(body);
                let callout = NodeId(i as u64);
                nodes[body.0 as usize].cites.push(callout);
                // It is the edge to its note now, and no child of
                // the block: the record stays, the edge's row,
                // and knows its block as its parent.
                if let Some(host) = nodes[i].parent {
                    nodes[host.0 as usize].children.retain(|c| *c != callout);
                }
            }
            None => undefined(nodes),
        }
    }
}

/// A note stands outside the tree (the user's ruling of 2026-11-27:
/// "the fact that //* does not reach notes is the whole point - //*
/// is the actual text, and notes sit outside of it. They are
/// reachable via the *// operator or ... //*<noteref>-><note>"): a
/// footnote's and an endnote's body is no child of the document and
/// has no parent; its edge reaches it, and the universal search. It
/// keeps what it holds. (An aside's body stays where it was until
/// he says.)
fn detach_notes(nodes: &mut [Node], root: NodeId) {
    let mut out = Vec::new();
    for (i, n) in nodes.iter_mut().enumerate() {
        if matches!(n.kind, Kind::Footnote | Kind::Endnote) && !n.deixis && n.parent == Some(root) {
            n.parent = None;
            out.push(NodeId(i as u64));
        }
    }
    nodes[root.0 as usize].children.retain(|c| !out.contains(c));
}

/// A milestone stands outside the tree (the user's ruling of
/// 2026-11-27: "milestones are not wrappers, they are single
/// positions ... So milestones as nodes in a tree - no!"; "ideally,
/// milestones would be living outside of the tree ... and pointing to
/// the text"): no child of the block it was met in. The block stays
/// on the node, for the place it marks (the milestone tables and
/// [`TextModel::milestone_edges`] read it); the adapter answers it
/// no parent.
fn detach_milestones(nodes: &mut [Node]) {
    let milestone: Vec<bool> = nodes.iter().map(|n| n.kind == Kind::Milestone).collect();
    if !milestone.contains(&true) {
        return;
    }
    for n in nodes.iter_mut() {
        n.children.retain(|c| !milestone[c.0 as usize]);
    }
}

/// The spans stand outside the tree (the user's ruling of 2026-11-27,
/// relayed by lang: "it should either be a node within the content
/// tree, which would break sentence structure, or it should sit
/// outside of it, like milestones do"; "Better use <span> as a trait
/// ... So <span>s have all the properties we are talking about, not
/// just quotation"): every node that wears `<span>` is a root outside
/// the tree, no child of its block and none of another span, joined
/// to the text by its two ends ([`START`], [`END`]). A block's
/// children are then its sentences, and the tree holds each word
/// once. Left as it was, by the scope he took: the dictionary
/// vocabulary's inline apparatus, the spans under an entry or a
/// sense. The lowering's own structure stays (a span under its block,
/// or under the span whose range holds its own): the tokens a span
/// covers, a token's inherited fields and a milestone's block are
/// read from it; what the adapter answers is what changes.
fn mark_outside_spans(nodes: &mut [Node]) {
    for i in 0..nodes.len() {
        if nodes[i].kind != Kind::Span {
            continue;
        }
        let mut dictionary = false;
        let mut at = nodes[i].parent;
        while let Some(p) = at {
            if matches!(nodes[p.0 as usize].kind, Kind::Entry | Kind::Sense) {
                dictionary = true;
                break;
            }
            at = nodes[p.0 as usize].parent;
        }
        nodes[i].outside = !dictionary;
    }
}

/// The schemes: one node a scheme the document's milestones count
/// in, outside the tree, named as the scheme, holding that scheme's
/// milestones in the order of the text (the user's ruling of
/// 2026-11-27, to lang's "`*//stephanus/30e`: a scheme as a container
/// outside the tree, each milestone named by its value": "Agreed with
/// all three recommendations"). The schemes stand in the order they
/// are first met.
fn gather_schemes(nodes: &mut Vec<Node>) {
    let mut made: Vec<(String, NodeId)> = Vec::new();
    for i in 0..nodes.len() {
        if nodes[i].kind != Kind::Milestone {
            continue;
        }
        let scheme = nodes[i]
            .fields
            .iter()
            .find(|(k, _)| k == "scheme")
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| MILESTONE.to_string());
        let holder = match made.iter().find(|(s, _)| *s == scheme) {
            Some((_, id)) => *id,
            None => {
                let id = NodeId(nodes.len() as u64);
                let mut n = Node::new(Kind::Scheme, None);
                // (its name, kept where a span keeps its own)
                n.span_kind = Some(scheme.clone());
                nodes.push(n);
                made.push((scheme, id));
                id
            }
        };
        nodes[holder.0 as usize].children.push(NodeId(i as u64));
        nodes[i].holder = Some(holder);
    }
}

/// An index term as written, with the `|...` formatting and range
/// directives stripped (ranges and
/// see-references are recorded follow-ups).
fn quarb_term(term: &str) -> String {
    normalize_ws(term.split('|').next().unwrap_or(term))
}

fn cursor(sections: &[NodeId], containers: &[NodeId], root: NodeId) -> NodeId {
    containers
        .last()
        .or(sections.last())
        .copied()
        .unwrap_or(root)
}

impl TextModel {
    /// The literary reading's cast layer: declare the
    /// characters a cast table names (those the source did not),
    /// annotate every word token a row's pattern matches with the
    /// row's id as its `prosopon`, then resolve every mention to
    /// its character.
    pub fn apply_cast(&mut self, rows: &[CastRow]) {
        self.mutated();
        for row in rows {
            let known = self
                .nodes
                .iter()
                .any(|n| n.kind == Kind::Character && n.onym.as_deref() == Some(row.id.as_str()));
            if known {
                continue;
            }
            let root = NodeId(0);
            let id = push(&mut self.nodes, Kind::Character, root);
            let n = &mut self.nodes[id.0 as usize];
            n.lemma = Some(row.name.clone())
                .filter(|l| !l.is_empty())
                .map(Into::into);
            n.onym = Some(row.id.clone());
            n.fields = row.fields.clone();
        }
        // A pattern of several words ("Aunt Polly") matches a run
        // of word tokens under one parent, joined by a space; the
        // run's first token carries the mention.
        let patterns: Vec<(&CastRow, &regex::Regex, usize)> = rows
            .iter()
            .filter_map(|r| r.pattern.as_ref().map(|p| (r, p, r.words.max(1))))
            .collect();
        let widest = patterns.iter().map(|(_, _, w)| *w).max().unwrap_or(0);
        if widest > 0 {
            let words = self.word_runs();
            for (k, (id, _, parent)) in words.iter().enumerate() {
                if self.has_token_field(*id, "prosopon") {
                    continue;
                }
                let mut run = vec![words[k].1.as_str()];
                for (_, form, p) in words.iter().skip(k + 1).take(widest - 1) {
                    if p != parent {
                        break;
                    }
                    run.push(form.as_str());
                }
                let hit = patterns.iter().find(|(_, p, w)| {
                    (1..=(*w).min(run.len()))
                        .rev()
                        .any(|n| p.is_match(&run[..n].join(" ")))
                });
                if let Some((row, _, _)) = hit {
                    self.push_token_field(*id, "prosopon", row.id.clone());
                }
            }
        }
        // A coreference chain (a `cluster` column, the source's
        // chain id): every mention of the chain is the character's,
        // its first token carrying the mention.
        let chains: Vec<(&CastRow, &str)> = rows
            .iter()
            .filter_map(|r| {
                r.fields
                    .iter()
                    .find(|(k, _)| k == "cluster" || k == "chain")
                    .map(|(_, v)| (r, v.as_str()))
            })
            .collect();
        if !chains.is_empty() {
            let firsts: Vec<(NodeId, String)> = self
                .mentions
                .iter()
                .filter_map(|m| {
                    let c = m.cluster.as_deref()?;
                    let (row, _) = chains.iter().find(|(_, id)| *id == c)?;
                    Some((*m.tokens.first()?, row.id.clone()))
                })
                .collect();
            for (t, id) in firsts {
                self.push_token_field(t, "prosopon", id);
            }
        }
        // A play's speech names its speaker by the label the source
        // printed (its lemma): a label a pattern matches is that
        // character's speech.
        if !patterns.is_empty() {
            for i in 0..self.nodes.len() {
                let n = &self.nodes[i];
                if n.kind != Kind::Speech || n.fields.iter().any(|(k, _)| k == "prosopon") {
                    continue;
                }
                let Some(label) = n.lemma.clone() else {
                    continue;
                };
                if let Some((row, _, _)) = patterns.iter().find(|(_, p, _)| p.is_match(&label)) {
                    self.nodes[i]
                        .fields
                        .push(("prosopon".to_string(), row.id.clone()));
                }
            }
        }
        self.link_characters();
    }

    /// Every word token in document order with its form and its
    /// parent (the stored tier's nodes, or the virtual tier's):
    /// what a cast or places table's patterns run over.
    fn word_runs(&self) -> Vec<(NodeId, String, NodeId)> {
        if self.tiered {
            return self.tier_words();
        }
        self.ann_words()
    }

    /// Resolve `->character`: every node whose own `prosopon`
    /// names a declared character links to it, and the character
    /// lists it among its mentions.
    fn link_characters(&mut self) {
        self.mutated();
        let mut by_onym: std::collections::HashMap<String, NodeId> =
            std::collections::HashMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.kind == Kind::Character
                && let Some(o) = &n.onym
            {
                by_onym.entry(o.clone()).or_insert(NodeId(i as u64));
            }
        }
        for n in &mut self.nodes {
            n.mentions.clear();
        }
        for i in 0..self.nodes.len() {
            if self.nodes[i].kind == Kind::Character {
                continue;
            }
            let target = self.nodes[i]
                .fields
                .iter()
                .find(|(k, _)| k == "prosopon")
                .and_then(|(_, v)| by_onym.get(v).copied());
            self.nodes[i].character = target;
            if let Some(c) = target {
                self.nodes[c.0 as usize].mentions.push(NodeId(i as u64));
            }
        }
        // The virtual tier's mentions, after the stored nodes' as
        // the stored tokens came after every block.
        self.virt_character.clear();
        let mut virt: Vec<(NodeId, NodeId)> = self
            .virt_fields
            .iter()
            .filter_map(|(id, f)| {
                let v = f.iter().find(|(k, _)| k == "prosopon")?;
                Some((*id, *by_onym.get(&v.1)?))
            })
            .collect();
        virt.sort();
        for (id, c) in virt {
            self.virt_character.insert(id, c);
            self.nodes[c.0 as usize].mentions.push(id);
        }
    }

    /// The literary reading's gazetteer: a places
    /// table declares the places a source names, as a cast table
    /// declares its people. Each row is a `place` node under the
    /// root (`::lemma` its name, `::onym` its id, every other
    /// column a field — `::lat`, `::lon`, `::kind`); a word token a
    /// row's pattern matches answers the row's id as `::chora` and
    /// reaches the place as `->place`, and the place reaches its
    /// mentions back as `<-place`.
    pub fn apply_places(&mut self, rows: &[CastRow]) {
        self.mutated();
        for row in rows {
            let known = self
                .nodes
                .iter()
                .any(|n| n.kind == Kind::Place && n.onym.as_deref() == Some(row.id.as_str()));
            if known {
                continue;
            }
            let root = NodeId(0);
            let id = push(&mut self.nodes, Kind::Place, root);
            let n = &mut self.nodes[id.0 as usize];
            n.lemma = Some(row.name.clone())
                .filter(|l| !l.is_empty())
                .map(Into::into);
            n.onym = Some(row.id.clone());
            n.fields = row.fields.clone();
        }
        let patterns: Vec<(&CastRow, &regex::Regex, usize)> = rows
            .iter()
            .filter_map(|r| r.pattern.as_ref().map(|p| (r, p, r.words.max(1))))
            .collect();
        let widest = patterns.iter().map(|(_, _, w)| *w).max().unwrap_or(0);
        if widest > 0 {
            let words = self.word_runs();
            for (k, (id, _, parent)) in words.iter().enumerate() {
                if self.has_token_field(*id, "chora") {
                    continue;
                }
                let mut run = vec![words[k].1.as_str()];
                for (_, form, p) in words.iter().skip(k + 1).take(widest - 1) {
                    if p != parent {
                        break;
                    }
                    run.push(form.as_str());
                }
                let hit = patterns.iter().find(|(_, p, w)| {
                    (1..=(*w).min(run.len()))
                        .rev()
                        .any(|n| p.is_match(&run[..n].join(" ")))
                });
                if let Some((row, _, _)) = hit {
                    self.push_token_field(*id, "chora", row.id.clone());
                }
            }
        }
        self.link_places();
    }

    /// Resolve `->place`: every node whose own `chora` names a
    /// declared place links to it, and the place lists it among
    /// its mentions.
    fn link_places(&mut self) {
        self.mutated();
        let mut by_onym: std::collections::HashMap<String, NodeId> =
            std::collections::HashMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.kind == Kind::Place
                && let Some(o) = &n.onym
            {
                by_onym.entry(o.clone()).or_insert(NodeId(i as u64));
            }
        }
        for n in &mut self.nodes {
            if n.kind == Kind::Place {
                n.mentions.clear();
            }
        }
        for i in 0..self.nodes.len() {
            if self.nodes[i].kind == Kind::Place {
                continue;
            }
            let target = self.nodes[i]
                .fields
                .iter()
                .find(|(k, _)| k == "chora")
                .and_then(|(_, v)| by_onym.get(v).copied());
            self.nodes[i].place = target;
            if let Some(c) = target {
                self.nodes[c.0 as usize].mentions.push(NodeId(i as u64));
            }
        }
        self.virt_place.clear();
        let mut virt: Vec<(NodeId, NodeId)> = self
            .virt_fields
            .iter()
            .filter_map(|(id, f)| {
                let v = f.iter().find(|(k, _)| k == "chora")?;
                Some((*id, *by_onym.get(&v.1)?))
            })
            .collect();
        virt.sort();
        for (id, c) in virt {
            self.virt_place.insert(id, c);
            self.nodes[c.0 as usize].mentions.push(id);
        }
    }

    /// The corpus reading: give every prose block its
    /// tokens as children. Segmentation is UAX #29 word boundaries
    /// (the standard `sentences` already follows): `don’t`, `Tom’s`
    /// and `3,000` are one token each, an em dash is its own, and
    /// whitespace is none. Positions and sentence ordinals count
    /// through the document in reading order. The block's own
    /// `::` is unchanged; the tokens sit after any children it
    /// already had (an inline ref, a callout).
    pub fn tokenize(&mut self) {
        self.mutated();
        self.tokenize_with(None)
    }

    /// Whether `id` is a block the corpus reading tokenizes — a
    /// paragraph, item, verse line, speech, or a note body that
    /// carries its own prose.
    fn is_prose_block(&self, id: usize) -> bool {
        let node = &self.nodes[id];
        let prose_block = match node.kind {
            // A treebank paragraph delegates to its declared
            // sentences; the sentences the
            // corpus reading derives beneath a block (ruling
            // #64) are annotation, not blocks.
            Kind::Paragraph => !node.children.iter().any(|c| {
                let c = &self.nodes[c.0 as usize];
                c.kind == Kind::Sentence && !c.derived
            }),
            Kind::Sentence => !node.derived,
            Kind::Line => true,
            // (a dialogue line; a speech, the `dialogue`, holds its
            // paragraphs and its verse, and those are the blocks)
            Kind::DialogueLine => true,
            // A list item and a note body are blocks for the text
            // they hold directly ([`TextModel::own_prose`]): an item
            // of paragraphs or of a nested list, a table's row, a
            // body of paragraphs carry their blocks' text too, and
            // those are the blocks.
            // …and a quotation whose text stands in it directly (a
            // quote paragraph of a word processor): it held no
            // token at all, being no block of any kind.
            Kind::UnorderedItem | Kind::OrderedItem | Kind::Blockquote => {
                !self.own_prose(id).is_empty()
            }
            Kind::Footnote | Kind::Endnote | Kind::Aside => {
                !node.deixis && !self.own_prose(id).is_empty()
            }
            _ => false,
        };
        prose_block && !node.prose.is_empty()
    }

    /// The prose a block's tier is built from. A list item's and a
    /// note body's is their OWN: the lemma an item leads with and the
    /// text they hold directly, and never what the blocks beneath
    /// them read, which is those blocks' to tokenize. It is the head
    /// of the flattened prose by construction ([`flatten_prose`]), so
    /// an offset in it is an offset in the block's `::`.
    ///
    /// (An item's tier was built from its whole flattened prose, and
    /// the items and cells beneath it were blocks too: under the
    /// corpus reading the words of a nested list were tokens twice,
    /// `- alpha` over `- beta`, `- gamma` gave five tokens for three
    /// words, and a table's words once under the cells and once more
    /// under the row. A note body that held text and paragraphs was
    /// no block, and its own text had no tokens.)
    fn own_prose(&self, id: usize) -> &str {
        let n = &self.nodes[id];
        let item = matches!(n.kind, Kind::UnorderedItem | Kind::OrderedItem);
        if !item
            && !matches!(
                n.kind,
                Kind::Footnote | Kind::Endnote | Kind::Aside | Kind::Blockquote
            )
        {
            return &n.prose;
        }
        let len = if !n.text.is_empty() {
            own_text_start(n) + n.text.len()
        } else if item {
            // (the lemma alone: it leads the item's prose)
            n.lemma.as_deref().map_or(0, str::len)
        } else {
            0
        };
        n.prose.get(..len).unwrap_or(&n.prose)
    }

    /// The prose blocks the corpus reading tokenizes: the flow in
    /// reading order, an aside's body after the block that holds
    /// its anchor, then each note's blocks. A note stands outside
    /// the tree (the user's ruling of 2026-11-27, which takes back
    /// the order of 2026-10-07 that set a footnote after its
    /// callout's block): "the note is outside of the tree, so its
    /// tokens live outside of the ordering". The flow's `:::n` and
    /// `:::sentence` run without the notes, and each note's count
    /// from one inside it ([`TextModel::outside_top`]). With
    /// `?notes=hidden` the bodies are left untokenized.
    fn prose_blocks(&self) -> Vec<NodeId> {
        let mut flow = Vec::new();
        let mut by_body: std::collections::BTreeMap<NodeId, Vec<NodeId>> = Default::default();
        for id in 0..self.nodes.len() {
            if !self.is_prose_block(id) {
                continue;
            }
            let block = NodeId(id as u64);
            // (a note nothing connects to the text is no part of it)
            if self.is_dropped(block) {
                continue;
            }
            match self.in_body(block) {
                Some(body) => by_body.entry(body).or_default().push(block),
                None => flow.push(block),
            }
        }
        if self.notes_omitted || by_body.is_empty() {
            return flow;
        }
        // Each body after the block its first callout stands in —
        // the nearest enclosing prose block, inside another body
        // when a note is itself noted — or after the flow.
        let mut after: std::collections::HashMap<NodeId, Vec<NodeId>> = Default::default();
        let mut trailing = Vec::new();
        for &body in by_body.keys() {
            let n = &self.nodes[body.0 as usize];
            // (a note stands outside the tree and outside this
            // order: its blocks follow the flow, counted from one
            // inside it. An aside's body is anchored still.)
            let anchor = (n.kind == Kind::Aside)
                .then(|| n.cites.first().and_then(|&c| self.block_of(c)))
                .flatten();
            match anchor {
                Some(block) => after.entry(block).or_default().push(body),
                None => trailing.push(body),
            }
        }
        // (mounted, `?notes=mounted`, the notes are read as the tree
        // holds them: each family's under its node)
        trailing.sort_by_key(|&body| (self.notes_holder(body), body));
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut seen: std::collections::HashSet<NodeId> = Default::default();
        fn emit(
            blocks: &[NodeId],
            by_body: &std::collections::BTreeMap<NodeId, Vec<NodeId>>,
            after: &std::collections::HashMap<NodeId, Vec<NodeId>>,
            seen: &mut std::collections::HashSet<NodeId>,
            out: &mut Vec<NodeId>,
        ) {
            for &b in blocks {
                out.push(b);
                if let Some(bodies) = after.get(&b) {
                    for &body in bodies {
                        if seen.insert(body) {
                            emit(&by_body[&body], by_body, after, seen, out);
                        }
                    }
                }
            }
        }
        emit(&flow, &by_body, &after, &mut seen, &mut out);
        for body in trailing {
            if seen.insert(body) {
                emit(&by_body[&body], &by_body, &after, &mut seen, &mut out);
            }
        }
        // A body whose callout block was never reached (the callout
        // stands outside the prose, or in a cycle): after the flow.
        for &body in by_body.keys() {
            if seen.insert(body) {
                emit(&by_body[&body], &by_body, &after, &mut seen, &mut out);
            }
        }
        out
    }

    /// The node that holds the mounted notes `node` stands among
    /// (`footnotes`, `endnotes`; [`TextModel::mount_notes`]), if any.
    pub(crate) fn notes_holder(&self, node: NodeId) -> Option<NodeId> {
        let mut cur = self.nodes[node.0 as usize].parent;
        while let Some(p) = cur {
            let n = &self.nodes[p.0 as usize];
            if matches!(n.kind, Kind::Footnotes | Kind::Endnotes) {
                return Some(p);
            }
            cur = n.parent;
        }
        None
    }

    /// The notes that nothing connects to the text, which are no
    /// part of the arbor (the user's ruling of 2026-11-27: "no need
    /// to keep it, drop unconnected notes unless mounted"; through
    /// pin 43 such a note was listed among the non-tree nodes and
    /// joined by no edge). A note outside the tree is kept where a
    /// callout that cites it stands in the text or in a kept note,
    /// or where a reference from such a place lands on it or inside
    /// it: it is connected then, by that edge. A note cited only
    /// from a dropped note goes with it. Mounted (`?notes=mounted`,
    /// `?notes=hidden`) every note stands in the tree, and none is
    /// dropped.
    fn dropped_notes(&self) -> &std::collections::HashSet<NodeId> {
        self.dropped_notes.get_or_init(|| {
            let root = self.root;
            let notes: Vec<NodeId> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, n)| {
                    matches!(n.kind, Kind::Footnote | Kind::Endnote)
                        && !n.deixis
                        && n.parent.is_none()
                        && *i != root.0 as usize
                })
                .map(|(i, _)| NodeId(i as u64))
                .collect();
            let top = |mut n: NodeId| {
                while let Some(p) = self.nodes[n.0 as usize].parent {
                    n = p;
                }
                n
            };
            // what points at each note: its callouts, and the
            // references that land on it or inside it
            let pointing: Vec<Vec<NodeId>> = notes
                .iter()
                .map(|&note| {
                    let mut from = self.nodes[note.0 as usize].cites.clone();
                    let mut within = vec![note];
                    while let Some(n) = within.pop() {
                        let node = &self.nodes[n.0 as usize];
                        from.extend(&node.ref_cites);
                        within.extend(&node.children);
                    }
                    from.into_iter().map(top).collect()
                })
                .collect();
            let mut kept: std::collections::HashSet<NodeId> = Default::default();
            loop {
                let before = kept.len();
                for (note, from) in notes.iter().zip(&pointing) {
                    if from.iter().any(|t| *t == root || kept.contains(t)) {
                        kept.insert(*note);
                    }
                }
                if kept.len() == before {
                    break;
                }
            }
            notes.into_iter().filter(|n| !kept.contains(n)).collect()
        })
    }

    /// Whether a stored node is a dropped note or stands in one
    /// ([`TextModel::dropped_notes`]).
    fn is_dropped(&self, node: NodeId) -> bool {
        let dropped = self.dropped_notes();
        !dropped.is_empty()
            && self
                .outside_top(node)
                .is_some_and(|top| dropped.contains(&top))
    }

    /// The node outside the tree that `node` is or stands beneath: a
    /// note. Its tokens and sentences are counted inside it.
    pub(crate) fn outside_top(&self, node: NodeId) -> Option<NodeId> {
        let mut top = node;
        while let Some(p) = self.nodes[top.0 as usize].parent {
            top = p;
        }
        (top != self.root).then_some(top)
    }

    /// The note body `node` stands in, if any — the body itself
    /// counts, for a body that carries its own prose.
    fn in_body(&self, node: NodeId) -> Option<NodeId> {
        let n = &self.nodes[node.0 as usize];
        if matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside) && !n.deixis {
            return Some(node);
        }
        self.note_body_of(node)
    }

    /// The nearest prose block enclosing `node` (itself included).
    fn block_of(&self, node: NodeId) -> Option<NodeId> {
        let mut cur = Some(node);
        while let Some(c) = cur {
            if self.is_prose_block(c.0 as usize) {
                return Some(c);
            }
            cur = self.nodes[c.0 as usize].parent;
        }
        None
    }

    /// The note body a node stands in, if any: the nearest
    /// ancestor that is a footnote, endnote or aside body (not the
    /// callout). A node in a body cites as the body's callout.
    fn note_body_of(&self, node: NodeId) -> Option<NodeId> {
        let mut cur = self.nodes[node.0 as usize].parent;
        while let Some(p) = cur {
            let n = &self.nodes[p.0 as usize];
            if matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside) && !n.deixis {
                return Some(p);
            }
            cur = n.parent;
        }
        None
    }

    /// The document's prose as one text — every prose block's `::`,
    /// blank-line separated, in reading order — the text an
    /// external annotator reads and a CoNLL-U source aligns to.
    pub fn corpus_text(&self) -> String {
        self.prose_blocks()
            .iter()
            .map(|&b| self.own_prose(b.0 as usize))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Whether the corpus reading's tokens are already in place.
    pub fn is_tokenized(&self) -> bool {
        self.tiered || !self.ann.is_empty()
    }

    /// [`tokenize`](Self::tokenize) with sentence bonds: a `.desm`
    /// set (the `syndesmos` crate) whose abbreviations and patterns
    /// undo UAX #29 breaks.
    pub fn tokenize_with(&mut self, bonds: Option<&syndesmos::Syndesmos>) {
        self.mutated();
        use unicode_segmentation::UnicodeSegmentation;
        self.token_index = Default::default();
        // Plain prose: nothing declared its tokens, so the tier is
        // virtual — computed per block when a query reaches it,
        // nothing stored now.
        let declared = self.prose_blocks().iter().any(|b| {
            let n = &self.nodes[b.0 as usize];
            !n.declared_tokens.is_empty() || !n.declared_sentences.is_empty()
        });
        if !declared && !self.is_tokenized() {
            self.tiered = true;
            self.bonds = bonds.cloned();
            self.tiers.borrow_mut().clear();
            self.attribute_spans();
            return;
        }
        let mut n: u32 = 0;
        let mut sentence: u32 = 0;
        // (the flow's count runs without the notes, and each note's
        // from one inside it: the count in force is the flow's, or
        // the note's being read, the flow's kept meanwhile)
        let mut flow_kept = (0u32, 0u32);
        let mut counted_in: Option<NodeId> = None;
        for id in self.tier_blocks() {
            let top = self.outside_top(NodeId(id as u64));
            if top != counted_in {
                if counted_in.is_none() {
                    flow_kept = (n, sentence);
                }
                (n, sentence) = if top.is_some() { (0, 0) } else { flow_kept };
                counted_in = top;
            }
            if self.heading_text(id).is_some() {
                self.push_heading_sentence(id, &mut n, &mut sentence);
                continue;
            }
            let block = NodeId(id as u64);
            let prose = self.own_prose(id).to_string();
            // The sentence tier: one derived sentence
            // node per span, under the block; a block the
            // segmenter leaves whole is one sentence.
            // The parsing pack: the source's own
            // sentences and tokens stand in for the segmenter's
            // where the source declared them.
            let declared_sentences = std::mem::take(&mut self.nodes[id].declared_sentences);
            let mut declared_tokens = std::mem::take(&mut self.nodes[id].declared_tokens);
            declared_tokens.sort_by_key(|t| t.lo);
            // (A declared sentence is one the block's prose holds:
            // its ends within the prose and between two characters.
            // One that is neither is left out, as one past the prose
            // always was, and its id with it: the ids were counted
            // off the sentences as declared, so the sentence after
            // one left out answered that one's. An end inside a
            // character ended the process: a sentence declared in a
            // table's cell is filed on the block before the table,
            // and its ends are places in another text.)
            let held: Vec<(usize, usize, &String)> = declared_sentences
                .iter()
                .map(|(lo, hi, sid)| (*lo as usize, *hi as usize, sid))
                .filter(|(lo, hi, _)| {
                    lo < hi && prose.is_char_boundary(*lo) && prose.is_char_boundary(*hi)
                })
                .collect();
            let mut spans: Vec<(usize, usize)> = if declared_sentences.is_empty() {
                sentence_spans(&prose, bonds)
            } else {
                held.iter().map(|(lo, hi, _)| (*lo, *hi)).collect()
            };
            if spans.is_empty() {
                spans.push((0, prose.len()));
            }
            let sentence_ids: Vec<Option<String>> = held
                .iter()
                .map(|(_, _, sid)| Some((*sid).clone()))
                .collect();
            let sentences: Vec<(usize, usize, u32, NodeId)> = spans
                .into_iter()
                .enumerate()
                .map(|(k, (lo, hi))| {
                    sentence += 1;
                    let node = self.push_derived_sentence(block, &prose[lo..hi], sentence);
                    if let Some(Some(sid)) = sentence_ids.get(k) {
                        self.nodes[node.0 as usize]
                            .fields
                            .push(("sent_id".to_string(), sid.clone()));
                    }
                    (lo, hi, sentence, node)
                })
                .collect();
            // Declared tokens by onym, for the heads.
            let mut by_onym: Vec<(String, NodeId)> = Vec::new();
            let mut heads: Vec<(NodeId, String)> = Vec::new();
            let mut next_declared = 0usize;
            let mut skip_until = 0usize;
            for (at, seg) in prose.split_word_bound_indices() {
                if at < skip_until {
                    continue;
                }
                // A declared token starting here takes the place
                // of the segmenter's, however many word bounds
                // it spans.
                while next_declared < declared_tokens.len()
                    && (declared_tokens[next_declared].lo as usize) < at
                {
                    next_declared += 1;
                }
                // (and its end between two characters of the prose,
                // as a declared sentence's is)
                if let Some(d) = declared_tokens.get(next_declared)
                    && d.lo as usize == at
                    && (d.hi as usize) > at
                    && prose.is_char_boundary(d.hi as usize)
                {
                    let d = d.clone();
                    next_declared += 1;
                    skip_until = d.hi as usize;
                    let form = &prose[d.lo as usize..d.hi as usize];
                    n += 1;
                    let (in_sentence, parent) = sentences
                        .iter()
                        .find(|(lo, hi, _, _)| *lo <= at && at < *hi)
                        .or_else(|| sentences.last())
                        .map(|(_, _, s, node)| (*s, *node))
                        .expect("a block has at least one sentence");
                    let tok = self.push_parsed(parent, form, &d, n, in_sentence, at as u32);
                    if let Some(o) = &d.onym {
                        by_onym.push((o.clone(), tok));
                    }
                    if let Some(h) = d.parsings.first().and_then(|p| p.kephale.clone()) {
                        heads.push((tok, h));
                    }
                    continue;
                }
                if seg.chars().all(char::is_whitespace) {
                    continue;
                }
                n += 1;
                let (in_sentence, _, parent) = sentences
                    .iter()
                    .find(|(lo, hi, _, _)| *lo <= at && at < *hi)
                    .or_else(|| sentences.last())
                    .map(|(lo, hi, s, node)| (*s, (*lo as u32, *hi as u32), *node))
                    .expect("a block has at least one sentence");
                self.push_plain_row(parent, seg, n, in_sentence, at as u32);
            }
            // The declared heads (`->head`, `<-head`), by onym.
            let linked: Vec<(NodeId, NodeId)> = heads
                .into_iter()
                .filter_map(|(tok, h)| {
                    by_onym
                        .iter()
                        .find(|(o, _)| *o == h)
                        .map(|(_, head)| (tok, *head))
                })
                .collect();
            self.link_declared_heads(&linked);
        }
        self.attribute_spans();
    }

    /// The literary reading: give every span the tokens its byte
    /// range covers (`->token`), and every token its spans,
    /// outermost first — after the tokens exist.
    fn attribute_spans(&mut self) {
        self.mutated();
        if self.tiered {
            self.attribute_spans_virtual();
            return;
        }
        let spans: Vec<NodeId> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].kind == Kind::Span && self.nodes[i].at.is_some())
            .map(|i| NodeId(i as u64))
            .collect();
        if spans.is_empty() {
            return;
        }
        for span in spans {
            let (lo, hi) = self.nodes[span.0 as usize].at.expect("filtered");
            // The flow block the span belongs to: up past the
            // enclosing spans.
            let mut block = span;
            while self.nodes[block.0 as usize].kind == Kind::Span
                && let Some(p) = self.nodes[block.0 as usize].parent
            {
                block = p;
            }
            let covered: Vec<NodeId> = self
                .ann_under(block.0 as usize)
                .into_iter()
                .filter(|&r| {
                    let at = self.ann[r as usize].at;
                    lo <= at && at < hi
                })
                .map(ann::ann_id)
                .collect();
            self.nodes[span.0 as usize].span_tokens = covered;
        }
        self.span_backlinks = Default::default();
    }

    /// A heading's sentence on a stored tier (a CoNLL-U sidecar's, a
    /// parsing pack's): headings are sentences under every
    /// segmentation, so each heading gets one derived sentence under
    /// its node, before its content, its tokens the segmenter's as
    /// rows, counted in sequence with the rest. (A title the
    /// document only declares is none: [`TextModel::heading_text`].)
    fn push_heading_sentence(&mut self, block: usize, n: &mut u32, sentence: &mut u32) {
        use unicode_segmentation::UnicodeSegmentation;
        let Some(text) = self.heading_text(block).map(str::to_string) else {
            return;
        };
        *sentence += 1;
        let node = self.push_derived_sentence(NodeId(block as u64), &text, *sentence);
        // Before the content: the node was appended last.
        let kids = &mut self.nodes[block].children;
        if let Some(pos) = kids.iter().position(|&c| c == node) {
            let id = kids.remove(pos);
            kids.insert(0, id);
        }
        for (at, seg) in text.split_word_bound_indices() {
            if seg.chars().all(char::is_whitespace) {
                continue;
            }
            *n += 1;
            self.push_plain_row(node, seg, *n, *sentence, at as u32);
        }
    }

    /// One sentence of the corpus reading's sentence tier (ruling
    /// #64), under `block`: a `sentence` node the segmentation in
    /// force derived, its `::` the span's text, its ordinal the
    /// document-wide sentence count. Annotation, never a block:
    /// the block's own prose is unchanged and the renderers never
    /// see it.
    fn push_derived_sentence(&mut self, block: NodeId, text: &str, ordinal: u32) -> NodeId {
        self.mutated();
        let node = push(&mut self.nodes, Kind::Sentence, block);
        let s = &mut self.nodes[node.0 as usize];
        s.text = text.trim().to_string();
        s.prose = s.text.clone();
        s.taxis = Some(ordinal as i64);
        s.derived = true;
        // Among the block's children the sentence stands where the
        // text reads it: the sentences of an item's, a note body's
        // or a quotation's own text before the blocks it holds, as
        // the computed tier lists them ([`children`](Self::children)).
        // It was appended after them, so a text's walk met a gloss
        // after its definition once any sentence of the text was
        // declared, where `:::n` counted it first. (The review of
        // 2026-12-17, text W5.)
        if self.own_text_before_blocks(block.0 as usize) {
            let kids = &self.nodes[block.0 as usize].children;
            let at = kids
                .iter()
                .take_while(|c| {
                    let c = &self.nodes[c.0 as usize];
                    c.kind == Kind::Sentence && c.derived
                })
                .count();
            let kids = &mut self.nodes[block.0 as usize].children;
            if kids.last() == Some(&node) && at < kids.len() - 1 {
                kids.pop();
                kids.insert(at, node);
            }
        }
        node
    }

    /// Whether a block's own text reads before the blocks it holds:
    /// an item, a note body or a quotation with a block among its
    /// children (`- alpha` over a nested list is `alpha`, then the
    /// list). What stands in the block's prose is no such child (a
    /// reference, an anchor, a span, a milestone, an index mark, a
    /// callout), nor is a sentence of its own.
    fn own_text_before_blocks(&self, block: usize) -> bool {
        let n = &self.nodes[block];
        matches!(
            n.kind,
            Kind::UnorderedItem
                | Kind::OrderedItem
                | Kind::Footnote
                | Kind::Endnote
                | Kind::Aside
                | Kind::Blockquote
        ) && n.children.iter().any(|c| {
            let c = &self.nodes[c.0 as usize];
            !c.deixis
                && !matches!(
                    c.kind,
                    Kind::Ref
                        | Kind::Cit
                        | Kind::Anchor
                        | Kind::Span
                        | Kind::Milestone
                        | Kind::IndexMark
                        | Kind::Sentence
                )
        })
    }

    /// The corpus reading from a CoNLL-U annotation (the corpus
    /// reading's second layer, carrying every column): the
    /// source's sentences and tokens replace the built-in
    /// segmentation wholesale, aligned to the document's prose by
    /// character offset — each token's form is found at the
    /// cursor, whitespace skipped — and every token carries the
    /// source's lemma, parts of speech, features, dependency
    /// relation, head edge, enhanced heads and miscellany. A form
    /// that does not align is an error naming the offset: the
    /// annotation must be of this text. A multiword range (`1-2
    /// don't`) aligns as the unit and its syntactic words share its
    /// span; an empty node (`8.1`) is not in the text and consumes
    /// none of it.
    pub fn annotate_conllu(&mut self, conllu: &str) -> Result<(), String> {
        self.mutated();
        if self.is_tokenized() {
            return Err("the document is already tokenized".into());
        }
        self.token_index = Default::default();
        let blocks = self.prose_blocks();
        // The document text and each block's range in it.
        let mut doc = String::new();
        let mut ranges: Vec<(usize, usize, NodeId)> = Vec::new();
        for (i, &b) in blocks.iter().enumerate() {
            if i > 0 {
                doc.push_str("\n\n");
            }
            let lo = doc.len();
            doc.push_str(self.own_prose(b.0 as usize));
            ranges.push((lo, doc.len(), b));
        }
        if ranges.is_empty() {
            return Err("the document has no prose to annotate".into());
        }
        let parsed = parse_conllu(conllu)?;
        let mut cursor = 0usize;
        let mut block_at = 0usize;
        let mut n: u32 = 0;
        // The headings, emitted as sentences before the first block
        // that follows each; the sentence count runs through them.
        let mut headings: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.heading_text(i).is_some())
            .collect();
        headings.reverse();
        let mut sentence_no: u32 = 0;
        let mut entered: Option<usize> = None;
        // (as where the tokens are computed: the flow's count runs
        // without the notes, and each note's from one inside it)
        let mut flow_kept = (0u32, 0u32);
        let mut counted_in: Option<NodeId> = None;
        for (sent_at, sent) in parsed.sentences.iter().enumerate() {
            // The sentence's ordinal, taken when its first token is
            // placed — after the headings it comes after.
            let mut ordinal: u32 = 0;
            let mut made: Vec<(NodeId, &ConlluToken)> = Vec::new();
            // The (block, lo, hi) extents the sentence covers — and
            // the sentence node under each block: a
            // sentence the annotator runs across a block boundary
            // is one node per block, sharing the ordinal.
            let mut extents: Vec<(NodeId, usize, usize)> = Vec::new();
            let mut nodes_by_block: Vec<(NodeId, NodeId)> = Vec::new();
            // A multiword range in force: its span, last word id,
            // id and surface form.
            let mut range: Option<(usize, usize, u32, String, String)> = None;
            for tok in &sent.tokens {
                // A whitespace-only form (a tool's SPACE token) is
                // no token of the text.
                if !tok.empty && tok.form.trim().is_empty() {
                    continue;
                }
                let (lo, hi, mwt) = if tok.empty {
                    (cursor, cursor, None)
                } else if let Some((lo, hi, until, id, form)) = &range
                    && tok.range.is_none()
                    && tok.ord <= *until
                {
                    (*lo, *hi, Some((id.clone(), form.clone())))
                } else {
                    range = None;
                    while doc[cursor..].starts_with(char::is_whitespace) {
                        cursor += doc[cursor..].chars().next().map_or(0, char::len_utf8);
                    }
                    if !doc[cursor..].starts_with(tok.form.as_str()) {
                        let seen: String = doc[cursor..].chars().take(24).collect();
                        return Err(format!(
                            "CoNLL-U sentence {}, token {}: {:?} does not align with the text at offset {cursor} ({seen:?})",
                            sent_at + 1,
                            tok.id,
                            tok.form
                        ));
                    }
                    let lo = cursor;
                    cursor += tok.form.len();
                    if let Some((_, b)) = tok.range {
                        range = Some((lo, cursor, b, tok.id.clone(), tok.form.clone()));
                        continue;
                    }
                    (lo, cursor, None)
                };
                if !tok.empty {
                    while block_at + 1 < ranges.len() && lo >= ranges[block_at].1 {
                        block_at += 1;
                    }
                }
                let (blo, _, block) = ranges[block_at];
                if entered != Some(block_at) {
                    // Entering a block: the headings before it first,
                    // in the flow's count.
                    if counted_in.is_some()
                        && headings.last().is_some_and(|&h| h < block.0 as usize)
                    {
                        (n, sentence_no) = flow_kept;
                        counted_in = None;
                    }
                    while let Some(&h) = headings.last()
                        && h < block.0 as usize
                    {
                        self.push_heading_sentence(h, &mut n, &mut sentence_no);
                        headings.pop();
                    }
                    let top = self.outside_top(block);
                    if top != counted_in {
                        if counted_in.is_none() {
                            flow_kept = (n, sentence_no);
                        }
                        (n, sentence_no) = if top.is_some() { (0, 0) } else { flow_kept };
                        counted_in = top;
                    }
                    entered = Some(block_at);
                }
                if ordinal == 0 {
                    sentence_no += 1;
                    ordinal = sentence_no;
                }
                if !tok.empty {
                    n += 1;
                }
                let sentence_node = match nodes_by_block.iter().find(|(b, _)| *b == block) {
                    Some((_, s)) => *s,
                    None => {
                        let s = self.push_derived_sentence(block, "", ordinal);
                        nodes_by_block.push((block, s));
                        s
                    }
                };
                let node = self.push_annotated(
                    sentence_node,
                    tok,
                    if tok.empty { 0 } else { n },
                    ordinal,
                    mwt,
                );
                if !tok.empty {
                    match extents.iter_mut().find(|(b, _, _)| *b == block) {
                        Some(e) => {
                            e.1 = e.1.min(lo - blo);
                            e.2 = e.2.max(hi - blo);
                        }
                        None => extents.push((block, lo - blo, hi - blo)),
                    }
                    if let Some(row) = ann::ann_row(node) {
                        self.ann[row as usize].at = (lo - blo) as u32;
                    }
                }
                made.push((node, tok));
            }
            // The sentence's span per block — on its node's text
            // and on each token — then the edges.
            for (block, s) in &nodes_by_block {
                if let Some((_, lo, hi)) = extents.iter().find(|(b, _, _)| b == block) {
                    let text = self.nodes[block.0 as usize].prose[*lo..*hi]
                        .trim()
                        .to_string();
                    let sn = &mut self.nodes[s.0 as usize];
                    sn.text = text.clone();
                    sn.prose = text;
                }
            }
            self.link_sentence(&made);
        }
        // (the headings left are the flow's)
        if counted_in.is_some() {
            (n, sentence_no) = flow_kept;
        }
        while let Some(h) = headings.pop() {
            self.push_heading_sentence(h, &mut n, &mut sentence_no);
        }
        let header = parsed
            .globals
            .iter()
            .find(|(k, _)| k == "Entity")
            .map(|(_, v)| v.as_str());
        self.decode_mentions(header);
        // The literary reading's spans take the tokens they cover on
        // this tier as on the computed one (they took none: under a
        // CoNLL-U annotation `//quotation->token` reached nothing).
        self.attribute_spans();
        Ok(())
    }

    /// A treebank read as a document: the file is the
    /// root; `# newdoc` opens a section, `# newpar` a paragraph,
    /// each sentence block a `sentence` node whose `::` is its
    /// `# text` (else the forms joined per `SpaceAfter`) and whose
    /// comments answer as properties. No tokens: the reading a
    /// bare `.conllu` or `text:` takes.
    pub fn parse_conllu_text(text: &str) -> Result<Self, String> {
        Self::from_conllu_set(&[(None, text)], false)
    }

    /// A treebank read as a corpus: [`parse_conllu_text`]'s
    /// document with the file's own tokens as each sentence's
    /// children, in id order, every column carried — the reading
    /// `corpus:` takes on a `.conllu`.
    ///
    /// [`parse_conllu_text`]: Self::parse_conllu_text
    pub fn parse_conllu_corpus(text: &str) -> Result<Self, String> {
        Self::from_conllu_set(&[(None, text)], true)
    }

    /// A set of treebank files read as one document — a UD
    /// treebank's train / dev / test files, a release directory:
    /// each file a level-1 `section` under the root whose
    /// `::lemma` is the name given, the file's own `# newdoc`
    /// sections nested beneath it. No tokens, as
    /// [`parse_conllu_text`](Self::parse_conllu_text).
    pub fn parse_conllu_text_set(files: &[(&str, &str)]) -> Result<Self, String> {
        let named: Vec<(Option<&str>, &str)> = files.iter().map(|(n, t)| (Some(*n), *t)).collect();
        Self::from_conllu_set(&named, false)
    }

    /// [`parse_conllu_text_set`](Self::parse_conllu_text_set) with
    /// every file's tokens under its sentences: token positions,
    /// sentence ordinals and mention ordinals run across the whole
    /// set, as they do across one file.
    pub fn parse_conllu_corpus_set(files: &[(&str, &str)]) -> Result<Self, String> {
        let named: Vec<(Option<&str>, &str)> = files.iter().map(|(n, t)| (Some(*n), *t)).collect();
        Self::from_conllu_set(&named, true)
    }

    fn from_conllu_set(files: &[(Option<&str>, &str)], tokens: bool) -> Result<Self, String> {
        let mut parsed: Vec<(Option<&str>, ConlluDoc)> = Vec::with_capacity(files.len());
        for (name, text) in files {
            let doc = parse_conllu(text).map_err(|e| match name {
                Some(n) => format!("{n}: {e}"),
                None => e,
            })?;
            parsed.push((*name, doc));
        }
        let mut nodes = vec![Node::new(Kind::Document, None)];
        let root = NodeId(0);
        // Every sentence node, with the file and sentence it came from.
        let mut sentences: Vec<(NodeId, usize, usize)> = Vec::new();
        for (fi, (name, doc)) in parsed.iter().enumerate() {
            let (base, doc_level) = match name {
                Some(n) => {
                    let sec = push(&mut nodes, Kind::Section, root);
                    nodes[sec.0 as usize].lemma = Some(n.to_string().into());
                    nodes[sec.0 as usize].level = Some(1);
                    (sec, 2)
                }
                None => (root, 1),
            };
            let mut section: Option<NodeId> = None;
            let mut para: Option<NodeId> = None;
            for (si, s) in doc.sentences.iter().enumerate() {
                if let Some(id) = &s.newdoc {
                    let sec = push(&mut nodes, Kind::Section, base);
                    nodes[sec.0 as usize].lemma = id.clone().map(Into::into);
                    nodes[sec.0 as usize].level = Some(doc_level);
                    section = Some(sec);
                    para = None;
                }
                if s.newpar.is_some() {
                    let p = push(&mut nodes, Kind::Paragraph, section.unwrap_or(base));
                    para = Some(p);
                }
                let parent = para.or(section).unwrap_or(base);
                let sent = push(&mut nodes, Kind::Sentence, parent);
                nodes[sent.0 as usize].taxis = Some(sentences.len() as i64 + 1);
                let text = s
                    .comments
                    .iter()
                    .find(|(k, _)| k == "text")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| conllu_surface(&s.tokens));
                nodes[sent.0 as usize].text = text;
                nodes[sent.0 as usize].fields = s.comments.clone();
                sentences.push((sent, fi, si));
            }
        }
        flatten_prose(&mut nodes);
        let mut model = TextModel {
            nodes,
            root,
            caches: Default::default(),
            onyms: Default::default(),
            document_url: None,
            link_base: None,
            document_path: None,
            cite_scheme: None,
            notes_omitted: false,
            source_base: Some(0),
            orthography: None,
            bib_aliases: Default::default(),
            head: HeadMeta::default(),
            token_index: Default::default(),
            mentions: Vec::new(),
            tiered: false,
            callout_sources: Default::default(),
            milestone_edges: Default::default(),
            span_backlinks: Default::default(),
            rootless_names: Default::default(),
            dropped_notes: Default::default(),
            bonds: None,
            tiers: Default::default(),
            given: Default::default(),
            ords: Default::default(),
            virt_fields: Default::default(),
            virt_character: Default::default(),
            virt_place: Default::default(),
            ann: Vec::new(),
            ann_names: Default::default(),
            ann_of: Default::default(),
            ann_deps: Default::default(),
            ann_edeps: Default::default(),
        };
        if tokens {
            let mut n: u32 = 0;
            for (i, (sent, fi, si)) in sentences.into_iter().enumerate() {
                let s = &parsed[fi].1.sentences[si];
                let ordinal = i as u32 + 1;
                let mut made: Vec<(NodeId, &ConlluToken)> = Vec::new();
                let mut cursor = 0usize;
                // A multiword range in force: last word id, id, form.
                let mut range: Option<(u32, String, String)> = None;
                for tok in &s.tokens {
                    if let Some((_, b)) = tok.range {
                        range = Some((b, tok.id.clone(), tok.form.clone()));
                        continue;
                    }
                    let mwt = match &range {
                        Some((until, id, form)) if !tok.empty && tok.ord <= *until => {
                            Some((id.clone(), form.clone()))
                        }
                        _ => {
                            range = None;
                            None
                        }
                    };
                    if !tok.empty {
                        n += 1;
                    }
                    let in_range = mwt.is_some();
                    let node = model.push_annotated(
                        sent,
                        tok,
                        if tok.empty { 0 } else { n },
                        ordinal,
                        mwt,
                    );
                    // The token's offset along the sentence's surface
                    // (`# text`, or the forms joined by SpaceAfter):
                    // the next occurrence of the form from the cursor.
                    if !tok.empty
                        && let Some(row) = ann::ann_row(node)
                    {
                        let surface = &model.nodes[sent.0 as usize].prose;
                        if let Some(found) =
                            surface[cursor.min(surface.len())..].find(tok.form.as_str())
                        {
                            let at = cursor + found;
                            model.ann[row as usize].at = at as u32;
                            if !in_range {
                                cursor = at + tok.form.len();
                            }
                        }
                    }
                    made.push((node, tok));
                }
                model.link_sentence(&made);
            }
            // One `# global.Entity` header serves the set: a
            // release declares it identically in every file.
            let header = parsed
                .iter()
                .flat_map(|(_, d)| d.globals.iter())
                .find(|(k, _)| k == "Entity")
                .map(|(_, v)| v.as_str());
            model.decode_mentions(header);
        }
        Ok(model)
    }
}

/// The innermost span under `flow` whose byte range contains
/// `lo..hi` — the parent a nested span (a name inside a speech)
/// lands under. Spans arrive in pre-order, so the deepest match
/// is the right one.
fn enclosing_span(nodes: &[Node], flow: NodeId, lo: u32, hi: u32) -> Option<NodeId> {
    let mut best: Option<NodeId> = None;
    let mut at = flow;
    loop {
        let next = nodes[at.0 as usize].children.iter().rev().find_map(|&c| {
            let n = &nodes[c.0 as usize];
            match (n.kind, n.at) {
                (Kind::Span, Some((slo, shi)))
                    if slo <= lo && hi <= shi && (slo, shi) != (lo, hi) =>
                {
                    Some(c)
                }
                _ => None,
            }
        });
        match next {
            Some(c) => {
                best = Some(c);
                at = c;
            }
            None => return best,
        }
    }
}

/// Every value under `name` among a node's fields: one value, a
/// list where the key repeats, nothing where it is absent.
fn field_values(fields: &[(String, String)], name: &str) -> Option<Value> {
    let vs: Vec<Value> = fields
        .iter()
        .filter(|(k, _)| k == name)
        .map(|(_, v)| Value::Str(v.clone()))
        .collect();
    match vs.len() {
        0 => None,
        1 => vs.into_iter().next(),
        _ => Some(Value::list(vs)),
    }
}

/// Whether a flow block holds prose a milestone can stand in: text of
/// its own, a heading, or lines of verse.
fn bears_prose(n: &Node) -> bool {
    !n.text.is_empty() || matches!(n.kind, Kind::Section | Kind::Verse)
}

/// File a milestone at byte `at` of the flow block's own text, under
/// the span that holds that place where one does.
fn file_milestone(
    nodes: &mut Vec<Node>,
    flow: NodeId,
    at: u32,
    scheme: String,
    value: String,
    genoses: Vec<String>,
) {
    let parent = enclosing_span(nodes, flow, at, at).unwrap_or(flow);
    let id = push(nodes, Kind::Milestone, parent);
    let n = &mut nodes[id.0 as usize];
    n.at = Some((at, at));
    // (a source that names no scheme counts in the scheme
    // `milestone`, the user's word: "use scheme's own name, or just
    // "milestone" if not provided"; in every place alike, the node
    // that holds it, `::scheme` and `::milestones`)
    let scheme = if scheme.trim().is_empty() {
        MILESTONE.to_string()
    } else {
        scheme
    };
    n.fields.push(("scheme".to_string(), scheme));
    n.fields.push(("value".to_string(), value));
    // Its unit, a trait after its kind and its scheme (the user's
    // ruling of 2026-11-27: "Agreed, use the trait"):
    // `*//stephanus/*<page>` is the pages, and the scheme stays one
    // flat list.
    n.genoses = genoses;
}

fn push(nodes: &mut Vec<Node>, kind: Kind, parent: NodeId) -> NodeId {
    let id = NodeId(nodes.len() as u64);
    nodes.push(Node::new(kind, Some(parent)));
    nodes[parent.0 as usize].children.push(id);
    id
}

/// Denormalize a table into nested lists (see the module doc).
/// The column name lands as the cell's `::lemma` — a cell's own
/// label (a row's `th`) wins over the positional header entry —
/// and never as folded text: addressing is property projection,
/// the flattening rule alone spells `lemma: value`.
///
/// The table as handed is kept on its node ([`TableSource`]), and
/// its grid is laid out from that when `| #` or a writer asks.
fn lower_table(
    nodes: &mut Vec<Node>,
    parent: NodeId,
    lemma: Option<String>,
    headers: Option<Vec<String>>,
    rows: Vec<Vec<Cell>>,
) -> (NodeId, Vec<Vec<Option<(NodeId, String)>>>) {
    let list = push(nodes, Kind::OrderedList, parent);
    {
        let n = &mut nodes[list.0 as usize];
        n.table = true;
        n.lemma = lemma
            .map(|l| normalize_ws(&l))
            .filter(|l| !l.is_empty())
            .map(Into::into);
    }
    // The table as handed, and beside it each cell's text before
    // its white space was folded, for the marks that stand in the
    // cell ([`Block::AtCell`]).
    let mut handed: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    let mut source = TableSource {
        headers: headers.map(|h| h.iter().map(|c| normalize_ws(c)).collect()),
        rows: Vec::with_capacity(rows.len()),
    };
    for row in rows {
        let mut texts = Vec::with_capacity(row.len());
        source.rows.push(
            row.into_iter()
                .map(|cell| {
                    let text = normalize_ws(&cell.text);
                    texts.push(cell.text);
                    SourceCell {
                        label: cell.label,
                        text,
                        colspan: cell.colspan,
                        rowspan: cell.rowspan,
                        head: cell.head,
                        node: None,
                    }
                })
                .collect(),
        );
        handed.push(texts);
    }
    let labeled = source.labeled();
    // each cell's node and its text as handed, by row and place in
    // the row; none for a cell that is empty ([`Block::AtCell`])
    let mut placed = Vec::with_capacity(source.rows.len());
    // The columns, walked as [`TableSource::laid_out`] walks them: a
    // cell is named by the header of the column it stands in, the
    // first of its row that no span from a row above still covers.
    // (A cell was named by its place among the row's cells: the one
    // after a spanning cell took the next header by count.)
    let mut covered: Covered<()> = Covered::default();
    let TableSource {
        headers,
        rows: cells_of,
    } = &mut source;
    // Each column's header as its cells bear it, made once and
    // shared. A cell held a copy of its column's header, so a
    // table's memory at the mount was its cells times the header's
    // bytes.
    let shared: Vec<Option<std::sync::Arc<str>>> = headers
        .as_ref()
        .map(|h| {
            h.iter()
                .map(|c| {
                    Some(normalize_ws(c))
                        .filter(|c| !c.is_empty())
                        .map(Into::into)
                })
                .collect()
        })
        .unwrap_or_default();
    for (i, texts) in handed.into_iter().enumerate() {
        let item = push(nodes, Kind::OrderedItem, list);
        nodes[item.0 as usize].taxis = Some(i as i64 + 1);
        nodes[item.0 as usize].row = true;
        let cells = push(nodes, Kind::UnorderedList, item);
        let mut placed_row = Vec::with_capacity(texts.len());
        let row = &mut cells_of[i];
        // (a labeled row of a grid without a header opens with its
        // label, a place before its first cell)
        let opens_with_label = !labeled
            && headers.is_none()
            && !row.is_empty()
            && row.iter().all(|c| c.label.is_some());
        let mut column = usize::from(opens_with_label);
        for (cell, text) in row.iter_mut().zip(texts) {
            let at = covered.pass(column, |_, ()| ());
            column = at + usize::from(cell.colspan.max(1));
            covered.fill(at..column, cell.rowspan.max(1) - 1, ());
            if cell.text.is_empty() {
                placed_row.push(None);
                continue;
            }
            // (a cell's own label is its own text, and its
            // column's header the column's one)
            let label: Option<std::sync::Arc<str>> = match cell.label.as_deref() {
                Some(own) => Some(normalize_ws(own))
                    .filter(|h| !h.is_empty())
                    .map(Into::into),
                None => shared.get(at).cloned().flatten(),
            };
            let cell_item = push(nodes, Kind::UnorderedItem, cells);
            let n = &mut nodes[cell_item.0 as usize];
            n.cell = true;
            n.lemma = label;
            n.text = cell.text.clone();
            cell.node = Some(cell_item);
            placed_row.push(Some((cell_item, text)));
        }
        covered.pass(column, |_, ()| ());
        placed.push(placed_row);
    }
    nodes[list.0 as usize].grid = Some(Box::new(source));
    (list, placed)
}

/// Lower a verse block: `verse` → `stanza`s → `line`s. The
/// line's taxis numbers lines 1-based, continuously across
/// stanzas — Iliad 1.34 is a taxis; the stanza's taxis is its
/// ordinal. Empty lines are dropped (the stanza boundary carries
/// the separation).
fn lower_verse(
    nodes: &mut Vec<Node>,
    parent: NodeId,
    lemma: Option<String>,
    strophes: Vec<Vec<String>>,
    hypograph: Option<String>,
) -> (NodeId, Vec<NodeId>) {
    let verse = push(nodes, Kind::Verse, parent);
    {
        let n = &mut nodes[verse.0 as usize];
        n.lemma = lemma
            .map(|l| normalize_ws(&l))
            .filter(|l| !l.is_empty())
            .map(Into::into);
        n.hypograph = hypograph
            .map(|h| normalize_ws(&h))
            .filter(|h| !h.is_empty());
    }
    let mut line_no = 0i64;
    let mut lines = Vec::new();
    for (i, strophe) in strophes.into_iter().enumerate() {
        let sid = push(nodes, Kind::Stanza, verse);
        nodes[sid.0 as usize].taxis = Some(i as i64 + 1);
        for line in strophe {
            let line = line.trim_end().to_string();
            if line.trim().is_empty() {
                continue;
            }
            line_no += 1;
            let lid = push(nodes, Kind::Line, sid);
            let n = &mut nodes[lid.0 as usize];
            n.taxis = Some(line_no);
            n.text = line;
            lines.push(lid);
        }
    }
    (verse, lines)
}

/// Compute every node's flattened prose: lemma first, then the
/// node's own text, then its children's prose in order, then the
/// hypograph, block-joined with newlines. On a list *item*, the
/// lemma joins the rest with `: ` instead — an item's lemma names
/// its content inline (a table cell reads `Outcome: Emus won`, a
/// definition reads `term: description`), where a section's lemma
/// opens its block. Children always carry larger indices than
/// their parents (nodes are interned in document order), so one
/// reverse index scan suffices — no recursion.
fn flatten_prose(nodes: &mut [Node]) {
    for i in (0..nodes.len()).rev() {
        flatten_node(nodes, i);
    }
}

/// One node's flattened prose, from its own parts and its children's
/// prose as it stands ([`flatten_prose`]).
fn flatten_node(nodes: &mut [Node], i: usize) {
    let inline_lemma = matches!(nodes[i].kind, Kind::UnorderedItem | Kind::OrderedItem);
    let mut lemma_part: Option<String> = None;
    let mut parts: Vec<String> = Vec::new();
    if let Some(lemma) = &nodes[i].lemma
        && !lemma.is_empty()
    {
        if inline_lemma {
            lemma_part = Some(lemma.to_string());
        } else if matches!(nodes[i].kind, Kind::Paragraph | Kind::Speech) {
            // A speech's lemma is its speaker — who said it,
            // not what was said: `::lemma`, never prose, so
            // the words alone are read, tokenized, counted.
        } else {
            parts.push(lemma.to_string());
        }
    }
    if !nodes[i].text.is_empty() {
        parts.push(nodes[i].text.clone());
    }
    let mut child_parts: Vec<String> = Vec::new();
    for &child in nodes[i].children.clone().iter() {
        // A ref's recorded link text is already part of the
        // flow it was met in; an anchor is invisible. Neither
        // adds prose (the deixis/index-mark rule).
        if matches!(
            nodes[child.0 as usize].kind,
            Kind::Ref | Kind::Cit | Kind::Anchor | Kind::Span | Kind::Milestone
        ) {
            continue;
        }
        let prose = &nodes[child.0 as usize].prose;
        if !prose.is_empty() {
            child_parts.push(prose.clone());
        }
    }
    // Ruling #37: a verse block separates its stanzas by a
    // blank line (lemma and hypograph still join normally) —
    // byte-compatible with the old verbatim lowering.
    if nodes[i].kind == Kind::Verse {
        let joined = child_parts.join("\n\n");
        if !joined.is_empty() {
            parts.push(joined);
        }
    } else if nodes[i].kind == Kind::Paragraph
        && !child_parts.is_empty()
        && nodes[i]
            .children
            .iter()
            .all(|c| nodes[c.0 as usize].kind == Kind::Sentence)
    {
        // Ruling #63: a treebank paragraph is its sentences
        // run together, as the prose would read.
        parts.push(child_parts.join(" "));
    } else {
        parts.extend(child_parts);
    }
    if let Some(hypograph) = &nodes[i].hypograph
        && !hypograph.is_empty()
    {
        parts.push(hypograph.clone());
    }
    let mut prose = parts.join("\n");
    if let Some(lemma) = lemma_part {
        prose = if prose.is_empty() {
            lemma
        } else {
            format!("{lemma}: {prose}")
        };
    }
    nodes[i].prose = prose;
}

/// Where a node's own text starts in its flattened prose, in bytes
/// ([`flatten_prose`]): at the start, or after the lemma an item
/// leads with (`lemma: text`) or a block opens with on a line of
/// its own. (A paragraph's lemma and a speech's are no prose.)
fn own_text_start(n: &Node) -> usize {
    let Some(lemma) = n.lemma.as_deref().filter(|l| !l.is_empty()) else {
        return 0;
    };
    match n.kind {
        Kind::Paragraph | Kind::Speech => 0,
        Kind::UnorderedItem | Kind::OrderedItem => lemma.len() + ": ".len(),
        _ => lemma.len() + "\n".len(),
    }
}

impl TextModel {
    /// The character offset a stored point or span answers as
    /// `:::at`: its byte offset, kept in the text it was measured
    /// in (the block's own text; a heading's on a section; the
    /// headword where it stood in an entry's lemma), counted in
    /// characters of the block's prose, as a token's `:::at` is and
    /// as `substr` counts (the user's word of 2026-11-27 on a
    /// callout's offset: "make sure it is the same offset that
    /// substr uses"). It answered the bytes: 10 for a callout after
    /// `“Behold,`, eight characters, where the comma's token ends
    /// at 8, so the word before the callout could not be found by
    /// its end.
    fn chars_at(&self, node: NodeId, byte: u32) -> i64 {
        let n = &self.nodes[node.0 as usize];
        // the block it stands in, past the spans that enclose it
        let mut host = n.parent.unwrap_or(node);
        while self.nodes[host.0 as usize].kind == Kind::Span
            && let Some(p) = self.nodes[host.0 as usize].parent
        {
            host = p;
        }
        let h = &self.nodes[host.0 as usize];
        let (lead, measured) = if n.at_in_lemma || h.kind == Kind::Section {
            (0, h.lemma.as_deref().unwrap_or(""))
        } else if n.at_in_hypograph {
            // (the hypograph closes the block's prose)
            let hypograph = h.hypograph.as_deref().unwrap_or("");
            (
                h.prose.chars().count() - hypograph.chars().count(),
                hypograph,
            )
        } else {
            let lead = h
                .prose
                .get(..own_text_start(h))
                .map_or(0, |s| s.chars().count());
            (lead, h.text.as_str())
        };
        let within = measured.get(..byte as usize).unwrap_or(measured);
        (lead + within.chars().count()) as i64
    }

    /// The body prose: everything between the lemma and the
    /// hypograph — the simmere anatomy's third member, derived
    /// from the flattened prose by construction (the lemma joins
    /// a block on its own line, an item with `: `; the hypograph
    /// closes on its own line).
    fn grammata(&self, node: NodeId) -> String {
        let n = &self.nodes[node.0 as usize];
        let mut s = n.prose.as_str();
        if let Some(lemma) = &n.lemma
            && !lemma.is_empty()
            && let Some(rest) = s.strip_prefix(&**lemma)
        {
            s = rest
                .strip_prefix(": ")
                .or_else(|| rest.strip_prefix('\n'))
                .unwrap_or(rest);
        }
        if let Some(h) = &n.hypograph
            && !h.is_empty()
            && let Some(rest) = s.strip_suffix(h.as_str())
        {
            s = rest.strip_suffix('\n').unwrap_or(rest);
        }
        s.trim_end().to_string()
    }
}

impl TextModel {
    /// The dictionary vocabulary: the abbreviations list's item
    /// whose lemma is `text` — what a usage label resolves to.
    fn abbreviation(&self, text: &str) -> Option<NodeId> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let list = self.nodes.iter().position(|n| {
            matches!(n.kind, Kind::UnorderedList | Kind::OrderedList)
                && n.fields
                    .iter()
                    .any(|(k, v)| k == "kind" && v == "abbreviations")
        })?;
        // An item's lemma may hold several spellings, comma-separated
        // (`adj., a.`): any of them is the label's.
        self.nodes[list].children.iter().copied().find(|&c| {
            self.nodes[c.0 as usize]
                .lemma
                .as_deref()
                .is_some_and(|l| l.split(',').any(|s| s.trim() == text))
        })
    }
}

/// The property names the text level answers whatever the document:
/// the anatomy and its aliases, the document's declared identity,
/// the links, the corpus reading's token and sentence properties,
/// an annotation's columns, and the annotations that answer at `::`
/// ([`aliased_metadata`](ArborAdapter::aliased_metadata)). What the
/// reads match on by name, and the keys the readings file a node's
/// fields under themselves, written once: `tests/vocabulary.rs`
/// holds the list to the reads' own arms and to those keys (the
/// koine route's are held in its own tests). A key the DOCUMENT
/// writes (a sim passed through under its name, a treebank's
/// comment, a token's feature) is not here. A node that lacks one of these
/// is data, never a mistyped name
/// ([`judged_by_the_run`](ArborAdapter::judged_by_the_run)).
/// The properties a node of the text level may hold as its own, in
/// the order its record lists them
/// ([`property_names`](ArborAdapter::property_names)): the anatomy
/// under its canonical names, what a kind adds (an index mark's
/// term, a reference's target, a citation's locator), a document's
/// declared identity. Each is of [`VOCABULARY`].
pub const OWN_PROPERTIES: &[&str] = &[
    "lemma",
    "onym",
    "hypograph",
    "taxis",
    "term",
    "target",
    "locator",
    "lang",
    "description",
    "author",
    "category",
    "tags",
    "published",
    "modified",
];

pub const VOCABULARY: &[&str] = &[
    // the anatomy and its aliases
    "lemma",
    "title",
    "grammata",
    "body",
    "hypograph",
    "attribution",
    "taxis",
    "ord",
    "text",
    "onym",
    // the citation in force, the links, the marks
    "cite",
    "milestone",
    "milestones",
    // (a callout's edge: its place in its block, `$-::at`)
    "at",
    "offset",
    "href",
    "anchor",
    "link",
    "term",
    "target",
    "locator",
    // the document's declared identity
    "lang",
    "description",
    "author",
    "category",
    "tags",
    "published",
    "modified",
    "head",
    // the corpus reading
    "id",
    "lower",
    "modern",
    "class",
    "sentence",
    "mention",
    "entity",
    // an annotation's columns
    "upos",
    "xpos",
    "feats",
    "deprel",
    "deps",
    "misc",
    "mwt",
    // the annotations that answer at `::`
    "level",
    "form",
    "n",
    // the names the level's readings file a node's fields under by
    // their own choosing, answered by the arm that reads a field
    // whatever its key: the dictionary vocabulary's `kind` (the
    // koine route; its `lang` is above), a milestone's scheme and
    // value, a speech's `prosopon` from the cast table, a treebank
    // sentence's `sent_id`, a cast row's `sem` and `alt`
    "kind",
    "scheme",
    "value",
    "prosopon",
    "sent_id",
    "sem",
    "alt",
];

impl TextModel {
    /// Whether `name` is a campus of a reference entry or an alias
    /// of one, as the entry's read meets them (the census's keys
    /// lowercased, the canon as written).
    fn names_a_campus(&self, name: &str) -> bool {
        self.bib_aliases.contains_key(&name.to_lowercase())
            || self.bib_aliases.values().any(|canon| canon == name)
    }
}

impl TextModel {
    /// Where each callout's edge leaves, and what leaves each
    /// source: under a reading that holds tokens the token the
    /// callout follows, the block's first token where the callout
    /// opens its block, the block where it holds no token; under any
    /// other reading the flow block the callout stands in. A callout
    /// that has no place in its block's own text (one met in a
    /// lemma, a table's header) leaves the block.
    fn callout_sources(&self) -> &CalloutSources {
        self.callout_sources.get_or_init(|| {
            let mut sources = CalloutSources::default();
            // the annotation rows of each block, where the tokens
            // are rows
            let mut rows_of: std::collections::HashMap<usize, Vec<u32>> = Default::default();
            for (i, r) in self.ann.iter().enumerate() {
                if !r.empty {
                    rows_of.entry(r.block as usize).or_default().push(i as u32);
                }
            }
            for (i, n) in self.nodes.iter().enumerate() {
                if !n.deixis {
                    continue;
                }
                let callout = NodeId(i as u64);
                // (a callout that stands in a dropped note is no edge)
                if self.is_dropped(callout) {
                    continue;
                }
                let host = n.parent.unwrap_or(self.root);
                let source = self.token_before(callout, &rows_of).unwrap_or(host);
                if n.note_edge.is_some() {
                    sources.of.insert(callout, source);
                    sources.from.entry(source).or_default().push(callout);
                } else {
                    sources.undefined.entry(source).or_default().push(callout);
                }
            }
            sources
        })
    }

    /// The token of its block a callout follows: the last that ends
    /// at or before the callout's place, the first where none does.
    /// `None` where the callout has no place, or stands where the
    /// block holds no token.
    fn token_before(
        &self,
        callout: NodeId,
        rows_of: &std::collections::HashMap<usize, Vec<u32>>,
    ) -> Option<NodeId> {
        let c = &self.nodes[callout.0 as usize];
        if c.closes {
            return self.last_token_of(c.parent?, rows_of);
        }
        let (at, _) = c.at?;
        let block = c.parent?.0 as usize;
        let h = &self.nodes[block];
        // (the place in the text the tier is built from: the
        // heading's own on a section; else the block's own prose,
        // which the lemma leads and its own text follows. A
        // hypograph is no part of it, and a lemma only where the
        // block's own prose holds it.)
        let at = if c.at_in_hypograph {
            return None;
        } else if self.heading_text(block).is_some() {
            at
        } else if c.at_in_lemma && matches!(h.kind, Kind::Paragraph | Kind::Speech) {
            // (a speech's speaker line is no prose and holds no
            // token: the place is the line's, never one in the
            // speech's own text)
            return None;
        } else if c.at_in_lemma {
            if at as usize > self.own_prose(block).len() {
                return None;
            }
            at
        } else {
            own_text_start(h) as u32 + at
        };
        if self.virtual_block(block) {
            let tier = self.tier(block);
            if tier.toks.is_empty() {
                return None;
            }
            let k = tier.toks.iter().rposition(|t| t.end <= at).unwrap_or(0);
            return Some(tier::token_id(block, k as u32));
        }
        let rows = rows_of.get(&block)?;
        let end = |row: u32| {
            let r = &self.ann[row as usize];
            r.at + self.ann_names.get(r.form).len() as u32
        };
        let k = rows.iter().rposition(|&row| end(row) <= at).unwrap_or(0);
        rows.get(k).map(|&row| ann::ann_id(row))
    }

    /// Where each milestone's edge leads (the user's ruling of
    /// 2026-11-27, and of where one that closes its block leads,
    /// "Yes, next block's first token"): under a reading that holds
    /// tokens, the token at whose start the milestone stands, the
    /// next block's first token where none of its own block follows
    /// it; under any other reading the block it stands in, and the
    /// next block where it closes its own. A milestone nothing
    /// follows leads to its own block. Built on the first read of an
    /// edge, and only the tiers of the blocks that hold a milestone
    /// with it.
    fn milestone_edges(&self) -> &MilestoneEdges {
        self.milestone_edges.get_or_init(|| {
            let mut edges = MilestoneEdges::default();
            let milestones: Vec<NodeId> = (0..self.nodes.len())
                .filter(|&i| self.nodes[i].kind == Kind::Milestone)
                .map(|i| NodeId(i as u64))
                .filter(|&m| !self.is_dropped(m))
                .collect();
            if milestones.is_empty() {
                return edges;
            }
            let mut rows_of: std::collections::HashMap<usize, Vec<u32>> = Default::default();
            for (i, r) in self.ann.iter().enumerate() {
                if !r.empty {
                    rows_of.entry(r.block as usize).or_default().push(i as u32);
                }
            }
            // the blocks in reading order, for the one that follows
            let order = self.tier_blocks();
            let place: std::collections::HashMap<usize, usize> =
                order.iter().enumerate().map(|(k, &b)| (b, k)).collect();
            let tokens = self.is_tokenized();
            for m in milestones {
                let block = self.milestone_block(m);
                let b = block.0 as usize;
                let at = self.nodes[m.0 as usize].at.map(|(a, _)| a).unwrap_or(0);
                // (the place in the text the tier is built from, as
                // a callout's is found)
                let at = match self.heading_text(b) {
                    Some(_) => at,
                    None => own_text_start(&self.nodes[b]) as u32 + at,
                };
                // the blocks after this one, in the text or in the
                // same note
                let following = || {
                    let top = self.outside_top(block);
                    place
                        .get(&b)
                        .into_iter()
                        .flat_map(|&k| order[k + 1..].iter().copied())
                        .take_while(move |&next| self.outside_top(NodeId(next as u64)) == top)
                };
                let target = if tokens {
                    self.token_from(b, at, &rows_of)
                        .or_else(|| following().find_map(|next| self.token_from(next, 0, &rows_of)))
                        .unwrap_or(block)
                } else {
                    let closes = at as usize >= self.tier_text(b).trim_end().len();
                    closes
                        .then(|| following().next().map(|next| NodeId(next as u64)))
                        .flatten()
                        .unwrap_or(block)
                };
                edges.to.insert(m, target);
                edges.from.entry(target).or_default().push(m);
            }
            edges
        })
    }

    /// The first token of `block` that starts at or after byte `at`
    /// of the text its tier is built from.
    fn token_from(
        &self,
        block: usize,
        at: u32,
        rows_of: &std::collections::HashMap<usize, Vec<u32>>,
    ) -> Option<NodeId> {
        if self.virtual_block(block) {
            let tier = self.tier(block);
            let k = tier.toks.iter().position(|t| t.at >= at)?;
            return Some(tier::token_id(block, k as u32));
        }
        rows_of
            .get(&block)?
            .iter()
            .find(|&&row| self.ann[row as usize].at >= at)
            .map(|&row| ann::ann_id(row))
    }

    /// The scheme a milestone counts in.
    fn scheme_of(&self, milestone: NodeId) -> &str {
        self.nodes[milestone.0 as usize]
            .fields
            .iter()
            .find(|(k, _)| k == "scheme")
            .map(|(_, v)| v.as_str())
            .unwrap_or(MILESTONE)
    }

    /// A milestone's edge, from it to where it stands. Its name is
    /// `milestone` under every scheme (the user's ruling of
    /// 2026-11-27, to lang's "The edge always named `milestone`, the
    /// scheme as the trait: `token<-milestone<stephanus>`"; his
    /// words before it: "using the scheme as the edge label feels
    /// awkward"). It bore the scheme's name.
    fn milestone_links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if tier::virt(node).is_some() || self.nodes[node.0 as usize].kind != Kind::Milestone {
            return Vec::new();
        }
        self.milestone_edges()
            .to
            .get(&node)
            .map(|&target| (MILESTONE.to_string(), target))
            .into_iter()
            .collect()
    }

    /// The milestones that stand at a node (`<-milestone` on a
    /// token; one scheme's by its trait, `<-milestone<web>`).
    fn milestone_backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.milestone_edges()
            .from
            .get(&node)
            .into_iter()
            .flatten()
            .map(|&m| (MILESTONE.to_string(), m))
            .collect()
    }

    /// The last token of a block: of its heading where it is a
    /// section (a callout alone after a heading closes the heading),
    /// else of the last text it holds, in reading order.
    fn last_token_of(
        &self,
        block: NodeId,
        rows_of: &std::collections::HashMap<usize, Vec<u32>>,
    ) -> Option<NodeId> {
        let last_in = |b: usize| -> Option<NodeId> {
            if self.virtual_block(b) {
                let tier = self.tier(b);
                let k = tier.toks.len().checked_sub(1)?;
                return Some(tier::token_id(b, k as u32));
            }
            rows_of.get(&b)?.last().map(|&row| ann::ann_id(row))
        };
        if self.nodes[block.0 as usize].kind == Kind::Section {
            return last_in(block.0 as usize);
        }
        let within = |mut b: NodeId| {
            loop {
                if b == block {
                    return true;
                }
                match self.nodes[b.0 as usize].parent {
                    Some(p) => b = p,
                    None => return false,
                }
            }
        };
        self.tier_blocks()
            .into_iter()
            .rev()
            .filter(|&b| within(NodeId(b as u64)))
            .find_map(last_in)
    }

    /// Where a callout that closes its block stands: after the
    /// block's prose, counted in characters; after its heading where
    /// the block is a section.
    fn closing_place(&self, callout: NodeId) -> i64 {
        let host = self.nodes[callout.0 as usize].parent.unwrap_or(self.root);
        let h = &self.nodes[host.0 as usize];
        let prose = match h.kind {
            Kind::Section => h.lemma.as_deref().unwrap_or(""),
            _ => h.prose.as_str(),
        };
        prose.chars().count() as i64
    }

    /// The callouts' edges that leave `node`, each to its note under
    /// the family's name (`->footnote`, `->endnote`, `->aside`), the
    /// callout's record its row.
    fn callout_links(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        let Some(callouts) = self.callout_sources().from.get(&node) else {
            return Vec::new();
        };
        callouts
            .iter()
            .filter_map(|&c| {
                let n = &self.nodes[c.0 as usize];
                Some((
                    n.kind.name().unwrap_or("footnote").to_string(),
                    n.note_edge?,
                    Some(c),
                ))
            })
            .collect()
    }

    /// The callouts' edges that reach a note, each from its source.
    fn callout_backlinks(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        if tier::virt(node).is_some() {
            return Vec::new();
        }
        let n = &self.nodes[node.0 as usize];
        if n.cites.is_empty() {
            return Vec::new();
        }
        let label = n.kind.name().unwrap_or("footnote");
        let sources = self.callout_sources();
        n.cites
            .iter()
            .filter_map(|c| Some((label.to_string(), *sources.of.get(c)?, Some(*c))))
            .collect()
    }

    /// The traits of a node a callout's edge leaves (ruling
    /// 2026-11-27): `<noteref>` where it cites a note, `<asideref>`
    /// where an aside is set from it, `<deixis>` over both, and
    /// `<ref>`, worn by everything in the text that points away.
    ///
    /// A callout that reaches no body gives its place the same
    /// traits with `undef-` before each, and none of the plain ones
    /// ("simply prefix with undef-"; "confirmed, <undef-siglum> it
    /// is"): a place with one good callout and one broken wears both
    /// sets, each for its own callout.
    fn source_traits(&self, node: NodeId, out: &mut Vec<String>) {
        let sources = self.callout_sources();
        let aside = |c: &NodeId| self.nodes[c.0 as usize].kind == Kind::Aside;
        for (callouts, prefix) in [
            (sources.from.get(&node), ""),
            (sources.undefined.get(&node), UNDEF),
        ] {
            let Some(callouts) = callouts else {
                continue;
            };
            let mut wear = |t: &str| {
                let t = format!("{prefix}{t}");
                if !out.contains(&t) {
                    out.push(t);
                }
            };
            if callouts.iter().any(|c| !aside(c)) {
                wear("noteref");
            }
            if callouts.iter().any(aside) {
                wear("asideref");
            }
            wear("deixis");
            wear("ref");
        }
    }

    /// The links a node has of its own, apart from the callouts'
    /// edges that leave it ([`TextModel::callout_links`]).
    fn own_links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if let Some(v) = tier::virt(node) {
            return self.v_links(v);
        }
        let n = &self.nodes[node.0 as usize];
        // The dictionary vocabulary: a usage label resolves against
        // the abbreviations list by its text.
        if n.kind == Kind::Span
            && n.span_kind.as_deref() == Some("label")
            && let Some(item) = self.abbreviation(&n.text)
        {
            return vec![("abbreviation".to_string(), item)];
        }
        // The literary reading: a mention reaches its character.
        let character: Vec<(String, NodeId)> = n
            .character
            .map(|c| ("character".to_string(), c))
            .into_iter()
            .chain(n.place.map(|p| ("place".to_string(), p)))
            .collect();
        // A token's dependency head (`->head`) and its enhanced
        // heads (`->ehead`, the relation at `$-::rel`), under a
        // CoNLL-U annotation.
        if !character.is_empty() && n.kind != Kind::Span {
            return character;
        }
        if let Some(t) = n.ref_edge {
            // The atrep rule: a resolved mention emits its typed
            // crosslink — `->ref`, or `->cit` for a citation.
            let label = if n.kind == Kind::Cit { "cit" } else { "ref" };
            return vec![(label.to_string(), t)];
        }
        // The literary reading: a span reaches the tokens it
        // covers (`//quotation<said>->token<word>`).
        // Its two ends first where it stands outside the tree
        // (`*//quotation->start`, `->end`).
        if n.kind == Kind::Span {
            let mut out: Vec<(String, NodeId)> = Vec::new();
            if n.outside {
                let (start, end) = self.span_ends(node);
                out.push((START.to_string(), start));
                out.push((END.to_string(), end));
            }
            out.extend(n.span_tokens.iter().map(|&t| ("token".to_string(), t)));
            out.extend(character);
            return out;
        }
        // (a callout is no source: its edge leaves its block or
        // the token it follows)
        Vec::new()
    }

    /// The position a node marks: a block and a byte of the text its
    /// tier is built from ([`TextModel::tier_text`]), the place just
    /// before a token. A token is its own start. A milestone is the
    /// token it points at; where it points at a block (a reading with
    /// no tokens, a milestone nothing follows) its own place in its
    /// block, or the start of the block after the one it closes. A
    /// block is the place its edge carried, in characters (a span's
    /// end under a reading with no tokens), else its own start. A
    /// span, a scheme and the document mark none.
    fn position(&self, node: NodeId, at: Option<i64>) -> Option<(usize, usize)> {
        if let Some(row) = ann::ann_row(node) {
            let r = self.ann.get(row as usize)?;
            return Some((r.block as usize, r.at as usize));
        }
        if let Some(v) = tier::virt(node) {
            return match v {
                tier::Virt::Token { block, k } => self
                    .tier(block)
                    .toks
                    .get(k as usize)
                    .map(|t| (block, t.at as usize)),
                _ => None,
            };
        }
        let n = &self.nodes[node.0 as usize];
        match n.kind {
            Kind::Milestone => {
                let target = self.milestone_edges().to.get(&node).copied()?;
                if ann::ann_row(target).is_some() || tier::virt(target).is_some() {
                    return self.position(target, None);
                }
                let block = self.milestone_block(node);
                if target != block {
                    return Some((target.0 as usize, 0));
                }
                let b = block.0 as usize;
                let own = n.at.map(|(a, _)| a).unwrap_or(0) as usize;
                let at = match self.heading_text(b) {
                    Some(_) => own,
                    None => own_text_start(&self.nodes[b]) + own,
                };
                Some((b, at.min(self.tier_text(b).len())))
            }
            Kind::Span | Kind::Scheme | Kind::Document => None,
            _ => {
                let b = node.0 as usize;
                let text = self.tier_text(b);
                let byte = match at {
                    Some(chars) if chars >= 0 => text
                        .char_indices()
                        .nth(chars as usize)
                        .map_or(text.len(), |(i, _)| i),
                    _ => 0,
                };
                Some((b, byte))
            }
        }
    }

    /// The milestone after `milestone` in its scheme OF THE SAME
    /// UNIT: its next sibling that wears what it wears beside the
    /// scheme (a page runs to the next page, a section to the next
    /// section, the user's words: "43 would run until 44, and 43a
    /// would run until 43b"). One with no unit runs to the next that
    /// has none either, which in a scheme with no units is the next
    /// sibling. Those of a dropped note are passed over.
    fn next_of_scheme(&self, milestone: NodeId) -> Option<NodeId> {
        let own = &self.nodes[milestone.0 as usize];
        let holder = own.holder?;
        let mut after = self.nodes[holder.0 as usize]
            .children
            .iter()
            .copied()
            .skip_while(|&m| m != milestone)
            .skip(1);
        after.find(|&m| !self.is_dropped(m) && self.nodes[m.0 as usize].genoses == own.genoses)
    }

    /// The prose from one position up to another, or to the end of
    /// the text: within one block the slice between, the spacing as
    /// the block has it; across blocks the rest of the first, the
    /// blocks between whole, and the head of the last, joined by a
    /// line break as a container's own text joins its blocks. `None`
    /// where the second stands before the first, or in another part
    /// (the text, or one note) than the first. (The reading order is
    /// found anew at each call that crosses a block: to be kept, if
    /// a query cuts many stretches.)
    fn cut(&self, from: (usize, usize), to: Option<(usize, usize)>) -> Option<String> {
        if let Some((b, hi)) = to
            && b == from.0
        {
            return self
                .tier_text(b)
                .get(from.1..hi)
                .map(|within| within.trim().to_string());
        }
        let order = self.tier_blocks();
        let first = order.iter().position(|&b| b == from.0)?;
        let last = match to {
            Some((b, _)) => Some(order.iter().position(|&x| x == b)?),
            None => None,
        };
        if last.is_some_and(|last| last < first) {
            return None;
        }
        let top = self.outside_top(NodeId(from.0 as u64));
        if let Some((b, _)) = to
            && self.outside_top(NodeId(b as u64)) != top
        {
            return None;
        }
        let mut parts: Vec<&str> = vec![self.tier_text(from.0).get(from.1..)?];
        for &b in &order[first + 1..last.unwrap_or(order.len())] {
            if self.outside_top(NodeId(b as u64)) == top {
                parts.push(self.tier_text(b));
            }
        }
        if let Some((b, hi)) = to {
            parts.push(self.tier_text(b).get(..hi)?);
        }
        Some(
            parts
                .iter()
                .map(|part| part.trim())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    /// The names borne by the roots outside the tree and by no node
    /// that is some node's child: no node of that name stands below
    /// any other ([`ArborAdapter::may_hold_below`]). The children are
    /// the arena's own lists, which is what `children` answers
    /// besides the sentences and tokens of a tier; those two names
    /// are never among them.
    fn rootless_names(&self) -> &std::collections::HashSet<String> {
        self.rootless_names.get_or_init(|| {
            let mut names: std::collections::HashSet<String> = self
                .non_tree_nodes()
                .into_iter()
                .filter_map(|root| self.name(root))
                .collect();
            if names.is_empty() {
                return names;
            }
            names.remove("sentence");
            names.remove("token");
            for n in &self.nodes {
                for &child in &n.children {
                    if names.is_empty() {
                        return names;
                    }
                    // (a span is no node's child, as the adapter
                    // answers)
                    if self.nodes[child.0 as usize].outside {
                        continue;
                    }
                    if let Some(name) = self.name(child) {
                        names.remove(&name);
                    }
                }
            }
            names
        })
    }

    /// The spans that cover each token, in the order of the text:
    /// the reverse of the edges a span reaches its tokens by.
    ///
    /// A span's two ends are POSITIONS, and a position is told by the
    /// token that follows it, as a milestone's is (the user's words of
    /// 2026-11-27: "note that the end token is not included as the
    /// convention is that the milestone points to the token following
    /// the position it designates"). So `start` leads to the span's
    /// first token and `end` to the token AFTER its last: the next of
    /// its block, the first of the next block where the span closes
    /// its own, and the span's block where no token follows at all
    /// (a milestone nothing follows leads to its own block). Where the
    /// reading holds no tokens both lead to the span's block, the
    /// place on the edge (`$-::at`).
    fn span_backlinks(&self) -> &SpanBack {
        self.span_backlinks.get_or_init(|| {
            let mut back = SpanBack::default();
            let spans: Vec<NodeId> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.kind == Kind::Span && (n.outside || !n.span_tokens.is_empty()))
                .map(|(i, _)| NodeId(i as u64))
                .filter(|&span| !self.is_dropped(span))
                .collect();
            if spans.is_empty() {
                return back;
            }
            // what follows a place in the reading order, as a
            // milestone's edge finds it ([`TextModel::milestone_edges`])
            let tokens = self.is_tokenized();
            let mut rows_of: std::collections::HashMap<usize, Vec<u32>> = Default::default();
            let mut order: Vec<usize> = Vec::new();
            if tokens {
                for (i, r) in self.ann.iter().enumerate() {
                    if !r.empty {
                        rows_of.entry(r.block as usize).or_default().push(i as u32);
                    }
                }
                order = self.tier_blocks();
            }
            let place: std::collections::HashMap<usize, usize> =
                order.iter().enumerate().map(|(k, &b)| (b, k)).collect();
            // the first token of the blocks after `block`, in the text
            // or in the same note
            let beyond = |block: usize| -> Option<NodeId> {
                let top = self.outside_top(NodeId(block as u64));
                place
                    .get(&block)
                    .into_iter()
                    .flat_map(|&k| order[k + 1..].iter().copied())
                    .take_while(|&next| self.outside_top(NodeId(next as u64)) == top)
                    .find_map(|next| self.token_from(next, 0, &rows_of))
            };
            // the token after `token`
            let after = |token: NodeId| -> Option<NodeId> {
                if let Some(row) = ann::ann_row(token) {
                    let block = self.ann.get(row as usize)?.block as usize;
                    let rows = rows_of.get(&block)?;
                    let i = rows.iter().position(|&r| r == row)?;
                    return rows
                        .get(i + 1)
                        .map(|&r| ann::ann_id(r))
                        .or_else(|| beyond(block));
                }
                match tier::virt(token)? {
                    tier::Virt::Token { block, k } => (self.tier(block).toks.len()
                        > k as usize + 1)
                        .then(|| tier::token_id(block, k + 1))
                        .or_else(|| beyond(block)),
                    _ => None,
                }
            };
            for span in spans {
                let n = &self.nodes[span.0 as usize];
                for &token in &n.span_tokens {
                    back.covering.entry(token).or_default().push(span);
                }
                if !n.outside {
                    continue;
                }
                let block = self.milestone_block(span);
                let ends = match (n.span_tokens.first(), n.span_tokens.last()) {
                    (Some(&first), Some(&last)) => (first, after(last).unwrap_or(block)),
                    // a span that covers no token, under a reading
                    // that has them: one position, the token after it
                    _ if tokens => {
                        let b = block.0 as usize;
                        let at = n.at.map(|(lo, _)| lo).unwrap_or(0);
                        let at = match self.heading_text(b) {
                            Some(_) => at,
                            None => own_text_start(&self.nodes[b]) as u32 + at,
                        };
                        let here = self
                            .token_from(b, at, &rows_of)
                            .or_else(|| beyond(b))
                            .unwrap_or(block);
                        (here, here)
                    }
                    _ => (block, block),
                };
                back.ends.entry(ends.0).or_default().push((START, span));
                back.ends.entry(ends.1).or_default().push((END, span));
                back.of.insert(span, ends);
            }
            back
        })
    }

    /// Where a span's two ends lead ([`TextModel::span_backlinks`]).
    fn span_ends(&self, span: NodeId) -> (NodeId, NodeId) {
        self.span_backlinks()
            .of
            .get(&span)
            .copied()
            .unwrap_or_else(|| {
                let block = self.milestone_block(span);
                (block, block)
            })
    }

    /// Where a token starts in its block's text, in bytes.
    fn token_at(&self, token: NodeId) -> Option<u32> {
        if let Some(row) = ann::ann_row(token) {
            return self.ann.get(row as usize).map(|r| r.at);
        }
        match tier::virt(token)? {
            tier::Virt::Token { block, k } => self.tier(block).toks.get(k as usize).map(|t| t.at),
            _ => None,
        }
    }

    /// What points at a node, apart from the callouts' edges that
    /// reach it ([`TextModel::callout_backlinks`]).
    fn own_backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        // A token is reached by the spans that cover it
        // (`//token<-token`, the reverse of `//quotation->token`:
        // a span's edge had no way back, lang's finding of
        // 2026-11-27; "`<-label` always there").
        // And by the spans that begin or end at it (`<-start`,
        // `<-end`): a token, or the block where the reading holds no
        // tokens.
        let back = self.span_backlinks();
        let covering = || {
            back.ends
                .get(&node)
                .into_iter()
                .flatten()
                .map(|&(end, span)| (end.to_string(), span))
                .chain(
                    back.covering
                        .get(&node)
                        .into_iter()
                        .flatten()
                        .map(|&span| ("token".to_string(), span)),
                )
        };
        if let Some(row) = ann::ann_row(node) {
            let mut out = self.a_backlinks(row);
            out.extend(covering());
            return out;
        }
        if tier::virt(node).is_some() {
            return covering().collect();
        }
        let n = &self.nodes[node.0 as usize];
        let mut out: Vec<(String, NodeId)> = covering().collect();
        out.extend(
            n.ref_cites
                .iter()
                .filter(|&&c| !self.is_dropped(c))
                .map(|&c| {
                    let label = if self.nodes[c.0 as usize].kind == Kind::Cit {
                        "cit"
                    } else {
                        "ref"
                    };
                    (label.to_string(), c)
                }),
        );
        let mention_label = if n.kind == Kind::Place {
            "place"
        } else {
            "character"
        };
        out.extend(n.mentions.iter().map(|&m| (mention_label.to_string(), m)));
        out
    }
}

impl TextModel {
    /// Where the nodes of a table's cells stand in its grid
    /// ([`quarb::adapter::TABLE_CELLS`]): `of`, by row and column of
    /// the grid, the number of a cell in `paths` or null; `paths`,
    /// each cell's way down from the table, the place among the
    /// children at every step. A way, and no node id: this model's
    /// ids are its own, and the adapter a writer holds may be one
    /// that composes it with others and numbers its nodes anew. Its
    /// children it hands on in their order, so a way holds under
    /// every such adapter. (The grid answered the ids themselves, in
    /// a value: a writer over two mounts asked the mount table for
    /// them and lost every cell's links, and over a directory of
    /// documents it asked for a node that was not there, and the
    /// process ended. The review of 2026-12-17, text B1.)
    fn table_cells(&self, table: NodeId, source: &TableSource) -> Value {
        let laid = source.laid_out();
        // each node's place among its parent's children, the
        // children listed once
        let mut places: std::collections::HashMap<
            NodeId,
            std::collections::HashMap<NodeId, usize>,
        > = Default::default();
        let mut place_of = |model: &TextModel, node: NodeId| -> Option<(NodeId, usize)> {
            let parent = model.parent(node)?;
            let at = *places
                .entry(parent)
                .or_insert_with(|| {
                    model
                        .children(parent)
                        .into_iter()
                        .enumerate()
                        .map(|(k, c)| (c, k))
                        .collect()
                })
                .get(&node)?;
            Some((parent, at))
        };
        let mut paths: Vec<Value> = Vec::new();
        // a cell's number in `paths`, by its row and its place there
        let numbers: Vec<Vec<Option<usize>>> = source
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        let mut at = cell.node?;
                        let mut way = Vec::new();
                        while at != table {
                            let (parent, k) = place_of(self, at)?;
                            way.push(Value::Int(k as i64));
                            at = parent;
                        }
                        way.reverse();
                        paths.push(Value::list(way));
                        Some(paths.len() - 1)
                    })
                    .collect()
            })
            .collect();
        let of = laid
            .rows
            .iter()
            .map(|row| {
                Value::list(
                    row.iter()
                        .map(|place| match place {
                            Place::Cell(i, k) => numbers[*i as usize][*k as usize]
                                .map_or(Value::Null, |n| Value::Int(n as i64)),
                            _ => Value::Null,
                        })
                        .collect(),
                )
            })
            .collect();
        Value::record(vec![
            ("of".to_string(), Value::list(of)),
            ("paths".to_string(), Value::list(paths)),
        ])
    }
}

impl ArborAdapter for TextModel {
    /// The shelf knows how many documents, sections and tokens a
    /// step reaches; nothing is read again.
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        quarb::adapter::arena_estimate(self, scope, plan, quarb::Latency::Memory, None)
    }

    fn root(&self) -> NodeId {
        self.root
    }

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    /// The notes: a footnote's and an endnote's body stands outside
    /// the tree, joined to it by its callouts' edges (one that
    /// nothing connects to the text is dropped:
    /// [`TextModel::dropped_notes`]). And the schemes, each holding
    /// its milestones, which are joined to the tree by their edges
    /// (it listed every milestone: 32103 roots for a Bible, where
    /// it lists one). And the spans, each a root of its own. In the
    /// order of their ids, which for the notes and the spans is the
    /// order of the text.
    fn non_tree_nodes(&self) -> Vec<NodeId> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                n.kind == Kind::Scheme
                    || n.outside
                    || (matches!(n.kind, Kind::Footnote | Kind::Endnote)
                        && !n.deixis
                        && n.parent.is_none()
                        && *i != self.root.0 as usize)
            })
            .map(|(i, _)| NodeId(i as u64))
            .filter(|&n| !self.is_dropped(n))
            // (a scheme whose every milestone stood in a dropped note)
            .filter(|&n| {
                self.nodes[n.0 as usize].kind != Kind::Scheme || !self.children(n).is_empty()
            })
            .collect()
    }

    /// A name only the roots outside the tree bear (a scheme's, and
    /// a note family where no node of the tree bears its name)
    /// stands below no node: a deep walk for it need not descend
    /// anywhere, and the universal search `*//stephanus` goes
    /// straight to the roots outside the tree where it walked every
    /// token first. A cost hint; the answer is the same. It answers
    /// for the model's own words alone: any other name keeps the
    /// whole walk (a model file's alias reaches these nodes under a
    /// spelling this model has never heard of), and so does a step
    /// that names only traits (`*//*<milestone>`).
    fn may_hold_below(&self, _node: NodeId, name: Option<&str>, _traits: &[&str]) -> bool {
        name.is_none_or(|sought| !self.rootless_names().contains(sought))
    }

    /// `text:span(START; END)` and `text:milestone-span`: the prose
    /// from one position up to another (the user's rulings of
    /// 2026-11-27: "text:span(start; end) is the same as
    /// *//<span>::, where one form is based on milestones, and the
    /// other on the span node"; "the end token is not included as the
    /// convention is that the milestone points to the token following
    /// the position it designates"). With no end, from a milestone up
    /// to the next of its scheme ("milestone-span takes a node outside
    /// the tree, so it can take the sibling"), to the end of the text
    /// from the last of a scheme.
    fn prose_between(
        &self,
        start: NodeId,
        start_at: Option<i64>,
        end: Option<NodeId>,
        end_at: Option<i64>,
    ) -> Option<String> {
        let from = self.position(start, start_at)?;
        let to = match end {
            Some(end) => Some(self.position(end, end_at)?),
            None => {
                if tier::virt(start).is_some()
                    || ann::ann_row(start).is_some()
                    || self.nodes[start.0 as usize].kind != Kind::Milestone
                {
                    return None;
                }
                match self.next_of_scheme(start) {
                    Some(next) => Some(self.position(next, None)?),
                    None => None,
                }
            }
        };
        self.cut(from, to)
    }

    fn walks_for_references(&self) -> bool {
        true
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if let Some(v) = tier::virt(node) {
            return self.v_children(v);
        }
        // A scheme holds its milestones, but for those of a note
        // nothing connects to the text.
        if self.nodes[node.0 as usize].kind == Kind::Scheme {
            return self.nodes[node.0 as usize]
                .children
                .iter()
                .copied()
                .filter(|&m| !self.is_dropped(m))
                .collect();
        }
        let mut c = self.nodes[node.0 as usize].children.clone();
        // (a span is no child of its block, nor of the span that
        // holds it: it stands outside the tree)
        c.retain(|child| !self.nodes[child.0 as usize].outside);
        if self.virtual_block(node.0 as usize) {
            let sentences = self.tier_sentences(node.0 as usize);
            // A heading's sentence stands before the content, and
            // so do the sentences of an item's or a note body's
            // own text before the blocks it holds, as the text
            // reads: `- alpha` over a nested list is `alpha`, then
            // the list.
            let holds_blocks = self.own_text_before_blocks(node.0 as usize);
            if self.heading_text(node.0 as usize).is_some() || holds_blocks {
                c.splice(0..0, sentences);
            } else {
                c.extend(sentences);
            }
        }
        if let Some(rows) = self.ann_of.get(&(node.0 as usize)) {
            c.extend(rows.iter().map(|&r| ann::ann_id(r)));
        }
        c
    }

    fn name(&self, node: NodeId) -> Option<String> {
        if let Some(v) = tier::virt(node) {
            return Self::v_name(v);
        }
        let n = &self.nodes[node.0 as usize];
        // (a scheme is named as itself)
        if matches!(n.kind, Kind::Span | Kind::Scheme) {
            return n.span_kind.clone();
        }
        // A milestone is named by its value, the name its scheme
        // reaches it by (`*//stephanus/30e`); what it is stays its
        // kind, the first of its traits.
        if n.kind == Kind::Milestone {
            return self.milestone_value(node).filter(|v| !v.is_empty());
        }
        n.kind.name().map(str::to_string)
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        if let Some(v) = tier::virt(node) {
            return self.v_parent(v);
        }
        let n = &self.nodes[node.0 as usize];
        // (a milestone stands outside the tree: the block kept on it
        // is the place it marks, and no parent of it; its scheme
        // holds it)
        if n.kind == Kind::Milestone {
            return n.holder;
        }
        // (and a span, a root of its own: its block and the span
        // around it are read from its two ends)
        if n.outside {
            return None;
        }
        n.parent
    }

    /// A node of the arena, a sentence or a token of a block's tier,
    /// an annotated token's row: what this model minted, and no
    /// other id. (The default guard asks `name`, and a virtual id is
    /// named by its bits alone: `((!N))` over any id with bit 55 set
    /// was a `sentence` or a `token` of no block.) A virtual id is
    /// one the model would mint again, bit for bit, for a sentence
    /// or a token that is there.
    fn has_node(&self, node: NodeId) -> bool {
        match tier::virt(node) {
            None => {
                (node.0 as usize) < self.nodes.len()
                    && (node == self.root
                        || self.parent(node).is_some()
                        || self.name(node).is_some())
            }
            Some(tier::Virt::Ann { row }) => {
                ann::ann_id(row) == node && (row as usize) < self.ann.len()
            }
            Some(tier::Virt::Sentence { block, k }) => {
                tier::sentence_id(block, k) == node
                    && self.virtual_block(block)
                    && (k as usize) < self.tier(block).sents.len()
            }
            Some(tier::Virt::Token { block, k }) => {
                tier::token_id(block, k) == node
                    && self.virtual_block(block)
                    && (k as usize) < self.tier(block).toks.len()
            }
        }
    }

    /// The positional index: `//token[::lower
    /// = "word"]` below any node answers from the form → tokens
    /// map, scoped to the node's subtree. Only a plain word is
    /// answered — a literal with a numeric, temporal, durational or
    /// unital reading is left to the walk, whose equality reads it.
    fn descendants_where(
        &self,
        node: NodeId,
        name: &str,
        property: &str,
        value: &Value,
    ) -> Option<Vec<(NodeId, usize)>> {
        if name != "token" || property != "lower" {
            return None;
        }
        let Value::Str(word) = value else {
            return None;
        };
        if word.is_empty() || !word.chars().all(|c| c.is_alphabetic() || "’'-".contains(c)) {
            return None;
        }
        if tier::virt(node).is_some() {
            return None;
        }
        let index = self.token_index.get_or_init(|| {
            if self.tiered {
                return self.tier_index();
            }
            let mut map: std::collections::HashMap<String, Vec<NodeId>> =
                std::collections::HashMap::new();
            for (i, r) in self.ann.iter().enumerate() {
                map.entry(self.lower(self.ann_names.get(r.form)))
                    .or_default()
                    .push(ann::ann_id(i as u32));
            }
            map
        });
        let Some(hits) = index.get(word.as_str()) else {
            return Some(Vec::new());
        };
        let mut out = Vec::new();
        for &t in hits {
            // The depth below `node`, if `t` is in its subtree.
            let mut depth = 0usize;
            let mut cur = t;
            while let Some(p) = self.any_parent(cur) {
                depth += 1;
                if p == node {
                    out.push((t, depth));
                    break;
                }
                cur = p;
            }
        }
        Some(out)
    }

    /// The kind first (spec: Traits) — the node's name word, the
    /// document's `document` — then the `<block>` family on every
    /// block node, plus `<table>` on a list that denormalizes a
    /// table.
    fn traits(&self, node: NodeId) -> Vec<String> {
        if let Some(v) = tier::virt(node) {
            let mut out = self.v_traits(v);
            self.source_traits(node, &mut out);
            return out;
        }
        let n = &self.nodes[node.0 as usize];
        // A part of a dictionary's entry (a variant, a pronunciation,
        // a citation) stays in the tree, and is of the kind its own
        // name says (the user's ruling of 2026-11-27, to lang's
        // recommendation: "Agreed with all three recommendations").
        // It wore `span`, the one exception to "every node that wears
        // span stands outside the tree".
        let kind = match (n.kind, n.span_kind.as_deref()) {
            (Kind::Span, Some(own)) if !n.outside => own,
            _ => n.kind.name().unwrap_or("document"),
        };
        let mut out = vec![kind.to_string()];
        // A milestone wears its scheme after its kind (the user's
        // word of 2026-11-27: "please make sure each *//milestone
        // carries its scheme as a trait"): `<-milestone<web>` is one
        // scheme's at a token, `*//*<milestone>` every scheme's. One
        // whose source names no scheme counts in `milestone`, and
        // wears the one word once.
        if n.kind == Kind::Milestone
            && let Some((_, scheme)) = n
                .fields
                .iter()
                .find(|(k, v)| k == "scheme" && !v.is_empty())
            && !out.contains(scheme)
        {
            out.push(scheme.clone());
        }
        // The document wears its declared classification: one
        // trait per tag and one for the category — the LDAP rule,
        // where a multi-valued classifying attribute is the node's
        // traits — each in its own namespace (`<tag:pandas>`,
        // `<category:Guides>`), so a tag can never collide with a
        // structural trait like `<table>` or `<note>`, and spelled
        // as declared, case kept.
        if n.kind == Kind::Document {
            for (ns, t) in self
                .head
                .tags
                .iter()
                .map(|t| ("tag", t))
                .chain(self.head.category.iter().map(|c| ("category", c)))
            {
                let name = HeadMeta::trait_name(t);
                if name.is_empty() {
                    continue;
                }
                let name = format!("{ns}:{name}");
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        // A callout is inline apparatus, not a block;
        // so is an index mark, and a scheme is no part of the text.
        // Stanzas and their lines are
        // sub-block structure (litogramma's own family rule) —
        // the verse block carries the trait.
        if n.kind != Kind::Document
            && !n.deixis
            && !n.derived
            && !matches!(
                n.kind,
                Kind::IndexMark
                    | Kind::Ref
                    | Kind::Cit
                    | Kind::Anchor
                    | Kind::Stanza
                    | Kind::Line
                    | Kind::Span
                    | Kind::Milestone
                    | Kind::Scheme
                    | Kind::Character
                    | Kind::Place
            )
        {
            out.push("block".to_string());
        }
        // The literary reading: a simmere's genoses are its
        // traits (`//quotation<said>`, `//annotation<persname>`).
        for g in &n.genoses {
            if !out.contains(g) {
                out.push(g.clone());
            }
        }
        // The corpus reading's sentence tier: a
        // sentence the segmentation derived, as against a
        // treebank's declared one.
        if n.derived {
            out.push("derived".to_string());
        }
        // The reference vocabulary (atrep's semantic traits):
        // `<target>` marks what bears a referable name — anchors
        // and labeled blocks, never the apparatus families (their
        // onyms pair within the family, not in this namespace).
        // A mention that resolves to nothing keeps its node and
        // wears `<undef-ref>` (below), where it wore `<dangling>`.
        // A structured entry's genus (liber, commentarius, …)
        // surfaces as its trait, the genos rule.
        if n.kind == Kind::Bib
            && let Some(g) = &n.genus
        {
            out.push(g.clone());
        }
        if n.kind == Kind::Anchor
            || (n.onym.is_some()
                && !n.deixis
                && !matches!(
                    n.kind,
                    Kind::Footnote
                        | Kind::Endnote
                        | Kind::Aside
                        | Kind::IndexMark
                        | Kind::Ref
                        | Kind::Cit
                        | Kind::Bib
                        | Kind::Span
                        | Kind::Milestone
                ))
        {
            out.push("target".to_string());
        }
        if n.kind == Kind::Cit && n.locator.is_some() {
            out.push("locator".to_string());
        }
        // The reference traits (ruling 2026-11-27, traits only: a
        // `cit` and a `ref` keep their nodes): a citation mark is a
        // `<siglum>`, and wears `<ref>` as everything does that
        // points away from the text (a `ref` node by its name).
        // One that resolves to nothing wears those traits with
        // `undef-` before each and none of the plain ones: a `cit`
        // with no entry `<undef-siglum>` and `<undef-ref>`, a `ref`
        // with no target `<undef-ref>` (it is a `ref` by its name
        // still).
        match (n.kind, n.dangling) {
            (Kind::Cit, false) => {
                out.push("siglum".to_string());
                out.push("ref".to_string());
            }
            (Kind::Cit, true) => {
                out.push(format!("{UNDEF}siglum"));
                out.push(format!("{UNDEF}ref"));
            }
            (Kind::Ref, true) => out.push(format!("{UNDEF}ref")),
            _ => {}
        }
        // …and the place a note or an aside is cited from.
        self.source_traits(node, &mut out);
        if matches!(n.kind, Kind::Footnote | Kind::Endnote | Kind::Aside) {
            // The body IS the note — `<note>` marks it, whichever
            // note family. An aside body is content, not apparatus:
            // no `<note>`. (`<deixis>` marks the place a note or an
            // aside is cited from: [`TextModel::source_traits`].)
            if !n.deixis && n.kind != Kind::Aside {
                out.push("note".to_string());
            }
        }
        if n.table {
            out.push("tabula".to_string());
        }
        if n.row {
            out.push("row".to_string());
        }
        if n.cell {
            out.push("cell".to_string());
        }
        out
    }

    /// `::lemma` (title), `::hypograph` (footer or attribution),
    /// `::taxis` (ordinal), `::text` (the flattened prose, same as
    /// the bare projection).
    /// The Greek anatomy — `::lemma`, `::grammata`, `::hypograph`,
    /// `::taxis` — plus the friendly aliases (`::title`, `::body`,
    /// `::attribution`, `::ord`), answered here because this
    /// adapter's property surface IS the vocabulary; on data
    /// adapters those spellings stay ordinary field names. The
    /// Greek is canon in docs and reflection preserves whichever
    /// spelling was written.
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if let Some(v) = tier::virt(node) {
            return self.v_property(v, name);
        }
        let n = &self.nodes[node.0 as usize];
        // A callout's edge carries its place (`$-::at`): the number
        // of characters of the block's prose before it.
        if n.deixis && name == "at" {
            // (a callout that closes its block stands after the
            // block's prose: its place is the prose's length)
            if n.closes {
                return Some(Value::Int(self.closing_place(node)));
            }
            return n.at.map(|(at, _)| Value::Int(self.chars_at(node, at)));
        }
        // …and where the callout stands in the source file
        // (`$-::offset`), in bytes.
        if n.deixis && name == "offset" {
            return self.source_offset(node);
        }
        // Where any node stands: the sections around it, and the
        // milestone in force at it.
        match name {
            "cite" => return self.cite(node),
            "milestone" => return self.milestone(node).map(Value::Str),
            "milestones" => return self.milestones(|table| self.milestone_under(table, node)),
            _ => {}
        }
        // The document node answers its declared identity: the
        // curated core of what the head says.
        if n.kind == Kind::Document {
            let h = &self.head;
            match name {
                "title" | "lemma" => return h.title.clone().map(Value::Str),
                // the document's declared language; where it
                // declares none, the node's own `lang` reads on
                "lang" if h.lang.is_some() => return h.lang.clone().map(Value::Str),
                "description" => return h.description.clone().map(Value::Str),
                "author" => return h.author.clone().map(Value::Str),
                "category" => return h.category.clone().map(Value::Str),
                "tags" => {
                    return (!h.tags.is_empty())
                        .then(|| Value::list(h.tags.iter().cloned().map(Value::Str).collect()));
                }
                "published" => return h.published.clone(),
                "modified" => return h.modified.clone(),
                // everything the document declares, as declared
                "head" => return h.record(),
                _ => {}
            }
        }
        // A structured entry answers its campi first — under the
        // canonical Latin name or any census alias (BibLaTeX's
        // field names included), case-insensitively — ahead of
        // the general vocabulary, so `::title` on a bib means
        // titulus, not the lemma alias.
        if n.kind == Kind::Bib && !n.fields.is_empty() {
            let canon = self
                .bib_aliases
                .get(&name.to_lowercase())
                .map(String::as_str)
                .unwrap_or(name);
            if let Some((_, v)) = n.fields.iter().find(|(k, _)| k == canon) {
                return Some(Value::Str(v.clone()));
            }
        }
        match name {
            // A link into the node, as far as the served form can
            // narrow it; the anchor it lands on; and the record a
            // client renders as a clickable result.
            "href" => return self.href(node).map(Value::Str),
            "anchor" => return self.nearest_onym(node).map(|(a, _)| Value::Str(a)),
            "link" => {
                let href = self.href(node)?;
                let text = match self.default_value(node) {
                    Some(Value::Str(t)) => t,
                    _ => String::new(),
                };
                return Some(Value::record(vec![
                    (
                        "title".to_string(),
                        self.document_title().map(Value::Str).unwrap_or(Value::Null),
                    ),
                    ("href".to_string(), Value::Str(href)),
                    ("text".to_string(), Value::Str(text)),
                ]));
            }
            _ => {}
        }
        match name {
            // The corpus reading's token properties; the linguistic
            // ones answer only under a CoNLL-U annotation.
            // A treebank sentence: `::id` its sent_id, every other
            // comment under its key.
            "id" if n.kind == Kind::Sentence => n
                .fields
                .iter()
                .find(|(k, _)| k == "sent_id")
                .map(|(_, v)| Value::Str(v.clone())),
            "lemma" | "title" => n.lemma.as_deref().map(|l| Value::Str(l.to_string())),
            "onym" => n.onym.clone().map(Value::Str),
            // On an index mark the onym IS the term.
            "term" if n.kind == Kind::IndexMark => n.onym.clone().map(Value::Str),
            // A ref's word: the identifier as written. Never the
            // resolved content — that is what `-->` is for.
            "target" if matches!(n.kind, Kind::Ref | Kind::Cit) => n.target.clone().map(Value::Str),
            // A cit's pinpoint, as written: `\cite[I.1]{key}`,
            // `[@key, I.1]`.
            "locator" if n.kind == Kind::Cit => n.locator.clone().map(Value::Str),
            "grammata" | "body" => {
                let g = self.grammata(node);
                if g.is_empty() {
                    None
                } else {
                    Some(Value::Str(g))
                }
            }
            "text" => Some(Value::Str(n.prose.clone())),
            // A structured entry answers its campi (auctor,
            // titulus, annus, …) — the bibliogramma vocabulary,
            // canonicalized upstream. (The arm stood above the two
            // before it, so an entry answered null for
            // `::text`, `::grammata` and `::body`, where "the bare
            // projection of any node is the flattened prose of its
            // subtree (`::text` answers the same)" and "`::grammata`
            // is the body" (Readings, The Vocabulary). The review of
            // 2026-12-17, text B14.)
            _ if n.kind == Kind::Bib => {
                let canon = self
                    .bib_aliases
                    .get(&name.to_lowercase())
                    .map(String::as_str)
                    .unwrap_or(name);
                n.fields
                    .iter()
                    .find(|(k, _)| k == canon)
                    .map(|(_, v)| Value::Str(v.clone()))
            }
            // (below the entry's arm, as they stood: an entry's
            // number is its `::onym`, and whether it is a taxis too
            // is the Readings' to say)
            "hypograph" | "attribution" => n.hypograph.clone().map(Value::Str),
            "taxis" | "ord" => n.taxis.map(Value::Int),
            // Every `Key=Value` of FEATS, MISC and a CoNLL-U Plus
            // column, as the annotation spells it or case-folded.
            // A cast table's own annotation on the token (its
            // `prosopon`) answers when the annotation has no such
            // key.
            // A treebank sentence's `# key = value` comments, the
            // same two spellings.
            _ if n.kind == Kind::Sentence => n
                .fields
                .iter()
                .find(|(k, _)| k == name)
                .or_else(|| n.fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)))
                .map(|(_, v)| Value::Str(v.clone())),
            // The literary reading: a span's, a speech's, a
            // paragraph's unseen metadata under the sim name of the
            // monosim that carried it (`::prosopon`), a list where
            // it repeats (`eidos`); a milestone's scheme and value.
            // (A list's own kind — the dictionary vocabulary's
            // abbreviations list — answers the same way.)
            _ if matches!(
                n.kind,
                Kind::Span
                    | Kind::DialogueLine
                    | Kind::Speech
                    | Kind::Paragraph
                    | Kind::Milestone
                    | Kind::Character
                    | Kind::Place
                    | Kind::UnorderedList
                    | Kind::OrderedList
            ) && !n.fields.is_empty() =>
            {
                field_values(&n.fields, name)
            }
            _ => None,
        }
    }

    /// The names of the properties a node answers: what its record
    /// lists (`| %`, a node as a record's item), `tree(props)` and
    /// the any-property match (the user's word of 2026-11-26:
    /// "properties like ::lemma should be included in %"). The level
    /// listed nothing of its own, so the adapters' default answered
    /// for it, a node's children by their names: `//dialogue[1] | %`
    /// was `%(sentence = null)` where `::lemma` on the node is the
    /// speaker.
    ///
    /// A node lists its OWN fields, each where the node answers it:
    /// the anatomy under its canonical names ([`OWN_PROPERTIES`];
    /// `title`, `attribution` and `ord` are spellings of three of
    /// them, not fields beside them), what its kind adds, a document
    /// node's declared identity, then every field the document or
    /// the reading filed on the node, under its key. Not listed: the
    /// node's text (`text`, `grammata`: that is `::`), what is read
    /// from where the node stands (`cite`, `href`, `anchor`, `link`,
    /// the document's `head`), and the adapter's facts that also
    /// answer at `::` (`level`, `form`, `n`). A token of the corpus
    /// reading lists its own and not what it inherits from the spans
    /// and blocks around it.
    fn property_names(&self, node: NodeId) -> Vec<String> {
        if let Some(v) = tier::virt(node) {
            return self.v_property_names(v);
        }
        let answered = |name: &str| {
            self.property(node, name)
                .is_some_and(|v| !matches!(v, Value::Null))
        };
        // An entry answers a campus under its aliases too (`author`
        // is its `auctor`): the campus is listed once, under its
        // key, below.
        let n = &self.nodes[node.0 as usize];
        let a_campus_alias = |name: &str| {
            n.kind == Kind::Bib
                && self.bib_aliases.get(name).is_some_and(|canon| {
                    canon != name && n.fields.iter().any(|(key, _)| key == canon)
                })
        };
        let mut names: Vec<String> = OWN_PROPERTIES
            .iter()
            .filter(|name| !a_campus_alias(name) && answered(name))
            .map(|name| name.to_string())
            .collect();
        for (key, _) in &n.fields {
            if !names.contains(key) && answered(key) {
                names.push(key.clone());
            }
        }
        if n.deixis && n.at.is_some() {
            names.push("at".to_string());
        }
        names
    }

    /// The default projection is the flattened prose of the
    /// subtree — lemma first, hypograph last.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        if let Some(v) = tier::virt(node) {
            return self.v_default_value(v);
        }
        let n = &self.nodes[node.0 as usize];
        if n.kind == Kind::IndexMark {
            // Invisible in the surrounding prose; its own
            // projection is the term it declares.
            return Some(Value::Str(n.onym.clone().unwrap_or_default()));
        }
        if n.deixis {
            // The atrep rule: a resolved reference projects as its
            // target's rendered form, degrading to the raw onym
            // when dangling.
            return Some(Value::Str(match n.note_edge {
                Some(body) => self.nodes[body.0 as usize].prose.clone(),
                None => n.onym.clone().unwrap_or_default(),
            }));
        }
        if n.kind == Kind::Ref {
            // The authored link text; LaTeX \ref has none, so the
            // atrep projection rule applies — the target's
            // rendered form (its lemma, else its prose), degrading
            // to the raw target when dangling.
            if !n.text.is_empty() {
                return Some(Value::Str(n.text.clone()));
            }
            return Some(Value::Str(match n.ref_edge {
                Some(t) => {
                    let b = &self.nodes[t.0 as usize];
                    b.lemma
                        .as_deref()
                        .map_or_else(|| b.prose.clone(), str::to_string)
                }
                None => n.target.clone().unwrap_or_default(),
            }));
        }
        if n.kind == Kind::Bib && n.prose.is_empty() && !n.fields.is_empty() {
            // A structured entry's plain form: its field values in
            // source order — the full data, no citation styling.
            return Some(Value::Str(
                n.fields
                    .iter()
                    .map(|(_, v)| v.as_str())
                    .collect::<Vec<_>>()
                    .join(". "),
            ));
        }
        if n.kind == Kind::Cit {
            // The mark's own identity: the raw key. The entry is
            // one arrow away (`//cit--> ::`); rendered citation
            // styles are presentation, not structure.
            return Some(Value::Str(n.target.clone().unwrap_or_default()));
        }
        if n.kind == Kind::Anchor {
            // Invisible in the prose; its own projection is the
            // name it bears.
            return Some(Value::Str(n.onym.clone().unwrap_or_default()));
        }
        Some(Value::Str(n.prose.clone()))
    }

    /// The edge label is the family name both ends share —
    /// `->footnote` / `->endnote` — the node's own kind, since
    /// resolution re-kinds an open-family callout to its body.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let mut out = self.own_links(node);
        out.extend(self.callout_links(node).into_iter().map(|(l, t, _)| (l, t)));
        out.extend(self.milestone_links(node));
        out
    }

    /// A callout's edge is its own: two callouts of one note from
    /// one place are two edges, each with its `at` (`$-::at`).
    fn link_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        let mut out: Vec<(String, NodeId, Option<NodeId>)> = self
            .own_links(node)
            .into_iter()
            .map(|(l, t)| (l, t, None))
            .collect();
        out.extend(self.callout_links(node));
        out.extend(
            self.milestone_links(node)
                .into_iter()
                .map(|(l, t)| (l, t, None)),
        );
        out
    }

    fn backlink_rows(&self, node: NodeId) -> Vec<(String, NodeId, Option<NodeId>)> {
        let mut out: Vec<(String, NodeId, Option<NodeId>)> = self
            .own_backlinks(node)
            .into_iter()
            .map(|(l, s)| (l, s, None))
            .collect();
        out.extend(self.callout_backlinks(node));
        out.extend(
            self.milestone_backlinks(node)
                .into_iter()
                .map(|(l, s)| (l, s, None)),
        );
        out
    }

    /// `$-::rel` on a dependency edge: the relation — `->head`'s
    /// is the dependent's `::deprel`, `->ehead`'s the enhanced
    /// relation to that head.
    fn link_property(
        &self,
        source: NodeId,
        label: &str,
        target: NodeId,
        name: &str,
    ) -> Option<Value> {
        // A span's end carries its place in the span's block, in
        // characters (`->start | $-::at`), as a callout's edge does:
        // what says where the end stands where the reading holds no
        // token for it to lead to.
        if name == "at"
            && (label == START || label == END)
            && ann::ann_row(source).is_none()
            && tier::virt(source).is_none()
        {
            let n = &self.nodes[source.0 as usize];
            if n.outside
                && let Some((lo, hi)) = n.at
            {
                let byte = if label == START { lo } else { hi };
                return Some(Value::Int(self.chars_at(source, byte)));
            }
        }
        if name != "rel" {
            return None;
        }
        if let Some(row) = ann::ann_row(source) {
            return self.a_link_property(row, label, target);
        }
        None
    }

    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        let mut out = self.own_backlinks(node);
        out.extend(
            self.callout_backlinks(node)
                .into_iter()
                .map(|(l, s, _)| (l, s)),
        );
        out.extend(self.milestone_backlinks(node));
        out
    }

    /// `//ref-->`: land on the bearer — the block if a block
    /// bears the name, the point anchor if a point does. The
    /// text-level hints choose the reading: `-->block` normalizes
    /// a point landing to its enclosing block, `-->point` selects
    /// point targets only; bare is the exact landing.
    fn resolve(&self, node: NodeId, property: &str, hint: Option<&str>) -> Option<NodeId> {
        if tier::virt(node).is_some() {
            return None;
        }
        let n = &self.nodes[node.0 as usize];
        if n.kind == Kind::Span && n.span_kind.as_deref() == Some("label") {
            return (property == "abbreviation"
                && matches!(hint, None | Some("*") | Some("block")))
            .then(|| self.abbreviation(&n.text))
            .flatten();
        }
        if !matches!(n.kind, Kind::Ref | Kind::Cit) || property != "target" {
            return None;
        }
        let landed = n.ref_edge?;
        let is_point = self.nodes[landed.0 as usize].kind == Kind::Anchor;
        match hint {
            None | Some("*") => Some(landed),
            Some("point") => is_point.then_some(landed),
            Some("block") => {
                if !is_point {
                    return Some(landed);
                }
                // The anchor's enclosing block.
                let mut at = self.nodes[landed.0 as usize].parent;
                while let Some(b) = at {
                    let bn = &self.nodes[b.0 as usize];
                    if bn.kind != Kind::Document
                        && !matches!(bn.kind, Kind::Ref | Kind::Anchor | Kind::IndexMark)
                    {
                        return Some(b);
                    }
                    at = bn.parent;
                }
                None
            }
            Some(_) => None,
        }
    }

    /// The bare arrow's property: a ref resolves its target.
    fn ref_property(&self, node: NodeId) -> Option<String> {
        if tier::virt(node).is_some() {
            return None;
        }
        let n = &self.nodes[node.0 as usize];
        if n.kind == Kind::Span && n.span_kind.as_deref() == Some("label") {
            return Some("abbreviation".to_string());
        }
        matches!(n.kind, Kind::Ref | Kind::Cit).then(|| "target".to_string())
    }

    /// A ref the producer declared external: the absolute URL,
    /// relative targets joined against the document's own URL —
    /// the same acquisition rung the html DOM reading speaks.
    fn external_ref(
        &self,
        node: NodeId,
        property: &str,
        hint: Option<&str>,
    ) -> Option<quarb::ExternalRef> {
        if !matches!(hint, None | Some("*")) || tier::virt(node).is_some() {
            return None;
        }
        let n = &self.nodes[node.0 as usize];
        if n.kind != Kind::Ref || property != "target" || n.internal {
            return None;
        }
        let t = n.target.as_deref()?.trim();
        if t.is_empty() || t.starts_with('#') {
            return None;
        }
        let u = match url::Url::parse(t) {
            Ok(u) => u,
            Err(url::ParseError::RelativeUrlWithoutBase) => self
                .link_base
                .as_ref()
                .or(self.document_url.as_ref())?
                .join(t)
                .ok()?,
            Err(_) => return None,
        };
        if u.scheme() != "http" && u.scheme() != "https" {
            return None;
        }
        Some(quarb::ExternalRef::uri(u.as_str()))
    }

    /// A sibling document's `#fragment` lands here: the bearer of
    /// that name — a labeled block, or a point anchor.
    fn resolve_fragment(&self, _node: NodeId, fragment: &str) -> Option<NodeId> {
        self.onyms.get(fragment).copied()
    }

    /// A name of the level's own vocabulary is never evidence of a
    /// slip (ruling 2026-11-25): the vocabulary is closed, no
    /// document can extend it, and a node without one of its names
    /// is data (`//*<cell>[::lemma]` over cells that have no lemma,
    /// `::year` on a reference entry that gives none). On an entry
    /// the vocabulary is its campi and their aliases as well. Any
    /// other name (a treebank's comments, a token's features, a
    /// span's sims are the document's own keys) is judged by the
    /// run.
    fn judged_by_the_run(&self, node: NodeId, name: &str) -> bool {
        if VOCABULARY.contains(&name) {
            return false;
        }
        let entry = tier::virt(node).is_none()
            && self
                .nodes
                .get(node.0 as usize)
                .is_some_and(|n| n.kind == Kind::Bib);
        !(entry && self.names_a_campus(name))
    }

    /// Ruling #29: the text level's surface is the vocabulary
    /// itself — no document can introduce a property name — so
    /// its two annotations answer at `::` as well.
    fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {
        &["level", "lang", "form", "n"]
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones
    /// a node answers).
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &["level", "lang", "n", "at", "offset"]
    }

    /// `:::level` on sections (the source heading level) and
    /// `:::lang` on verbatim blocks (the declared language).
    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        if let Some(v) = tier::virt(node) {
            return self.v_metadata(v, key);
        }
        let n = &self.nodes[node.0 as usize];
        // What the document declares is the record `::head` (ruling
        // 2026-11-14); three colons are the adapter's own facts.
        match key {
            // a table's grid as its producer laid it out, for `| #`
            // and the writers: laid out now, and kept nowhere
            quarb::adapter::TABLE_GRID => n.grid.as_ref().map(|table| {
                let laid = table.laid_out();
                Value::record(vec![
                    (
                        "header".to_string(),
                        match &laid.header {
                            Some(h) => Value::list(h.iter().cloned().map(Value::Str).collect()),
                            None => Value::Null,
                        },
                    ),
                    ("index".to_string(), Value::Bool(laid.index)),
                    (
                        "rows".to_string(),
                        Value::list(
                            laid.rows
                                .iter()
                                .map(|row| {
                                    Value::list(
                                        row.iter()
                                            .map(|&place| {
                                                Value::Str(table.text(&laid, place).to_string())
                                            })
                                            .collect(),
                                    )
                                })
                                .collect(),
                        ),
                    ),
                ])
            }),
            // (and where each cell's node stands in it, for a writer:
            // a cell's links and its code are read from its node)
            quarb::adapter::TABLE_CELLS => {
                n.grid.as_ref().map(|table| self.table_cells(node, table))
            }
            "level" => n.level.map(|l| Value::Int(l as i64)),
            // A verbatim block's declared language; on the
            // literary reading, the genos after `foreign`
            // (`@/…/@.foreign.la`).
            "lang" => n
                .lang
                .clone()
                .or_else(|| {
                    let i = n.genoses.iter().position(|g| g == "foreign")?;
                    n.genoses.get(i + 1).cloned()
                })
                .map(Value::Str),
            // A span's two ends, its place in its block in characters
            // (`:::start`, `:::end`: where its prose begins and where
            // it stops, as a token's `:::at` and `:::end` are counted).
            "start" if n.outside => n.at.map(|(lo, _)| Value::Int(self.chars_at(node, lo))),
            "end" if n.outside => n.at.map(|(_, hi)| Value::Int(self.chars_at(node, hi))),
            // (in characters, as a token's: [`TextModel::chars_at`])
            "at" if n.at.is_some() => n.at.map(|(lo, _)| Value::Int(self.chars_at(node, lo))),
            // Where the node starts in the source file, in bytes:
            // the adapter's own fact, null where its producer does
            // not know (the user's words of 2026-11-27: "if this is
            // an adapter-provided thing, then it's :::offset").
            "offset" => self.source_offset(node),
            // The corpus reading: a token's position and sentence.
            // A sentence node's document-wide ordinal, under both
            // spellings, so `/paragraph[7]/sentence[3]:::n` and a
            // token's `:::sentence` agree.
            "n" | "sentence" if n.kind == Kind::Sentence => n.taxis.map(Value::Int),
            // A stored sentence's coordinates: its first row's
            // offset and its last row's end in the block's text (a
            // treebank's own sentence is the block: 0 and its length).
            "at" | "end" if n.kind == Kind::Sentence => {
                let rows = self.ann_of.get(&(node.0 as usize))?;
                let (first, last) = (*rows.first()?, *rows.last()?);
                let block = self.ann[first as usize].block as usize;
                if block == node.0 as usize {
                    return Some(Value::Int(if key == "at" {
                        0
                    } else {
                        n.prose.chars().count() as i64
                    }));
                }
                Some(Value::Int(if key == "at" {
                    self.chars_to(block, self.ann[first as usize].at)
                } else {
                    let r = &self.ann[last as usize];
                    self.chars_to(block, r.at) + self.ann_names.get(r.form).chars().count() as i64
                }))
            }
            // `:::resolved` on an internal ref and a citation mark:
            // the broken-cross-reference linter's fact. External
            // refs resolve at query time, so the fact is not theirs
            // to answer. (A callout is no node, and its place
            // answers none: the `undef-` traits say it.)
            "resolved" if n.kind == Kind::Cit || (n.kind == Kind::Ref && n.internal) => {
                Some(Value::Bool(n.ref_edge.is_some()))
            }
            // The declared spelling was a margin form (a Tufte
            // sidenote): family footnote, placement preserved.
            "form" if n.margin => Some(Value::Str("margin".to_string())),
            // The entry's genus, also queryable as an annotation.
            "genus" if n.kind == Kind::Bib => n.genus.clone().map(Value::Str),
            _ => None,
        }
    }
}
