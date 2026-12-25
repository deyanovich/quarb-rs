//! The koine renderer: serialize a subtree that speaks the
//! text-level vocabulary (`section`, `paragraph`, `blockquote`,
//! lists, `verbatim`, with `::lemma`/`::taxis`/`::hypograph` as
//! universal affordances) into Markdown, HTML, plain text, or
//! litogramma (atrep's markup). Adapter-generic: it reads names
//! and properties through the trait, so it renders `text:`
//! mounts, atrep documents, and anything else emitting the
//! vocabulary; kinds outside it degrade to a paragraph of their
//! prose. Powers the `| markdown` / `| html` / `| atrep`
//! pipeline commands, the extension's export buttons, and the
//! notebook renderers.

use crate::graph::adapter::ArborAdapter;
use crate::{NodeId, Value};

/// The output markup of a render call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Render {
    Markdown,
    Html,
    Plain,
    /// litogramma (atrep's markup), full standard dialect — the
    /// emitted subset is the koine by construction. Section depth
    /// is normalized relative to the rendered root (litogramma
    /// enforces real nesting); prose lines that would open a sim
    /// are a known escaping seam, recorded in the spec.
    Atrep,
    /// CoNLL-U: the tokens of the rendered subtree as
    /// sentence blocks — the corpus reading's round trip to the
    /// treebank tools. Prose without tokens renders nothing.
    Conllu,
}

impl Render {
    /// Parse a format name (`md`/`markdown`, `html`, `txt`/`text`/
    /// `plain`, `atrep`, `conllu`).
    pub fn from_name(name: &str) -> Option<Render> {
        match name {
            "md" | "markdown" => Some(Render::Markdown),
            "html" => Some(Render::Html),
            "txt" | "text" | "plain" => Some(Render::Plain),
            "atrep" | "atd" => Some(Render::Atrep),
            "conllu" => Some(Render::Conllu),
            _ => None,
        }
    }
}

/// The CoNLL-U rendering of the tokens under `roots`, in document
/// order, one block per sentence (consecutive tokens sharing
/// `:::sentence`): `# sent_id` from a sentence node's `::id`,
/// `# text` from the tokens' `::sentence`, then the ten columns —
/// `::id` (else the position), the form, `::lemma`, `::upos`,
/// `::xpos`, `::feats`, the `->head` target's id (`0` for a root
/// that carries a relation, `_` for an unannotated token),
/// `::deprel`, `::deps`, `::misc` — with a multiword range line
/// (`:::mwt`, `::mwt`) before the first of its words.
/// Adapter-generic: any arbor speaking the corpus vocabulary.
fn render_conllu(a: &dyn ArborAdapter, roots: &[NodeId]) -> String {
    fn collect(a: &dyn ArborAdapter, node: NodeId, out: &mut Vec<NodeId>, depth: usize) {
        if a.name(node).as_deref() == Some("token") {
            out.push(node);
            return;
        }
        if depth > MAX_DEPTH {
            return;
        }
        for c in a.children(node) {
            collect(a, c, out, depth + 1);
        }
    }
    let mut tokens = Vec::new();
    for &r in roots {
        collect(a, r, &mut tokens, 0);
    }
    let col = |t: NodeId, name: &str| str_prop(a, t, name).unwrap_or_else(|| "_".to_string());
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        let s = int_meta(a, tokens[i], "sentence");
        let mut j = i;
        while j < tokens.len() && int_meta(a, tokens[j], "sentence") == s {
            j += 1;
        }
        let group = &tokens[i..j];
        i = j;
        if !out.is_empty() {
            out.push('\n');
        }
        if let Some(p) = a.parent(group[0])
            && a.name(p).as_deref() == Some("sentence")
            && let Some(id) = str_prop(a, p, "id")
        {
            out.push_str(&format!("# sent_id = {id}\n"));
        }
        if let Some(text) = str_prop(a, group[0], "sentence") {
            out.push_str(&format!("# text = {text}\n"));
        }
        // A token's id: the annotation's, else its position among
        // the sentence's tokens.
        let id_of = |t: NodeId| -> String {
            str_prop(a, t, "id").unwrap_or_else(|| {
                let pos = group.iter().position(|&g| g == t).unwrap_or(0) + 1;
                pos.to_string()
            })
        };
        let mut last_range: Option<String> = None;
        for &t in group {
            match a.metadata(t, "mwt") {
                Some(Value::Str(rid)) => {
                    if last_range.as_deref() != Some(rid.as_str()) {
                        let form = str_prop(a, t, "mwt").unwrap_or_default();
                        out.push_str(&format!("{rid}\t{form}\t_\t_\t_\t_\t_\t_\t_\t_\n"));
                        last_range = Some(rid);
                    }
                }
                _ => last_range = None,
            }
            let form = prose(a, t);
            let deprel = col(t, "deprel");
            let head = a
                .links(t)
                .into_iter()
                .find(|(label, _)| label == "head")
                .map(|(_, h)| id_of(h))
                .unwrap_or_else(|| {
                    if deprel == "_" {
                        "_".to_string()
                    } else {
                        "0".to_string()
                    }
                });
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                id_of(t),
                form,
                col(t, "lemma"),
                col(t, "upos"),
                col(t, "xpos"),
                col(t, "feats"),
                head,
                deprel,
                col(t, "deps"),
                col(t, "misc"),
            ));
        }
    }
    out
}

/// Nesting deeper than this renders as flattened prose rather than
/// recursing further — a guard against pathological container
/// depth, mirroring the producers' iterative walkers.
const MAX_DEPTH: usize = 128;

/// Render value results: one line each for plain text,
/// blank-line-separated paragraphs for Markdown, escaped `<p>`
/// lines for HTML.
pub fn render_values(values: &[Value], kind: Render) -> String {
    // A table value is drawn as a table of a document is, by the
    // same writer (the user's ruling of 2026-12-08, AS168): the pipe
    // table under Markdown, the `<table>` under HTML, so that the
    // Markdown reading reads back the table `| markdown` wrote. It
    // was written in its Quarb form, as a record and a list of
    // records still are.
    let lines: Vec<String> = values
        .iter()
        .map(|v| match (v, kind) {
            (Value::Table(t), Render::Markdown) => {
                pipe_table(&value_grid(t), &|_, _, c| escape_markdown(c, false))
            }
            (Value::Table(t), Render::Html) => {
                html_table(&value_grid(t), None, &|_, _, c| escape_html(c))
            }
            _ => v.to_string(),
        })
        .collect();
    let mut out = match kind {
        Render::Plain | Render::Conllu => lines.join("\n"),
        Render::Markdown => lines.join("\n\n"),
        Render::Atrep => {
            let body = lines.join("\n\n");
            if body.is_empty() {
                body
            } else {
                format!("@@@!litogramma\n\n{body}")
            }
        }
        Render::Html => values
            .iter()
            .zip(&lines)
            .map(|(v, l)| match v {
                Value::Table(_) => l.clone(),
                _ => format!("<p>{}</p>", escape_html(l)),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Render each node's subtree in order, blank-line separated.
pub fn render_nodes(a: &dyn ArborAdapter, nodes: &[NodeId], kind: Render) -> String {
    if kind == Render::Conllu {
        return render_conllu(a, nodes);
    }
    let mut blocks: Vec<String> = Vec::new();
    for &n in nodes {
        let s = render_node(a, n, kind);
        if !s.is_empty() {
            blocks.push(s);
        }
    }
    let mut out = blocks.join("\n\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Render one subtree. For litogramma the document opens with
/// its dialektos declaration, so every rendered subtree is a
/// valid `.atd` from byte one.
pub fn render_node(a: &dyn ArborAdapter, node: NodeId, kind: Render) -> String {
    if kind == Render::Conllu {
        return render_conllu(a, &[node]);
    }
    let mut ctx = Ctx {
        a,
        kind,
        atrep_depth: 0,
    };
    let blocks = ctx.blocks(node, 1, 0);
    let body = blocks.join("\n\n");
    match kind {
        Render::Atrep if !body.is_empty() => {
            format!("@@@!litogramma\n\n{body}")
        }
        _ => body,
    }
}

struct Ctx<'a> {
    a: &'a dyn ArborAdapter,
    kind: Render,
    /// Section nesting within this render — litogramma's marker
    /// count (`@#`, `@##`, …), relative to the rendered root.
    atrep_depth: usize,
}

fn str_prop(a: &dyn ArborAdapter, node: NodeId, name: &str) -> Option<String> {
    match a.property(node, name) {
        Some(Value::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

fn int_meta(a: &dyn ArborAdapter, node: NodeId, key: &str) -> Option<i64> {
    match a.metadata(node, key)? {
        Value::Int(i) => Some(i),
        _ => None,
    }
}

fn prose(a: &dyn ArborAdapter, node: NodeId) -> String {
    match a.default_value(node) {
        Some(Value::Str(s)) => s,
        // bytes are no prose: an image of a directory writes nothing
        Some(Value::Bytes(_)) => String::new(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

/// The node's *own* inline text: its prose projection minus the
/// lemma prefix and the children/hypograph suffix. Exact by
/// construction — the projection is those parts joined with
/// newlines. An *item's* lemma is inline (`lemma: text` — a table
/// cell, a definition) and stays in the emitted text; only the
/// block-shaped lemma of a section or list is stripped here.
fn own_text(a: &dyn ArborAdapter, node: NodeId) -> String {
    let full = prose(a, node);
    let mut s = full.as_str();
    let inline_lemma = matches!(
        a.name(node).as_deref(),
        Some("unordered-item") | Some("ordered-item")
    );
    if !inline_lemma
        && let Some(lemma) = str_prop(a, node, "lemma")
        && let Some(rest) = s.strip_prefix(lemma.as_str())
    {
        s = rest.strip_prefix('\n').unwrap_or(rest);
    }
    // (a reference is a mention inside the node's own text, and no
    // part of what follows it)
    let mut tail: Vec<String> = a
        .children(node)
        .into_iter()
        // (nor is an anchor, a place inside it)
        .filter(|&c| !matches!(a.name(c).as_deref(), Some("ref" | "anchor")))
        .map(|c| prose(a, c))
        .filter(|p| !p.is_empty())
        .collect();
    if let Some(h) = str_prop(a, node, "hypograph") {
        tail.push(h);
    }
    let tail = tail.join("\n");
    if !tail.is_empty()
        && let Some(rest) = s.strip_suffix(tail.as_str())
    {
        s = rest.strip_suffix('\n').unwrap_or(rest);
    }
    s.trim_end().to_string()
}

/// A table as its writer needs it: the header, where the table has
/// one, and the rows, every cell the text as written; and for a
/// table of a document the node each cell is, where it is one, from
/// which the writer reads the cell's links and its code. A table
/// value has no nodes.
struct Grid {
    header: Option<Vec<String>>,
    rows: Vec<Vec<String>>,
    nodes: Vec<Vec<Option<NodeId>>>,
}

/// Where a cell stands in its table, for the function that writes
/// it: a body row by its number from zero, or the header row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GridRow {
    Header,
    Body(usize),
}

impl Grid {
    fn width(&self) -> usize {
        self.rows
            .iter()
            .map(Vec::len)
            .chain(self.header.iter().map(Vec::len))
            .max()
            .unwrap_or(0)
    }
}

/// A table value as its writer needs it (spec: The node
/// serializers; the user's ruling of 2026-12-08, AS168): the header
/// where the table has one, the index column first as a column like
/// the others, and each cell as `csv` writes it before any quoting,
/// a null an empty cell.
fn value_grid(t: &crate::Table) -> Grid {
    Grid {
        nodes: Vec::new(),
        header: t.header.clone(),
        rows: t
            .rows()
            .map(|r| {
                r.iter()
                    .map(|v| match v {
                        Value::Null => String::new(),
                        Value::Str(s) => s,
                        other => other.display_form(),
                    })
                    .collect()
            })
            .collect(),
    }
}

/// A table as Markdown's pipe table: the header row, the delimiter
/// row and a row per row, a `|` of a cell written `\|`. A table
/// without headers gets an empty header row, which a pipe table
/// cannot do without; a table without rows is the header and the
/// delimiter row. No alignment is written. `cell` writes one cell's
/// text in the markup, its place and its text in hand: the plain
/// escape for a table value, the prose writer for a document's
/// cell, with its links and its code.
fn pipe_table(grid: &Grid, cell: &dyn Fn(GridRow, usize, &str) -> String) -> String {
    let width = grid.width();
    let line = |row: GridRow, cells: &[String]| -> String {
        let mut texts = cells.to_vec();
        texts.resize(width, String::new());
        let cells: Vec<String> = texts
            .iter()
            .enumerate()
            .map(|(j, c)| cell(row, j, c).replace('|', "\\|"))
            .collect();
        format!("| {} |", cells.join(" | "))
    };
    let mut lines = vec![
        line(GridRow::Header, grid.header.as_deref().unwrap_or(&[])),
        format!("|{}", "---|".repeat(width)),
    ];
    lines.extend(
        grid.rows
            .iter()
            .enumerate()
            .map(|(i, r)| line(GridRow::Body(i), r)),
    );
    lines.join("\n")
}

/// A table as HTML: `<table>` with its `<caption>` where it has one,
/// a `<thead>` where there are headers, and the rows in `<tbody>`,
/// which is empty for a table without rows. `cell` writes one
/// cell's text, as for [`pipe_table`].
fn html_table(
    grid: &Grid,
    caption: Option<&str>,
    cell: &dyn Fn(GridRow, usize, &str) -> String,
) -> String {
    let width = grid.width();
    let tr = |row: GridRow, cells: &[String], tag: &str| -> String {
        let mut texts = cells.to_vec();
        texts.resize(width, String::new());
        let cells: String = texts
            .iter()
            .enumerate()
            .map(|(j, c)| format!("<{tag}>{}</{tag}>", cell(row, j, c)))
            .collect();
        format!("<tr>{cells}</tr>\n")
    };
    let mut out = String::from("<table>\n");
    if let Some(c) = caption {
        out.push_str(&format!("<caption>{}</caption>\n", escape_html(c)));
    }
    if let Some(header) = &grid.header {
        out.push_str("<thead>\n");
        out.push_str(&tr(GridRow::Header, header, "th"));
        out.push_str("</thead>\n");
    }
    out.push_str("<tbody>\n");
    for (i, row) in grid.rows.iter().enumerate() {
        out.push_str(&tr(GridRow::Body(i), row, "td"));
    }
    out.push_str("</tbody>\n</table>");
    out
}

/// The table a `<tabula>` node of the text-level vocabulary holds:
/// its rows are the children that wear `<row>`, a row's cells the
/// nodes below it that wear `<cell>`. Where the cells carry their
/// column as `::lemma`, the columns are the lemmas in order of first
/// appearance and a row's missing lemma is an empty cell, which is
/// how `| #` reads the same node (the reading keeps no node for an
/// empty cell). Where no cell carries one the table has no header
/// and is written by position. A line break inside a cell is a
/// space. `None` for a node that is no table, or one without rows.
fn table_grid(a: &dyn ArborAdapter, node: NodeId) -> Option<Grid> {
    if !a.has_trait(node, "tabula") {
        return None;
    }
    // A text reading's table answers its grid as its producer laid
    // it out, and that is the table to write: the one `| #` reads,
    // a spanning cell repeated across its span.
    if let Some(Value::Record(grid)) = a.metadata(node, crate::adapter::TABLE_GRID) {
        let texts = |v: &Value| -> Vec<String> {
            match v {
                Value::List(items) => items.iter().map(|c| c.to_string()).collect(),
                _ => Vec::new(),
            }
        };
        let rows: Vec<Vec<String>> = match grid.get("rows") {
            Some(Value::List(rows)) => rows.iter().map(texts).collect(),
            _ => Vec::new(),
        };
        if rows.is_empty() {
            return None;
        }
        // each cell's node, where the reading says which it is
        let nodes = grid_nodes(a, node);
        return Some(Grid {
            header: match grid.get("header") {
                Some(h @ Value::List(_)) => Some(texts(h)),
                _ => None,
            },
            rows,
            nodes,
        });
    }
    let cell = |c: NodeId| -> (Option<String>, String, NodeId) {
        let lemma = str_prop(a, c, "lemma");
        let mut text = a
            .property(c, "body")
            .or_else(|| a.default_value(c))
            .map(|v| v.to_string())
            .unwrap_or_default();
        if let Some(l) = &lemma {
            if let Some(rest) = text.strip_prefix(&format!("{l}: ")) {
                text = rest.to_string();
            } else if text == *l || text == format!("{l}:") {
                text.clear();
            }
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (lemma, text, c)
    };
    let rows: Vec<Vec<(Option<String>, String, NodeId)>> = a
        .children(node)
        .into_iter()
        .filter(|&r| a.has_trait(r, "row"))
        .map(|r| {
            crate::graph::tabula::cells_of(a, r)
                .into_iter()
                .map(cell)
                .collect()
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let keyed =
        rows.iter().flatten().all(|(l, ..)| l.is_some()) && rows.iter().any(|r| !r.is_empty());
    if !keyed {
        return Some(Grid {
            header: None,
            nodes: rows
                .iter()
                .map(|r| r.iter().map(|(_, _, c)| Some(*c)).collect())
                .collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(|(_, t, _)| t).collect())
                .collect(),
        });
    }
    let mut header: Vec<String> = Vec::new();
    for (l, ..) in rows.iter().flatten() {
        let l = l.as_deref().unwrap_or_default();
        if !header.iter().any(|h| h == l) {
            header.push(l.to_string());
        }
    }
    let (rows, nodes): (Vec<Vec<String>>, Vec<Vec<Option<NodeId>>>) = rows
        .into_iter()
        .map(|r| {
            let mut out = vec![String::new(); header.len()];
            let mut of = vec![None; header.len()];
            for (l, text, c) in r {
                let l = l.unwrap_or_default();
                if let Some(j) = header.iter().position(|h| *h == l) {
                    out[j] = text;
                    of[j] = Some(c);
                }
            }
            (out, of)
        })
        .unzip();
    Some(Grid {
        header: Some(header),
        rows,
        nodes,
    })
}

/// The node of each cell of a text reading's table, by row and
/// column of its grid ([`TABLE_CELLS`](crate::adapter::TABLE_CELLS)):
/// the reading answers each cell's way down from the table, and the
/// way is walked here through the children `a` lists, so the nodes
/// are `a`'s own whatever stands between it and the reading (a
/// mount table, a directory of documents). A way that leads to no
/// cell is no node, and the cell is written as its words.
fn grid_nodes(a: &dyn ArborAdapter, table: NodeId) -> Vec<Vec<Option<NodeId>>> {
    let Some(Value::Record(cells)) = a.metadata(table, crate::adapter::TABLE_CELLS) else {
        return Vec::new();
    };
    // (a node's children are asked once)
    let mut children: std::collections::HashMap<NodeId, Vec<NodeId>> = Default::default();
    let reached: Vec<Option<NodeId>> = match cells.get("paths") {
        Some(Value::List(paths)) => paths
            .iter()
            .map(|way| {
                let Value::List(steps) = way else {
                    return None;
                };
                let mut at = table;
                for step in steps.iter() {
                    let Value::Int(k) = step else {
                        return None;
                    };
                    at = *children
                        .entry(at)
                        .or_insert_with(|| a.children(at))
                        .get(usize::try_from(*k).ok()?)?;
                }
                a.has_trait(at, "cell").then_some(at)
            })
            .collect(),
        _ => Vec::new(),
    };
    match cells.get("of") {
        Some(Value::List(rows)) => rows
            .iter()
            .map(|row| match row {
                Value::List(row) => row
                    .iter()
                    .map(|cell| match cell {
                        Value::Int(n) => usize::try_from(*n)
                            .ok()
                            .and_then(|n| reached.get(n).copied().flatten()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A reference of a flow block that points somewhere: its words,
/// its target as written, and its place, the number of characters
/// of the block's prose that stand before its words (`:::at`),
/// where the reading knows it.
#[derive(Clone)]
struct Link {
    text: String,
    target: String,
    at: Option<usize>,
}

fn links(a: &dyn ArborAdapter, node: NodeId) -> Vec<Link> {
    a.children(node)
        .into_iter()
        .filter(|&c| a.name(c).as_deref() == Some("ref"))
        .filter_map(|c| {
            let target = str_prop(a, c, "target")?;
            let text = prose(a, c);
            (!text.is_empty()).then(|| Link {
                text,
                target,
                at: match a.metadata(c, "at") {
                    Some(Value::Int(n)) if n >= 0 => Some(n as usize),
                    _ => None,
                },
            })
        })
        .collect()
}

/// The inline code of a block: where each `code` span begins and
/// ends in the block's prose, in characters (`:::start`, `:::end`),
/// in the order of the text. A span stands outside the tree and is
/// joined to its block by its two ends, so the block's are found by
/// what leads to it as a `start`: to the block itself, and under a
/// reading that holds tokens to the token the span begins at (spec:
/// the Readings, The Vocabulary, "Inline code is kept as a span").
fn code_spans(a: &dyn ArborAdapter, block: NodeId) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut take = |at: NodeId| {
        for (label, span) in a.backlinks(at) {
            if label == "start"
                && a.name(span).as_deref() == Some("code")
                && let (Some(from), Some(to)) =
                    (int_meta(a, span, "start"), int_meta(a, span, "end"))
                && from >= 0
                && to > from
            {
                spans.push((from as usize, to as usize));
            }
        }
    };
    take(block);
    for child in a.children(block) {
        match a.name(child).as_deref() {
            Some("token") => take(child),
            Some("sentence") => {
                take(child);
                for token in a.children(child) {
                    if a.name(token).as_deref() == Some("token") {
                        take(token);
                    }
                }
            }
            _ => {}
        }
    }
    spans.sort_unstable();
    spans.dedup();
    spans
}

/// A stretch of code as Markdown writes it: between backticks, more
/// of them than the longest run the code holds, with a space inside
/// each end where the code begins or ends with a backtick (and,
/// since a writer's space is taken off again on reading, where it
/// begins and ends with a space of its own). Nothing inside is
/// escaped: a code span is read as it stands.
fn markdown_code(code: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for c in code.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = code.starts_with('`')
        || code.ends_with('`')
        || (code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty());
    match pad {
        true => format!("{fence} {code} {fence}"),
        false => format!("{fence}{code}{fence}"),
    }
}

/// Where each link's words stand in `text`, as byte ranges in the
/// order of the text: at the link's place where the reading gave
/// one and the words stand there, else at the first place the words
/// stand after the link before it (the user's ruling of
/// 2026-12-03). `lead` is the characters of the block's prose that
/// stand before `text` (an item's lemma). A link whose words are
/// not found is left out, and its words stay plain.
fn link_places<'l>(text: &str, lead: usize, links: &'l [Link]) -> Vec<(usize, usize, &'l Link)> {
    // the byte each character starts at, and the end
    let starts: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut placed: Vec<(usize, usize, &Link)> = Vec::new();
    let mut cursor = 0usize;
    for link in links {
        let said = link
            .at
            .and_then(|at| at.checked_sub(lead))
            .and_then(|c| starts.get(c).copied())
            .filter(|&b| b >= cursor && text[b..].starts_with(link.text.as_str()));
        let found = said.or_else(|| text[cursor..].find(link.text.as_str()).map(|b| cursor + b));
        if let Some(b) = found {
            let end = b + link.text.len();
            placed.push((b, end, link));
            cursor = end;
        }
    }
    placed
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A block's running text as Markdown writes it: a backslash before
/// each of Markdown's own marks, so that the text read back is the
/// text that was written (spec, The node serializers: a writer
/// writes "what the node's adapter models and nothing it does not").
/// Until 0.77 the text was written as it stood: a trait's name in
/// angle brackets (`<word>`) was an HTML tag to any reader and
/// dropped, `.near@[-1..1](body)` read back as a link the page never
/// had, and a pair of stars as emphasis (lang's export of the site,
/// 2026-12-04). The HTML writer always escaped.
///
/// Anywhere: `\` `` ` `` `*` `[` `]` `<`, an `_` that does not stand
/// between two letters or digits (`120_km` and `t_score` are no
/// emphasis and stay as written), an `&` that opens an entity
/// (`&lt;` written in a page stays `&lt;`), and a `~` where the text
/// holds two runs of them or more: our reader strikes through
/// between two tildes as between two pairs, and a lone one
/// (`~/notes`, `~5 km`) is text to it. Where the text opens a
/// line (`opens`, and after each line break): `#` before a space,
/// `+` and `-` before a space, `>`, the dot or the parenthesis after
/// a run of digits, and a line of `-` or `=` alone, which would head
/// or rule the line above. A code block and a link's target are not
/// running text and are not handed here.
fn escape_markdown(s: &str, opens: bool) -> String {
    escape_markdown_in(s, opens, tilde_runs(s) > 1)
}

/// The runs of `~` in a text: one alone closes nothing.
fn tilde_runs(s: &str) -> usize {
    let mut runs = 0usize;
    let mut inside = false;
    for c in s.chars() {
        if c == '~' && !inside {
            runs += 1;
        }
        inside = c == '~';
    }
    runs
}

/// [`escape_markdown`] over a stretch of a block's text, where
/// `tildes` says whether the whole text holds tildes that can pair.
fn escape_markdown_in(s: &str, opens: bool, tildes: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    let mut at_start = opens;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if at_start {
            at_start = false;
            // the line from here, for the marks that open one
            let end = chars[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |n| i + n);
            let line = &chars[i..end];
            let spaced = |n: usize| line.get(n).is_none_or(|c| c.is_whitespace());
            let ruled = !line.is_empty()
                && (line.iter().all(|&c| c == '-' || c == ' ')
                    || line.iter().all(|&c| c == '=' || c == ' '))
                && line[0] != ' ';
            let hashes = line.iter().take_while(|&&c| c == '#').count();
            let digits = line.iter().take_while(|c| c.is_ascii_digit()).count();
            if ruled
                || (hashes > 0 && hashes <= 6 && spaced(hashes))
                || (matches!(c, '+' | '-') && spaced(1))
                || c == '>'
            {
                out.push('\\');
                out.push(c);
                i += 1;
                continue;
            }
            if digits > 0
                && digits <= 9
                && matches!(line.get(digits), Some('.' | ')'))
                && spaced(digits + 1)
            {
                out.extend(&line[..digits]);
                out.push('\\');
                out.push(line[digits]);
                i += digits + 1;
                continue;
            }
        }
        match c {
            '\n' => {
                at_start = true;
                out.push(c);
            }
            '\\' | '`' | '*' | '[' | ']' | '<' => {
                out.push('\\');
                out.push(c);
            }
            '~' => {
                if tildes {
                    out.push('\\');
                }
                out.push(c);
            }
            '_' => {
                let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
                let before = i.checked_sub(1).and_then(|b| chars.get(b));
                if !(word(before) && word(chars.get(i + 1))) {
                    out.push('\\');
                }
                out.push(c);
            }
            '&' => {
                // `&name;`, `&#123;`, `&#x1F;`: an entity to a reader
                let rest = &chars[i + 1..];
                let body = rest
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == '#')
                    .count();
                if body > 0 && rest.get(body) == Some(&';') {
                    out.push('\\');
                }
                out.push(c);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// What a heading line reads beside the running text's marks, over
/// a stretch already escaped: a `#` (a closing run of them ends the
/// heading).
fn escape_heading_marks(escaped: String) -> String {
    escaped.replace('#', "\\#")
}

/// A heading that ends in a brace is written with that brace as its
/// character reference. Our reader, like others that read heading
/// attributes, takes a closing `{…}` off the end as the heading's
/// attributes, and a backslash before its brace does not stop it:
/// `### Quantified push .name(…)\{N}` read back as "Quantified push
/// .name(…)\" (lang's round trip of the site, 2026-12-04).
fn close_heading(mut written: String) -> String {
    if written.ends_with('}') {
        written.pop();
        written.push_str("&#125;");
    }
    written
}

/// The fence of a code block in Markdown: three backticks, or one
/// more than the longest run of them in the block, so that a fence
/// the block prints (a page that shows Markdown sources) does not
/// close it.
fn fence_for(text: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    "`".repeat(3.max(longest + 1))
}

/// Prefix every line of `body` with `first` (first line) and `rest`
/// (continuation lines).
fn prefix_lines(body: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    for (i, line) in body.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let pre = if i == 0 { first } else { rest };
        let composed = format!("{pre}{line}");
        out.push_str(composed.trim_end());
    }
    if body.is_empty() {
        out.push_str(first.trim_end());
    }
    out
}

impl Ctx<'_> {
    /// The text of a flow block in the output markup, its references
    /// written as links and its inline code as code where the markup
    /// has them: `[text](target)` and backticks in Markdown, an `a`
    /// and a `code` element in HTML (whose text is escaped here,
    /// links and all). Plain text and litogramma keep the words.
    /// `text` is the node's own text, wherever in its prose it
    /// starts.
    fn flow(&self, node: NodeId, text: &str) -> String {
        if !matches!(self.kind, Render::Markdown | Render::Html) {
            return text.to_string();
        }
        let links = links(self.a, node);
        let codes = code_spans(self.a, node);
        // The characters of the node's prose before its own text.
        // The own text is what the prose ENDS in, after the lemma an
        // item leads with (`lemma: text`) or a block opens with on a
        // line of its own, which is where the reading counts a span's
        // and a reference's place from. (The prose was searched for
        // the text, and the first place it occurs was taken: where
        // the whole text also stands in the lemma, a cell `x` under
        // the column `x`, prose `x: x`, the search found it at 0, the
        // span at 3 fell outside the text and the cell's code was
        // written as plain words. The review of 2026-12-17, text W8.)
        let lead = if links.is_empty() && codes.is_empty() {
            0
        } else {
            let prose = prose(self.a, node);
            match prose.strip_suffix(text) {
                Some(before) if !text.is_empty() => before.chars().count(),
                _ => prose.find(text).map_or(0, |b| prose[..b].chars().count()),
            }
        };
        self.linked(text, lead, &links, &codes, false)
    }

    /// A heading's words in the output markup, its references
    /// written as links at their places (spec, The node serializers:
    /// "Each writes a reference with its target … at the place the
    /// reference answers as `:::at`") and its inline code as code. A
    /// section's own `ref` children are its heading's, placed in the
    /// lemma, and so are the `code` spans that lead to it. Until
    /// 0.77 a heading was written as its words alone, so a hub page
    /// of linked headings came out without one link (475 references
    /// on 7 pages of the site, lang's round trip of 2026-12-04).
    fn heading(&self, node: NodeId, lemma: &str) -> String {
        let codes = match self.kind {
            Render::Markdown | Render::Html => code_spans(self.a, node),
            _ => Vec::new(),
        };
        let written = self.linked(lemma, 0, &links(self.a, node), &codes, true);
        match self.kind {
            Render::Markdown => close_heading(written),
            _ => written,
        }
    }

    /// `text` in the output markup, `links` written at their places
    /// in it and `codes` as inline code at theirs (`lead` characters
    /// of the block's prose stand before it). `heading` says the
    /// text is a heading line's, which opens no line of its own and
    /// reads a `#` as its end.
    ///
    /// A stretch of code inside a link's words is written inside the
    /// link, `[run `qua`](target)`, and so is one of the link's own
    /// extent. One that holds a link beside other words is written
    /// around the link in HTML, `<code>qua <a …>man</a> sort</code>`,
    /// and in parts in Markdown, whose code span holds no markup of
    /// its own: `` `qua` [`man`](target) `sort` ``, the white space
    /// at a cut outside the marks. One that a link's end cuts is
    /// written in parts in both. As first written (dev 4ca789bd)
    /// such a span was written as its words and the link kept
    /// (lang's finding of 2026-12-08, against the Readings'
    /// Serialization Commands: "a `code` span as inline code … at
    /// its place in its block's prose").
    ///
    /// Two spans with nothing between them are one code span in
    /// Markdown, `<code>a</code><code>b</code>` written `` `ab` ``:
    /// written each between its own backticks they read back as one
    /// span holding two backticks, so the text read back was not the
    /// text written (dev 4ca789bd; five places in the spec's and the
    /// Readings' own pages). HTML writes the two elements.
    fn linked(
        &self,
        text: &str,
        lead: usize,
        links: &[Link],
        codes: &[(usize, usize)],
        heading: bool,
    ) -> String {
        // (a stretch of the text opens a line where the text does
        // and nothing was written before it; the tildes pair across
        // the whole text, a link between them or not)
        let tildes = tilde_runs(text) > 1;
        let escape = |s: &str, opens: bool| match self.kind {
            Render::Html => escape_html(s),
            Render::Markdown if heading => {
                escape_heading_marks(escape_markdown_in(s, false, tildes))
            }
            Render::Markdown => escape_markdown_in(s, opens, tildes),
            _ => s.to_string(),
        };
        if links.is_empty() && codes.is_empty() {
            return escape(text, true);
        }
        // the byte each character starts at, and the end: a span's
        // ends are counted in characters of the block's prose
        let starts: Vec<usize> = text
            .char_indices()
            .map(|(b, _)| b)
            .chain(std::iter::once(text.len()))
            .collect();
        let coded: Vec<(usize, usize)> = match self.kind {
            Render::Markdown | Render::Html => codes
                .iter()
                .filter_map(|&(from, to)| {
                    let from = starts.get(from.checked_sub(lead)?).copied()?;
                    let to = starts.get(to.checked_sub(lead)?).copied()?;
                    (from < to).then_some((from, to))
                })
                .collect(),
            _ => Vec::new(),
        };
        // Spans that overlap are one stretch of code. In Markdown so
        // are two that touch, `<code>a</code><code>b</code>`: their
        // backticks would run together, `` `a``b` ``, which reads
        // back as one span that holds two backticks more than the
        // page did.
        let touching = self.kind != Render::Html;
        let mut codes: Vec<(usize, usize)> = Vec::with_capacity(coded.len());
        for (lo, hi) in coded {
            match codes.last_mut() {
                Some(last) if lo < last.1 || (touching && lo == last.1) => last.1 = last.1.max(hi),
                _ => codes.push((lo, hi)),
            }
        }
        let placed = link_places(text, lead, links);
        // The text in stretches, cut at every place a link or a
        // stretch of code begins or ends: each lies whole inside a
        // link or outside every one, and whole inside code or
        // outside it.
        let mut cuts: Vec<usize> = Vec::with_capacity(2 + 2 * (placed.len() + codes.len()));
        cuts.extend([0, text.len()]);
        cuts.extend(placed.iter().flat_map(|&(start, end, _)| [start, end]));
        cuts.extend(codes.iter().flat_map(|&(lo, hi)| [lo, hi]));
        cuts.sort_unstable();
        cuts.dedup();
        // (a target with a space or a parenthesis stands in angle
        // brackets, as CommonMark has it)
        let closed = |link: &Link| match link.target.contains([' ', '(', ')']) {
            true => format!("](<{}>)", link.target),
            false => format!("]({})", link.target),
        };
        #[derive(Clone, Copy, PartialEq)]
        enum Inline {
            Link(usize),
            Code(usize),
        }
        let mut out = String::new();
        // HTML: the elements open around the stretch, the outer first
        let mut open: Vec<Inline> = Vec::with_capacity(2);
        // Markdown: the link whose words are being written
        let mut within: Option<usize> = None;
        let (mut l, mut c) = (0usize, 0usize);
        for cut in cuts.windows(2) {
            let (a, b) = (cut[0], cut[1]);
            while placed.get(l).is_some_and(|&(_, end, _)| end <= a) {
                l += 1;
            }
            while codes.get(c).is_some_and(|&(_, hi)| hi <= a) {
                c += 1;
            }
            let link = placed
                .get(l)
                .is_some_and(|&(start, ..)| start <= a)
                .then_some(l);
            let code = codes.get(c).is_some_and(|&(lo, _)| lo <= a).then_some(c);
            let piece = &text[a..b];
            if self.kind == Render::Html {
                // The code stands around a link it holds beside
                // other words, and inside a link that holds it or
                // has its extent. Where a link's end cuts it, it
                // closes there and opens again on the other side.
                let around = |l: usize, c: usize| {
                    let (start, end, _) = placed[l];
                    let (lo, hi) = codes[c];
                    lo <= start && end <= hi && (lo, hi) != (start, end)
                };
                let want: Vec<Inline> = match (link, code) {
                    (Some(l), Some(c)) if around(l, c) => vec![Inline::Code(c), Inline::Link(l)],
                    (Some(l), Some(c)) => vec![Inline::Link(l), Inline::Code(c)],
                    (Some(l), None) => vec![Inline::Link(l)],
                    (None, Some(c)) => vec![Inline::Code(c)],
                    (None, None) => Vec::new(),
                };
                let kept = open.iter().zip(&want).take_while(|(x, y)| x == y).count();
                while open.len() > kept {
                    out.push_str(match open.pop() {
                        Some(Inline::Link(_)) => "</a>",
                        _ => "</code>",
                    });
                }
                for &inline in &want[kept..] {
                    match inline {
                        Inline::Link(l) => out.push_str(&format!(
                            "<a href=\"{}\">",
                            escape_html(&placed[l].2.target).replace('"', "&quot;")
                        )),
                        Inline::Code(_) => out.push_str("<code>"),
                    }
                    open.push(inline);
                }
                out.push_str(&escape_html(piece));
                continue;
            }
            if within != link {
                if let Some(before) = within {
                    out.push_str(&closed(placed[before].2));
                }
                if link.is_some() {
                    out.push('[');
                }
                within = link;
            }
            match code {
                Some(c) => {
                    // a part of a span that a link's end cuts: the
                    // white space at the cut stands outside the marks
                    let (lo, hi) = codes[c];
                    let marked = match (a > lo, b < hi) {
                        (true, true) => piece.trim(),
                        (true, false) => piece.trim_start(),
                        (false, true) => piece.trim_end(),
                        (false, false) => piece,
                    };
                    match marked.is_empty() {
                        true => out.push_str(piece),
                        false => {
                            let before = piece.len() - piece.trim_start().len();
                            let before = if a > lo { before } else { 0 };
                            out.push_str(&piece[..before]);
                            out.push_str(&markdown_code(marked));
                            out.push_str(&piece[before + marked.len()..]);
                        }
                    }
                }
                None => out.push_str(&escape(piece, link.is_none() && a == 0)),
            }
        }
        while let Some(inline) = open.pop() {
            out.push_str(match inline {
                Inline::Link(_) => "</a>",
                Inline::Code(_) => "</code>",
            });
        }
        if let Some(before) = within {
            out.push_str(&closed(placed[before].2));
        }
        out
    }

    /// The rendered block sequence of `node`'s subtree. `level` is
    /// the heading level the next derived section takes when it
    /// carries no `:::level`; `depth` guards recursion.
    fn blocks(&mut self, node: NodeId, level: usize, depth: usize) -> Vec<String> {
        if depth > MAX_DEPTH {
            let p = prose(self.a, node);
            return if p.is_empty() {
                vec![]
            } else {
                vec![self.para(&p)]
            };
        }
        let name = self.a.name(node);
        match name.as_deref() {
            None => self.child_blocks(node, level, depth),
            Some("section") => self.section(node, level, depth),
            Some("paragraph") => {
                let p = prose(self.a, node);
                if p.is_empty() {
                    vec![]
                } else {
                    let text = self.flow(node, &p);
                    vec![match self.kind {
                        Render::Html => format!("<p>{text}</p>"),
                        _ => text,
                    }]
                }
            }
            Some("blockquote") => vec![self.blockquote(node, depth)],
            // A list's lemma (a denormalized table's caption) has no
            // list-level home in the output markups: it renders as a
            // caption paragraph before the list, keeping the prose
            // identical.
            Some(list @ ("unordered-list" | "ordered-list")) => {
                // A table the reading lowered to a list of rows
                // (`<tabula>`) is written as a table where the markup
                // has one (the user's ruling of 2026-12-03). Until
                // 0.76.0 it was written as the list it became, a
                // numbered item per row holding a bullet per cell.
                if matches!(self.kind, Render::Markdown | Render::Html)
                    && let Some(grid) = table_grid(self.a, node)
                {
                    return self.table(node, &grid);
                }
                let list = self.list(node, list == "ordered-list", depth);
                self.captioned(node, list)
            }
            Some("unordered-item") | Some("ordered-item") => {
                // An item reached directly (outside its list):
                // render its content sequence.
                self.item_blocks(node, depth)
            }
            Some("verbatim") => vec![self.verbatim(node)],
            // The corpus reading's tokens are annotation, already
            // in their block's prose: nothing of their own to
            // render.
            Some("token") => vec![],
            // A reference is a mention inside its block's prose,
            // written there as a link ([`Ctx::flow`]): no block of
            // its own. (Under a list item or a blockquote it was
            // written again as a paragraph after the block, `- See`
            // and then `the frame`, and an item that ended in the
            // link lost those words.)
            Some("ref") => vec![],
            // An anchor is a place in its block's text that a
            // reference lands on: "invisible, in flow position"
            // (Readings), and nothing of it is written. (Since 0.80
            // an inline `id` in a run of bare text is an `anchor`
            // node, and it fell to the arm below, a paragraph of its
            // prose: `| markdown` and `| html` printed the id's own
            // text under a list item, `ae` after "Aeneid, by
            // Virgil". Lang's finding on the pin dev-d4aebc5a,
            // 2026-12-18.)
            Some("anchor") => vec![],
            // A table of a tree outside the vocabulary: a web page's
            // `table` element on its plain mount, the Markdown
            // adapter's table. The node carries `tabula` and `| #`
            // reads it, and the writers write "the table that `| #`
            // reads of the node, its header, its spans repeated and
            // its rows" (spec, The node serializers). It fell to the
            // arm below, a paragraph of its prose, the cells run
            // together: `TitleYearGenre`. Lang's finding of
            // 2026-12-21.
            Some(_)
                if matches!(self.kind, Render::Markdown | Render::Html)
                    && self.a.has_trait(node, "tabula") =>
            {
                match self.table_as_read(node) {
                    Some(written) => written,
                    None => {
                        let p = prose(self.a, node);
                        if p.is_empty() {
                            vec![]
                        } else {
                            vec![self.para(&p)]
                        }
                    }
                }
            }
            // Outside the vocabulary and holding blocks of it: the
            // node is a document's holder (a web page's row, a file
            // of a mounted directory), and its blocks are rendered as
            // the document's root renders them. Until 0.76.0 such a
            // node was one paragraph of its prose: `//page |
            // markdown` wrote a page's headings, lists and code as
            // plain lines, where `//page/* | markdown` wrote their
            // marks.
            Some(_)
                if self.a.children(node).into_iter().any(|c| {
                    matches!(
                        self.a.name(c).as_deref(),
                        Some(
                            "section"
                                | "paragraph"
                                | "blockquote"
                                | "unordered-list"
                                | "ordered-list"
                                | "verbatim"
                        )
                    )
                }) =>
            {
                self.child_blocks(node, level, depth)
            }
            // Outside the vocabulary: a paragraph of its prose.
            Some(_) => {
                let p = prose(self.a, node);
                if p.is_empty() {
                    vec![]
                } else {
                    vec![self.para(&p)]
                }
            }
        }
    }

    /// A lowered table in the output markup, with its caption: the
    /// paragraph before a pipe table, which has none of its own, and
    /// the `<caption>` of a `<table>`. The table itself is written
    /// by [`pipe_table`] and [`html_table`], as a table value is,
    /// and each cell by the prose writer: a body cell that is a node
    /// with its links and its code at their places (spec, The node
    /// serializers: "A ref is written as a link wherever it stands,
    /// a table's cell included"; the user's ruling of 2026-12-08,
    /// AS152). A header cell is no node, and the references met in
    /// one are the table's own, with no place: each is written in
    /// the first header cell that holds its words. Until 0.78 a cell
    /// was written as its words alone.
    fn table(&self, node: NodeId, grid: &Grid) -> Vec<String> {
        let caption = str_prop(self.a, node, "lemma");
        let own: Vec<Link> = links(self.a, node)
            .into_iter()
            .filter(|l| l.at.is_none())
            .collect();
        let written = std::cell::RefCell::new(vec![false; own.len()]);
        let plain = |c: &str| match self.kind {
            Render::Html => escape_html(c),
            _ => escape_markdown(c, false),
        };
        let cell = |row: GridRow, j: usize, c: &str| -> String {
            match row {
                GridRow::Body(i) => {
                    match grid.nodes.get(i).and_then(|r| r.get(j)).copied().flatten() {
                        Some(of) => self.flow(of, c),
                        None => plain(c),
                    }
                }
                GridRow::Header => {
                    let mut written = written.borrow_mut();
                    let mut here: Vec<Link> = Vec::new();
                    for (k, link) in own.iter().enumerate() {
                        if !written[k] && c.contains(link.text.as_str()) {
                            written[k] = true;
                            here.push(link.clone());
                        }
                    }
                    match here.is_empty() {
                        true => plain(c),
                        false => self.linked(c, 0, &here, &[], false),
                    }
                }
            }
        };
        if self.kind == Render::Html {
            return vec![html_table(grid, caption.as_deref(), &cell)];
        }
        let table = pipe_table(grid, &cell);
        match caption {
            Some(c) => vec![self.para(&c), table],
            None => vec![table],
        }
    }

    /// A table node of a tree outside the text level's vocabulary,
    /// written as the table `| #` reads of it: the header where it
    /// has one, a spanning cell repeated, the rows, every cell its
    /// text as written (no null word, no locale). Its caption, where
    /// the tree has one as the table's `caption` child, is written
    /// as a lowered table's is: the paragraph before a pipe table
    /// and the `<caption>` of a `<table>`. `None` where the table is
    /// refused (one nested in a cell) or holds nothing.
    fn table_as_read(&self, node: NodeId) -> Option<Vec<String>> {
        use crate::graph::tabula;
        let opts = tabula::ReadOptions {
            nulls: Vec::new(),
            ..Default::default()
        };
        let read = tabula::node_table_texts(self.a, node, &opts).ok()?;
        if read.header.is_none() && read.rows.is_empty() {
            return None;
        }
        let grid = Grid {
            header: read.header,
            rows: read.rows,
            nodes: Vec::new(),
        };
        let caption = self
            .a
            .children(node)
            .into_iter()
            .find(|&c| tabula::local_name(self.a, c) == "caption")
            .map(|c| {
                prose(self.a, c)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|c| !c.is_empty());
        let cell = |_: GridRow, _: usize, c: &str| match self.kind {
            Render::Html => escape_html(c),
            _ => escape_markdown(c, false),
        };
        if self.kind == Render::Html {
            return Some(vec![html_table(&grid, caption.as_deref(), &cell)]);
        }
        let table = pipe_table(&grid, &cell);
        Some(match caption {
            Some(c) => vec![self.para(&c), table],
            None => vec![table],
        })
    }

    fn captioned(&self, node: NodeId, list: String) -> Vec<String> {
        match str_prop(self.a, node, "lemma") {
            Some(lemma) => vec![self.para(&lemma), list],
            None => vec![list],
        }
    }

    /// A paragraph block in the output markup.
    fn para(&self, p: &str) -> String {
        match self.kind {
            Render::Html => format!("<p>{}</p>", escape_html(p)),
            Render::Markdown => escape_markdown(p, true),
            Render::Plain | Render::Atrep | Render::Conllu => p.to_string(),
        }
    }

    fn child_blocks(&mut self, node: NodeId, level: usize, depth: usize) -> Vec<String> {
        let mut out = Vec::new();
        for c in self.a.children(node) {
            out.extend(self.blocks(c, level, depth + 1));
        }
        out
    }

    fn section(&mut self, node: NodeId, level: usize, depth: usize) -> Vec<String> {
        let lemma = str_prop(self.a, node, "lemma").unwrap_or_default();
        let level = int_meta(self.a, node, "level")
            .map(|l| l.clamp(1, 6) as usize)
            .unwrap_or(level.min(6));
        if self.kind == Render::Atrep {
            self.atrep_depth += 1;
            let marks = "#".repeat(self.atrep_depth);
            let mut out = vec![format!("@{marks} {lemma}")];
            out.extend(self.child_blocks(node, level + 1, depth));
            out.push(format!("{marks}@"));
            self.atrep_depth -= 1;
            return out;
        }
        let heading = match self.kind {
            Render::Markdown => format!("{} {}", "#".repeat(level), self.heading(node, &lemma)),
            Render::Html => format!("<h{level}>{}</h{level}>", self.heading(node, &lemma)),
            Render::Plain | Render::Conllu => lemma.clone(),
            Render::Atrep => unreachable!(),
        };
        let mut out = vec![heading];
        out.extend(self.child_blocks(node, level + 1, depth));
        out
    }

    fn blockquote(&mut self, node: NodeId, depth: usize) -> String {
        let mut inner = self.child_blocks(node, 1, depth + 1);
        let own = own_text(self.a, node);
        if !own.is_empty() {
            inner.insert(0, self.flow(node, &own));
        }
        let hypograph = str_prop(self.a, node, "hypograph");
        match self.kind {
            Render::Atrep => {
                let body = inner.join("\n\n");
                match &hypograph {
                    Some(h) => format!("@\"/\n{body}\n/\"@ {h}"),
                    None => format!("@\"\n{body}\n\"@"),
                }
            }
            Render::Markdown => {
                let mut body = inner.join("\n\n");
                if let Some(h) = &hypograph {
                    if !body.is_empty() {
                        body.push_str("\n\n");
                    }
                    body.push_str(&escape_markdown(&attribution(h), true));
                }
                prefix_lines(&body, "> ", "> ")
            }
            Render::Html => {
                let mut out = String::from("<blockquote>\n");
                for b in &inner {
                    out.push_str(b);
                    out.push('\n');
                }
                if let Some(h) = &hypograph {
                    out.push_str(&format!("<footer>{}</footer>\n", escape_html(h)));
                }
                out.push_str("</blockquote>");
                out
            }
            Render::Plain | Render::Conllu => {
                let mut body = inner.join("\n\n");
                if let Some(h) = &hypograph {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(&attribution(h));
                }
                body
            }
        }
    }

    fn list(&mut self, node: NodeId, ordered: bool, depth: usize) -> String {
        let items: Vec<NodeId> = self.a.children(node);
        if self.kind == Render::Atrep {
            return self.list_atrep(node, ordered, depth, &items);
        }
        match self.kind {
            Render::Html => {
                let start = items
                    .first()
                    .and_then(|&i| match self.a.property(i, "taxis") {
                        Some(Value::Int(t)) => Some(t),
                        _ => None,
                    })
                    .unwrap_or(1);
                let tag = if ordered { "ol" } else { "ul" };
                let mut out = if ordered && start != 1 {
                    format!("<ol start=\"{start}\">\n")
                } else {
                    format!("<{tag}>\n")
                };
                for &item in &items {
                    let mut inner = self.child_blocks(item, 1, depth + 2);
                    let own = own_text(self.a, item);
                    if !own.is_empty() {
                        inner.insert(0, self.flow(item, &own));
                    }
                    out.push_str("<li>");
                    out.push_str(&inner.join("\n"));
                    out.push_str("</li>\n");
                }
                out.push_str(&format!("</{tag}>"));
                out
            }
            Render::Markdown | Render::Plain | Render::Atrep | Render::Conllu => {
                let mut lines = Vec::new();
                for (i, &item) in items.iter().enumerate() {
                    let marker = if ordered {
                        let taxis = match self.a.property(item, "taxis") {
                            Some(Value::Int(t)) => t,
                            _ => i as i64 + 1,
                        };
                        format!("{taxis}. ")
                    } else {
                        "- ".to_string()
                    };
                    let indent = " ".repeat(marker.len());
                    let content = join_item_content(&self.item_blocks(item, depth + 1));
                    lines.push(prefix_lines(&content, &marker, &indent));
                }
                lines.join("\n")
            }
        }
    }

    /// litogramma lists: `@.. @.-(n) … -.@ ..@` ordered,
    /// `@-- @- … -@ --@` unordered — and when every item carries
    /// a `::lemma` (a definition list, a table row's cells), the
    /// definition form `@::; @:: lemma @; … ;@ ::@ … ;::@`, the
    /// lemma emitted as the term rather than folded into prose.
    fn list_atrep(
        &mut self,
        _node: NodeId,
        ordered: bool,
        depth: usize,
        items: &[NodeId],
    ) -> String {
        let all_lemmad = !items.is_empty()
            && items
                .iter()
                .all(|&i| str_prop(self.a, i, "lemma").is_some());
        if all_lemmad && !ordered {
            let mut out = String::from("@::;");
            for &item in items {
                let lemma = str_prop(self.a, item, "lemma").unwrap_or_default();
                let body = self.item_body_atrep(item, &lemma, depth);
                out.push_str(&format!(
                    "\n@:: {lemma}\n@;\n{}\n;@\n::@",
                    if body.is_empty() { "\u{2014}" } else { &body }
                ));
            }
            out.push_str("\n;::@");
            return out;
        }
        let (open, iopen, iclose, close) = if ordered {
            ("@..", "@.-", "-.@", "..@")
        } else {
            ("@--", "@-", "-@", "--@")
        };
        let mut out = String::from(open);
        for (i, &item) in items.iter().enumerate() {
            let marker = if ordered {
                let taxis = match self.a.property(item, "taxis") {
                    Some(Value::Int(t)) => t,
                    _ => i as i64 + 1,
                };
                format!("{iopen}({taxis})")
            } else {
                iopen.to_string()
            };
            let content = join_item_content(&self.item_blocks(item, depth + 1));
            out.push_str(&format!("\n{marker}\n{content}\n{iclose}"));
        }
        out.push_str(&format!("\n{close}"));
        out
    }

    /// A lemma'd item's content with the lemma lifted off — the
    /// definition form spells the term separately, so the inline
    /// `lemma: ` fold comes back off the prose.
    fn item_body_atrep(&mut self, item: NodeId, lemma: &str, depth: usize) -> String {
        let blocks = self.item_blocks(item, depth + 1);
        let joined = join_item_content(&blocks);
        let prefix = format!("{lemma}: ");
        match joined.strip_prefix(&prefix) {
            Some(rest) => rest.to_string(),
            None => joined,
        }
    }

    /// An item's content sequence: its own text first, then its
    /// child blocks.
    fn item_blocks(&mut self, item: NodeId, depth: usize) -> Vec<String> {
        let mut out = Vec::new();
        let own = own_text(self.a, item);
        if !own.is_empty() {
            out.push(self.flow(item, &own));
        }
        out.extend(self.child_blocks(item, 1, depth + 1));
        out
    }

    fn verbatim(&mut self, node: NodeId) -> String {
        let text = prose(self.a, node);
        let lang = match self.a.metadata(node, "lang") {
            Some(Value::Str(l)) => l,
            _ => String::new(),
        };
        match self.kind {
            Render::Atrep => {
                let genos = if lang.is_empty() {
                    String::new()
                } else {
                    format!(".{lang}")
                };
                format!("@@@\"\n{text}\n\"@@@{genos}")
            }
            Render::Markdown => {
                let fence = fence_for(&text);
                format!("{fence}{lang}\n{text}\n{fence}")
            }
            Render::Html => {
                let class = if lang.is_empty() {
                    String::new()
                } else {
                    format!(" class=\"language-{lang}\"")
                };
                format!("<pre><code{class}>{}</code></pre>", escape_html(&text))
            }
            Render::Plain | Render::Conllu => text,
        }
    }
}

/// Join an item's content blocks: a nested list follows its item
/// text directly (a blank line would loosen the list on re-parse
/// and break the round trip); anything else gets the normal blank
/// line.
fn join_item_content(blocks: &[String]) -> String {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push_str(if starts_list_marker(b) { "\n" } else { "\n\n" });
        }
        out.push_str(b);
    }
    out
}

fn starts_list_marker(b: &str) -> bool {
    if b.starts_with("- ") {
        return true;
    }
    let digits = b.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && b[digits..].starts_with(". ")
}

/// An attribution line: an em-dash prefix unless the text already
/// leads with a dash.
fn attribution(h: &str) -> String {
    if h.starts_with('—') || h.starts_with('–') || h.starts_with('-') {
        h.to_string()
    } else {
        format!("— {h}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block's running text behind its backslashes (the rule of
    /// [`escape_markdown`]): the marks anywhere, the marks that
    /// open a line, and what stays as written.
    #[test]
    fn markdown_escapes_its_own_marks() {
        let e = |s: &str| escape_markdown(s, true);
        // anywhere in the text
        assert_eq!(
            e("push .near@[-1..1](body), a <word>, /* and `x`"),
            r"push .near@\[-1..1\](body), a \<word>, /\* and \`x\`"
        );
        assert_eq!(e(r"a back\slash"), r"a back\\slash");
        // an underscore between two letters or digits is no mark
        assert_eq!(
            e("snake_case, 120_km, t_score"),
            "snake_case, 120_km, t_score"
        );
        assert_eq!(e("_c_ and {*_km}"), r"\_c\_ and {\*\_km}");
        // an entity, and an ampersand that opens none
        assert_eq!(e("&lt; and &#60; and R&D"), r"\&lt; and \&#60; and R&D");
        // one run of tildes pairs with nothing; two can
        assert_eq!(e("~/notes"), "~/notes");
        assert_eq!(e("about ~5 km"), "about ~5 km");
        assert_eq!(e("~a~ and ~~b~~"), r"\~a\~ and \~\~b\~\~");
        // what opens a line, at the text's start and after a break
        assert_eq!(e("# no heading"), r"\# no heading");
        assert_eq!(e("#hashtag"), "#hashtag");
        assert_eq!(e("- no item"), r"\- no item");
        assert_eq!(e("-5 degrees"), "-5 degrees");
        assert_eq!(e("+ nor this"), r"\+ nor this");
        assert_eq!(e("> no quote"), r"\> no quote");
        assert_eq!(e("a > b"), "a > b");
        assert_eq!(e("1. no list"), r"1\. no list");
        assert_eq!(e("12) nor this"), r"12\) nor this");
        assert_eq!(e("3.14 is a number"), "3.14 is a number");
        assert_eq!(e("---"), r"\---");
        assert_eq!(e("a line\n==="), "a line\n\\===");
        assert_eq!(e("first\n- second"), "first\n\\- second");
        // inside a line the same marks are text
        assert_eq!(escape_markdown("- x", false), "- x");
        assert_eq!(escape_markdown("1. x", false), "1. x");
        // a heading reads a closing run of #, and a closing brace
        // group as its attributes whatever stands before the brace
        let h = |s: &str| close_heading(escape_heading_marks(escape_markdown(s, false)));
        assert_eq!(h("The push {#x} and C# #"), r"The push {\#x} and C\# \#");
        assert_eq!(
            h("Quantified push .name(…){N}"),
            "Quantified push .name(…){N&#125;"
        );
        // a fence one longer than the longest run the block holds
        assert_eq!(fence_for("fn main() {}"), "```");
        assert_eq!(fence_for("a\n```\nb\n```"), "````");
        assert_eq!(fence_for("a ````` b"), "``````");
        // plain prose is written as it stands
        let plain = "Nel mezzo del cammin di nostra vita (Inferno I, 1).";
        assert_eq!(e(plain), plain);
    }

    fn link(text: &str, at: Option<usize>) -> Link {
        Link {
            text: text.to_string(),
            target: "t".to_string(),
            at,
        }
    }

    /// A link stands at its place where the reading gave one, and at
    /// the first place its words stand after the link before it
    /// where it gave none (a reader that records no place).
    #[test]
    fn a_link_is_placed_by_its_offset_or_after_the_one_before() {
        let text = "three canticles, and three canticles it stays: the frame";
        // by its place: the second pair
        let links = [link("three canticles", Some(21))];
        let placed = link_places(text, 0, &links);
        assert_eq!((placed[0].0, placed[0].1), (21, 36));
        // no place: the first
        let links = [link("three canticles", None), link("the frame", None)];
        let placed = link_places(text, 0, &links);
        assert_eq!((placed[0].0, placed[0].1), (0, 15));
        assert_eq!(&text[placed[1].0..placed[1].1], "the frame");
        // the same words linked twice, no place: one after the other
        let links = [link("three canticles", None), link("three canticles", None)];
        let placed = link_places(text, 0, &links);
        assert_eq!(placed.len(), 2);
        assert_eq!((placed[0].0, placed[1].0), (0, 21));
        // a place where the words do not stand falls back, and words
        // that stand nowhere are left out
        let links = [link("the frame", Some(3)), link("Paradiso", None)];
        let placed = link_places(text, 0, &links);
        assert_eq!(placed.len(), 1);
        assert_eq!(&text[placed[0].0..placed[0].1], "the frame");
        // the place counts characters, and the lead is taken off
        let text = "д’Артаньян: see the frame";
        let links = [link("the frame", Some(20))];
        let placed = link_places(text, 4, &links);
        assert_eq!(&text[placed[0].0..placed[0].1], "the frame");
    }
}
