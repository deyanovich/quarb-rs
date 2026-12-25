//! The query AST.
//!
//! A query is a root-anchored sequence of navigation steps. Each step
//! is an axis (which direction to move), a matcher (which name to
//! keep).

pub mod visit;

use crate::value::Value;
use globset::GlobMatcher;
use regex::Regex;

/// A parsed query: a union of navigation branches, then a pipeline of
/// commands applied to the union.
#[derive(Debug, Clone)]
pub struct Query {
    /// Prior expressions joined by `<=>`, evaluated into the context
    /// trace before this query's body; empty for a plain query.
    pub correlations: Vec<Query>,
    pub branches: Vec<Branch>,
    pub pipeline: Vec<Command>,
    /// Where the correlations bind: the number of the driver's
    /// pipeline commands written before the first `<=>`. Those commands
    /// run first, the join binds against the threads as they then
    /// stand (register, marks, node), and the rest of the pipeline
    /// follows — a join forks the thread it leaves, as a step does.
    pub join_at: usize,
    /// Meaningful on a correlation entry: `true` when the marker
    /// following it was `<=>?` — the outer join. The entry's
    /// context may then bind null: a current-side row that no
    /// tuple admits survives with this witness slot null, its
    /// trace-referencing predicates vacuous (the ON clause of a
    /// LEFT JOIN).
    pub outer: bool,
    /// Meaningful on a correlation entry: `true` when the marker
    /// was `<=>*` (or `<=>*?`) — every witness (ruling 2026-11-11).
    /// The driver's thread forks once per node of the entry's
    /// context that satisfies its ON, in the context's order: the
    /// SQL JOIN, where the plain `<=>` binds the first and keeps
    /// the driver's cardinality.
    pub every: bool,
    /// The query opens with the expression head, `= expr`, or with a
    /// value that can only open one (spec: Expression Head): its one
    /// branch is the head's placeholder, anchored at the root with
    /// no step, and the thread it opens stands on NO node until the
    /// query navigates (the user's ruling of 2026-12-08, IM13: "=
    /// means no data is looked at, therefore there is no root to
    /// speak of"). Until 0.78 the tree did not tell `= expr` from
    /// `^ | expr`: the printer and the run knew a head by that shape
    /// with an expression as the first command, so `^ | ::title`
    /// printed as `= ::title`, which the parser refuses, and a read
    /// after a head read the root.
    pub head: bool,
}

/// Where a navigation (a branch, a navigation command, or an operand
/// path) starts. The parenthesized mark anchors mirror the
/// register's sigil law on the node side: `(name)` one mark by
/// name, `(N)` one by ordinal, `(.)` the latest, `(@)`
/// ALL of the thread's marks — forking into one thread per marked
/// node — and `(@name)` every node marked under one (possibly
/// shadowed) name.
/// Every anchor resolves to a LIST of start nodes; the singular
/// forms yield at most one, and a miss yields nothing (never an
/// error).
#[derive(Debug, Clone)]
pub enum Anchor {
    /// Navigate from the current node (the default).
    Current,
    /// `^` — navigate from the arbor root. At the top level the
    /// two coincide; inside a subcontext body the anchor reaches
    /// back to the root (`.t(^/row @| count)` — the whole-table
    /// total from any thread).
    Root,
    /// `(name)` — the most recent mark under `name` in scope.
    Mark(String),
    /// `(N)` — the mark of ordinal `N` in the thread's
    /// mark array (names never shift ordinals; they are
    /// references layered on top).
    MarkIndex(usize),
    /// `(.)` — the most recent mark, named or not (the top of
    /// the mark array, mirroring the register's `$.`).
    MarkTop,
    /// `$$.-N` / `((.-N))` — the mark N places back from the latest
    /// (`$$.-2` the penultimate, also `$$..` / `((..))`).
    MarkBack(usize),
    /// `(@)` — every mark in the thread's array, in push order:
    /// the navigation forks into one thread per marked node,
    /// registers and marks carried (the sigil law's plural — it
    /// yields THREADS, not a list value; node identity never
    /// enters the value space).
    MarksAll,
    /// `(@name)` — every mark pushed under `name`, shadowed ones
    /// included, in push order; forks like `(@)`.
    MarksNamed(String),
    /// `((!expr))` — the node-id anchor: the node
    /// whose id the expression yields — a literal (`((!7))`), a
    /// value's origin (`((!$.v:%origin:id))`), a coordinate record
    /// (`:%origin`, its `id` field), or a list of them, which
    /// forks like `((@))`. The coordinate stood on again — in this
    /// run or the next, since adapters mint ids deterministically.
    /// An id the adapter never minted yields no node.
    Id(Box<Operand>),
    /// `$-:source` / `$-:target` — an end of the arrived-by edge, in
    /// the declaration's orientation (spec: Edge facts): a node
    /// operand in its own right, so a path, a projection or a node
    /// read may follow it (`$-:target::code`, `$-:source:.d`).
    /// Nothing where no edge has been walked.
    EdgeEnd(End),
}

/// Which end of an edge: the node the declaration points from, or
/// the one it points to — whichever way the step walked it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Source,
    Target,
}

impl End {
    pub fn name(self) -> &'static str {
        match self {
            End::Source => "source",
            End::Target => "target",
        }
    }
}

impl PartialEq for Anchor {
    fn eq(&self, other: &Anchor) -> bool {
        match (self, other) {
            (Anchor::Current, Anchor::Current)
            | (Anchor::Root, Anchor::Root)
            | (Anchor::MarkTop, Anchor::MarkTop)
            | (Anchor::MarksAll, Anchor::MarksAll) => true,
            (Anchor::Mark(a), Anchor::Mark(b)) | (Anchor::MarksNamed(a), Anchor::MarksNamed(b)) => {
                a == b
            }
            (Anchor::MarkIndex(a), Anchor::MarkIndex(b)) => a == b,
            (Anchor::EdgeEnd(a), Anchor::EdgeEnd(b)) => a == b,
            // Two id anchors are equal when they are spelled alike.
            (Anchor::Id(a), Anchor::Id(b)) => {
                crate::syntax::unparse::operand_text(a) == crate::syntax::unparse::operand_text(b)
            }
            _ => false,
        }
    }
}

impl Eq for Anchor {}

/// The refusal of a mark read (`$$.name`, `((@name))`) of a name
/// that holds a value (ruling 2026-11-11): the parser's where every
/// push of the name pushes a value, the run's where the latest
/// regula under the name turns out to hold one.
pub(crate) fn value_read_as_mark(name: &str) -> String {
    let shown = display_name(name);
    format!(
        "'.{shown}' holds a value, not a node: read it as '$.{shown}'; '$$.{shown}' reads a \
         mark ('/path .{shown}', or '| .{shown}' on a node)"
    )
}

/// One `||` branch: navigation and an optional projection.
#[derive(Debug, Clone)]
pub struct Branch {
    pub steps: Vec<PathElem>,
    pub projection: Option<Projection>,
    /// Where the branch starts navigating (see [`Anchor`]).
    pub anchor: Anchor,
    /// What is read on the projected value after the projection: a
    /// field (`::head:year`) or brackets (`::tags[1]`, ruling
    /// 2026-11-21: "value mode => predicate/indexing works on the
    /// list value"), each the command the same read is over a pipe
    /// (`| :year`, `| $_[1]`). Kept here where the branch stands in
    /// a union whose branches do not all read the same chain: each
    /// branch's closing projection takes its own (spec: the field of
    /// a record). Where every branch reads the same chain, and for a
    /// branch alone, the parser reads it over the pipe and this is
    /// empty.
    ///
    /// A projector glued to the path closes the chain, structured
    /// (`/x:%(…)`, `/x:@(…)`, `/x:#(…)`), computed or held
    /// (`/x:(expr)`, `/x:$.cols`, `/x::("k")`): the command it is
    /// after the pipe, by the same rule (the user's ruling of
    /// 2026-12-08, AS177). Such a branch may have a chain and no
    /// projection.
    pub fields: Vec<Command>,
}

impl Branch {
    /// Whether the branch's threads hold a value where the pipeline
    /// takes them: a projection closes the branch, or a chain of its
    /// own does (`/a:%(::x)` in a union, which has no projection).
    /// The mode a pipeline enters in, and the run's typing of it,
    /// ask this of every branch.
    pub fn yields_values(&self) -> bool {
        self.projection.is_some() || !self.fields.is_empty()
    }

    /// The marks standing after the branch's last element that is
    /// not a mark (`/albums/*[…] .al`): how many there are.
    pub(crate) fn trailing_marks(&self) -> usize {
        let n = self
            .steps
            .iter()
            .rev()
            .take_while(|e| matches!(e, PathElem::Mark(_)))
            .count();
        // a branch of marks alone has no step for them to follow
        if n == self.steps.len() { 0 } else { n }
    }

    /// The index of the branch's final element, the marks after it
    /// aside: where a joined expression's condition stands.
    pub(crate) fn final_elem(&self) -> Option<usize> {
        (self.steps.len() - self.trailing_marks()).checked_sub(1)
    }
}

impl Query {
    /// On a joined expression: the marks its witness is marked under
    /// (ruling 2026-11-14), the marks that END the expression, in
    /// the order written. With no pipeline of its own they are the
    /// path marks after the final step of its last branch (`D <=>
    /// J[cond] .al`); with one, the dots that close that pipeline
    /// (`D <=> J[cond] | /artist-> | .al <=> …`), since the witness
    /// is then what the pipeline leaves. The node the join binds is
    /// marked under them on the driver's thread, read back as
    /// `$$.al`. Every other mark inside the expression is its own.
    pub(crate) fn join_marks(&self) -> Vec<Option<String>> {
        if !self.pipeline.is_empty() {
            let n = self
                .pipeline
                .iter()
                .rev()
                .take_while(|c| matches!(c, Command::Push(_)))
                .count();
            return self.pipeline[self.pipeline.len() - n..]
                .iter()
                .filter_map(|c| match c {
                    Command::Push(name) => Some(name.clone()),
                    _ => None,
                })
                .collect();
        }
        let Some(b) = self.branches.last() else {
            return Vec::new();
        };
        b.steps[b.steps.len() - b.trailing_marks()..]
            .iter()
            .filter_map(|e| match e {
                PathElem::Mark(name) => Some(name.clone()),
                _ => None,
            })
            .collect()
    }
}

/// A pipeline command.
///
/// The execution unit here is the *thread* — a node with a register
/// (its breadcrumbs) and a current topic (the scalar being worked on).
#[derive(Debug, Clone)]
pub enum Command {
    /// `| f` — a per-thread scalar transform of the topic.
    Func(FnCall),
    /// `| .` or `| .name` — push the topic onto the register.
    Push(Option<String>),
    /// `| .(expr)` or `| .name(expr)` — evaluate `expr` from the
    /// current node, reduce it to a scalar, set it as the topic, and
    /// push it (grouped aggregation).
    Subcontext {
        name: Option<String>,
        body: Box<Query>,
    },
    /// `| ::a * ::b` — a value expression evaluated against the
    /// thread's node, set as the topic.
    Expr(Operand),
    /// `| .(::a * ::b)` or `| .name(::a * ::b)` — a value expression
    /// evaluated against the thread's node, set as the topic and
    /// pushed (a computed column).
    ExprPush { name: Option<String>, expr: Operand },
    /// `| .:name(body)` / `| .:name` / `| .:%` — the attaching push
    /// (spec: Attached Regulae): the push it wraps pushes in the
    /// capsa exactly as `.name(body)` or `.%` does, and the same
    /// regulae are attached to the node the thread stands at, where
    /// `X:.name` reads them by the node's identity — the one named,
    /// or every field the fields push pushed (`name` is then `None`).
    /// Takes the quantifier like any push.
    Attach {
        name: Option<String>,
        command: Box<Command>,
    },
    /// `@| f` — reduce the whole context's topics to a new context.
    /// Keyed aggregates (`sort_by`, `unique_by`, `min_by`, `max_by`,
    /// `top`, `bottom`) instead reorder or filter the threads
    /// themselves, preserving nodes and registers.
    Agg(FnCall),
    /// The aggregate push: the body is a subcontext fed the context
    /// as a whole (its seed topic the list of the peers' topics, its
    /// register the regulae every thread shares), its value pushed
    /// under the name. Two spellings (ruling 2026-11-04): `@|
    /// .name(body)` (`keep` false) is the aggregation pipe's command
    /// like any other — the context collapses to the one thread the
    /// pipe answers, standing nowhere, its topic the list it was
    /// handed, the regula pushed on it (under a fold, one thread per
    /// partition); `| .name@(body)` (`keep` true) pushes the value on
    /// EVERY thread and passes them on, so a later body reads the
    /// same stream and the regula just pushed, and `| .name@{.x}(body)`
    /// runs the body per partition of the regulae in the braces (the
    /// fold's selector, tuples included), pushing each partition's
    /// value on its members; `regs` is empty for the whole context.
    /// `| .name@[span](body)` is the WINDOWED push (the user's ruling
    /// of 2026-11-25), the third scope: for each thread the body is
    /// fed that thread's neighbours within the span, reads that
    /// thread's own capsa, and its answer is filed on that thread
    /// alone ([`Window`]); with a selector the offsets are counted
    /// inside the thread's partition.
    AggPush {
        name: Option<String>,
        body: Operand,
        regs: Vec<RegRef>,
        keep: bool,
        window: Option<Window>,
    },
    /// `@| %(…)` / `@| %%(…)` — the aggregate record: the
    /// constructor's fields are bodies fed the context as a whole,
    /// and the result is one thread whose topic is the record (the
    /// enriched form opens with the shared named regulae).
    AggRecord { call: FnCall, enriched: bool },
    /// `@| @(0; $_)`, `@| 0`, `@| %(…) ++ %(…)` — a literal or a
    /// constructor after the aggregation pipe opens an expression
    /// over the context as a whole (spec: Literals and
    /// constructors): `$_` is the list of the topics, and the
    /// result is one thread holding the expression's value.
    AggExpr(Operand),
    /// `@| %.`, `@| $.name`, `@| @.` — a register accessor after the
    /// aggregation pipe reads once: the regulae every thread shares,
    /// as one thread.
    AggRecall(RegRef),
    /// `@| [n]` / `@| [a..b]` — selection by ordinal of threads from
    /// the whole context, with the same numbering as the
    /// navigation-side index and range predicates.
    Select(Predicate),
    /// `| [cond]` — a per-thread filter: each thread is kept iff the
    /// condition holds against its node.
    Filter(PredExpr),
    /// `| $.`, `| $.name`, `| @.` — recall a register value as the
    /// topic.
    Recall(RegRef),
    /// `| &$.p` — the quarq a register holds, spliced at the recall
    /// (spec: Quarqs): its body runs here as the next commands, late
    /// bound, where `&name` splices a def at parse time. A register
    /// holding no quarq refuses.
    Splice(RegRef),
    /// `| &$.x!` / `| &$.x!!` — the held quarq applied with the
    /// capsa windowed before the regula holding `x` (spec: Quarqs,
    /// the held quarq's appliers): `!` with the applying cursor,
    /// `!!` (`shot`) with the topic and position recorded at the
    /// push.
    SpliceAs { reg: RegRef, shot: bool },
    /// `@|{.g} count` — the fold by a regula (spec: The Pipeline,
    /// the fold by a regula): the context partitioned by the regulae
    /// the selector names (one, or several `;`-separated, the key
    /// their tuple), the aggregation-pipe command run per partition
    /// as `@|` runs it over the whole context, the folding regulae
    /// pushed on top of each answer in selector order, holding the
    /// group's values.
    Fold {
        regs: Vec<RegRef>,
        command: Box<Command>,
    },
    /// `t |{:k} count` — the fold over the rows (spec: Table
    /// Construction, "The fold over the rows"): the rows of a table
    /// topic partitioned by the columns the selector names (one, or
    /// several `;`-separated, the key their tuple), the plain-pipe
    /// command run over each partition as over a table, the
    /// partition being the table of its rows without the key's
    /// columns, and the answers bound into one table under the
    /// key's columns in the partitions' order.
    RowFold {
        keys: Vec<String>,
        command: Box<Command>,
    },
    /// `$then` in command position inside a definition body: a
    /// parameter a quarq argument fills with its commands (design
    /// paper: Arguments); after `@|` the quarq's one command is
    /// read as the aggregate it names. Never survives substitution.
    Param { name: String, agg: bool },
    /// `| ${…}` inside a quarq template: an expansion in command
    /// position, filled with the commands its value brings when the
    /// literal is evaluated (design paper: the quasiquote); after
    /// `@|` the aggregate form of what it brings.
    Hole { hole: Hole, agg: bool },
    /// `| ,name` — the SESSION PUSH (spec: Capsa Operations, "Session
    /// memory", draft 166): the topic pushed under the name for the
    /// rest of the session; it gathers — one thread pushes its topic,
    /// several file the list of their topics — and the threads pass
    /// on untouched.
    SessionPush(String),
    /// `| %%(...)` — the named register view (`%.`) enriched with
    /// the given fields: register fields first in the `%.` layout,
    /// the args after in written order, an arg overriding a
    /// register field that shares its name. The call carries the
    /// record convention, normalized to `rec`.
    RecordWith(FnCall),
    /// `| .%(...)` / `| .name%(...)` — build the record and push it
    /// in one step, anonymous or named, the topic set to the record
    ///; `.%%(...)` builds the enriched register view
    /// instead. The operand spelling `.name(%(...))` cannot exist: a
    /// record constructor in operand position would ride its first
    /// field as the topic, so the push carries the
    /// constructor itself.
    RecordPush {
        name: Option<String>,
        call: FnCall,
        enriched: bool,
    },
    /// `| ...` — the spread: fork a list topic into one thread per
    /// element (Cypher's UNWIND). Core syntax, not a command — it
    /// computes nothing, it changes how many threads exist. Null
    /// forks to nothing; a non-list scalar passes through; a record
    /// passes whole. The outer form `| ...?` differs in exactly one
    /// case: where the plain spread would fork to nothing (null or
    /// an empty list), it emits ONE thread with a null topic — the
    /// row-multiplying half of OPTIONAL MATCH / LEFT JOIN.
    Spread { outer: bool },
    /// `| .%` — the fields push: the topic is a record, and each of
    /// its fields is pushed as a named regula — the mirror image of
    /// `%.`, which reads the named regulae as a record. (`| .`
    /// pushes the record as ONE regula; the bare `.%` spreads it.)
    FieldsPush,
    /// `| /path…` — a navigation command: resume navigation from each
    /// thread's node (or from `^` / a `(name)` mark), fanning out
    /// into one thread per result with registers and marks carried
    /// forward — the pipeline spelling of a path continuation. The
    /// steps behave in every respect (predicates, marks, groups,
    /// the navigation-predicate scope law) as if written in the
    /// path. Legal only in navigation mode — no live topic; after a
    /// projection, a push (`| .`) pushes the topic and navigation
    /// resumes. A trailing projection moves the thread to scalar
    /// mode exactly like a branch projection. Refused under `@|`
    /// and `$|`: steps are per-thread.
    Nav(Branch),
    /// `$| command` — the map pipe, the scope-dual of `@|`: where
    /// `@|` hands its command ALL topics at once (the context), `$|`
    /// hands it ONE element at a time, within the topic — per
    /// thread, threads unchanged. `$| f` maps, `$| [cond]` filters
    /// elements (`$_` = the element; a comprehension's WHERE),
    /// `$| [a..b]` slices. Null maps to null; a non-list topic is
    /// a singleton; an expanding inner command flattens.
    MapPipe(Box<Command>),
    /// `.v(body){N}` — a quantified push: the push
    /// applied to the context again and again, each round reading
    /// the previous round's values (the snapshot rule) and pushing
    /// one more regula on the same capsa — the iteration loop.
    /// `{N}` runs exactly N rounds; `{m;n}` at least m, then stops
    /// at a fixpoint (a round that repointed no name and changed
    /// no topic) or at n; `{m;}` likewise up to the quantifier
    /// bound.
    Repeat {
        command: Box<Command>,
        min: usize,
        max: Option<usize>,
    },
}

/// What a quantifier knows of the read it encloses (rulings
/// 2026-11-21: "How about $iter?", "$iter for the innermost
/// iteration counter … and all outer ones named in order $iter2,
/// $iter3", "move $steps, $total, $costs off the edge", "Let's use
/// @total"). The iteration is a quantified walk's or a quantified
/// push's; the other three are a walk's alone. A `$` word is one
/// value and the `@` word a list: the totals under every brace are
/// `@total`. None takes a unit of its own: the unit trait converts
/// the one total as it converts any held value (`$total<_h>`), and
/// a unit in the list's brackets keeps the total of its dimension
/// (`@total[<_h>]`). Until 0.73 a walk's four were read off the
/// edge accessor (`$-:round`, `$-:steps`, `$-:total`, `$-:costs`),
/// and a push had no counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkFact {
    /// `$iter`: the repetition being made, one for the first; zero
    /// at the start of a walk that admits no repetition.
    Iter,
    /// `$steps`: the steps the walk has taken.
    Steps,
    /// `$total`: under a budget, the weight folded so far.
    Total,
    /// `@total`: the total under every brace, in brace order.
    Totals,
}

impl WalkFact {
    /// The word after the sigil.
    pub fn word(self) -> &'static str {
        match self {
            WalkFact::Iter => "iter",
            WalkFact::Steps => "steps",
            WalkFact::Total | WalkFact::Totals => "total",
        }
    }

    /// The sigil: `$` for a fact that is one value, `@` for the list.
    pub fn sigil(self) -> char {
        match self {
            WalkFact::Totals => '@',
            _ => '$',
        }
    }

    /// The spelling at a level: `$iter`, `$iter2`, `@total`.
    pub fn spelling(self, level: usize) -> String {
        match level {
            0 | 1 => format!("{}{}", self.sigil(), self.word()),
            n => format!("{}{}{n}", self.sigil(), self.word()),
        }
    }

    /// What a name after `$` spells: the fact and its level. The
    /// word alone is level one; the word and a number from two that
    /// level. `Err` holds the refusal for a word that is one of the
    /// three with a number that is none (`$iter1`, `$iter0`,
    /// `$iter02`); `Ok(None)` any other name.
    pub fn of_name(name: &str) -> Result<Option<(WalkFact, usize)>, String> {
        for fact in [WalkFact::Iter, WalkFact::Steps, WalkFact::Total] {
            if let Some(level) = Self::level_of(name, fact)? {
                return Ok(Some((fact, level)));
            }
        }
        Ok(None)
    }

    /// What a name after `@` spells: the list of the totals at a
    /// level, `@total` the nearest quantifier's and `@total2` the
    /// one around it. `Err` holds the refusal for a number that is
    /// none; `Ok(None)` any other name.
    pub fn list_of_name(name: &str) -> Result<Option<usize>, String> {
        Self::level_of(name, WalkFact::Totals)
    }

    /// The level a name gives a fact: the fact's word alone is one,
    /// the word and a number from two that number.
    fn level_of(name: &str, fact: WalkFact) -> Result<Option<usize>, String> {
        let Some(rest) = name.strip_prefix(fact.word()) else {
            return Ok(None);
        };
        if !rest.chars().all(|c| c.is_ascii_digit()) {
            return Ok(None);
        }
        if rest.is_empty() {
            return Ok(Some(1));
        }
        match rest.parse::<usize>() {
            Ok(n) if n >= 2 && !rest.starts_with('0') => Ok(Some(n)),
            _ => Err(format!(
                "'{s}{name}': the nearest quantifier is '{s}{w}', the one around it \
                 '{s}{w}2', and so on outward",
                s = fact.sigil(),
                w = fact.word()
            )),
        }
    }

    /// The edge fact that spelled this until 0.73, after `$-:`.
    pub fn retired_key(self) -> &'static str {
        match self {
            WalkFact::Iter => "round",
            WalkFact::Totals => "costs",
            other => other.word(),
        }
    }
}

/// A row literal's key: the text, and whether it was quoted (a
/// quoted key stays text where a bare one reads as the literal it
/// spells, `%(1 = …)`, `%(2013-01-01 = …)`).
///
/// The parser passes both to the row's reader in a single value.
/// (The quoting was a NUL written at the head of the name, which
/// every reader had to remember to take off.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowKey {
    pub text: String,
    pub quoted: bool,
}

impl RowKey {
    /// A key written bare, or named by the item it stands for.
    pub fn bare(text: impl Into<String>) -> Self {
        RowKey {
            text: text.into(),
            quoted: false,
        }
    }

    /// The key as it is written: in quotes where it was quoted
    /// (`"2013-01-01" = 5`), bare otherwise.
    pub fn written(&self) -> String {
        if self.quoted {
            crate::value::quarb_string(&self.text)
        } else {
            self.text.clone()
        }
    }
}

/// One item of a row literal: named or positional.
pub type RowItem = (Option<RowKey>, Operand);

/// The core property names (spec: Core Properties), reserved on the
/// adapter level: `:name` refuses with a pointer to `:name`.
pub const CORE_KEYS: &[&str] = &[
    "name",
    "id",
    "index",
    "depth",
    "parent-name",
    "parent-id",
    "parent-index",
    "n-children",
    "n-descendants",
    "n-siblings",
    "traits",
    "is-leaf",
    "is-root",
    "is-first-child",
    "is-last-child",
    "is-top-level",
    "is-non-tree",
    "name-path",
    "index-path",
    "id-path",
    "path",
    "source",
    "instant",
    "dpid",
    "claim",
    "provenance",
    "origin",
    "elided",
    "%provenance",
    "@provenance",
    "%origin",
    "@origin",
    "node-digest",
    "ancestry-digest",
    "subtree-digest",
];

/// A reference into a thread's register (spec: The Capsa). The
/// register is one sequence of regulae, values and node references
/// alike, under one name pool; the reads below number and view the
/// two kinds apart: the value side (`$.`, `@.`, `%.`, `%..`) sees
/// the regulae that are not references, the node side (`$$.`,
/// `@@.`, `%%.`, `%%..`) the references. A name reads whatever was
/// pushed under it last.
#[derive(Debug, Clone)]
pub enum RegRef {
    /// `$,name` — the session memory's value under the name (spec:
    /// Capsa Operations, "Session memory", draft 166).
    Session(String),
    /// `%,` — the whole session memory as a record.
    SessionRecord,
    /// `$.` — the latest value regula.
    Top,
    /// `$.N` — the N-th value regula (1-based, references not
    /// counted).
    Index(usize),
    /// `$.-N` — the N-th value regula counted back from the latest
    /// (`$.-1` is `$.`, `$.-2` the penultimate, also `$..`).
    Back(usize),
    /// `$.name` — the latest regula under the name, whatever its
    /// kind (a reference reads as its locator).
    Named(String),
    /// `@.` — the value regulae in the order of the pushes, as a list.
    Whole,
    /// `%.` — the *named* view of the values, as a record: one
    /// field per name, in first-push order, carrying the latest
    /// value pushed under that name. Unnamed regulae are invisible
    /// to it (they stay reachable positionally).
    Record,
    /// `%.*` — the FULL value view, as a record: the named regulae
    /// exactly as `%.` renders them, plus every anonymous value
    /// regula keyed `.N` by its value position (the same number
    /// `$.N` recalls it by). `.` cannot head a push name, so the
    /// keys cannot collide — names themselves MAY be numeric (the
    /// pivot macro writes data-valued column names). Spelled `%%.`
    /// before draft 153 and `%..` before draft 163.
    FullRecord,
    /// `@@.` — the node references in the order of the pushes, as a list.
    NodeWhole,
    /// `%%.` — the named view of the references: the latest
    /// reference per name, as a record.
    NodeRecord,
    /// `%%.*` — the full node view: the named references plus the
    /// anonymous ones keyed `.N` by their reference position
    /// (`%%..` before draft 163).
    NodeFullRecord,
}

/// A simple command: `name` or `name(operand; …)`.
#[derive(Debug, Clone)]
pub struct FnCall {
    pub name: String,
    pub args: Vec<Arg>,
    /// Written at the head of an expression or in a subcontext body,
    /// where no pipe fills the stdin slot (spec: The stdin slot,
    /// ruling 2026-11-02): the first operand fills it when the
    /// operands reach the parameters, the seed otherwise.
    pub headless: bool,
}

impl FnCall {
    /// The `--of=expr` / `-o=expr` option of a reducing aggregate
    /// (spec: Aggregating Pipe, draft 164): the expression read on
    /// each item of the input in turn before the reduction.
    pub fn of_expr(&self) -> Option<&Operand> {
        self.args.iter().find_map(|a| match a {
            Arg::Opt {
                name,
                value: Some(e),
            } if name == "--of" || name == "-o" => Some(e),
            _ => None,
        })
    }

    /// The call without its `--of` option, for the reduction itself.
    pub fn without_of(&self) -> FnCall {
        FnCall {
            headless: self.headless,
            name: self.name.clone(),
            args: self
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { name, .. } if name == "--of" || name == "-o"))
                .cloned()
                .collect(),
        }
    }
}

/// A template expansion (design paper: the quasiquote is a quarq
/// with expansions): the hole's text as written and its expression,
/// parsed at the definition and evaluated when the literal is, in
/// the scope the literal stands in. Its kind is the position it
/// stands at; a name position holds the hole in the name itself,
/// spelled by [`hole_name`].
#[derive(Debug, Clone)]
pub struct Hole {
    pub text: String,
    pub expr: Box<Operand>,
    /// The hole's place in the template's list: two holes may be
    /// written alike (`.${$_}(… ${$_} …)`) and fill apart.
    pub index: usize,
}

/// The reserved spelling of a hole standing where a name stands —
/// a push, a step matcher, a property key: `\u{1}`, the hole's index
/// in the template's list, `\u{1}`, and its text. No written name
/// begins with the control character.
pub fn hole_name(index: usize, text: &str) -> String {
    format!("\u{1}{index}\u{1}{text}")
}

/// The hole a name position holds — its index in the template's
/// list and its text — if the name is one.
pub fn name_hole(name: &str) -> Option<(usize, &str)> {
    let rest = name.strip_prefix('\u{1}')?;
    let (index, text) = rest.split_once('\u{1}')?;
    Some((index.parse().ok()?, text))
}

/// A binder's name as written in a macro's own template (design
/// paper: Hygiene): `\u{2}` and the name, so the graft can tell a
/// template-born binder from one an argument brought. Stripped at
/// the graft, never run, never printed.
pub fn template_name(name: &str) -> String {
    format!("\u{2}{name}")
}

/// The name a template-born binder was written with, if the name
/// carries the template mark.
pub fn template_bare(name: &str) -> Option<&str> {
    name.strip_prefix('\u{2}')
}

/// A private binder's name as the reader keeps it (the user's ruling
/// of 2026-11-25: a binder written with the fragment sigil after its
/// dot, `.&t`, read `$.&t`, rounded `.=t` and `(.=t)`; a mark `.&m`
/// read `$$.&m`, rounded `((=m))`): `\u{4}` and the written name.
/// No argument invites it, and it takes a fresh name whatever the
/// invocation spells: per expansion in a macro's template, per
/// splice in a `def`'s body, per literal in any other quarq, where
/// it is the quarq's local. The mark stays in the fresh name, so a
/// private binder is known as one after it is named.
pub const PRIVATE: char = '\u{4}';

/// Whether a binder's name is a private one, at any stage.
pub fn is_private_name(name: &str) -> bool {
    name.contains(PRIVATE)
}

/// Whether a private binder still waits for its fresh name.
pub fn awaits_fresh_name(name: &str) -> bool {
    template_bare(name).unwrap_or(name).starts_with(PRIVATE)
}

/// A private binder's name as it was written, without its sigil,
/// in a text that holds it at any stage (`\u{4}t`, or the fresh
/// `\u{3}1\u{3}\u{4}t`, alone or after a recall's `$.`): the fresh
/// number and the private mark out. What reflection gives for the
/// name beside its `private` property.
pub fn written_private(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\u{3}') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match after.split_once('\u{3}') {
            Some((number, tail)) if number.chars().all(|c| c.is_ascii_digit()) => rest = tail,
            _ => {
                out.push('\u{3}');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace(PRIVATE, "")
}

/// A fresh name for a template-born binder nobody invited (design
/// paper: renamed unless invited): `\u{3}`, the expansion's number,
/// `\u{3}` and the written name. Consistent across one expansion,
/// absent from `%.` and `#.`, present in `%.*` and `#.*`, skipped by
/// ordinalal recalls.
pub fn fresh_name(name: &str, expansion: usize) -> String {
    format!("\u{3}{expansion}\u{3}{name}")
}

/// A binder's name as it was written, whatever stage it is held at:
/// a template's mark, a fresh name's number and a private binder's
/// mark off (`\u{3}1\u{3}\u{4}t` is `t`). What a record's field is
/// called where a recall names it: `%($.&t)` is `%(t = …)`.
pub fn written_name(name: &str) -> &str {
    let mut rest = template_bare(name).unwrap_or(name);
    // (a name made fresh inside a macro that another macro's quarq
    // invokes bears a number for each expansion, the outer one
    // first: `%($.v)` there was `%("\u{3}1\u{3}v" = …)`)
    while let Some((_, tail)) = fresh_parts(rest) {
        rest = tail;
    }
    rest.strip_prefix(PRIVATE).unwrap_or(rest)
}

/// A fresh name's outermost number and what stands after it.
fn fresh_parts(name: &str) -> Option<(&str, &str)> {
    let (number, tail) = name.strip_prefix('\u{3}')?.split_once('\u{3}')?;
    (!number.is_empty() && number.chars().all(|c| c.is_ascii_digit())).then_some((number, tail))
}

/// Whether a name is a fresh one.
pub fn is_fresh_name(name: &str) -> bool {
    name.starts_with('\u{3}')
}

/// A binder's name as shown: a fresh name as the written name and
/// its expansion's number joined by a middle dot (`t·1`), a
/// template-marked one bare, any other as it is. A name made fresh
/// in a macro that another macro's quarq invokes was made fresh
/// twice, and shows both numbers in the order of the expansions,
/// `v·1·3`: the two keep apart what two invocations of either macro
/// push. (It showed the inner mark raw and in quotes,
/// `."\u{3}1\u{3}v·3"`.)
pub fn display_name(name: &str) -> String {
    let mut numbers: Vec<&str> = Vec::new();
    let mut rest = template_bare(name).unwrap_or(name);
    while let Some((number, tail)) = fresh_parts(rest) {
        numbers.push(number);
        rest = tail;
    }
    let mut shown = rest.strip_prefix(PRIVATE).unwrap_or(rest).to_string();
    for number in numbers.iter().rev() {
        shown.push('·');
        shown.push_str(number);
    }
    shown
}

/// Where a trait written on a value belongs: the pointer of the
/// refusal of `::year<int>` standing where a value does. A trait
/// declares a field where the field is made, and the refusal shows
/// that spelling, `%(year<int> = ::year)`. (It said "cast a value
/// with int(::year)": the type's word written as a command, and no
/// command stands under a type's name. A text reads as a number
/// through `| number`, which the numeric types are told of.)
pub(crate) fn declare_the_field(read: &Operand, typing: &crate::Typing) -> String {
    let Some(declared) = typing.declared() else {
        return String::new();
    };
    let name = auto_field_name(read).map_or_else(|| "name".to_string(), display_name);
    let numeric = matches!(
        declared,
        crate::ColumnType::Integer | crate::ColumnType::Float
    );
    format!(
        "; declare it where the field is made, '%({name}{} = {})'{}",
        typing.spelling(),
        crate::syntax::unparse::operand(read),
        if numeric {
            " (a text reads as a number through '| number')"
        } else {
            ""
        }
    )
}

/// The window of a windowed push, `[span][condition]` (ruling
/// 2026-11-25): the span of the neighbours' offsets, and the
/// condition that keeps of them those it holds for, so that the body
/// is fed these alone. The condition is read as a step's predicate
/// is: a node read and `$_` in it are the neighbour's, a recall the
/// thread's own.
#[derive(Debug, Clone)]
pub struct Window {
    pub span: Span,
    pub cond: Option<PredExpr>,
}

/// The neighbours a windowed push feeds its body, by their offsets
/// from the thread in the context's order (ruling 2026-11-25).
/// Offset 0 is the thread itself: a span holds the thread when it
/// includes 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// `[-1]` — the ONE thread at the offset, fed to the body as a
    /// plain value: its topic the body's topic, its node the body's
    /// node, null and nowhere at the edge (as `v[1]` is an item).
    One(i64),
    /// `[-1..1]`, `[..0]`, `[0..]`, `[..]` — the threads at the
    /// offsets from the first to the last, an open end running to
    /// the context's edge; what exists, at an edge. The body's topic
    /// is the list of their topics (as `v[1..1]` is a list of one).
    Range(Option<i64>, Option<i64>),
}

impl Span {
    /// The span as written between its brackets.
    pub fn spelling(&self) -> String {
        let end = |e: &Option<i64>| e.map_or_else(String::new, |n| n.to_string());
        match self {
            Span::One(n) => n.to_string(),
            Span::Range(a, b) => format!("{}..{}", end(a), end(b)),
        }
    }

    /// The span a text spells, or what it should have been.
    pub fn parse(text: &str) -> Result<Span, String> {
        let wrong = || {
            format!(
                "'[{text}]' is no span: a windowed push takes the neighbours' offsets from the \
                 thread, one ('[-1]') or a range with either end open ('[-1..1]', '[..0]', \
                 '[0..]', '[..]'); 0 is the thread itself"
            )
        };
        let offset = |t: &str| t.trim().parse::<i64>().map_err(|_| wrong());
        let end = |t: &str| {
            if t.trim().is_empty() {
                Ok(None)
            } else {
                offset(t).map(Some)
            }
        };
        match text.split_once("..") {
            Some((a, b)) => Ok(Span::Range(end(a)?, end(b)?)),
            None => offset(text).map(Span::One),
        }
    }
}

/// One command operand: a literal, a value expression evaluated
/// per thread against its node (the key of a keyed aggregate like
/// `sort_by(::age)`), or a range (`substr(2..4)`, `first(..3)`,
/// either end optional).
#[derive(Debug, Clone)]
pub enum Arg {
    /// `${…}` where a record field or a call argument stands inside
    /// a quarq template: a sequence expansion, one argument per
    /// value reached (design paper: the quasiquote).
    Hole(Hole),
    /// A record field's key that is no text (spec: Record, draft
    /// 166): `%(1 = "a"; 2013-01-01 = 5)`, the value of the field
    /// following it, as a text key's `Lit(Str)` does.
    Key(Value),
    Lit(Value),
    Expr(Operand),
    Range(Option<i64>, Option<i64>),
    /// A named option of the call (`csv(";")` carries its
    /// delimiter as `delimiter`), typed rather than a marker
    /// string a consumer has to recognise.
    Named {
        name: String,
        value: Value,
    },
    /// An option of a simple command, spelled as in the shell in
    /// the one option segment that closes the parentheses
    /// (`upper(-i)`, `sort(::name; --locale=ru)`): the name as
    /// written with its dashes, and the value `=` bound to it (a
    /// switch has none). The void option `-=` opens a segment and
    /// is not kept.
    Opt {
        name: String,
        value: Option<Operand>,
    },
    /// `%(@(a; b) = @(1; 2))`, `%($.k = $.v)` — the pairwise fields
    /// (spec: the record constructor): a list of names on the left
    /// of `=` takes a list of values pairwise, in order, among the
    /// ordinary fields in the order written.
    Pairs {
        keys: Operand,
        values: Operand,
    },
}

/// The refusal of a range open on one side where a value stands
/// (spec: par:ranges: a range of values is two integers glued
/// around the dots; the open forms are the index's and the ordinal
/// predicate's). One text for the evaluator and for the reader of a
/// field's value.
pub const OPEN_RANGE_AS_VALUE: &str = "a range open on one side stands in brackets, where it \
     names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds";

/// The name a list read asks for, `:@marks` (spec: The Table, "List
/// columns"): the key under the list sigil, where it is none of a
/// value's own layers (`:@provenance`, `:@origin`, which the same
/// spelling reads and no list column is named after).
pub fn list_read_key(key: &str) -> Option<&str> {
    key.strip_prefix('@')
        .filter(|name| !name.is_empty() && !matches!(*name, "provenance" | "origin"))
}

/// Whether a list column's name stands bare after the list sigil,
/// `:@marks`, `:@2`, `:@_x`: letters, digits, `_` and `-`, begun by
/// a letter, a digit or an underscore (the lexer's rule for the
/// name after the sigil). Any other is quoted there, `:@"my tags"`.
pub fn bare_after_list_sigil(name: &str) -> bool {
    let mut cs = name.chars();
    matches!(cs.next(), Some(c) if c.is_alphanumeric() || c == '_')
        && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// The field name an expression carries on its own, for `record(...)`
/// auto-naming: the projection's key (`::href` → `href`,
/// `/a/b::c` → `c`, `:name` → `name`, `:::tag` → `tag`). Computed
/// expressions and bare paths carry none and need an explicit name.
pub fn auto_field_name(op: &Operand) -> Option<&str> {
    if let Operand::Invoking(inner) | Operand::Position(inner) | Operand::Driver(inner) = op {
        return auto_field_name(inner);
    }
    // a recall by name names the field as the name was written: a
    // private binder without its mark, a fresh name without its
    // number (the key was the name as the engine holds it, control
    // characters and all: `%($.&t)` in a quarq printed `%("1t" = …)`)
    if let Operand::Recall(RegRef::Named(n)) = op {
        return Some(written_name(n));
    }
    // `:title` — a record's field derives its name as a projection
    // does: `group(:title)`, `%(:title, 'n', 1)`; a projector
    // (the head's `= %(:A; :B)`) by its bare key likewise.
    if let Operand::Field { name, .. } = op {
        return Some(name);
    }
    if let Operand::Typed { inner, .. }
    | Operand::InUnit { inner, .. }
    | Operand::InOffset { inner, .. }
    | Operand::InType { inner, .. } = op
    {
        return auto_field_name(inner);
    }
    if let Operand::Lit(crate::Value::Projection { key, .. }) = op {
        return Some(key);
    }
    // (a list read names its field as the plain read does, `:@tags`
    // the field `tags`: the sigil is the read's, no part of the name)
    if let Operand::ValueMeta { key, .. } = op {
        return Some(list_read_key(key).unwrap_or(key));
    }
    // `<-link:.v` — an attached regula derives its name as a
    // recall does.
    if let Operand::PeerReg {
        reg: RegRef::Named(n),
        ..
    } = op
    {
        return Some(written_name(n));
    }
    // (a field is named by the word, as `$STEPS` names `STEPS`)
    if matches!(op, Operand::ThreadOrdinal) {
        return Some("THREAD");
    }
    if matches!(op, Operand::GroupOrdinal) {
        return Some("thread");
    }
    if matches!(op, Operand::ThreadCount) {
        return Some("NTHREADS");
    }
    if matches!(op, Operand::GroupCount) {
        return Some("nthreads");
    }
    if matches!(op, Operand::LocalOrdinal) {
        return Some("ord");
    }
    if let Operand::WalkFact { fact, .. } = op {
        return Some(fact.word());
    }
    if matches!(op, Operand::StepsTaken) {
        return Some("STEPS");
    }
    if let Operand::Edge { projection } | Operand::Edges { projection } = op {
        return Some(match projection {
            Some(Projection::Property(Some(k))) => k,
            _ => {
                if matches!(op, Operand::Edge { .. }) {
                    "edge"
                } else {
                    "edges"
                }
            }
        });
    }
    let projection = match op {
        Operand::Rel { projection, .. } | Operand::Ctx { projection, .. } => projection.as_ref(),
        _ => None,
    }?;
    match projection {
        Projection::Property(Some(k)) => Some(k),
        Projection::CoreMeta(k) | Projection::AdapterMeta(k) => Some(k),
        Projection::Property(None) => None,
    }
}

/// Whether an item of a record constructor that carries no name of
/// its own can answer a node: a path or a context read with no
/// projection (`/albums/1`, `->album`, `$$.M`, `$$1`), or the topic.
/// Such an item is read as all of the node's property projections,
/// each naming itself (ruling 2026-11-18). A literal, an arithmetic,
/// a call can answer none, and still need a key.
pub fn node_item(op: &Operand) -> bool {
    match op {
        Operand::Rel {
            projection: None, ..
        }
        | Operand::Ctx {
            projection: None, ..
        }
        | Operand::Topic => true,
        Operand::Invoking(inner) | Operand::Position(inner) | Operand::Driver(inner) => {
            node_item(inner)
        }
        _ => false,
    }
}

impl Operand {
    /// Whether the operand is a path that walks and projects: one
    /// whose glued brackets and fields are read on each node it
    /// reaches ([`Operand::RelRead`]). A projection read on the
    /// thread's own node (`::tags[1]`) is one value, and its brackets
    /// read inside it either way.
    pub(crate) fn reads_each_node(&self) -> bool {
        matches!(
            self,
            Operand::Rel {
                steps,
                projection: Some(_),
                anchor,
            } if !steps.is_empty() || !matches!(anchor, Anchor::Current)
        )
    }
}

/// A projection turning the node context into scalar values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Projection {
    /// `::name` (a named property) or `::` (the default projection).
    Property(Option<String>),
    /// `:key` — a core field, the fields the engine gives every node.
    CoreMeta(String),
    /// `:::key` — adapter-defined metadata.
    AdapterMeta(String),
}

/// One element of a navigation path: a plain step, a parenthesized
/// path-pattern group (alternation + quantifier), or — inside a
/// group — a breadcrumb push.
#[derive(Debug, Clone)]
pub enum PathElem {
    /// `$col` glued to a path inside a definition body (`^/row$col`):
    /// a parameter the argument's form continues the walk with — a
    /// projection, steps — or, holding a quarq, ends the branch and
    /// follows it with the quarq's commands (design paper: the
    /// quasiquote, a parameter bare in a template). Never survives
    /// substitution.
    Param(String),
    /// `${…}` where a path element stands inside a quarq template:
    /// filled with steps, a predicate refining the element before
    /// it, or a projection ending the branch (design paper: the
    /// quasiquote).
    Hole(Hole),
    /// `.name` (bare, node context) — mark the current node in the
    /// thread's mark array, under `name` when one is given; a bare
    /// `.` marks anonymously (the slot is still `((.N))`-addressable,
    /// and `((.))`/`((@))` see it). A name is an identifier or a
    /// quoted string — positions number themselves. Not a step:
    /// navigation continues from the same node.
    Mark(Option<String>),
    Step(Step),
    Group(Group),
    /// `.(body)` / `.name(body)` inside a path pattern: evaluate the
    /// body from the path's current node (with `$-` in scope after
    /// an edge step), reduce to a scalar, and push it onto the
    /// expansion path's register. A pattern that pushes yields one
    /// result per path, the register carried into the result thread.
    Push {
        name: Option<String>,
        body: PushBody,
    },
}

/// A pattern push's body: a navigating sub-query (reduced like a
/// subcontext), or a plain value expression.
#[derive(Debug, Clone)]
pub enum PushBody {
    Query(Box<Query>),
    Expr(Operand),
}

/// `( alt | alt | … ) quant reach` — a path-pattern group. A set
/// walk (an open quantifier with a floor of at most one, under all
/// matches or the proximal reach, no push or mark inside) reaches
/// each node once, at the fewest rounds, and runs to its fixpoint;
/// every other group is an exact walk over acyclic walks: within one
/// expansion path no node is visited twice (the start node
/// included), the rounds capped by the ceiling the quantifier
/// writes, by the quantifier bound where it writes none, and the
/// paths in flight by the frontier bound.
#[derive(Debug, Clone)]
pub struct Group {
    /// Alternative subpaths (at least one, each non-empty). Each
    /// repetition takes the union over the alternatives.
    pub alts: Vec<Vec<PathElem>>,
    pub quant: Quant,
    /// The braces stacked after the first (spec: Def. Walk, the
    /// braces stack): each a condition of its own — its own weight,
    /// cost function and bounds — a walk admitted when every brace admits it;
    /// the reach selector after the predicates belongs to the last.
    pub more: Vec<Quant>,
    /// `[...]` conditional predicates on the group's matches,
    /// applied per repetition count BEFORE reach — so
    /// `(...)+[P]?` is "the proximal satisfying P" (a shortest
    /// path search, stopping at the first tier with a survivor).
    /// Ordinal predicates are refused (no ordering across
    /// tiers). Mirrors the axis rule: matcher before reach.
    pub predicates: Vec<Predicate>,
    /// `<...>` trait filters on the group's matches, tested with
    /// the predicates (before reach): `(>token){2}<word>` is the
    /// second next token when it is a word. Multiple clauses are
    /// ANDed together.
    pub traits: Vec<TraitClause>,
    /// `?` / `!` after the quantifier: keep only the matches at the
    /// smallest / largest repetition count. Default keeps all.
    pub reach: Reach,
    /// The reach selectors written directly after the braces before
    /// the last, `{…}?{…}[P]?` (ruling 2026-11-10, a reach selector
    /// per brace): one per brace of the stack but the last, in the
    /// braces' order, `Reach::All` where a brace has none; empty
    /// where none is written. The last brace's selector is `reach`
    /// and selects first; each earlier brace that carries one then
    /// selects among the walks still tied, from right to left. A
    /// brace without one orders nothing.
    pub selectors: Vec<Reach>,
}

/// `{m,n}`-style repetition. `max` is `None` for the open-ended
/// forms, which the quantifier bound limits at execution (a walk
/// with edges left at the bound is refused, never cut); a written
/// ceiling stands above the bound.
/// A plain group is `{1,1}`; `+` is `{1,}`; `*` is `{0,}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quant {
    pub min: usize,
    pub max: Option<usize>,
    /// The cost function the brace names before its bounds, `{abs:2_km;3_km}`
    /// (spec: Def. Cost Function): the fold of the legs' weights the
    /// bounds measure; `None` is the signed sum.
    pub function: Option<CostFunction>,
    /// A budget instead of a count (spec: The budget quantifier):
    /// `{;100_km}`, `{10_km;100_km}`, `{2_h;}` — the floor and the
    /// ceiling as written, quantities the walk sums an edge weight
    /// against — or the star unit `{*_km}`, the dimension named and
    /// no bound. With a budget `min` is 0 and `max` is `None`.
    pub budget: Option<Budget>,
}

/// The refusal of a second brace of one dimension, in one wording
/// at the parse and at the walk (a unit the run declares resolves
/// only at the walk, where the same check runs on the bases).
pub(crate) fn two_braces_of(dimension: &str) -> String {
    format!("two braces measure {dimension}: one brace per dimension, each a condition of its own")
}

/// A budget quantifier's bounds, as written: each a signed quantity
/// literal (`100_km`, `2_h`, `-200_m`), resolved at the walk under
/// the run's declared units; an absent bound is no bound (ruling
/// 2026-11-07: the formalia's `a ≤ c ≤ b`, either side absent). The
/// star-unit brace `{*_km}` / `{min:*_m}` (ruling 2026-11-08) names
/// the dimension and the printing unit alone, both bounds absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    pub floor: Option<String>,
    pub ceiling: Option<String>,
    /// The star unit, `km` of `{*_km}`, when the brace names its
    /// dimension without bounds.
    pub unit: Option<String>,
}

/// A cost function (spec: Def. Cost Function, ruling 2026-11-07): how the
/// legs' weights x_i of a brace's weight fold into the walk's cost
/// under it. `Sum` is the signed sum, the unnamed default; `Abs` Σ|x|
/// (total variation), `Rise` Σ max(x, 0) (total ascent), `Fall`
/// Σ max(−x, 0) (total descent, positive), `Max` and `Min` the
/// extreme leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostFunction {
    Sum,
    Abs,
    Rise,
    Fall,
    Max,
    Min,
}

impl CostFunction {
    /// The rule a brace names, or `None` for a name that is no rule.
    pub fn parse(name: &str) -> Option<CostFunction> {
        Some(match name {
            "abs" => CostFunction::Abs,
            "rise" => CostFunction::Rise,
            "fall" => CostFunction::Fall,
            "max" => CostFunction::Max,
            "min" => CostFunction::Min,
            _ => return None,
        })
    }

    /// The rule's name as written in the brace.
    pub fn name(self) -> &'static str {
        match self {
            CostFunction::Sum => "",
            CostFunction::Abs => "abs",
            CostFunction::Rise => "rise",
            CostFunction::Fall => "fall",
            CostFunction::Max => "max",
            CostFunction::Min => "min",
        }
    }

    /// The cost after one more leg of weight `w`, from the cost so far
    /// (`None` before the first leg).
    pub fn fold(self, so_far: Option<f64>, w: f64) -> f64 {
        match (self, so_far) {
            (CostFunction::Sum, c) => c.unwrap_or(0.0) + w,
            (CostFunction::Abs, c) => c.unwrap_or(0.0) + w.abs(),
            (CostFunction::Rise, c) => c.unwrap_or(0.0) + w.max(0.0),
            (CostFunction::Fall, c) => c.unwrap_or(0.0) + (-w).max(0.0),
            (CostFunction::Max, None) => w,
            (CostFunction::Max, Some(c)) => c.max(w),
            (CostFunction::Min, None) => w,
            (CostFunction::Min, Some(c)) => c.min(w),
        }
    }
}

/// One navigation step.
#[derive(Debug, Clone)]
pub struct Step {
    pub axis: Axis,
    pub matcher: Matcher,
    /// The name algebra (spec: Name algebra): designators joined
    /// by `&&`, `||` and a leading `!`, in CNF. On a crosslink step
    /// it is the label selection, `->(a && !b)`, read over the
    /// labels; on every other axis it reads the node's name,
    /// `/(*.rs && !test_*)`, the complement among the step's own
    /// candidates. Empty when the matcher alone names the step; the
    /// matcher is `Any` when it is set.
    pub labels: Vec<LabelClause>,
    /// `<...>` trait filters. Multiple clauses are ANDed together.
    pub traits: Vec<TraitClause>,
    /// `[...]` predicates. All must pass.
    pub predicates: Vec<Predicate>,
    /// Whether the incoming arrow was written by its alias, the
    /// glued `-:name`. A spelling: the step walks as `<-name` does
    /// and prints as it, and one reader asks, the run where the step
    /// is evaluated on no node, to name the negation the glued
    /// minus most likely meant (NOT_A_NODE).
    pub rounded: bool,
}

/// A `[...]` filter on a step.
#[derive(Debug, Clone)]
pub enum Predicate {
    /// `[n]` — keep the `n`-th node (1-based; negative counts from
    /// the end, `[-1]` is the last) of the step's result list from
    /// one source node, as filtered by the predicates to its left.
    /// Ordinal among the step's results, *not* sibling position —
    /// that is spelled `[:index = n]`. Out of range selects
    /// nothing.
    Index(i64),
    /// `[a..b]`, `[a..b..s]`, `[a..]`, `[..b]` — a range of ordinals
    /// (rulings 2026-11-24). Closed, it is the numbers it lists, from
    /// the first bound toward the second, by the stride where one is
    /// written: each is looked up as `Index` looks one up and
    /// answered in that order, so `[3..1]` is the third, the second,
    /// the first, and `[2..-2]` the second, the first, nothing for
    /// the zero, the last and the one before it. A number that names
    /// nothing answers nothing; a stride that points away from the
    /// second bound lists nothing, as the range value's does. With
    /// one end omitted (`[2..]`, `[..3]`, `[..-2]`, `[-3..]`) it
    /// names a side of the list and not a number: from that ordinal
    /// to the end, or from the start to it, in the list's order. The
    /// third field is the stride, written between two bounds only.
    Range(Option<i64>, Option<i64>, Option<i64>),
    /// `[expr]` — keep nodes for which `expr` is truthy.
    Expr(PredExpr),
    /// `[2; 4; 5]`, `[1; 3..4; -1]` — a list of ordinals (spec: Ordinal
    /// Predicates): ordinals and ranges, each read as `Index` /
    /// `Range` and answered in the order written, as often as
    /// written (rulings 2026-11-24: "$_[3;1] should return @($_[3];
    /// $_[1])", "[1; 1] should return a list of two"). The items are
    /// `Index` and `Range`.
    Positions(Vec<Predicate>),
    /// `[@(2; 4; 5)]`, `[$.pos]`, `[$.n]` — brackets that look at no
    /// node: an expression of literals and registers alone, read at
    /// run time as an ordinal (an integer) or an ordinal list (a
    /// list of integers); any other value is taken for its
    /// truthiness.
    Computed(Operand),
    /// `[..$n]`, `[$a..$b]`, `[1..$n]` — a positional range inside a
    /// fragment's body with a parameter for a bound (spec: Fragments,
    /// call by name): resolved at the invocation to `Range`, each
    /// parameter bound to an integer literal, or refused naming the
    /// parameter. Never reaches evaluation.
    RangeForm(Bound, Bound),
}

/// One bound of a [`Predicate::RangeForm`]: open, an integer, or a
/// fragment parameter standing for one.
#[derive(Debug, Clone)]
pub enum Bound {
    Open,
    Int(i64),
    Param(String),
}

/// The place of a comparison among the comparisons of a run: a
/// number it is given when it is parsed, which every copy of it
/// keeps. What a run tells once for a comparison as written, and
/// what it counts for one, is kept under it.
///
/// (The place was the address of the comparison's left side. An
/// address names a place only while nothing is copied, and `map`
/// evaluates a copy of its body: the second `map` of a query got
/// its copy where the first one's had stood, two comparisons were
/// told as one, and a warning was lost to the looks the first had
/// spent. The review of 2026-12-17, values B3.)
///
/// The default is no place: a comparison built to be printed, which
/// no run reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Site(u32);

/// A place prints without its number: two parses of one text are
/// one tree as they print, and the parser's tests hold them so.
impl std::fmt::Debug for Site {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Site")
    }
}

impl Site {
    /// A place no other comparison has, with `links` places in all
    /// reserved from it: one for a comparison, one for each operator
    /// of a chain.
    pub fn fresh(links: usize) -> Site {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let links = u32::try_from(links.max(1)).unwrap_or(u32::MAX);
        Site(NEXT.fetch_add(links, Ordering::Relaxed))
    }

    /// The place of the comparison `i` of a chain, from zero.
    pub fn link(self, i: usize) -> Site {
        match self.0 {
            0 => self,
            n => Site(n.wrapping_add(i as u32)),
        }
    }

    /// The key the run's tallies keep this place under: zero where
    /// there is none.
    pub(crate) fn key(self) -> usize {
        self.0 as usize
    }
}

/// A boolean predicate expression.
#[derive(Debug, Clone)]
pub enum PredExpr {
    Or(Box<PredExpr>, Box<PredExpr>),
    And(Box<PredExpr>, Box<PredExpr>),
    Not(Box<PredExpr>),
    /// A comparison between two operands, with its place among the
    /// run's comparisons ([`Site`]).
    Compare(Operand, CmpOp, Operand, Site),
    /// A comparison chain `a R b S c …` (spec: Chains in
    /// Predicates): the conjunction of the adjacent comparisons,
    /// every operand evaluated once. Two or more operators. Its
    /// [`Site`] is its first comparison's, and the others follow it
    /// ([`Site::link`]).
    Chain(Vec<Operand>, Vec<CmpOp>, Site),
    /// A bare operand, taken for its truthiness (a structural path is
    /// truthy when it selects any node; a projection when its value is
    /// truthy).
    Truthy(Operand),
}

/// One segment of a pattern literal on `=` / `!=`:
/// quoted literal text and the glob star. The stars live outside
/// the quotes, so the quoted text is always literal and no escape
/// mechanism exists or is needed; strict alternation is enforced
/// by the parser (stars never touch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatSeg {
    Star,
    Lit(String),
}

/// One index of a value (spec: Indexing a Value): an ordinal
/// (1-based, negative from the end), a range, or a column's name.
#[derive(Debug, Clone)]
pub enum IndexSpec {
    At(i64),
    /// A range of ordinals, as [`Predicate::Range`] reads one:
    /// closed, the numbers it lists in their order, by the stride of
    /// the third field where one is written; one end omitted, a side
    /// of the value.
    Range(Option<i64>, Option<i64>, Option<i64>),
    Name(String),
    /// A list of ordinals: `v[2; 4; 5]`, the rows `t[@(2; 4)]`, each
    /// answered in the order written, as often as written.
    List(Vec<IndexSpec>),
    /// `[@(2; 4)]`, `[$.pos]`: an expression read when the value is
    /// indexed, an integer the ordinal, a list of integers the
    /// ordinal list; any other value a condition, judged once.
    Expr(Box<Operand>),
    /// `v[<_h>]` — the items of a list that are quantities of the
    /// unit's dimension, each as it is written (ruling 2026-11-21:
    /// "@total[<_h>]"): a condition that names no item, so the
    /// number a count brace holds is never kept. The unit's word
    /// without its underscore.
    Unit(String),
    /// `t[:A > 0]`, `v[$_ > 2]`, `t[nulls = 0]` — a condition on the
    /// rows of a table or the items of a list (spec: Indexing a
    /// Value, draft 166), each judged as the topic, as `| [cond]`
    /// judges them; the table keeps its header and index.
    Cond(Box<PredExpr>),
    /// Three or more written coordinates, `v[2; 4; 5]`: an ordinal
    /// list on a list or a record; a table has two coordinates and
    /// refuses (its listed rows are `t[@(2; 4; 5)]`).
    Coords(Vec<IndexSpec>),
}

/// The shape after the projection operator's colon: a constructor or
/// an expression (`@(…)`, `%(…)`, `(…)`, `$.proj`) whose value is
/// read on the base, or the `#(…)` form, the table of the named
/// columns (each item a bare projection or `name = expr`).
#[derive(Debug, Clone)]
pub enum ProjShape {
    Value(Box<Operand>),
    /// `/row::($.k)`, `/row::$.k`, `/row:::("ident")`: a key held
    /// after two or three colons (the user's ruling of 2026-11-29:
    /// "fill the gaps, including the computed key"). The colons give
    /// the level as before a written key, 2 the property and 3 the
    /// adapter's metadata, and the value, a text or a number, is the
    /// key read there. After one colon the held value may be a
    /// projector too, and stands under `Value`.
    Key {
        level: u8,
        key: Box<Operand>,
    },
    /// `#(:A; :B)`, `#(:A; :B; -i=:A)`: the columns, and the index
    /// option naming one of them (spec: The Table, "The index").
    Columns {
        items: Vec<(Option<String>, Operand)>,
        index: Option<Box<Operand>>,
        /// `-a|--autoindex` (ruling 2026-11-06): the rows' ordinals
        /// prepended as the index, as `| autoindex` does.
        autoindex: bool,
        /// `-c|--cast=:col<type>` (ruling 2026-11-06): the columns
        /// cast after the build, each a typed projector or a tuple.
        casts: Vec<Operand>,
    },
}

/// One row of a table literal: a list row, or a record row whose
/// items are named or positional.
#[derive(Debug, Clone)]
pub enum TableRow {
    List(Vec<Operand>),
    Record(Vec<RowItem>),
}

/// An operand: a value relative to the current node, or a literal.
#[derive(Debug, Clone)]
pub enum Operand {
    /// `${…}` where an operand stands inside a quarq template: a
    /// literal expansion — the value as a literal node, a reached
    /// form as the operand it is (design paper: the quasiquote).
    Hole(Hole),
    /// A pattern literal — `*"sub"*`, `"app"*`, `*".gz"`,
    /// `*"a"*"b"*` — legal only as the right operand of `=` / `!=`
    /// (the parser assembles it from a glued star/string chain and
    /// refuses it anywhere else). The stars are syntax, not data: a
    /// value containing `*` never globs.
    Pattern(Vec<PatSeg>),
    /// A path from the current node — descending, ascending, sideways,
    /// or across a crosslink — with an optional projection. Empty
    /// `steps` + a projection is a projection of the
    /// current node (`::size`); non-empty `steps` navigate first
    /// (`/address::city`). The anchor mirrors the branch anchor:
    /// `[:::short = ^/tags/*:::short]` compares against a set
    /// gathered elsewhere (existentially, like any multi-valued
    /// operand); `(name)`/`(N)`/`(.)` start from one marked node;
    /// `(@)`/`(@name)` union the values gathered from every
    /// matching mark. An unset anchor yields no values.
    Rel {
        steps: Vec<PathElem>,
        projection: Option<Projection>,
        anchor: Anchor,
    },
    /// A literal string or number.
    Lit(Value),
    /// An arithmetic combination of two operands, each contributing
    /// its first value; operands without a numeric reading make the
    /// result null (spec: Value Expressions and Arithmetic).
    Arith {
        op: ArithOp,
        left: Box<Operand>,
        right: Box<Operand>,
    },
    /// `a ++ b`, `a ++! b`, `a +@+ b` — concatenation (spec: Value
    /// Expressions, Concatenation): a binary operator at the
    /// additive level, the left side giving the shape — a list, a
    /// record, a table or a text; null on either side is null.
    Concat {
        mode: ConcatMode,
        left: Box<Operand>,
        right: Box<Operand>,
    },
    /// `%(…)` on the right of a concatenation: a row under the table
    /// literal's rules, its items positional by the left side's
    /// header or named, resolved at run time; on a record or a list
    /// a named row is the record it spells. Nowhere else an operand.
    Row(Vec<RowItem>),
    /// Unary minus.
    Neg(Box<Operand>),
    /// A negation written bare before an operator (`!::age > 18`,
    /// `!::n + 1`): `!` binds to the atom after it (the user's
    /// ruling of 2026-11-29: "Users will expect tight binding"), so
    /// the operand is the truth value of the atom, negated, and the
    /// operator stands between that boolean and its other side. The
    /// run tells a comparison that opens so (`NEGATED_OPERAND`: "I
    /// would not refuse it but give a warning"). A negation that
    /// stands alone (`[!::ok]`) stays the condition's own, and one
    /// written in parentheses, `(!::age) > 18`, a group: neither is
    /// this operand, and neither is told. The second field is the
    /// word the negation was written in where it was a word
    /// (`.not.`), for the line that quotes it; canonical text
    /// writes the sign.
    Not(Box<Operand>, Option<String>),
    /// A name written with its dollar inside an expansion's braces,
    /// `${$.n}`, `${$.2}`, `${$col}`, `${$THREAD}`, in a string or in
    /// a quarq: deprecated (the user's rulings of 2026-11-29:
    /// "deprecate ${$.n}"; "There is no double $ form in the shell,
    /// all those like "${$col}" should be deprecated"). It reads as
    /// the operand it holds, and the run tells the form that
    /// replaces it, once for each spelling
    /// (`INTERPOLATION_DEPRECATED`): `written` is the expansion as
    /// the query wrote it, `remedy` the rest of the line. Canonical
    /// text writes the form that replaces it.
    Doubled {
        written: String,
        remedy: String,
        inner: Box<Operand>,
    },
    /// A glued minus before a projector (`-::fare`): the
    /// descending marker on a sort key (spec: Keyed Aggregates) —
    /// the key descends whatever its type, and ascends under
    /// `--desc`. Anywhere else the negation, as `Neg`.
    Desc(Box<Operand>),
    /// `v:@(:id; 1)`, `v:%(n = :name)`, `t:#(:A; :B)`, `v:($.cols)`,
    /// `v:$.proj` — the projection operator (spec: The Projection
    /// Operator, draft 166): the constructor after a glued colon is
    /// applied to the value on its left — every projector in
    /// it, at any depth, replaced by its reading on that value (on
    /// each node, for a path), every other value kept. The `#`
    /// shape is the table of the named columns.
    Projected {
        base: Box<Operand>,
        shape: ProjShape,
    },
    /// `PATH::cite[2]`, `PATH::head:year`, `PATH::tags[!= "x"][1]`
    /// where the path is an operand (a record's field, a
    /// parenthesized group, a call's argument, a predicate's
    /// operand): the brackets and fields glued to what the path
    /// projects are read on EACH node the path reaches, on that
    /// node's own value, standing on that node (spec: Indexing a
    /// Value; the user's ruling of 2026-11-27, "mend the bracket
    /// before the release"). `rel` is the path, an
    /// [`Operand::Rel`] with its projection; `reads` what follows
    /// it, each as the command the same read is over a pipe (`|
    /// $_[2]`, `| :year`), as the head of a query reads them. One
    /// value a node, as the path operand itself answers: compared
    /// one at a time, gathered as a list. The bracket after a
    /// parenthesis, `(PATH::cite)[2]`, reads what the group
    /// answers and is [`Operand::Index`].
    RelRead {
        rel: Box<Operand>,
        reads: Vec<Command>,
    },
    /// `REF::prop`, `REF::` — a property read through the node a
    /// value names (spec: reading through a reference, draft.191):
    /// the base's value is a node reference, or a list of them, and
    /// the projection is read on that node, as `:source::code` reads
    /// the source's code off the edges table.
    Through {
        base: Box<Operand>,
        projection: Projection,
    },
    /// `:props...` — the spread suffix on a record item: a list of
    /// projectors spread into the record's fields, each keyed
    /// by its bare key and read on the cursor (`%(:props...)` is what
    /// `| %` abbreviates).
    Spread(Box<Operand>),
    /// `-:Cabin` as an item of a projector, `t:#(:*; -:Cabin)`,
    /// `r:%(:*; -:Cabin)` (spec: Projection by the Glued Colon; the
    /// user's ruling AS144 of 2026-12-07): the column, or the field,
    /// that the star leaves out. It has no place of its own and
    /// stands only beside a `:*`. The two characters reach the
    /// parser as the reverse arrow's colon spelling, so the item is
    /// read where an item starts and its name ends it.
    MinusItem {
        name: String,
        /// Written with the list sigil, `-:@tags`: the item names a
        /// list column, as that column's projector does (spec: The
        /// Table, "List columns").
        list: bool,
    },
    /// `:Fare@{:Pclass}`, `:Fare@[-1..1]`, `:Fare@{:Pclass}[-1]` —
    /// the windowed read (spec: Table Construction, "Windowed
    /// reads"): the column over the rows around the row whose cell a
    /// bare read is. `keys` are the columns of the selector, the
    /// row's partition (none: the whole table); `span` the offsets
    /// counted from the row inside it, one offset a cell and a range
    /// a list (none: the partition whole).
    WindowedRead {
        column: String,
        keys: Vec<String>,
        span: Option<Span>,
    },
    /// `&::n` in a value's brackets, `::options[&::answer]` — the
    /// dereferenced projection (spec: Indexing a Value; the user,
    /// 2026-11-24: "we could make it work with an explicit syntax by
    /// dereferencing the projector: ::tags[&::n]"): the projection is
    /// read once, on the thread that holds the value, before any item
    /// is looked at, and its number is the ordinal the brackets pick
    /// by, a list of numbers an ordinal list. Written bare there,
    /// `::options[::answer]`, the same projection is a flag asked of
    /// each item. It stands in arithmetic and as a range's bound. In
    /// a condition of the brackets it is refused ("Yes, withdraw the
    /// condition case": a bare `::n` there reads the thread's node
    /// already, `v[$_ = ::n]`), and so is the form at a step and
    /// after a pipe ("Step's &: leave step form refused for now").
    Deref(Box<Operand>),
    /// The first argument of a reducing callee (`sum(/*::n)`): the
    /// values it reaches, gathered into one list as the command's
    /// input would be (spec: Value Expressions, draft 164); one
    /// value passes as it is. Transparent in reflection and unparse.
    Gathered(Box<Operand>),
    /// A parenthesized sub-expression used as a value; a boolean
    /// group in operand position is its truth value.
    Group(Box<PredExpr>),
    /// `$.name` / `$.` — a register recall as an operand. Null when
    /// no thread scope is in reach (e.g. navigation predicates).
    Recall(RegRef),
    /// `$_` — the topic: the current pipeline value.
    Topic,
    /// `_` — the cursor (spec: The Cursor): the record of the two
    /// cursor operands, `%(topic = $_; position = $$_)`; `_:topic`
    /// and `_:position` read as the sigils do, and `_::k` is refused
    /// (the position's property is `_:position::k` or `$$_::k`).
    Cursor,
    /// `base:name` — a field of a record value: the
    /// bottom rung of the colon ladder, a value's field below a
    /// node's property. A leading `:name` reads the topic's field:
    /// `bare` says the colon was written without its base (`:name`,
    /// the base the topic), where `$_:name` writes the topic out —
    /// alike everywhere but under a row in reach (ruling 2026-11-05:
    /// a table projector's expression item and `map`'s body read the
    /// bare `:name` as the row's cell, the written `$_` staying the
    /// table or the cell).
    Field {
        base: Box<Operand>,
        name: String,
        bare: bool,
    },
    /// `t[[label]]`, `t[[x; y]]`, `t[[a..b]]`, `r[[k]]` — the lookup
    /// by label (spec: Indexing a Value, draft 166): on an indexed
    /// table the rows carrying the label, on a record the field
    /// under the key, compared as values; a range takes both ends
    /// in. Where the single bracket counts ordinals.
    LabelIndex {
        base: Box<Operand>,
        labels: Vec<Operand>,
    },
    /// `:A<int>`, `::price<float>`, `<int>` — a typed projector
    /// (spec: Projectors, draft 166): a projection with its trait
    /// brackets, declaring the type of the field it names; `inner`
    /// is the projection as written (the topic alone under `map`'s
    /// bare trait body, `map(<int>; --to=:A)`). It stands only where
    /// a field is declared — a header item, a record key, a
    /// structured projector's item, `map`'s body — and is refused as
    /// a value.
    Typed {
        inner: Box<Operand>,
        typing: crate::value::Typing,
    },
    /// `::time<_h>` as a value — right of `=`, as an operand, as a
    /// body (spec: Projectors, the unit trait, ruling 2026-11-08):
    /// the inner's reading under the unit, convert's rule plus the
    /// minting of bare numbers, null where it does not read; the
    /// field, if any, stays undeclared. The same brackets on a
    /// declaring item are [`Operand::Typed`].
    InUnit { inner: Box<Operand>, unit: String },
    /// `::at<+02:00>` as a value right of `=` (spec: Projectors, the
    /// offset trait, ruling 2026-11-10), as the unit trait stands
    /// there: the inner's reading declared or displayed at the
    /// offset, in minutes east of UTC, null on what is no instant;
    /// the field stays undeclared.
    InOffset { inner: Box<Operand>, minutes: i16 },
    /// `a = ::x<int>` — a type on a read standing right of `=` in a
    /// record (ruling 2026-11-29: "A type stands on a read"): the
    /// value read under the type, null where it does not read, the
    /// key undeclared. Its own variant because [`Operand::Typed`]
    /// after a key is how the declared key, `a<int> = ::x`, is held;
    /// anywhere else a typed read is the `Typed` it was parsed as.
    InType {
        inner: Box<Operand>,
        ty: crate::ColumnType,
        /// The read as it was written, where the operand's own text
        /// is not it: the trait glued to the projection a path ends
        /// in, `/row::age<int>`, is held as a read of the topic, and
        /// what it tells (NOT_OF_TYPE) is told under `::age<int>`.
        site: Option<String>,
    },
    /// `base:key` — a value's provenance: the core-metadata rung
    /// after a register value or the topic, defined over the
    /// origins the value was read from (`source`, `instant`,
    /// `dpid`, `provenance`, `origins`, `elided`).
    ValueMeta { base: Box<Operand>, key: String },
    /// `X:.name`, `:.name`, `X:%.` — the node read (spec: Attached
    /// Regulae): the regula attached to the node `at` reaches under
    /// the name (`RegRef::Named`), or the record of everything
    /// attached there (`RegRef::Record`); `at` is a bare node
    /// operand (a path, a mark, the invoking position, a bound
    /// node), or `None` for the current node (`:.name` alone, also
    /// inside a predicate). One value per node reached, in context
    /// order, as the previous command left the attachments; a node
    /// with nothing attached under the name yields no value (null
    /// as a scalar, nothing to an aggregate).
    PeerReg {
        at: Option<Box<Operand>>,
        reg: RegRef,
    },
    /// `%+` — the record of the last match's named groups (Perl's
    /// `%+`); the empty record outside any match.
    NamedCaptures,
    /// `@(a; b; c)` — the list literal: each item
    /// contributes every value it yields, so `@(/tags/*::)` gathers
    /// a path's values into one list. `@()` is the empty list.
    List(Vec<Operand>),
    /// `#(...)` — the table literal (spec: The Table Kind): an
    /// optional header list of names, then rows, each a list
    /// (`@(1; 2)`, an array) or a record (`%("Braund"; 22)`, a
    /// frame; an unnamed item is positional in header order, a
    /// named one matches the header by name).
    Table {
        header: Option<Vec<String>>,
        /// The header's declarations (ruling 2026-11-06, a type rides
        /// the name): `#(@(n<int>; s); …)` declares column n; empty
        /// where no name carries a trait.
        declared: Vec<Option<crate::value::ColumnType>>,
        rows: Vec<TableRow>,
        /// Whether the header writes a path of levels,
        /// `#(@(bar:A; bar:B; baz); …)` (ruling 2026-11-10): the
        /// table's names are then paths. A quoted name is one name
        /// whatever it holds, `"Time (HH:MM)"`, and makes no level.
        levels: bool,
        /// The columns the header writes as LIST columns, with the
        /// list sigil, `#(@(t; :@marks<int>); …)` (spec: The Table,
        /// "List columns"), by the column's ordinal; empty where it
        /// writes none. Such a column is of lists: declared with its
        /// items' type it takes a single value for a list of one,
        /// and with none it is refused over single values.
        lists: Vec<bool>,
    },
    /// `@%(...)` — the record array (spec: List Construction):
    /// sugar over a list of records in the table literal's shape, a
    /// header list then one `%(...)` row per record, positional by
    /// the header or named; a name the header lacks extends it, null
    /// in every other row. A cell holds any value: no width is
    /// promised, the value is a plain list.
    RecordArray {
        header: Vec<String>,
        rows: Vec<Vec<RowItem>>,
    },
    /// `a..b`, `a..b..step` — the range (spec: the calculator's
    /// range): every integer from `a` to `b`, one value at a time,
    /// as a path yields its matches; `5..1` counts down; a step
    /// strides, and its sign is the direction: a step that points
    /// away from the second bound yields nothing. Bounds are integer
    /// literals or parenthesized expressions. A bound is absent in
    /// brackets alone, where a range open on one side names a side
    /// of what the brackets pick from (`[..($.n)]`, `[($.n)..]`,
    /// ruling 2026-11-24); as a value such a range is refused.
    Range {
        from: Option<Box<Operand>>,
        to: Option<Box<Operand>>,
        step: Option<Box<Operand>>,
    },
    /// `value[i]`, `value[a..b]`, `table[i; j]` — brackets glued to a
    /// value expression index the value (spec: Indexing a Value): on
    /// a list the item or the sublist, on a table the row, the rows,
    /// or with a second index the cell, a column slice, a row slice
    /// or a sub-table. Brackets on a path step stay the predicate.
    Index {
        base: Box<Operand>,
        rows: IndexSpec,
        cols: Option<IndexSpec>,
    },
    /// `$THREAD` — the ordinal of the thread at the top of the
    /// query, a global read wherever a thread stands (ruling
    /// 2026-11-23; `$ORD` in 0.73, `$ord` and `$ordinal` before).
    /// After a pipe it is the thread's number in the context. At a
    /// step it is the ordinal of the thread taking the step. Inside
    /// parentheses, a group or a subcontext, and in a join condition
    /// it is the ordinal of the thread that entered, at every step
    /// and after a pipe inside, and through parentheses inside
    /// parentheses it stays the top thread's. Ephemeral order (it
    /// changes with every sort, filter, and group), unlike the stable
    /// tree fact `:index`.
    ThreadOrdinal,
    /// `$thread` — the ordinal among the threads that parentheses
    /// have in flight, a group or a subcontext, counted from one for
    /// each thread that entered (ruling 2026-11-23): a subcontext's
    /// own threads, one on its first step; inside a group the walks
    /// of one repetition, the exact walk's, under a count and under
    /// a cost budget alike. With no parentheses around it, it is
    /// refused when the query is parsed (`syntax::local_ordinal`).
    GroupOrdinal,
    /// `$NTHREADS` — how many threads the query's context holds, the
    /// number `$THREAD` runs up to (the user's ruling of 2026-12-01:
    /// "$NTHREADS (= count(@_))"). It reads the context, so it is
    /// read where the context stands, after a pipe, and it holds the
    /// stream as `@_` does. Inside parentheses it stays the count of
    /// the context at the top of the query, as `$THREAD` stays the
    /// top thread's ordinal.
    ThreadCount,
    /// `$nthreads` — how many threads the parentheses around the
    /// read have in flight, the number `$thread` runs up to: what
    /// `(@_ | count)` answers there. With no parentheses around it,
    /// it is refused when the query is parsed.
    GroupCount,
    /// `$ord` — the ordinal within a construct (ruling 2026-11-23),
    /// where `$THREAD` is the thread's. Inside a condition in brackets
    /// it numbers what the condition is asked of, as a number
    /// written in the same brackets counts them: at a step the nodes
    /// the step reached from one origin and the predicates to its
    /// left kept, on a value its items, after a pipe the threads.
    /// Inside a map pipe's command it numbers the items. It
    /// reads the nearest of these around it; with none the query is
    /// refused when it is parsed (`syntax::local_ordinal`).
    LocalOrdinal,
    /// `$iter`, `$steps`, `$total`, `@total` — a fact of a
    /// quantifier that encloses the read (rulings 2026-11-21; see
    /// [`WalkFact`]). `level` counts the enclosing quantifiers from
    /// the nearest, one for the innermost: `$iter` is level one,
    /// `$iter2` the quantifier around it, a walk or a quantified
    /// push alike.
    WalkFact { fact: WalkFact, level: usize },
    /// `$STEPS` — the steps the thread has taken since the query
    /// began (ruling 2026-11-21): every step one, a deep step too,
    /// a quantified walk's steps with them, across pipes and into a
    /// subcontext's body; 0 before any step; refused after an
    /// aggregation, where a thread stands for many paths. A global
    /// of the language, in capitals as `$THREAD` is; the walk's own
    /// count is `$steps`.
    StepsTaken,
    /// `$name` — a fragment parameter, legal only inside a `def`
    /// body; expansion replaces it with the invocation's argument
    /// form. Never reaches the executor.
    Param(String),
    /// `$1` … `$9` — a regex capture: the group captured by the last
    /// successful `=~` match in a per-thread predicate command. Null until
    /// a filter has matched (and in navigation predicates, where no
    /// thread exists).
    Capture(usize),
    /// `$$__` — the invoking position (spec: The Cursor): the
    /// position at the last query-body invocation, the opener's
    /// node, held through the body's steps and rebound by a deeper
    /// query body; with an optional relative path and projection
    /// (`$$__::prop`, `$$__/child::x`); null at the top level. The
    /// only reach out of a scope: there is no scope stack and no
    /// stepping out per doubled sigil. Spelled `_` before draft 153.
    Invoking(Box<Operand>),
    /// `$$_` — the position (spec: The Cursor): the node the thread
    /// stands on, the candidate inside a predicate or a join
    /// condition, with an optional relative path and projection
    /// (`$$_::prop`, `$$_/child`); bare, a reference to the node.
    Position(Box<Operand>),
    /// `$$0` — the driver of the enclosing correlation, inside its
    /// join condition (a parse-time refusal anywhere else), with an
    /// optional relative path and projection; bare, a reference.
    Driver(Box<Operand>),
    /// `$-` — the arrived-by edge: the crosslink step the current
    /// thread most recently walked. Bare, it reads as the edge's
    /// label; projected (`$-::prop`), as the edge's own property
    /// (adapter-provided). Null where no edge has been walked — an
    /// edge-step's own predicates and pattern commands after an edge
    /// step are the defined scopes.
    Edge { projection: Option<Projection> },
    /// `@_` — the context's topics as a list, the plural of `$_`:
    /// every thread of the command's INPUT (the snapshot rule — a
    /// command is the transition, so "the context" during its
    /// evaluation is what it received). Null where no context
    /// exists (navigation predicates). Rounded `(*_)`.
    Topics,
    /// `@@_` — the context's positions as node references, the
    /// plural of `$$_`; a glued projection (`@@_::prop`) maps over
    /// them. Rounded `((*_))`.
    Positions { projection: Option<Projection> },
    /// `#.` / `#.*` / `##.` / `##.*` — the context as a table: one
    /// row per thread in context order, one column per named value
    /// regula (`#.`, as `%.` names them) or per every regula (`#.*`,
    /// the anonymous ones as `.N`, as `%.*` names them); `node` the
    /// reference face. A view built when read, columns typed by the
    /// table rule (spec: Context Accessors). `#*` and `##*` before
    /// draft 163.
    Matrix { node: bool, full: bool },
    /// `#_` — the context table (spec: The Cursor): one row per
    /// thread in context order, the columns `topic` and `position`,
    /// so `#_:topic` is `@_` and `#_:position` is `@@_`; the
    /// aggregate input, beside `_` the cursor record.
    CtxTable,
    /// The seed of a subcontext body: the enclosing thread as the
    /// control operator that feeds the body hands it to a command
    /// — the topic (`$_`) on its node, the register readable. It
    /// stands only as the head of a headless body pipeline:
    /// `.n(cc)` is `Piped { Seed, [cc] }`, a command applied to
    /// the seed exactly as `| cc` applies to its input.
    Seed,
    /// `(expr | f @| g ...)` — an operand with a pipe tail. Command
    /// semantics mirror the pipeline exactly: each value rides a
    /// pseudo-thread (the enclosing node and register, the value as
    /// topic) through the ordinary command machinery. `@|` aggregates
    /// the threads it is handed, a list held in one thread being one
    /// thread as at the top level (ruling 2026-11-22; the spread
    /// `| ...` opens it). Pushes and subcontexts refuse (a pipe
    /// inside an expression transforms a value; pushes belong to
    /// real threads).
    Piped {
        expr: Box<Operand>,
        commands: Vec<Command>,
    },
    /// `v&$.f`, `v&$.f!`, `v&$.f!!` — the sigil glued to a value
    /// applies the held quarq to it (spec: Quarqs, the held quarq's
    /// recalls): the pipe form `v | &$.f` as one operand, the suffix
    /// the recall's (`!` the closure, `!!` the photograph).
    Apply {
        base: Box<Operand>,
        reg: RegRef,
        shot: Option<bool>,
    },
    /// `now()` — the invocation instant (spec: The Temporal
    /// Fragment, Determinism): one timeline point bound by the
    /// runner BEFORE evaluation begins, denoted identically by
    /// every occurrence in the query, displayed as UTC. The only
    /// nullary call operand; evaluation itself never reads a
    /// clock, and the runner lets the caller pin it (`qua --now`).
    Now,
    /// `(cond ? then : else)` — the conditional, parenthesized
    /// only (like every boolean-bearing operand). The condition is
    /// a full predicate expression, decided by truthiness; only the
    /// taken branch evaluates. Branches parse the conditional rule
    /// themselves, so chains need no inner parens:
    /// `(a < 1 ? 'low' : a < 10 ? 'mid' : 'high')`.
    Cond {
        cond: Box<PredExpr>,
        then: Box<Operand>,
        other: Box<Operand>,
    },
    /// `a ?? b` — the null default (spec: The Conditional, "The null
    /// default"): `a` unless it is null, then `b`; null alone is
    /// tested, so false, 0 and "" stay. The left side evaluates once,
    /// the right only when needed; `a ?? b ?? c` groups to the right.
    /// Below arithmetic and comparison, above the conditional.
    Coalesce {
        left: Box<Operand>,
        right: Box<Operand>,
    },
    /// `@-` — ALL the edges that reached this thread on the walk's
    /// final step, as a list (the sigil law: `$` one, `@` all). Bare,
    /// the labels; projected (`@-::prop`), each edge's property.
    /// Aggregated, never forking: a node reached by three crossings
    /// keeps one thread whose `@-` has three elements. Empty where
    /// the walk's last element was not a step.
    Edges { projection: Option<Projection> },
    /// `"text ${expr} text"` — an interpolated string: text segments
    /// and holes, each hole an expression evaluated in the current
    /// scope and spliced as text (null splices as empty).
    Interp(Vec<InterpSeg>),
    /// `(x ?= k1 ? r1 : k2 ? r2 : else)` — the switch: the
    /// scrutinee is evaluated once and compared against each arm's
    /// test in order (equality by the standard coercion; a regex
    /// arm tests `=~` instead); the first hit's result is the
    /// value, only that branch evaluating. The final expression —
    /// the first not followed by `?` — is the required else.
    Match {
        scrutinee: Box<Operand>,
        /// (test, is-regex, result) per arm, in document order.
        arms: Vec<(Operand, bool, Operand)>,
        other: Box<Operand>,
    },
    /// A correlation context reference, optionally navigated and
    /// projected: `$*N/child::proj` descends from the `N`-th prior
    /// context's bound node before projecting, exactly as `Rel` does
    /// from the current node. `index` is `None` for the current node
    /// (`$*`); empty `steps` projects the bound node in place
    /// (`$*1::limit`).
    Ctx {
        index: Option<usize>,
        steps: Vec<PathElem>,
        projection: Option<Projection>,
    },
}

/// One segment of an interpolated string.
#[derive(Debug, Clone)]
pub enum InterpSeg {
    Text(String),
    Expr(Operand),
    /// `${expr:?}` / `${expr:?message}` — the strict expansion (ruling
    /// #34): refuses when the hole would splice nothing, with the
    /// optional message. Bash's own spelling for "error if unset".
    Strict(Operand, Option<String>),
    /// `${expr:-fallback}` — the default hole:
    /// `default(expr, fallback)`, bash-faithfully spelled. The
    /// fallback is a full value expression — quote a literal.
    Default(Operand, Operand),
}

/// An arithmetic operator (spec: Value Expressions and Arithmetic).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `-.` — the monus, truncated subtraction (ruling 2026-11-21):
    /// `a -. b` is `a - b` where that is zero or more, and zero where
    /// it would be negative, a quantity's zero in its unit; null
    /// where a side is null, as arithmetic has it. Spaced on both
    /// sides like `-`, at its precedence. An ordinal computed with
    /// it stops at the edge: `@_[$THREAD -. 2]` is ordinal 0, null, in
    /// the first two threads.
    Monus,
    /// `*`
    Mul,
    /// `div` — always a float.
    Div,
    /// `idiv` — integer division, truncating toward zero.
    IDiv,
    /// `mod` — remainder; the sign follows the dividend.
    Mod,
    /// `x` — the matrix product (spec: The matrix): between a matrix
    /// (an array of one numeric type) and a vector (a list of
    /// numbers), and nowhere else; a reserved word of the value
    /// grammar.
    MatMul,
}

impl ArithOp {
    /// The operator as written.
    pub fn symbol(self) -> &'static str {
        match self {
            ArithOp::Add => "+",
            ArithOp::Sub => "-",
            ArithOp::Monus => "-.",
            ArithOp::Mul => "*",
            ArithOp::Div => "div",
            ArithOp::IDiv => "idiv",
            ArithOp::Mod => "mod",
            ArithOp::MatMul => "x",
        }
    }

    /// The operator a spelling names: the inverse of
    /// [`ArithOp::symbol`], so what the reflection writes of a node
    /// the constructor reads back.
    pub fn from_symbol(spelling: &str) -> Option<ArithOp> {
        [
            ArithOp::Add,
            ArithOp::Sub,
            ArithOp::Monus,
            ArithOp::Mul,
            ArithOp::Div,
            ArithOp::IDiv,
            ArithOp::Mod,
            ArithOp::MatMul,
        ]
        .into_iter()
        .find(|op| op.symbol() == spelling)
    }
}

/// The concatenation operators (spec: Concatenation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConcatMode {
    /// `++` — a right side of the left's own shape merges, anything
    /// else is appended as one element; a text takes the right
    /// side's text; a record's duplicate field is refused.
    Merge,
    /// `++!` — records only: the right side's field replaces the
    /// left's.
    Overwrite,
    /// `++?` — the mirror of `++!` (ruling 2026-11-18): the left
    /// side's field stays, and the right side brings only the names
    /// the left lacks.
    Keep,
    /// `+@+` — lists only: the right side goes in as one item
    /// whatever it is.
    Item,
}

impl ConcatMode {
    /// The operator as written.
    pub fn symbol(self) -> &'static str {
        match self {
            ConcatMode::Merge => "++",
            ConcatMode::Overwrite => "++!",
            ConcatMode::Keep => "++?",
            ConcatMode::Item => "+@+",
        }
    }
}

/// A comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Match,
    NotMatch,
    /// `*=` — the left value contains the right as a substring.
    Contains,
    /// `!*=` — the negation of `*=` as one operator (ruling
    /// 2026-11-23): true wherever the substring test is false, a
    /// null on either side among those cases, as `!(a *= b)` is.
    NotContains,
    /// `<<=` — the left value lies within the right (spec:
    /// Containment): a member of a list or a range, an instant or a
    /// period inside a period.
    Within,
    /// `>>=` — the mirror: the left value contains the right.
    Encloses,
    /// `!<<=` — the negation of `<<=` as one operator (ruling
    /// 2026-11-21), as `!=` stands beside `=`: true wherever the
    /// containment is false, a null on either side among those cases.
    NotWithin,
    /// `!>>=` — the negation of `>>=`.
    NotEncloses,
    /// `><=` — the two sides overlap (the user's ruling of
    /// 2026-12-09, AS222, by lang's relay: "intersection means
    /// overlap. if there is a single value that is contained on
    /// both sides, that is true"): two lists that share an item, two
    /// periods that share an instant, a list beside a period where
    /// an item lies within it; one value stands as a list of one.
    Meets,
    /// `!><=` — the negation of `><=`.
    NotMeets,
    /// `!<` — the negation of `<` as one operator (the user's ruling
    /// of 2026-11-29: "all comparison operators should have a
    /// negative form as well"; `a !op b` is `!(a op b)`): true
    /// wherever the ordering does not hold, a null on either side
    /// and a pair with no order among those cases. So it is not
    /// `>=`, which holds for neither.
    NotLt,
    /// `!<=` — the negation of `<=`.
    NotLe,
    /// `!>` — the negation of `>`.
    NotGt,
    /// `!>=` — the negation of `>=`.
    NotGe,
}

impl CmpOp {
    /// The operator as written, in its canonical spelling: the one
    /// table of it, which the printer, the reflection and the
    /// parser's pointers read (each had its own).
    pub fn symbol(self) -> &'static str {
        match self {
            CmpOp::Eq => "=",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
            CmpOp::Match => "==",
            CmpOp::NotMatch => "!==",
            CmpOp::Contains => "*=",
            CmpOp::NotContains => "!*=",
            CmpOp::Within => "<<=",
            CmpOp::Encloses => ">>=",
            CmpOp::NotWithin => "!<<=",
            CmpOp::NotEncloses => "!>>=",
            CmpOp::Meets => "><=",
            CmpOp::NotMeets => "!><=",
            CmpOp::NotLt => "!<",
            CmpOp::NotLe => "!<=",
            CmpOp::NotGt => "!>",
            CmpOp::NotGe => "!>=",
        }
    }

    /// The operator that holds wherever this one does not, and the
    /// other way: `!=` for `=`, `!>` for `>`, `>` for `!>`. (An
    /// equality's negative is the inequality, which differs from the
    /// negated equality on a side of several values alone.)
    pub fn negative(self) -> CmpOp {
        match self {
            CmpOp::Eq => CmpOp::Ne,
            CmpOp::Ne => CmpOp::Eq,
            CmpOp::Lt => CmpOp::NotLt,
            CmpOp::Le => CmpOp::NotLe,
            CmpOp::Gt => CmpOp::NotGt,
            CmpOp::Ge => CmpOp::NotGe,
            CmpOp::NotLt => CmpOp::Lt,
            CmpOp::NotLe => CmpOp::Le,
            CmpOp::NotGt => CmpOp::Gt,
            CmpOp::NotGe => CmpOp::Ge,
            CmpOp::Match => CmpOp::NotMatch,
            CmpOp::NotMatch => CmpOp::Match,
            CmpOp::Contains => CmpOp::NotContains,
            CmpOp::NotContains => CmpOp::Contains,
            CmpOp::Within => CmpOp::NotWithin,
            CmpOp::NotWithin => CmpOp::Within,
            CmpOp::Encloses => CmpOp::NotEncloses,
            CmpOp::NotEncloses => CmpOp::Encloses,
            CmpOp::Meets => CmpOp::NotMeets,
            CmpOp::NotMeets => CmpOp::Meets,
        }
    }

    /// The ordering a negated ordering negates: `<` for `!<`, and
    /// so on; `None` for every other operator.
    pub fn negated_ordering(self) -> Option<CmpOp> {
        match self {
            CmpOp::NotLt => Some(CmpOp::Lt),
            CmpOp::NotLe => Some(CmpOp::Le),
            CmpOp::NotGt => Some(CmpOp::Gt),
            CmpOp::NotGe => Some(CmpOp::Ge),
            _ => None,
        }
    }

    /// The operator a spelling names: the inverse of
    /// [`CmpOp::symbol`], so what the reflection writes of a node
    /// the constructor reads back.
    pub fn from_symbol(spelling: &str) -> Option<CmpOp> {
        [
            CmpOp::Eq,
            CmpOp::Ne,
            CmpOp::Lt,
            CmpOp::Le,
            CmpOp::Gt,
            CmpOp::Ge,
            CmpOp::Match,
            CmpOp::NotMatch,
            CmpOp::Contains,
            CmpOp::NotContains,
            CmpOp::Within,
            CmpOp::Encloses,
            CmpOp::NotWithin,
            CmpOp::NotEncloses,
            CmpOp::Meets,
            CmpOp::NotMeets,
            CmpOp::NotLt,
            CmpOp::NotLe,
            CmpOp::NotGt,
            CmpOp::NotGe,
        ]
        .into_iter()
        .find(|op| op.symbol() == spelling)
    }
}

/// One `<...>` trait filter. Alternatives inside it are ORed; a
/// node passes if it has at least one.
///
/// A trait is atomic: a sequence of segments joined by colons
/// (`tag:pandas`, `category:Guides`), tested by exact name. The
/// only wildcards are whole segments (spec: Traits): `.` stands
/// for one segment and `*` for a run of one or more, so `<tag:.>`
/// is a two-segment trait of the tag namespace, `<tag:*>` any
/// trait under it at any depth, `<*:draft>` draft under any
/// namespace, `<.>` any unnamespaced trait, `<*>` any trait at
/// all. Neither sign is ever part of a segment: `head*` and
/// `v1.2` stay literal names.
#[derive(Debug, Clone)]
pub struct TraitClause {
    pub alts: Vec<String>,
}

/// Whether a trait literal carries a segment wildcard — a whole
/// segment that is `.` or `*`. Such an alternative is tested
/// against the node's trait list, never pushed to an index.
pub fn trait_has_wildcard(alt: &str) -> bool {
    alt.trim_start_matches('!')
        .split(':')
        .any(|seg| seg == "." || seg == "*")
}

/// Whether a trait pattern matches a trait name segment by
/// segment: `.` takes exactly one segment, `*` one or more,
/// anything else its own text.
pub fn trait_pattern_matches(pattern: &str, name: &str) -> bool {
    fn go(pat: &[&str], name: &[&str]) -> bool {
        match (pat.split_first(), name.split_first()) {
            (None, None) => true,
            (None, Some(_)) | (Some(_), None) => false,
            (Some((&"*", rest)), Some(_)) => (1..=name.len()).any(|k| go(rest, &name[k..])),
            (Some((&".", rest)), Some((_, tail))) => go(rest, tail),
            (Some((p, rest)), Some((n, tail))) => p == n && go(rest, tail),
        }
    }
    let pat: Vec<&str> = pattern.split(':').collect();
    let segs: Vec<&str> = name.split(':').collect();
    go(&pat, &segs)
}

impl TraitClause {
    /// Whether a node satisfies this clause. A leading `!` negates
    /// a literal (impossible in a real trait name, so the marker
    /// cannot collide). A literal runs through the adapter's
    /// `has_trait`, which may honour aliases; a segment wildcard
    /// (`*`, `tag:.`, `*:draft`) runs over `traits`, the node's
    /// own list — so `*` matches any node with a trait and `!*` a
    /// traitless one.
    pub fn matches_with(&self, traits: &[String], has: impl Fn(&str) -> bool) -> bool {
        self.alts.iter().any(|alt| {
            let (neg, lit) = match alt.strip_prefix('!') {
                Some(lit) => (true, lit),
                None => (false, alt.as_str()),
            };
            let hit = if trait_has_wildcard(lit) {
                traits.iter().any(|t| trait_pattern_matches(lit, t))
            } else {
                has(lit)
            };
            hit != neg
        })
    }
}

/// One conjunct of a name algebra — `/(*.rs && !test_*)`,
/// `->(a && !b)`, spec: Name algebra — its alternatives OR'd, each
/// a designator (a name, a glob, a regex), negated or not. A step's
/// clauses are ANDed, as a trait's are. On a crosslink step the
/// selection reads the labels a crosslink carries together:
/// `(a && b)` is one crosslink labeled both ways. `*` is any
/// label or name, so `!*` selects nothing.
#[derive(Debug, Clone)]
pub struct LabelClause {
    pub alts: Vec<LabelAlt>,
}

/// One alternative of a [`LabelClause`].
#[derive(Debug, Clone)]
pub struct LabelAlt {
    pub neg: bool,
    pub matcher: Matcher,
}

impl LabelClause {
    /// Whether a crosslink carrying `labels` satisfies the clause.
    pub fn matches(&self, labels: &[String]) -> bool {
        self.alts.iter().any(|a| {
            let hit = labels.iter().any(|l| a.matcher.matches(l));
            hit != a.neg
        })
    }
}

impl Axis {
    /// A crosslink axis: the step's matcher and name algebra read
    /// the edge labels, not the node's name.
    pub fn is_link(&self) -> bool {
        matches!(self, Axis::OutLink | Axis::InLink | Axis::BothLink)
    }
}

/// The direction a step moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Axis {
    /// `/` — immediate children.
    Child,
    /// `//`, `//?`, `//!` — descendants at any depth.
    Descendant(Reach),
    /// `*//` — the universal search: every node of the arbor,
    /// the root and its descendants in document order, then the
    /// nodes outside the tree in the adapter's order. Written
    /// only as the head of a branch; it takes no reach.
    Universal,
    /// `^\` — the metadata step: from the root to what stands beyond
    /// it, an arbor's metadata, the nodes outside the tree that hang
    /// on no other node (in a text a note, a scheme, a span), in the
    /// adapter's order. It visits no node of the tree. Written only
    /// as the head of a path, the root's anchor with it.
    Metadata,
    /// `\` — the immediate parent.
    Parent,
    /// `\\`, `\\?`, `\\!` — ancestors at any distance.
    Ancestor(Reach),
    /// `>` — the next sibling.
    NextSibling,
    /// `<` — the previous sibling.
    PrevSibling,
    /// `>>`, `>>?`, `>>!` — following siblings at any distance
    /// (all matches / proximal / distal match), in document
    /// order.
    FollowingSiblings(Reach),
    /// `<<`, `<<?`, `<<!` — preceding siblings at any distance,
    /// in document order; the proximal (`?`) is the latest one
    /// before the node.
    PrecedingSiblings(Reach),
    /// `->` — outgoing crosslink; the step's matcher matches the edge
    /// label, not the target's name.
    OutLink,
    /// `<-` — incoming crosslink; the matcher matches the edge label.
    InLink,
    /// `--` — either-direction crosslink: the union of `->` and
    /// `<-` under one matcher. The headless member of the arrow
    /// family — an edge followed without asserting its direction;
    /// on typed data (a value node vs. the rows referencing it)
    /// only one direction usually exists, so the spelling drops
    /// the direction claim the data never needed.
    BothLink,
    /// `~` — the navop star, the wildcard of the operator slot: every
    /// edge touching the position, a tree edge or a crosslink, either
    /// direction, keeping the far ends whose edge matches the name —
    /// a child's or the parent's name, a crosslink's label: `~x` ≡
    /// `(/x|\x|->x|<-x)`, `~*` every edge. Siblings are an order, not
    /// edges, so it never walks `>` or `<`.
    Any,
    /// `~~`, `~~?`, `~~!` — the deep navop star: the walk over every
    /// edge ending at a matching one, as `//name` is to `/name`.
    AnyDeep(Reach),
    /// `::prop-->label` — resolve a cross-reference (the glued name
    /// is the reference label): the adapter maps
    /// `(node, property, label)` to a target node. With no property
    /// (`//a-->`, the bare arrow) the adapter names the node's own
    /// reference property — an html anchor's `href`.
    Resolve {
        property: Option<String>,
        label: Option<String>,
    },
    /// `<--label(SCOPE::prop)` — reverse resolution, the inverse of
    /// `-->`: every node whose `prop` resolves to the current node
    /// ("what points here?"). The argument names the referring
    /// nodes' property and, by its scope path, where to look; with
    /// no property, each candidate's own reference property; `::*`
    /// any property (a scope is then required). Bare `<--` takes the
    /// whole arbor, which an adapter must open to the walk.
    ReverseResolve {
        label: Option<String>,
        /// The scope path, root-anchored; `None` is the whole arbor.
        scope: Option<ScopePath>,
        property: RefProp,
    },
    /// `::a=>(SCOPE::b)` — the value match: the nodes of SCOPE whose
    /// `b` equals the current node's `a`, plain equality of two named
    /// properties, no resolution function, neither a key. One
    /// spelling in both directions; a 1-to-many step.
    ValueMatch {
        property: String,
        scope: Option<ScopePath>,
        target: String,
    },
}

/// A root-anchored scope path inside an arrow's argument. Two
/// scopes are equal when they are spelled alike.
#[derive(Debug, Clone)]
pub struct ScopePath(pub Vec<PathElem>);

impl ScopePath {
    /// The scope as the canonical query text — what a model's
    /// `index SCOPE::prop;` declaration is matched against.
    pub fn text(&self) -> String {
        self.0.iter().map(crate::syntax::unparse::elem).collect()
    }
}
impl PartialEq for ScopePath {
    fn eq(&self, other: &ScopePath) -> bool {
        self.text() == other.text()
    }
}
impl Eq for ScopePath {}

/// Which property of a candidate a reverse resolution consults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefProp {
    /// `(::y)` — the named property.
    Named(String),
    /// `(SCOPE::*)` — any property the candidate has.
    Any,
    /// Omitted — the candidate's own reference property.
    Default,
}

/// For descendant/ancestor axes, which matches to keep by distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// All matches at any distance.
    All,
    /// `?` — only the proximal match(es) (minimum distance).
    Proximal,
    /// `!` — only the distal match(es) (maximum distance).
    Distal,
}

/// How a step selects among candidate nodes by name.
#[derive(Clone)]
pub enum Matcher {
    /// A literal name (`src`, `main.rs`).
    Name(String),
    /// A glob over the name (`*.rs`, `data.*`).
    Glob(GlobMatcher),
    /// A `~(...)` regex over the name.
    Regex(Regex),
    /// `*` — any name.
    Any,
    /// `.` inside a path pattern — matches any step name (the pattern
    /// dot wildcard; unnamed nodes included, like `*`).
    Dot,
}

impl Matcher {
    /// Whether `name` satisfies this matcher.
    pub fn matches(&self, name: &str) -> bool {
        match self {
            Matcher::Name(n) => n == name,
            Matcher::Glob(g) => g.is_match(name),
            Matcher::Regex(r) => r.is_match(name),
            Matcher::Any | Matcher::Dot => true,
        }
    }
}

impl std::fmt::Debug for Matcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Matcher::Name(n) => write!(f, "Name({n:?})"),
            Matcher::Glob(g) => write!(f, "Glob({:?})", g.glob().glob()),
            Matcher::Regex(r) => write!(f, "Regex({:?})", r.as_str()),
            Matcher::Any => write!(f, "Any"),
            Matcher::Dot => write!(f, "Dot"),
        }
    }
}

#[cfg(test)]
mod trait_segment_tests {
    use super::{TraitClause, trait_has_wildcard, trait_pattern_matches};

    #[test]
    fn whole_segments_are_the_only_wildcards() {
        assert!(trait_has_wildcard("*"));
        assert!(trait_has_wildcard("tag:."));
        assert!(trait_has_wildcard("*:draft"));
        assert!(trait_has_wildcard("!tag:*"));
        assert!(!trait_has_wildcard("head*"));
        assert!(!trait_has_wildcard("v1.2"));
        assert!(!trait_has_wildcard(".draft"));
        assert!(!trait_has_wildcard("tag:pandas"));
    }

    #[test]
    fn dot_is_one_segment_star_a_run() {
        assert!(trait_pattern_matches("tag:.", "tag:capsa"));
        assert!(!trait_pattern_matches("tag:.", "tag"));
        assert!(!trait_pattern_matches("tag:.", "tag:a:b"));
        assert!(trait_pattern_matches("tag:*", "tag:capsa"));
        assert!(trait_pattern_matches("tag:*", "tag:a:b"));
        assert!(!trait_pattern_matches("tag:*", "tag"));
        assert!(trait_pattern_matches(".:draft", "label:draft"));
        assert!(!trait_pattern_matches(".:draft", "draft"));
        assert!(trait_pattern_matches("*:draft", "a:b:draft"));
        assert!(!trait_pattern_matches("*:draft", "draft"));
        assert!(trait_pattern_matches(".", "draft"));
        assert!(!trait_pattern_matches(".", "tag:draft"));
        assert!(trait_pattern_matches("*", "draft"));
        assert!(trait_pattern_matches("*", "tag:draft"));
        assert!(trait_pattern_matches("a:*:b", "a:x:y:b"));
        assert!(!trait_pattern_matches("a:*:b", "a:b"));
    }

    #[test]
    fn clause_runs_literals_through_has_and_wildcards_over_the_list() {
        let traits = vec!["tag:capsa".to_string(), "block".to_string()];
        let has = |n: &str| traits.iter().any(|t| t == n) || n == "alias";
        let c = |alts: &[&str]| TraitClause {
            alts: alts.iter().map(|s| s.to_string()).collect(),
        };
        assert!(c(&["alias"]).matches_with(&traits, has));
        assert!(c(&["tag:."]).matches_with(&traits, has));
        assert!(c(&["."]).matches_with(&traits, has));
        assert!(!c(&["*:draft"]).matches_with(&traits, has));
        assert!(c(&["!tag:*"]).matches_with(&[], has));
        assert!(!c(&["!tag:*"]).matches_with(&traits, has));
        assert!(c(&["*"]).matches_with(&traits, has));
        assert!(!c(&["*"]).matches_with(&[], has));
        assert!(c(&["!*"]).matches_with(&[], has));
        assert!(!c(&["!*"]).matches_with(&traits, has));
    }
}
