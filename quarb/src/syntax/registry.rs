//! The command registry: every name a pipeline may call, with the
//! positions it stands in, the family that evaluates it, and a line
//! of documentation — one table behind the parser's validation, the
//! executor's dispatch, completion and highlighting.
//!
//! A name is *scalar* when it works per thread on the plain pipe
//! (`| upper`), and an *aggregate* when it reads the whole context
//! on `@|`. The aggregates divide by what they do with the threads:
//! a [`Agg::Reducing`] aggregate folds them to a value (and so also
//! works per partition under a fold by a regula: `| .k(::k) @|{.k}
//! mean`); a [`Agg::Context`] command reads the whole context only and
//! never takes the plain pipe; a [`Agg::Keyed`] aggregate reorders or
//! filters the threads themselves by per-thread keys; an
//! [`Agg::Association`] reduces two per-thread expressions to one
//! number. A few names are both scalar and aggregate (`json` renders
//! each topic, or the whole context as one document).

use crate::syntax::ast::FnCall;

/// What an aggregate does with the threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agg {
    /// Folds the threads to a value; per thread on a list topic too.
    Reducing,
    /// Reads the whole context only: `@|` and never `|`.
    Context,
    /// Reorders or filters the threads by per-thread keys.
    Keyed,
    /// Reduces two per-thread expressions to one number; an
    /// *agreement* measure reads them as labels, not numbers.
    Association { agreement: bool },
}

/// The argument check the parser runs on a call to this name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// No shape beyond the generic argument rules.
    None,
    /// The record convention (`key = value` fields, auto-named
    /// projections).
    Record,
    /// A keyed aggregate: expression keys, the count of `top` /
    /// `bottom`, the collation words of `sort`, `group`'s keys.
    Keyed,
    /// A whole-context command's own shape: `window` / `shift` (an
    /// offset range or distance, then a key), the sizes of
    /// `combinations` / `pairs` / `triples`, the columns of `csv` /
    /// `table`, `number`, `timeline`, `outline`, `zscore`.
    Command,
    /// `decode` / `dec`: one reversible scheme name.
    Decode,
    /// The statistics round: `sample` for the dispersion measures,
    /// two expressions for an association.
    Stat,
}

/// One registered command.
/// The layer a command answers from: a value (the calculator has it)
/// or the thread's position (the graph's; a bare value has nothing to
/// give it). A value command on a thread standing on a node reads the
/// node's scalar when it has no topic, which is the graph's business,
/// not the command's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Value,
    Node,
}

/// What a scalar answers to a null topic (spec: the inventory's
/// rule — a null topic has no coercion).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnNull {
    /// Null: the reading has nothing to read.
    Null,
    /// Nothing: an expander yields no thread.
    Nothing,
    /// The command reads null on purpose (`default`, `type`, the
    /// serializers) and answers in its own arm.
    Keep,
}

/// What a numeric command takes. What such a command does with a
/// value of another kind is one rule, decided where a scalar command
/// broadcasts (`stdlib::apply_scalar`); the row says which commands
/// it holds for, and how the warning names what they take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// A number.
    Number,
    /// A number, or a quantity in its written unit (the rounders,
    /// `abs`, `neg`).
    NumberOrQuantity,
    /// `factorial`: a non-negative integer up to 20.
    CountTo20,
    /// `choose`: a non-negative integer.
    Count,
}

impl Takes {
    /// The words of the warning.
    pub fn text(self) -> &'static str {
        match self {
            Takes::Number => "a number",
            Takes::NumberOrQuantity => "a number or a quantity",
            Takes::CountTo20 => "a non-negative integer up to 20",
            Takes::Count => "a non-negative integer",
        }
    }
}

/// What a reducer's one answer is over a list topic on the plain
/// pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListAnswer {
    /// The value, handed over bare: `sum` answers a number.
    Bare,
    /// The list it was given, ordered or cut: a list of one member
    /// as of several (ruling 2026-11-15: `@(5) | sort` is `@(5)`).
    /// A topic that is no list is one value before and after.
    Kept,
    /// As [`ListAnswer::Kept`] where a count is written (`first(1)`
    /// the list of one), the one value where none is.
    KeptByCount,
    /// A list by nature, however many members it holds: `@("a";
    /// "b") | pairs` is `@(@("a"; "b"))`.
    Always,
}

/// The inventory's kinds (`langspec/commands.tsv`, the `kind`
/// column), each constructor's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One value in, one out, per thread on the plain pipe.
    Scalar,
    /// A reducer that is a scalar command too (`| count` on a list).
    Both,
    /// The context to one value.
    Reducing,
    /// The context to a context, row-aligned or redrawn.
    Context,
    /// A closing renderer, and a scalar command after a value.
    Rendering,
    /// Threads in, threads out: the selections by key, `collapse`.
    Thread,
    /// An association of two columns.
    Assoc,
}

impl Kind {
    /// The inventory's word.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Scalar => "scalar",
            Kind::Both => "both",
            Kind::Reducing => "reducing",
            Kind::Context => "context",
            Kind::Rendering => "rendering",
            Kind::Thread => "thread",
            Kind::Assoc => "assoc",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FnSpec {
    pub name: &'static str,
    /// Where the command's answer comes from.
    pub layer: Layer,
    /// Works per thread on the plain pipe.
    pub scalar: bool,
    /// Works on `@|`, and how.
    pub agg: Option<Agg>,
    /// The parser's argument check.
    pub check: Check,
    /// The inventory's word for the command's kind, which the two
    /// flags above do not decide alone: a context command with a
    /// value form (`shift`, `tree`) rides both pipes as a renderer
    /// does, and `collapse` reads the context as a context command
    /// and is a thread command.
    pub kind: Kind,
    /// The answer to a null topic on the plain pipe.
    pub null: OnNull,
    /// A scalar command that reads a list, a record or a table whole
    /// all the same, where the others read a structure item by item:
    /// the constructors, the serializers of a value, the exchange
    /// over a rates record, the anchor of a timex record, the
    /// quantity word `dimension`, one per column on a table (spec:
    /// Quantity Commands; `unit` reads a structure item by item as
    /// `convert` does, ruling 2026-11-24), the table reshapers `stack`
    /// and `unstack` and `map` itself, which take `|` alone (the
    /// inventory's kind `scalar` since its 0.43.0 rows), and `rnd`,
    /// which reads no topic: a list before it is one thread, one
    /// draw. (`default(v)` broadcasts as `??` does, the substitution
    /// `s/…/…/` as `lower`.)
    pub whole: bool,
    /// A numeric command, and what it takes.
    pub numeric: Option<Takes>,
    /// A reducer's one answer over a list topic on the plain pipe.
    pub list: ListAnswer,
    /// A numeric or statistical reducer over a structure (spec:
    /// Aggregating Pipe, draft 164): over a record it reduces the
    /// values, over a table each column into a record keyed by the
    /// header.
    pub by_column: bool,
}

const fn scalar(name: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: true,
        agg: None,
        check: Check::None,
        kind: Kind::Scalar,
        null: OnNull::Null,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

/// The command's answer to a null topic, where it is not null.
const fn with_null(spec: FnSpec, null: OnNull) -> FnSpec {
    FnSpec { null, ..spec }
}

/// Whether the command takes `--of=expr` (`-o=expr`): every
/// reducing aggregate of the inventory (spec: Aggregating Pipe,
/// draft 164) — the expression is read on each item of the input in
/// turn, and the reduction runs over the results.
pub fn takes_of(name: &str) -> bool {
    // Under the signature notation the row says so (`-o|--of=expr?`
    // on every reducing row).
    if let Some(by_row) = crate::syntax::man::takes_of_by_signature(name) {
        return by_row;
    }
    spec(name).is_some_and(|s| matches!(s.agg, Some(Agg::Reducing)) && !s.scalar)
}

const fn reducing(name: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Reducing),
        check: Check::None,
        kind: Kind::Reducing,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn context(name: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Context),
        check: Check::None,
        kind: Kind::Context,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

/// A closing renderer: an aggregate the tool takes off and renders
/// (`@| csv`, `@| pretty`), and a scalar command after a value
/// (`| pretty` after a table).
const fn rendering(name: &'static str) -> FnSpec {
    let mut s = context(name);
    s.scalar = true;
    s.kind = Kind::Rendering;
    s
}

const fn keyed(name: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Keyed),
        check: Check::Keyed,
        kind: Kind::Thread,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn assoc(name: &'static str, agreement: bool) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Association { agreement }),
        check: Check::Stat,
        kind: Kind::Assoc,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn both(name: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: true,
        agg: Some(Agg::Reducing),
        check: Check::None,
        kind: Kind::Both,
        null: OnNull::Null,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

/// The kind the inventory names, where the constructor's is another.
const fn kind(spec: FnSpec, kind: Kind) -> FnSpec {
    FnSpec { kind, ..spec }
}

const fn with_check(spec: FnSpec, check: Check) -> FnSpec {
    FnSpec { check, ..spec }
}

/// A scalar command that reads a structure whole.
const fn whole(spec: FnSpec) -> FnSpec {
    FnSpec {
        whole: true,
        ..spec
    }
}

/// A numeric command, by what it takes.
const fn numeric(spec: FnSpec, takes: Takes) -> FnSpec {
    FnSpec {
        numeric: Some(takes),
        ..spec
    }
}

/// A reducer whose one answer over a list is a list.
const fn list(spec: FnSpec, list: ListAnswer) -> FnSpec {
    FnSpec { list, ..spec }
}

/// A numeric or statistical reducer: over a table, each column.
const fn by_column(spec: FnSpec) -> FnSpec {
    FnSpec {
        by_column: true,
        ..spec
    }
}

/// A command that reads the thread's position: the graph's.
const fn on_node(spec: FnSpec) -> FnSpec {
    FnSpec {
        layer: Layer::Node,
        ..spec
    }
}

/// The retired commands, each with the pointer its refusal gives:
/// the one place a retired command is named. The parser refuses by
/// it ([`retired`]), the advice for a mistyped word leaves these out
/// ([`nearest`]), and a listing shows the pointer where a live
/// command has its line. Three of them keep a row below for what the
/// engine still does under the name: `rec` and `record` are how the
/// tree holds `%(…)`, and `strip` was a command one release ago.
const RETIRED: &[(&str, &str)] = &[
    ("rec", "'rec(…)' is retired: the record is '%(…)'"),
    ("record", "'record(…)' is retired: the record is '%(…)'"),
    // retired 2026-11-04 (spec: The Pipeline, the fold by a regula):
    // the key is pushed and the fold by it gathers the groups
    (
        "group",
        "'group(key)' is retired: push the key and fold by it, '| .k(key) @|{.k} …' \
         ('@| group(k) | f' is '| .k(k) @|{.k} f'; the members as one list, '@|{.k} (@@_)')",
    ),
    // retired 2026-11-15 (it was an alias of `deaccent`, kept one
    // release on 2026-11-03): the name is Python's `strip` to one
    // reader and the old alias to another, so the pointer names
    // both commands
    (
        "strip",
        "'strip' is retired: 'deaccent' without an operand removes every combining \
         mark, and 'trim' removes surrounding whitespace",
    ),
    (
        "types",
        "'types' is retired: the type of a table's columns is 'type'",
    ),
    ("table", "'table' is retired: the table is '@| pretty'"),
    // retired 2026-10-31 (spec: The graph library): the rank is
    // the library's, a float per node, the table `@| nodes`
    (
        "pagerank",
        "'@| pagerank' is retired: the graph library ranks the context, '@| graph:pagerank(->link)' (a float per node; '@| nodes' for the table)",
    ),
    // retired at 0.75.0 (the user's ruling of 2026-11-29, relayed by
    // lang: "Let's retire window and ungroup in 0.75"; they were
    // deprecated since 2026-11-25, the windowed push replacing the
    // window, and due to leave in 0.76)
    (
        "window",
        // (a refusal says push, into the capsa: it said "filed
        // under the name on each thread". The review of 2026-12-17,
        // syntax T1.)
        "'@| window' is retired: the windowed push reads a thread's neighbours, \
         '| .name@[span](body)', its body fed their topics and its result pushed under the \
         name into each thread's capsa; by a key, '| .k(key) | .name@{.k}[span](body)'",
    ),
    (
        "ungroup",
        "'@| ungroup' is retired: it handed a window's members back as the context, and \
         '@| window' is retired with it; the windowed push, '| .name@[span](body)', keeps \
         every thread where it is, and nothing is left to ungroup",
    ),
    // retired at 0.42.0 (spec: Projectors, the projection operator)
    (
        "project",
        "'project(…)' is retired: the projection operator — 'v:%(…)', 't:#(:A; :B)', 'v:$.p' — and '| %' for a node's record",
    ),
];

/// The pointer a retired command's refusal gives, where the name is
/// one.
pub fn retired(name: &str) -> Option<&'static str> {
    RETIRED
        .iter()
        .find(|(retired, _)| *retired == name)
        .map(|(_, pointer)| *pointer)
}

/// The command's one line for people (completion, the listing): the
/// inventory's own, `langspec/commands.tsv` vendored beside this
/// file, so that the line a reader meets is the one the manual
/// prints; a retired command's pointer. The registry held a line of
/// its own for every command, and the two had drifted.
pub fn doc(name: &str) -> Option<&'static str> {
    retired(name).or_else(|| crate::syntax::man::row(canonical(name)).map(|e| e.en.as_str()))
}

/// Every command, in the order the manual lists them.
pub const SPECS: &[FnSpec] = &[
    // Text.
    scalar("upper"),
    scalar("lower"),
    scalar("title"),
    scalar("trim"),
    scalar("slug"),
    scalar("ltrim"),
    scalar("rtrim"),
    scalar("alpha"),
    scalar("digit"),
    scalar("alnum"),
    scalar("cc"),
    scalar("bc"),
    scalar("wc"),
    scalar("lc"),
    scalar("sc"),
    with_null(scalar("lines"), OnNull::Nothing),
    with_null(scalar("words"), OnNull::Nothing),
    list(
        with_check(with_null(both("ngrams"), OnNull::Nothing), Check::Command),
        ListAnswer::Always,
    ),
    scalar("levenshtein"),
    // `captures((/(?<w>[a-z]+)/))`: the named groups of the first
    // match as a record (the user's ruling AS165)
    scalar("captures"),
    scalar("jaro_winkler"),
    with_null(scalar("tokens"), OnNull::Nothing),
    scalar("casefold"),
    scalar("deaccent"),
    // retired 2026-11-15 (the user: "Retire strip in 0.65"): it was
    // an alias of `deaccent`, kept one release on 2026-11-03.
    // Registered for its pointer alone, as `record` is.
    scalar("strip"),
    scalar("stem"),
    scalar("s"),
    with_null(scalar("split"), OnNull::Nothing),
    scalar("chars"),
    scalar("substr"),
    scalar("pad"),
    scalar("lpad"),
    scalar("rpad"),
    scalar("repeat"),
    scalar("indent"),
    with_null(scalar("sentences"), OnNull::Nothing),
    with_null(scalar("default"), OnNull::Keep),
    whole(with_check(scalar("map"), Check::Command)),
    // (`project` is retired at 0.42.0: the projection operator, see
    // `retired_command` in the parser)
    // Unicode, stress, transliteration, spelling.
    scalar("nfc"),
    scalar("nfd"),
    scalar("vowels"),
    scalar("stress"),
    scalar("stress_at"),
    scalar("unstress"),
    scalar("accent"),
    scalar("translit"),
    scalar("modernize"),
    scalar("gc"),
    // Numbers.
    with_check(scalar("number"), Check::Command),
    numeric(scalar("round"), Takes::NumberOrQuantity),
    numeric(scalar("floor"), Takes::NumberOrQuantity),
    numeric(scalar("ceil"), Takes::NumberOrQuantity),
    numeric(scalar("abs"), Takes::NumberOrQuantity),
    numeric(scalar("neg"), Takes::NumberOrQuantity),
    numeric(scalar("factorial"), Takes::CountTo20),
    // it reads no topic, null included: the pipe before it says how
    // many threads draw
    whole(with_null(
        with_check(scalar("rnd"), Check::Command),
        OnNull::Keep,
    )),
    numeric(scalar("choose"), Takes::Count),
    // null is false, and its negation true: `not` reads it
    with_null(scalar("not"), OnNull::Keep),
    numeric(scalar("log"), Takes::Number),
    numeric(scalar("log2"), Takes::Number),
    numeric(scalar("log10"), Takes::Number),
    numeric(scalar("exp"), Takes::Number),
    numeric(scalar("sqrt"), Takes::Number),
    numeric(scalar("pow"), Takes::Number),
    scalar("loglik"),
    scalar("chi2"),
    scalar("mi"),
    scalar("t_score"),
    scalar("log_dice"),
    scalar("dice"),
    scalar("haversine"),
    scalar("quantity"),
    scalar("convert"),
    whole(scalar("exchange")),
    scalar("scale"),
    scalar("dfmt"),
    numeric(scalar("nfmt"), Takes::NumberOrQuantity),
    // a file's content is its topic whole: a list is no content
    whole(scalar("file")),
    scalar("unit"),
    scalar("magnitude"),
    whole(scalar("dimension")),
    // The two readings of a table (spec: Command Libraries, "A
    // library value") and the reshapes that need no algorithm.
    with_null(both("@"), OnNull::Nothing),
    both("%"),
    both("transpose"),
    // `explode(:@tags)`: a list column opened into a row per item
    // (spec: The Table, "List columns")
    both("explode"),
    // `rename(new = :old)`: columns or fields under new names, each
    // in its place (the user's ruling AS167)
    both("rename"),
    both("#"),
    with_null(both("rows"), OnNull::Nothing),
    both("columns"),
    both("header"),
    both("dim"),
    both("keys"),
    both("fields"),
    both("values"),
    with_null(both("flatten"), OnNull::Keep),
    with_null(both("type"), OnNull::Keep),
    both("[]"),
    both("cell"),
    both("row-to-header"),
    both("header-to-row"),
    both("pivot"),
    with_null(both("melt"), OnNull::Nothing),
    // Serializations.
    with_null(both("json"), OnNull::Keep),
    with_null(both("jsonl"), OnNull::Keep),
    with_null(both("kaiv"), OnNull::Keep),
    whole(on_node(scalar("link"))),
    with_null(scalar("graft"), OnNull::Keep),
    whole(scalar("xml")),
    whole(scalar("markdown")),
    whole(scalar("html")),
    whole(scalar("atrep")),
    whole(scalar("conllu")),
    scalar("bibref"),
    whole(with_check(
        with_null(scalar("record"), OnNull::Keep),
        Check::Record,
    )),
    whole(with_check(
        with_null(scalar("rec"), OnNull::Keep),
        Check::Record,
    )),
    // The temporal fragment.
    scalar("datetime"),
    scalar("epoch"),
    scalar("truncate"),
    scalar("isoformat"),
    scalar("offset"),
    scalar("year"),
    scalar("month"),
    scalar("day"),
    scalar("hour"),
    scalar("minute"),
    scalar("second"),
    scalar("weekday"),
    scalar("date"),
    scalar("isodate"),
    scalar("isomonth"),
    scalar("isoweek"),
    scalar("seconds"),
    scalar("minutes"),
    scalar("hours"),
    scalar("days"),
    scalar("duration"),
    scalar("calendar"),
    scalar("era"),
    scalar("strptime"),
    scalar("strftime"),
    with_null(scalar("timex"), OnNull::Nothing),
    whole(scalar("time_anchor")),
    scalar("period"),
    scalar("grain"),
    // Encodings and the shell.
    scalar("sha256"),
    scalar("base64"),
    scalar("base64url"),
    scalar("base32"),
    scalar("crockford32"),
    scalar("hex"),
    with_check(scalar("decode"), Check::Decode),
    // (`sh(cmd)` is retired, 2026-11-02: the shell is the environment
    // mount `sh=shell:`, its programs the commands `sh:tr(…)`.)
    // Reductions.
    reducing("count"),
    by_column(reducing("sum")),
    reducing("any"),
    reducing("all"),
    by_column(reducing("prod")),
    by_column(reducing("min")),
    by_column(reducing("max")),
    by_column(reducing("mean")),
    reducing("describe"),
    reducing("nulls"),
    FnSpec {
        ..scalar("session")
    },
    whole(scalar("stack")),
    whole(scalar("unstack")),
    whole(scalar("autoindex")),
    whole(scalar("autocast")),
    whole(scalar("clean")),
    whole(scalar("correlate")),
    by_column(reducing("median")),
    by_column(reducing("percentile")),
    by_column(with_check(reducing("std"), Check::Stat)),
    by_column(with_check(reducing("var"), Check::Stat)),
    reducing("entropy"),
    reducing("ttr"),
    reducing("hapax"),
    list(
        with_check(reducing("skipgrams"), Check::Command),
        ListAnswer::Always,
    ),
    reducing("jaccard"),
    reducing("yule_k"),
    reducing("mtld"),
    list(
        with_check(reducing("bigrams"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("trigrams"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("frequencies"), Check::Command),
        ListAnswer::Kept,
    ),
    with_check(reducing("bins"), Check::Command),
    with_check(reducing("histogram"), Check::Command),
    list(
        with_check(reducing("combinations"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("permutations"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("pairs"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("sample"), Check::Command),
        ListAnswer::Always,
    ),
    list(reducing("shuffle"), ListAnswer::Always),
    list(
        with_check(reducing("triples"), Check::Command),
        ListAnswer::Always,
    ),
    list(with_check(reducing("sort"), Check::Keyed), ListAnswer::Kept),
    list(reducing("unique"), ListAnswer::Kept),
    list(reducing("reverse"), ListAnswer::Kept),
    list(reducing("first"), ListAnswer::KeptByCount),
    list(reducing("last"), ListAnswer::KeptByCount),
    reducing("join"),
    // Associations.
    assoc("corr", false),
    assoc("spearman", false),
    assoc("cosine", false),
    assoc("delta", false),
    assoc("dp", false),
    assoc("kappa", true),
    assoc("precision", true),
    assoc("recall", true),
    assoc("f1", true),
    // Whole-context commands.
    // (`ungroup` and `window` are retired: registered for their
    // rows of the inventory, refused through the retired table)
    context("ungroup"),
    context("window"),
    // `shift` is a command of one value: a list's items, a record's
    // or an indexed table's values moved, the keys and labels kept.
    // (It was a whole-context command too, `@| shift`, retired at
    // 0.76 and refused where it is parsed; null and a lone value are
    // refused in its own arm.)
    with_check(with_null(scalar("shift"), OnNull::Keep), Check::Command),
    with_check(context("zscore"), Check::Command),
    // `rank` is row-aligned after `@|` and a command of one value on
    // the plain pipe: a list's ranks, or the topic's rank in the
    // list its operand names. Null answers null in its own arm.
    with_check(
        kind(
            with_null(
                FnSpec {
                    scalar: true,
                    ..context("rank")
                },
                OnNull::Null,
            ),
            Kind::Both,
        ),
        Check::Command,
    ),
    with_check(context("outline"), Check::Command),
    with_check(context("timeline"), Check::Command),
    with_check(on_node(context("edges")), Check::Command),
    with_check(on_node(context("nodes")), Check::Command),
    with_check(
        // threads in, threads out: the inventory's thread command,
        // which reads the context as a context command does
        kind(on_node(context("collapse")), Kind::Thread),
        Check::Command,
    ),
    with_check(
        // `tree` draws the context on `@|` and each thread's node on
        // `|` (ruling 2026-11-11): a context command still, no
        // renderer the tool takes off
        kind(on_node(rendering("tree")), Kind::Context),
        Check::Command,
    ),
    with_check(context("threads"), Check::Command),
    with_check(rendering("csv"), Check::Command),
    with_check(
        FnSpec {
            ..rendering("pretty")
        },
        Check::Command,
    ),
    context("encoding"),
    both("copy"),
    // Keyed aggregates.
    keyed("sort_by"),
    keyed("unique_by"),
    keyed("min_by"),
    keyed("max_by"),
    keyed("top"),
    keyed("bottom"),
];

/// The canonical name of a command written by an alias, the name
/// itself otherwise. The parser spells every call canonical (ruling
/// 2026-11-03, draft 204), so the reflection's `::form`, the
/// unparser, the refusals and the evaluator name one command.
///
/// An alias is declared in one place, the `aliases` cell of its
/// command's row in the inventory (ruling 2026-11-15): this table
/// held a second list, and the inventory a row per alias that had
/// drifted from its command's. No name is spelled by hand.
pub fn canonical(name: &str) -> &str {
    crate::syntax::man::alias_of(name).unwrap_or(name)
}

/// Whether a command takes a range operand, `a..b`: `window`'s span,
/// `substr`'s, a rank range on the commands that select by rank, the
/// range `rnd` draws an integer of. A bound of it may be computed,
/// in parentheses as a bound of a range in brackets is (the rule of
/// 2026-11-24, "every operand that takes a number takes an
/// expression"): `substr(..(n))`, `substr(2..(n))`, `substr((n)..)`.
pub fn range_operand(name: &str) -> bool {
    matches!(
        name,
        "substr" | "frequencies" | "top" | "bottom" | "first" | "last" | "rnd"
    )
}

/// The registered command called `name`; an alias answers with its
/// command's entry.
/// Whether the operand at `place` (among a call's positional
/// operands, from zero) of a command that reduces, orders or reads a
/// context is a VALUE the command takes once: a count, a size, a
/// share, a separator, a list. Such an operand takes an expression
/// (ruling 2026-11-24: "every operand that takes a number takes an
/// expression … 0.74 should have no silent case"), read before the
/// command runs. Every other operand of these commands is read on
/// each item: a key, a body. (A command of one value reads all its
/// operands on its thread, and `--of` is read on each item.)
pub fn value_operand(name: &str, place: usize) -> bool {
    match name {
        "first" | "last" | "top" | "bottom" | "shift" | "sample" | "frequencies" | "bins"
        | "histogram" | "percentile" | "ngrams" | "combinations" | "permutations" | "join"
        | "mtld" | "flatten" | "jaccard" => place == 0,
        "skipgrams" | "cell" => place <= 1,
        _ => false,
    }
}

/// The long spelling of an option of a command as written, short or
/// long (`-d` of `tree` is `--depth`, of `graph:pagerank`
/// `--damping`); the spelling itself where the command has no such
/// option.
pub fn long_option<'a>(command: &str, written: &'a str) -> &'a str {
    match crate::syntax::man::signatures(command)
        .and_then(|forms| forms.iter().find_map(|f| f.option(written)))
        .and_then(|o| o.long.as_deref())
    {
        Some(long) => long,
        // (a library's rows are not among the parsed signatures: the
        // graph measures' short spellings are named here)
        None => match (command, written) {
            ("graph:pagerank", "-d") => "--damping",
            ("graph:pagerank", "-n") => "--rounds",
            ("graph:communities" | "graph:modularity", "-r") => "--resolution",
            _ => written,
        },
    }
}

/// Whether an option of such a command holds a number it takes once,
/// which an expression may write: `sample(--share=x --seed=n)`,
/// `shuffle(--seed=n)`, `histogram(--width=cells)`, `tree(--depth=n
/// --sample=n)`, `threads(--depth=n)`, `pretty(--precision=n)`, and
/// the graph measures' `--damping`, `--rounds`, `--resolution`. By
/// the option as written, short or long.
pub fn value_option(command: &str, written: &str) -> bool {
    let long = long_option(command, written);
    match command {
        "sample" => matches!(long, "--share" | "--seed"),
        "shuffle" => long == "--seed",
        "histogram" => long == "--width",
        "tree" => matches!(long, "--depth" | "--sample"),
        "threads" => long == "--depth",
        "pretty" => long == "--precision",
        "graph:pagerank" => matches!(long, "--damping" | "--rounds"),
        "graph:communities" | "graph:modularity" => long == "--resolution",
        _ => false,
    }
}

/// Whether an option holds a count: a whole number, zero or more.
/// (The others hold a number whose bounds their command checks.)
pub fn count_option(command: &str, written: &str) -> bool {
    matches!(
        (command, long_option(command, written)),
        ("tree", "--depth" | "--sample") | ("threads", "--depth") | ("pretty", "--precision")
    )
}

/// Whether the operand at `place` (among a call's positional
/// operands, from zero) is an INTEGER: a count, a size, a number of
/// places, an ordinal. Such an operand takes a whole float as its
/// integer and refuses a float with a fraction (ruling 2026-11-24:
/// "commands that expect an integer operand should cast to int and
/// refuse in case of fractional floats"): `first(4 div 2)` and
/// `first(2.0)` are `first(2)`, and `first(2.5)` is refused, the
/// value named.
pub fn integer_operand(name: &str, place: usize) -> bool {
    match name {
        "first" | "last" | "top" | "bottom" | "shift" | "sample" | "frequencies" | "bins"
        | "histogram" | "ngrams" | "combinations" | "permutations" | "flatten" | "pad" | "lpad"
        | "rpad" | "repeat" | "indent" | "round" | "stress" | "choose" => place == 0,
        "skipgrams" | "cell" => place <= 1,
        _ => false,
    }
}

/// Whether an option holds an integer, cast the same way: the counts
/// ([`count_option`]), a seed, the cells of a histogram's bars, the
/// rounds of a ranking.
pub fn integer_option(command: &str, written: &str) -> bool {
    count_option(command, written)
        || matches!(
            (command, long_option(command, written)),
            ("sample" | "shuffle", "--seed")
                | ("histogram", "--width")
                | ("graph:pagerank", "--rounds")
        )
}

pub fn spec(name: &str) -> Option<&'static FnSpec> {
    // (by a table made once: the evaluator asks a row's facts for
    // every thread a command reads)
    static BY_NAME: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static FnSpec>> =
        std::sync::OnceLock::new();
    let rows = BY_NAME.get_or_init(|| SPECS.iter().map(|s| (s.name, s)).collect());
    let own = |name: &str| rows.get(name).copied();
    own(name).or_else(|| own(crate::syntax::man::alias_of(name)?))
}

/// A command's name and its aliases after it, as the inventory
/// declares them: the names a position offers.
fn with_aliases(spec: &'static FnSpec) -> impl Iterator<Item = &'static str> {
    std::iter::once(spec.name).chain(
        crate::syntax::man::aliases_of(spec.name)
            .iter()
            .map(String::as_str),
    )
}

/// The commands that may stand in a position, for enumeration
/// (completion, the manual).
pub fn names(scalar: bool, agg: Option<Agg>) -> impl Iterator<Item = &'static str> {
    SPECS
        .iter()
        .filter(move |s| (scalar && s.scalar) || (agg.is_some() && s.agg == agg))
        .flat_map(with_aliases)
}

/// The names of the commands a test keeps, aliases after their
/// command: the enumerations outside this module (the aggregates of
/// completion).
pub fn names_where(keep: impl Fn(&FnSpec) -> bool) -> impl Iterator<Item = &'static str> {
    SPECS.iter().filter(move |s| keep(s)).flat_map(with_aliases)
}

/// The parser's argument check for a call, by name.
pub fn check(call: &FnCall) -> Check {
    spec(&call.name).map_or(Check::None, |s| s.check)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for s in SPECS {
            assert!(seen.insert(s.name), "{} registered twice", s.name);
            assert!(s.scalar || s.agg.is_some(), "{} stands nowhere", s.name);
        }
        // an alias is no entry of its own and names one command
        for s in SPECS {
            for alias in crate::syntax::man::aliases_of(s.name) {
                assert!(
                    seen.insert(alias.as_str()),
                    "{alias} is a command and an alias"
                );
                assert_eq!(canonical(alias), s.name);
                assert_eq!(spec(alias).map(|a| a.name), Some(s.name));
            }
        }
        assert_eq!(canonical("mean"), "mean");
        assert_eq!(canonical("no-such-word"), "no-such-word");
    }

    /// Every command has its one line, the inventory's or a retired
    /// command's pointer: the registry holds none of its own. A
    /// command registered with no row in the vendored inventory
    /// would be listed with an empty line.
    #[test]
    fn every_command_has_its_line() {
        for s in SPECS {
            // `session` heads a query and rides no pipe: it is
            // registered for its options' sake and not listed
            if s.name == "session" && doc(s.name).is_none() {
                continue;
            }
            assert!(
                doc(s.name).is_some_and(|line| !line.is_empty()),
                "{} has no line: no row in commands.tsv and no pointer in RETIRED",
                s.name
            );
        }
        // a retired command is named once, and its pointer says so
        let mut seen = std::collections::HashSet::new();
        for (name, pointer) in RETIRED {
            assert!(seen.insert(name), "{name} retired twice");
            assert!(pointer.contains("is retired: "), "{name}: {pointer}");
            assert_eq!(doc(name), Some(*pointer));
            // and it is no advice for a mistyped word
            assert!(!nearest(name, false).contains(name), "{name} is advised");
        }
    }

    /// The kind is the constructor's, and the inventory's word where
    /// the vendored row has one: the listing (`qua --commands`) is
    /// held to the inventory by the lang gate, and the same holds
    /// here without a binary.
    #[test]
    fn the_kind_is_the_inventorys() {
        for s in SPECS {
            if retired(s.name).is_some() {
                continue;
            }
            let Some(row) = crate::syntax::man::row(s.name) else {
                continue;
            };
            // an expression function's row (`pipes` is `expr`) is no
            // pipeline command's: the name is registered for another
            // reason, as the lang gate has it
            if row.pipes == "expr" {
                continue;
            }
            assert_eq!(s.kind.word(), row.kind, "{}", s.name);
        }
    }

    #[test]
    fn the_nearest_names_of_a_word_that_names_none() {
        // part of a name, or a name part of it
        assert_eq!(nearest("summ", false), ["sum"]);
        assert!(nearest("produ", false).starts_with(&["prod", "product"]));
        // one slip, and two for a longer word
        assert_eq!(nearest("uper", false), ["upper"]);
        assert_eq!(nearest("cuont", true), ["count"]);
        // a short word and a far one are near nothing
        assert!(nearest("tr", false).is_empty());
        assert!(nearest("frobnicate", false).is_empty());
        // after `@|` only its own commands are near
        assert!(!nearest("uper", true).contains(&"upper"));
        // an alias is near, a retired command is not
        assert_eq!(nearest("stdde", false), ["std", "stddev"]);
        assert!(!nearest("recc", false).contains(&"rec"));
        assert!(!nearest("stri", false).contains(&"strip"));
        // the word with its hyphens or underscores dropped
        assert_eq!(nearest("word-count", false), ["wordcount"]);
        assert_eq!(nearest("sortby", true), ["sort_by"]);
        assert_eq!(edits("kitten", "sitting"), 3);
        assert_eq!(edits("prod", "prod"), 0);
    }
}

/// The environment prefix and command name of a call, when the call
/// is an environment command (`sh:tr` → `("sh", "tr")`).
pub fn split_env(name: &str) -> Option<(&str, &str)> {
    let (alias, cmd) = name.split_once(':')?;
    (!alias.is_empty() && !cmd.is_empty()).then_some((alias, cmd))
}

/// Whether `name` is a keyed aggregate (for `@|`).
/// The layer a known command answers from.
pub fn layer(name: &str) -> Option<Layer> {
    spec(name).map(|s| s.layer)
}

/// The names of the commands of one layer, in the manual's order.
pub fn names_of_layer(layer: Layer) -> impl Iterator<Item = &'static str> {
    SPECS
        .iter()
        .filter(move |s| s.layer == layer)
        .flat_map(with_aliases)
}

pub fn known_keyed(name: &str) -> bool {
    spec(name).is_some_and(|s| s.agg == Some(Agg::Keyed))
}

/// Whether an argument of the command names a column of the topic
/// table rather than a value to read on the thread: every operand of
/// `autocast`, `melt`, `clean` and `pivot`, and `correlate`'s `--on`.
/// The pipe and a parenthesised pipe tail both resolve a scalar
/// command's expression arguments, and both ask this, so a command
/// behaves the same in either position. (Each had a list of its own;
/// `(T | melt(:a))` read `:a` on the enclosing topic. `pivot` was
/// missing: `(T | pivot(:d; :loc; :v))` and, since a command takes a
/// bracket, `T | pivot(:d; :loc; :v)[..2]` read its three names as
/// values and were refused.)
pub fn names_columns(command: &str, arg: &crate::syntax::ast::Arg) -> bool {
    match command {
        "autocast" | "melt" | "clean" | "pivot" | "explode" | "rename" => true,
        "correlate" => {
            matches!(arg, crate::syntax::ast::Arg::Opt { name, .. } if name == "--on")
        }
        _ => false,
    }
}

/// The command names nearest to a word that names none (`produt`
/// is near `prod` and `product`, `uper` near `upper`): the names
/// the word is part of or that are part of it, then the names one
/// slip away (two for a word of five letters or more); nearest
/// first, three at most. A word of fewer than three letters is
/// near nothing. `agg_only` keeps to the commands of `@|`.
pub fn nearest(word: &str, agg_only: bool) -> Vec<&'static str> {
    let word = word.to_lowercase();
    let letters = word.chars().count();
    if letters < 3 {
        return Vec::new();
    }
    let reach = if letters >= 5 { 2 } else { 1 };
    let names: Vec<&'static str> = SPECS
        .iter()
        .filter(|s| !agg_only || s.agg.is_some())
        // a retired command is no advice (`recc` was told `rec`)
        .filter(|s| retired(s.name).is_none())
        .flat_map(with_aliases)
        // (the sigil commands, `@`, `%`, `#`, `[]`, are no words)
        .filter(|name| name.chars().any(char::is_alphabetic))
        .collect();
    // a name the word is, its hyphens and underscores aside, is the
    // answer alone (`word-count` is `wordcount`, not `count`)
    let bare = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, '-' | '_'))
            .collect::<String>()
            .to_lowercase()
    };
    let same: Vec<&'static str> = names
        .iter()
        .copied()
        .filter(|name| bare(name) == bare(&word))
        .take(3)
        .collect();
    if !same.is_empty() {
        return same;
    }
    let mut near: Vec<(usize, &'static str)> = names
        .into_iter()
        .filter_map(|name| {
            let lower = name.to_lowercase();
            if lower.contains(&word) || (lower.chars().count() >= 3 && word.contains(&lower)) {
                return Some((0, name));
            }
            let slips = edits(&word, &lower);
            (slips <= reach).then_some((slips, name))
        })
        .collect();
    near.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.len().cmp(&b.1.len()))
            .then(a.1.cmp(b.1))
    });
    near.dedup();
    near.into_iter().map(|(_, name)| name).take(3).collect()
}

/// The edit distance of two words: a letter added, dropped or
/// changed counts one.
fn edits(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut left_above = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (left_above + usize::from(x != y))
                .min(above + 1)
                .min(row[j] + 1);
            left_above = above;
        }
    }
    row[b.len()]
}

/// Whether `name` is a per-thread scalar command (for `|`).
pub fn known_scalar(name: &str) -> bool {
    spec(name).is_some_and(|s| s.scalar)
}

/// Whether `name` is an aggregate command (for `@|`).
pub fn known_agg(name: &str) -> bool {
    spec(name).is_some_and(|s| s.agg.is_some())
}
