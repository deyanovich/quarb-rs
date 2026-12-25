//! `@| tree` (spec: The tree): the context drawn as Unix `tree`
//! draws a directory. Every context node is a starting point whose
//! subtree prints in full, solid box lines in document order; the
//! mount root is the top line always, and a starting point below it
//! hangs by a dotted stub labelled with the skipped path. A drawn
//! node's outgoing crosslinks to context nodes are listed under its
//! line, one step deep; a node is drawn once, where first met. The
//! operands pick a depth, the kind, the traits, the property names,
//! the properties as a record, and column expressions. One text
//! value.
use crate::graph::adapter::ArborAdapter;
use crate::graph::identity::name_path;
use crate::graph::memo::links_of;
use crate::syntax::ast::{Arg, FnCall, Operand};
use crate::{NodeId, Value};
use std::collections::HashSet;

/// What a node's line carries after its label, in the operands'
/// order.
pub(crate) enum Part {
    /// `--kind`: the node's kind, its first trait, `<file>`.
    Kind,
    /// `--traits`: the node's traits, `<file; md>`.
    Traits,
    /// `props`: the node's property names, `::name ::size`.
    Props,
    /// `%`: the node's properties as a record.
    Record,
    /// Any other expression, evaluated at the node.
    Column(Operand),
}

/// The operands of a `tree` call.
pub(crate) struct TreeSpec {
    /// Levels drawn below each starting point; None draws all.
    pub(crate) depth: Option<usize>,
    pub(crate) parts: Vec<Part>,
    /// `--sample=n`: the first n children of every node that has
    /// more, the rest one line "… and N more".
    pub(crate) sample: Option<usize>,
}

impl TreeSpec {
    /// The call's operands: column expressions by position, the
    /// depth and the display switches in the option segment (the
    /// parser admitted them).
    pub(crate) fn from_call(call: &FnCall) -> TreeSpec {
        let mut spec = TreeSpec {
            depth: None,
            parts: Vec::new(),
            sample: None,
        };
        for arg in &call.args {
            match arg {
                // the depth (draft 203: an option, `-d=2`)
                Arg::Opt {
                    name,
                    value: Some(Operand::Lit(Value::Int(n))),
                } if name == "--depth" || name == "-d" => spec.depth = Some((*n).max(0) as usize),
                // the display switches (draft 164)
                Arg::Opt { name, .. } if name == "--kind" || name == "-k" => {
                    spec.parts.push(Part::Kind)
                }
                Arg::Opt { name, .. } if name == "--traits" || name == "-t" => {
                    spec.parts.push(Part::Traits)
                }
                Arg::Opt { name, .. } if name == "--props" || name == "-p" => {
                    spec.parts.push(Part::Props)
                }
                Arg::Opt { name, .. } if name == "--record" || name == "-r" => {
                    spec.parts.push(Part::Record)
                }
                Arg::Opt {
                    name,
                    value: Some(Operand::Lit(Value::Int(n))),
                } if name == "--sample" || name == "-s" => spec.sample = Some((*n).max(0) as usize),
                Arg::Expr(e) => spec.parts.push(Part::Column(e.clone())),
                _ => {}
            }
        }
        spec
    }
}

/// The label of a symlink-style crosslink: the one outgoing link an
/// adapter gives a node that stands for another (the filesystem
/// adapter's symlink), drawn inline on the node's line as Unix
/// `tree` draws `CLAUDE.md -> SYNOPSIS/CLAUDE.md`.
const INLINE_LINK: &str = "target";

struct Drawer<'a, A: ArborAdapter> {
    adapter: &'a A,
    spec: &'a TreeSpec,
    column: &'a dyn Fn(NodeId, &Operand) -> Value,
    /// The starting points.
    context: HashSet<NodeId>,
    /// Drawn already: a node is drawn once, where first met.
    drawn: HashSet<NodeId>,
    out: Vec<String>,
    /// The lines as structure, for the HTML form: the depth (the
    /// top at 0), what the line is, its text without the box
    /// characters.
    events: Vec<(usize, Line, String)>,
}

/// What a drawn line is, for the HTML form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    /// The top line, or a node's line.
    Node,
    /// A dotted stub: the skipped path.
    Stub,
    /// A crosslink listed under a node.
    Link,
}

/// One level down in the drawing. The drawing descends as the
/// source does, a level of recursion for a level of nesting, and a
/// source may nest thousands of levels deep: each level asks for
/// room on the stack and takes a new segment where it is short, as
/// the evaluator and the parser do. (It ran on the thread's own
/// stack: `^ | tree` over an XML nested 6,000 levels deep ended the
/// process on a stack overflow.)
fn deep<R>(f: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(128 * 1024, 2 * 1024 * 1024, f)
}

/// The depth of a line from the prefix before its tee: four cells
/// per level below the top.
fn depth_of(prefix: &str) -> usize {
    prefix.chars().count() / 4 + 1
}

/// The HTML form of the drawing (spec: The tree): every node with
/// children a `details` element the browser folds and unfolds, its
/// line the `summary`; a leaf a plain line; a stub a dotted line;
/// a crosslink a line of its own. Dressed by `.quarb-tree` in the
/// one stylesheet.
fn html_of(events: &[(usize, Line, String)]) -> String {
    use crate::value::table::escape;
    // the controls: fold and unfold every node at once
    let mut out = String::from(
        "<div class=\"quarb-tree\"><div class=\"controls\">\
         <button type=\"button\" onclick=\"for (const d of this.closest('.quarb-tree').querySelectorAll('details')) d.open = true\">expand all</button>\
         <button type=\"button\" onclick=\"for (const d of this.closest('.quarb-tree').querySelectorAll('details')) d.open = false\">collapse all</button>\
         </div>",
    );
    // open containers, by depth
    let mut open: Vec<usize> = Vec::new();
    for (i, (depth, line, text)) in events.iter().enumerate() {
        while open.last().is_some_and(|d| *d >= *depth) {
            open.pop();
            out.push_str("</details>");
        }
        let has_children = events.get(i + 1).is_some_and(|(d, _, _)| *d > *depth);
        let class = match line {
            Line::Node => "node",
            Line::Stub => "stub",
            Line::Link => "link",
        };
        if has_children && *line != Line::Link {
            out.push_str(&format!(
                "<details open class=\"{class}\"><summary>{}</summary>",
                escape(text)
            ));
            open.push(*depth);
        } else {
            out.push_str(&format!("<div class=\"{class}\">{}</div>", escape(text)));
        }
    }
    while open.pop().is_some() {
        out.push_str("</details>");
    }
    out.push_str("</div>");
    out
}

/// The ancestors between a top and its starting points, as a trie:
/// a node, and what hangs under it in the context's order.
struct Trie {
    node: NodeId,
    items: Vec<Item>,
}

enum Item {
    /// A starting point, its subtree drawn in place.
    Start(NodeId),
    /// An ancestor of starting points further down.
    Below(Trie),
}

/// Draw the tree of `starts` (the context, in its order).
pub(crate) fn render(
    adapter: &impl ArborAdapter,
    starts: &[NodeId],
    spec: &TreeSpec,
    column: &dyn Fn(NodeId, &Operand) -> Value,
) -> String {
    let root = adapter.root();
    // Several mounts under an unnamed, sourceless root: a forest,
    // one top line per mount (each mount root carries its source).
    // A model's containers stand at a root of mounts beside them and
    // are tops with them: such a child is none of the mounts, was
    // read from no mount and carries no source (until 0.80 it
    // answered a derivation as its source, and was a top by that).
    let (tops, forest): (Vec<NodeId>, bool) = {
        let children = adapter.children(root);
        let mounts = adapter.mount_names();
        let beside_the_mounts = |c: NodeId| {
            mounts
                .as_ref()
                .is_some_and(|mounted| adapter.name(c).is_none_or(|name| !mounted.contains(&name)))
        };
        let forest = adapter.name(root).is_none()
            && adapter.provenance(root).source.is_none()
            && !children.is_empty()
            && children
                .iter()
                .all(|c| adapter.provenance(*c).source.is_some() || beside_the_mounts(*c));
        if forest {
            (children, true)
        } else {
            (vec![root], false)
        }
    };
    // The root of a forest has no line of its own: as a starting
    // point it is its sources, listed one below the other, each to
    // the depth given (the user's word of 2026-11-26: "all sources
    // should be listed one below the other, each with the depth
    // given"): what `/* @| tree` draws. (The root stood under no
    // top and hung from the last one as a stray, `└── /`, with
    // nothing below: the first look, `^ | tree(--depth=2)`, drew no
    // tree under a named mount or beside a second source.)
    let through_root: Vec<NodeId>;
    let starts: &[NodeId] = if forest && starts.contains(&root) {
        through_root = starts
            .iter()
            .copied()
            .filter(|s| *s != root)
            .chain(tops.iter().copied().filter(|t| !starts.contains(t)))
            .collect();
        &through_root
    } else {
        starts
    };
    let mut d = Drawer {
        adapter,
        spec,
        column,
        context: starts.iter().copied().collect(),
        drawn: HashSet::new(),
        out: Vec::new(),
        events: Vec::new(),
    };
    // A starting point under no top at all (a non-tree node brought
    // in by `*//` or an arrow) hangs from the last top, without a
    // stub.
    let mut placed: HashSet<NodeId> = HashSet::new();
    for (i, top) in tops.iter().enumerate() {
        let last = i + 1 == tops.len();
        let under: Vec<NodeId> = starts
            .iter()
            .copied()
            .filter(|s| !placed.contains(s) && d.under(*s, *top))
            .collect();
        placed.extend(under.iter().copied());
        let strays: Vec<NodeId> = if last {
            starts
                .iter()
                .copied()
                .filter(|s| !placed.contains(s))
                .collect()
        } else {
            Vec::new()
        };
        // a source of a forest that holds no starting point is no
        // part of the drawing (`/org | tree` over two sources listed
        // the other's name under the tree, a line with nothing below)
        if forest && under.is_empty() && strays.is_empty() {
            continue;
        }
        d.draw_top(*top, &under, &strays);
    }
    crate::pipeline::set_drawing_html(html_of(&d.events));
    d.out.join("\n")
}

impl<A: ArborAdapter> Drawer<'_, A> {
    /// Whether `node` is `top` or one of its descendants.
    fn under(&self, node: NodeId, top: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if n == top {
                return true;
            }
            cur = self.adapter.parent(n);
        }
        false
    }

    /// Whether a strict ancestor of `node` is a starting point: the
    /// node is then drawn inside that ancestor's subtree.
    fn covered(&self, node: NodeId) -> bool {
        let mut cur = self.adapter.parent(node);
        while let Some(n) = cur {
            if self.context.contains(&n) {
                return true;
            }
            cur = self.adapter.parent(n);
        }
        false
    }

    /// A node's label: its name; a nameless node its ordinal among
    /// its siblings, as the predicate that selects it writes it
    /// (`[1]` the first).
    fn label(&self, node: NodeId) -> String {
        if let Some(name) = self.adapter.name(node) {
            return name;
        }
        match self.adapter.parent(node) {
            Some(p) => {
                let pos = self
                    .adapter
                    .children(p)
                    .iter()
                    .position(|c| *c == node)
                    .unwrap_or(0);
                format!("[{}]", pos + 1)
            }
            None => "/".to_string(),
        }
    }

    /// The top line: the mount root as its locator — `.` for a
    /// directory, a mount's name, a document's file name.
    fn top_label(&self, top: NodeId) -> String {
        if self.adapter.traits(top).iter().any(|t| t == "dir") {
            return ".".to_string();
        }
        if let Some(name) = self.adapter.name(top) {
            return name;
        }
        match self.adapter.provenance(top).source {
            Some(src) => std::path::Path::new(&src)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or(src),
            None => "/".to_string(),
        }
    }

    fn draw_top(&mut self, top: NodeId, starts: &[NodeId], strays: &[NodeId]) {
        let line = format!("{}{}", self.top_label(top), self.suffix(top));
        self.events.push((0, Line::Node, line.clone()));
        self.out.push(line);
        self.drawn.insert(top);
        // The items under the top line, in the context's order: a
        // starting point that is the top itself draws the top's
        // subtree in place; one directly below hangs without a
        // stub; one deeper hangs by the stub of its skipped path,
        // shared with its siblings. Where the skipped paths diverge,
        // their shared prefix is drawn once, as solid nodes, and
        // the stubs hang from the divergence. A starting point
        // inside another starting point's subtree is drawn there.
        if starts.contains(&top) {
            // the whole subtree, every other item inside it
            self.links_and_children(top, "", self.spec.depth);
            return;
        }
        let mut trie = Trie {
            node: top,
            items: Vec::new(),
        };
        for &s in starts {
            if self.covered(s) {
                continue;
            }
            // the ancestors below the top, top-down
            let mut chain = Vec::new();
            let mut cur = self.adapter.parent(s);
            while let Some(n) = cur
                && n != top
            {
                chain.push(n);
                cur = self.adapter.parent(n);
            }
            chain.reverse();
            let mut at = &mut trie;
            for n in chain {
                let pos = match at
                    .items
                    .iter()
                    .position(|i| matches!(i, Item::Below(t) if t.node == n))
                {
                    Some(pos) => pos,
                    None => {
                        at.items.push(Item::Below(Trie {
                            node: n,
                            items: Vec::new(),
                        }));
                        at.items.len() - 1
                    }
                };
                at = match &mut at.items[pos] {
                    Item::Below(t) => t,
                    Item::Start(_) => unreachable!(),
                };
            }
            at.items.push(Item::Start(s));
        }
        trie.items.extend(strays.iter().map(|s| Item::Start(*s)));
        self.draw_items(trie.items, "");
    }

    /// The items under a drawn line: a starting point as its own
    /// subtree, a run of ancestors that nothing else hangs from as
    /// one dotted stub, a shared ancestor as a solid node drawn
    /// once with its own items below it.
    fn draw_items(&mut self, items: Vec<Item>, prefix: &str) {
        deep(|| self.draw_items_in(items, prefix))
    }

    fn draw_items_in(&mut self, items: Vec<Item>, prefix: &str) {
        // consecutive starting points are siblings in the drawing:
        // they sample and collapse as children do
        let mut grouped: Vec<Result<Vec<NodeId>, Trie>> = Vec::new();
        for item in items {
            match item {
                Item::Start(s) => match grouped.last_mut() {
                    Some(Ok(run)) => run.push(s),
                    _ => grouped.push(Ok(vec![s])),
                },
                Item::Below(t) => grouped.push(Err(t)),
            }
        }
        let n = grouped.len();
        for (i, item) in grouped.into_iter().enumerate() {
            let last = i + 1 == n;
            let (tee, below) = if last {
                ("└── ", "    ")
            } else {
                ("├── ", "│   ")
            };
            match item {
                Ok(starts) => self.draw_siblings(starts, prefix, self.spec.depth, last),
                Err(t) => {
                    // the run of single-child ancestors, down to the
                    // node where the paths diverge or the starting
                    // points hang
                    let mut run = vec![t.node];
                    let mut at = t;
                    while let [Item::Below(_)] = at.items.as_slice() {
                        let Some(Item::Below(next)) = at.items.pop() else {
                            unreachable!()
                        };
                        run.push(next.node);
                        at = next;
                    }
                    let shared = at.items.iter().any(|i| matches!(i, Item::Below(_)));
                    if !shared {
                        // every item a starting point: one stub
                        let path: Vec<String> = run.iter().map(|n| self.label(*n)).collect();
                        let tee = if last { "└┄┄ " } else { "├┄┄ " };
                        self.events
                            .push((depth_of(prefix), Line::Stub, path.join("/")));
                        self.out.push(format!("{prefix}{tee}{}", path.join("/")));
                        let under = format!("{prefix}{below}");
                        self.draw_items(at.items, &under);
                        continue;
                    }
                    // the paths diverge below the run: solid nodes,
                    // each the only item under the one above
                    let mut p = prefix.to_string();
                    let mut tee = tee;
                    let mut below = below;
                    for (j, node) in run.iter().enumerate() {
                        let text = format!("{}{}", self.label(*node), self.suffix(*node));
                        self.events.push((depth_of(&p), Line::Node, text));
                        self.out.push(format!(
                            "{p}{tee}{}{}",
                            self.label(*node),
                            self.suffix(*node)
                        ));
                        self.drawn.insert(*node);
                        p.push_str(below);
                        if j == 0 {
                            tee = "└── ";
                            below = "    ";
                        }
                    }
                    self.draw_items(at.items, &p);
                }
            }
        }
    }

    /// One node's line under `prefix`, then its crosslinks and its
    /// children. `remaining` is the depth still allowed below it; a
    /// starting point resets it to the call's.
    fn draw_node(&mut self, node: NodeId, prefix: &str, last: bool, remaining: Option<usize>) {
        deep(|| self.draw_node_in(node, prefix, last, remaining))
    }

    fn draw_node_in(&mut self, node: NodeId, prefix: &str, last: bool, remaining: Option<usize>) {
        let (tee, below) = if last {
            ("└── ", "    ")
        } else {
            ("├── ", "│   ")
        };
        let text = format!("{}{}", self.label(node), self.suffix(node));
        self.events.push((depth_of(prefix), Line::Node, text));
        self.out.push(format!(
            "{prefix}{tee}{}{}",
            self.label(node),
            self.suffix(node)
        ));
        self.drawn.insert(node);
        let remaining = if self.context.contains(&node) {
            self.spec.depth
        } else {
            remaining
        };
        let child_prefix = format!("{prefix}{below}");
        self.links_and_children(node, &child_prefix, remaining);
    }

    /// The crosslink lines of a drawn node (step one: the target in
    /// the context, drawn under the line when not drawn yet), then
    /// its children not drawn yet, in document order.
    fn links_and_children(&mut self, node: NodeId, prefix: &str, remaining: Option<usize>) {
        for (label, target) in self.listed_links(node) {
            let text = format!("->{label} {}", name_path(self.adapter, target));
            self.events
                .push((depth_of(prefix), Line::Link, text.clone()));
            if self.drawn.contains(&target) {
                self.out.push(format!("{prefix}{text}"));
                continue;
            }
            self.out.push(format!("{prefix}{text}"));
            self.drawn.insert(target);
            // step two: the target's own crosslinks by path only, and
            // its children
            let deeper = format!("{prefix}    ");
            for (l2, t2) in self.listed_links(target) {
                let onward = if links_of(self.adapter, t2, None)
                    .iter()
                    .any(|(_, t, _)| self.context.contains(t))
                {
                    " -> ..."
                } else {
                    ""
                };
                let text = format!("->{l2} {}{onward}", name_path(self.adapter, t2));
                self.events
                    .push((depth_of(&deeper), Line::Link, text.clone()));
                self.out.push(format!("{deeper}{text}"));
            }
            self.children(target, &deeper, self.spec.depth);
        }
        self.children(node, prefix, remaining);
    }

    fn children(&mut self, node: NodeId, prefix: &str, remaining: Option<usize>) {
        if remaining == Some(0) {
            return;
        }
        let kids: Vec<NodeId> = self
            .adapter
            .children(node)
            .into_iter()
            .filter(|c| !self.drawn.contains(c))
            .collect();
        self.draw_siblings(kids, prefix, remaining.map(|r| r - 1), true);
    }

    /// Siblings drawn in order (spec: The tree): under `--sample=n`
    /// the first n and one line "… and N more"; a run of same-named
    /// leaves collapses into one line with its count (`row ×891`);
    /// a run of nodes whose subtrees draw alike is the first drawn
    /// whole and one line with the count of the rest (`… ×199999`),
    /// where the rest is more than one;
    /// the count and the more lines stand outside the depth.
    fn draw_siblings(
        &mut self,
        kids: Vec<NodeId>,
        prefix: &str,
        remaining: Option<usize>,
        last_group: bool,
    ) {
        let (shown, more) = match self.spec.sample {
            Some(n) if kids.len() > n => (kids[..n].to_vec(), kids.len() - n),
            _ => (kids, 0),
        };
        // the items: a node, or a run of same-named leaves
        enum Sib {
            One(NodeId),
            Run(String, Vec<NodeId>),
        }
        let mut items: Vec<Sib> = Vec::new();
        for kid in shown {
            let leaf = self.adapter.children(kid).is_empty() && self.listed_links(kid).is_empty();
            if leaf {
                // a run collapses when the lines would read alike:
                // the name and what follows it
                let name = format!("{}{}", self.label(kid), self.suffix(kid));
                if let Some(Sib::Run(last, run)) = items.last_mut()
                    && *last == name
                {
                    run.push(kid);
                    continue;
                }
                items.push(Sib::Run(name, vec![kid]));
                continue;
            }
            items.push(Sib::One(kid));
        }
        let total = items.len() + usize::from(more > 0);
        // A run of sibling nodes whose subtrees draw alike (the user's
        // ruling of 2026-11-26: the items of an array of like objects
        // drew a line each, 200,002 lines for the first look at a
        // file): the first is drawn whole and the rest are one line
        // with their count. Alike is what was drawn: the same lines
        // below the node, to the depth drawn, and the same suffix on
        // its own line, so a switch or a column that differs from
        // node to node keeps them apart. The labels are one name, or
        // the ordinals of a list, each the last one's successor: a
        // run never hides a name.
        //
        // A rest of one is drawn as itself, whatever lies under it:
        // two alike siblings are a pair, the two sides of a
        // comparison, the two fields of a record, and "… ×1" would
        // tell less than the subtree it stands for; the count line
        // earns its place from a rest of two. (`^ | tree` over the
        // query `/row/* | %(::name; ::age)` drew the record's second
        // path as "… ×1".)
        struct Alike {
            suffix: String,
            /// Where the first of the run stands in the lines drawn:
            /// its own line, and one past the last line below it.
            /// The lines of a sibling drawn alike are taken off
            /// again, so the first's stay where they are until the
            /// run closes, and a later sibling is held against them
            /// there. (Each node's lines below were copied when it
            /// was drawn, at every level, for a sibling that might
            /// follow: a chain nested 1,600 deep took 2.5 s to draw
            /// and one of 3,000 gave no answer in ten.)
            first: (usize, usize),
            last_label: String,
            /// How many after the first were drawn alike.
            rest: usize,
            /// The first of the rest as it was drawn, kept until a
            /// second comes.
            held: Option<Drawn>,
        }
        type Drawn = (Vec<String>, Vec<(usize, Line, String)>);
        // two lines below two siblings read alike: the same after
        // what stands before a child's tee
        let ahead = prefix.chars().count() + 4;
        let same_below = |a: &str, b: &str| a.chars().skip(ahead).eq(b.chars().skip(ahead));
        let follows = |before: &str, label: &str| {
            before == label
                || matches!(
                    (before.parse::<i64>(), label.parse::<i64>()),
                    (Ok(a), Ok(b)) if a.checked_add(1) == Some(b)
                )
        };
        let mut run: Option<Alike> = None;
        for (i, item) in items.into_iter().enumerate() {
            let last = i + 1 == total && last_group;
            match item {
                Sib::One(kid) => {
                    let (label, suffix) = (self.label(kid), self.suffix(kid));
                    let (at, event) = (self.out.len(), self.events.len());
                    self.draw_node(kid, prefix, last, remaining);
                    // a crosslink's line names its target: such a
                    // subtree is drawn, whatever it is like
                    let plain = self.events[event..]
                        .iter()
                        .all(|(_, kind, _)| *kind == Line::Node);
                    let alike = plain
                        && run.as_ref().is_some_and(|r| {
                            r.suffix == suffix
                                && follows(&r.last_label, &label)
                                && r.first.1 - r.first.0 == self.out.len() - at
                                && self.out[r.first.0 + 1..r.first.1]
                                    .iter()
                                    .zip(&self.out[at + 1..])
                                    .all(|(a, b)| same_below(a, b))
                        });
                    if alike {
                        let drawn = (self.out.split_off(at), self.events.split_off(event));
                        let r = run.as_mut().expect("alike to a run");
                        r.rest += 1;
                        r.last_label = label;
                        r.held = (r.rest == 1).then_some(drawn);
                        continue;
                    }
                    // the run before it closes ahead of this node's
                    // lines, which then stand after what closed it
                    // (the node was taken to stand where it was
                    // drawn: its own line counted among the lines
                    // below it, no sibling after it read alike, and
                    // a second run of alike siblings under one
                    // parent was drawn whole, node by node)
                    let mut at = at;
                    if let Some(r) = run.take().filter(|r| r.rest > 0) {
                        let lines = self.out.split_off(at);
                        let events = self.events.split_off(event);
                        self.close_run(prefix, false, r.held, r.rest);
                        at = self.out.len();
                        self.out.extend(lines);
                        self.events.extend(events);
                    }
                    run = plain.then(|| Alike {
                        suffix,
                        first: (at, self.out.len()),
                        last_label: label,
                        rest: 0,
                        held: None,
                    });
                }
                item => {
                    if let Some(r) = run.take().filter(|r| r.rest > 0) {
                        self.close_run(prefix, false, r.held, r.rest);
                    }
                    match item {
                        Sib::One(_) => unreachable!("matched above"),
                        // a lone leaf is a node, drawn with its suffix
                        Sib::Run(_, leaves) if leaves.len() == 1 => {
                            self.draw_node(leaves[0], prefix, last, remaining)
                        }
                        Sib::Run(name, leaves) => {
                            self.drawn.extend(leaves.iter().copied());
                            self.push_line(prefix, last, format!("{name} ×{}", leaves.len()));
                        }
                    }
                }
            }
        }
        if let Some(r) = run.take().filter(|r| r.rest > 0) {
            self.close_run(prefix, more == 0 && last_group, r.held, r.rest);
        }
        if more > 0 {
            self.push_line(prefix, last_group, format!("… and {more} more"));
        }
    }

    /// What stands for the rest of a run of alike siblings: the one
    /// node as it was drawn, or the count of several.
    fn close_run(
        &mut self,
        prefix: &str,
        last: bool,
        held: Option<(Vec<String>, Vec<(usize, Line, String)>)>,
        rest: usize,
    ) {
        match held {
            Some((lines, events)) => {
                self.out.extend(lines);
                self.events.extend(events);
            }
            None => self.push_line(prefix, last, format!("… ×{rest}")),
        }
    }

    /// A line that is no node: a collapsed run or the more line.
    fn push_line(&mut self, prefix: &str, last: bool, text: String) {
        let tee = if last { "└── " } else { "├── " };
        self.events
            .push((depth_of(prefix), Line::Node, text.clone()));
        self.out.push(format!("{prefix}{tee}{text}"));
    }

    /// The crosslinks listed under a node's line: the outgoing links
    /// whose target is a context node, the inline one excepted.
    fn listed_links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if self.inline_link(node).is_some() {
            return Vec::new();
        }
        links_of(self.adapter, node, None)
            .iter()
            .filter(|(_, t, _)| self.context.contains(t))
            .map(|(l, t, _)| (l.clone(), *t))
            .collect()
    }

    /// The one link drawn inline (`name -> path`): a node whose only
    /// outgoing link is its symlink target.
    fn inline_link(&self, node: NodeId) -> Option<NodeId> {
        match links_of(self.adapter, node, None).as_slice() {
            [(label, target, _)] if label == INLINE_LINK => Some(*target),
            _ => None,
        }
    }

    /// What follows a node's label: the inline link, then the parts
    /// in the operands' order.
    fn suffix(&self, node: NodeId) -> String {
        let mut s = String::new();
        if let Some(target) = self.inline_link(node) {
            let path = name_path(self.adapter, target);
            s.push_str(" -> ");
            s.push_str(path.strip_prefix('/').unwrap_or(&path));
        }
        for part in &self.spec.parts {
            match part {
                Part::Kind => {
                    if let Some(kind) = self.adapter.traits(node).into_iter().next() {
                        s.push_str(" <");
                        s.push_str(&kind);
                        s.push('>');
                    }
                }
                Part::Traits => {
                    let traits = self.adapter.traits(node);
                    if !traits.is_empty() {
                        s.push_str(" <");
                        s.push_str(&traits.join("; "));
                        s.push('>');
                    }
                }
                Part::Props => {
                    for name in self.adapter.property_names(node) {
                        s.push_str(" ::");
                        s.push_str(&name);
                    }
                }
                // the node's scalar properties (the leaves directly
                // under it), never a child node as a field, none
                // when there are none, six then an ellipsis
                Part::Record => {
                    // a property that is a child node with children
                    // of its own (an object, an array) is no field
                    // here; a leaf child is the scalar it holds
                    let kids: Vec<NodeId> = self.adapter.children(node);
                    let inner: Vec<String> = kids
                        .iter()
                        .filter(|c| !self.adapter.children(**c).is_empty())
                        .filter_map(|c| self.adapter.name(*c))
                        .collect();
                    let leaves: Vec<String> =
                        kids.iter().filter_map(|c| self.adapter.name(*c)).collect();
                    let fields: Vec<(String, Value)> = self
                        .adapter
                        .property_names(node)
                        .into_iter()
                        .filter(|name| !inner.contains(name))
                        .filter_map(|name| {
                            let v = self.adapter.property(node, &name).unwrap_or(Value::Null);
                            // a child whose value is null is a member,
                            // not a datum
                            let datum = !matches!(
                                v,
                                Value::List(_)
                                    | Value::Record(_)
                                    | Value::Table(_)
                                    | Value::Node(_)
                            ) && !(matches!(v, Value::Null) && leaves.contains(&name));
                            datum.then_some((name, v))
                        })
                        .collect();
                    if fields.is_empty() {
                        continue;
                    }
                    let more = fields.len() > 6;
                    let shown: Vec<(String, Value)> = fields.into_iter().take(6).collect();
                    let mut text = Value::Record(shown.into()).display_form();
                    if more {
                        text.pop();
                        text.push_str("; …)");
                    }
                    s.push(' ');
                    s.push_str(&text);
                }
                // a null column value prints nothing, not a blank
                Part::Column(op) => match (self.column)(node, op) {
                    Value::Null => {}
                    v => {
                        s.push_str("  ");
                        s.push_str(&v.display_form());
                    }
                },
            }
        }
        s
    }
}
