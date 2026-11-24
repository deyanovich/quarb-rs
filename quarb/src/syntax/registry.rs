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
    /// One line for people: completion, the manual.
    pub doc: &'static str,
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

const fn scalar(name: &'static str, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: true,
        agg: None,
        check: Check::None,
        doc,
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

const fn reducing(name: &'static str, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Reducing),
        check: Check::None,
        doc,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn context(name: &'static str, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Context),
        check: Check::None,
        doc,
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
const fn rendering(name: &'static str, doc: &'static str) -> FnSpec {
    let mut s = context(name, doc);
    s.scalar = true;
    s
}

const fn keyed(name: &'static str, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Keyed),
        check: Check::Keyed,
        doc,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn assoc(name: &'static str, agreement: bool, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: false,
        agg: Some(Agg::Association { agreement }),
        check: Check::Stat,
        doc,
        null: OnNull::Keep,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
}

const fn both(name: &'static str, doc: &'static str) -> FnSpec {
    FnSpec {
        name,
        layer: Layer::Value,
        scalar: true,
        agg: Some(Agg::Reducing),
        check: Check::None,
        doc,
        null: OnNull::Null,
        whole: false,
        numeric: None,
        list: ListAnswer::Bare,
        by_column: false,
    }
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

/// Every command, in the order the manual lists them.
pub const SPECS: &[FnSpec] = &[
    // Text.
    scalar("upper", "the text in upper case"),
    scalar("lower", "the text in lower case"),
    scalar("title", "the text with each word capitalized"),
    scalar("trim", "the text without leading and trailing whitespace"),
    scalar(
        "slug",
        "the text as a slug: lowercased, every run of characters that are neither letters nor digits replaced by the separator ('_' by default, slug(\"-\") for anchors and file names), the ends trimmed; letters of any script stay; a list item by item; null where nothing is left",
    ),
    scalar("ltrim", "the text without leading whitespace"),
    scalar("rtrim", "the text without trailing whitespace"),
    scalar("alpha", "the letters of the text"),
    scalar("digit", "the digits of the text"),
    scalar("alnum", "the letters and digits of the text"),
    scalar("cc", "the count of codepoints"),
    scalar("bc", "the count of UTF-8 bytes"),
    scalar("wc", "the count of words"),
    scalar("lc", "the count of lines"),
    scalar("sc", "the count of sentences"),
    with_null(
        scalar("lines", "the lines of the text, one thread each"),
        OnNull::Nothing,
    ),
    with_null(
        scalar("words", "the words of the text, one thread each"),
        OnNull::Nothing,
    ),
    list(
        with_check(
            with_null(
                both(
                    "ngrams",
                    "the word n-grams of the text: ngrams(N); after the aggregation \
             pipe, the adjacent N-windows of the stream, full windows only",
                ),
                OnNull::Nothing,
            ),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    scalar("levenshtein", "the edit distance to the operand"),
    scalar(
        "jaro_winkler",
        "the Jaro–Winkler similarity to the operand, 0 to 1",
    ),
    with_null(
        scalar(
            "tokens",
            "the corpus tier's tokens of the text as a list; tokens(word) the \
         word class alone",
        ),
        OnNull::Nothing,
    ),
    scalar("casefold", "Unicode case folding (ß to ss, final sigma)"),
    scalar(
        "deaccent",
        "the text without the accents of a language, its letters kept: \
         deaccent(fr); bare, every combining mark off",
    ),
    // retired 2026-11-15 (the user: "Retire strip in 0.65"): it was
    // an alias of `deaccent`, kept one release on 2026-11-03.
    // Registered for its pointer alone, as `record` is.
    scalar(
        "strip",
        "retired: deaccent without an operand removes every combining mark, and trim removes surrounding whitespace",
    ),
    scalar(
        "stem",
        "the Snowball stem under a language: stem(en), stem(ru), …",
    ),
    scalar(
        "s",
        "regex substitution: s/pattern/replacement/mods (mods from g, i, m, s, x)",
    ),
    with_null(
        scalar(
            "split",
            "the pieces between a separator, or between whitespace with none",
        ),
        OnNull::Nothing,
    ),
    scalar("chars", "the characters of the text, as a list"),
    scalar("substr", "the codepoints of a range: substr(a..b)"),
    scalar("pad", "the text padded on the right to a width"),
    scalar("lpad", "the text padded on the left to a width"),
    scalar("rpad", "the text padded on the right to a width"),
    scalar("repeat", "the text repeated N times"),
    scalar("indent", "every line indented by N spaces"),
    with_null(
        scalar(
            "sentences",
            "the sentences of the text, under the session's bonds",
        ),
        OnNull::Nothing,
    ),
    with_null(
        scalar("default", "the operand where the topic is null"),
        OnNull::Keep,
    ),
    whole(with_check(
        scalar(
            "map",
            "the body applied to every value one level deep — the cells of a table, the items of a list, \
                 the fields of a record, each the topic of the body in turn — and the structure answered \
                 with the results in place (a table re-types its columns); --to=:col, or a parenthesised \
                 list of columns, restricts the mapping",
        ),
        Check::Command,
    )),
    // (`project` is retired at 0.42.0: the projection operator, see
    // `retired_command` in the parser)
    // Unicode, stress, transliteration, spelling.
    scalar("nfc", "the text in Unicode NFC"),
    scalar("nfd", "the text in Unicode NFD"),
    scalar("vowels", "the vowel count of the word"),
    scalar("stress", "the word with the stress mark on vowel N"),
    scalar("stress_at", "the index of the stressed vowel"),
    scalar("unstress", "the word without stress marks"),
    scalar("accent", "the stress mark rendered in a style"),
    scalar(
        "translit",
        "the text transliterated under a table: the script's ISO table by \
         default; gost, scientific, bgn, passport, ala, slug, iso9-cyrl, \
         gost-cyrl, uk, bg, be, kk, mn, sr-latn, sr-cyrl; elot, betacode; \
         din31635, buckwalter, heb; ka; iast, hunterian; hepburn, pinyin, wade, \
         rr, mr; de, mrz, ascii",
    ),
    scalar(
        "modernize",
        "historical orthography modernized under a table",
    ),
    scalar("gc", "the count of grapheme clusters"),
    // Numbers.
    with_check(
        scalar(
            "number",
            "the numeric cast under a locale's conventions (number(fr) reads 1 234,56)",
        ),
        Check::Command,
    ),
    numeric(
        scalar("round", "the number rounded to N digits"),
        Takes::NumberOrQuantity,
    ),
    numeric(
        scalar("floor", "the number rounded down"),
        Takes::NumberOrQuantity,
    ),
    numeric(
        scalar("ceil", "the number rounded up"),
        Takes::NumberOrQuantity,
    ),
    numeric(scalar("abs", "the absolute value"), Takes::NumberOrQuantity),
    numeric(scalar("neg", "the number negated"), Takes::NumberOrQuantity),
    numeric(
        scalar("factorial", "the factorial of a non-negative integer"),
        Takes::CountTo20,
    ),
    // it reads no topic, null included: the pipe before it says how
    // many threads draw
    whole(with_null(
        with_check(
            scalar(
                "rnd",
                "a random float, integer of a range, or member of a list",
            ),
            Check::Command,
        ),
        OnNull::Keep,
    )),
    numeric(
        scalar("choose", "the number of ways to choose K of the number"),
        Takes::Count,
    ),
    // null is false, and its negation true: `not` reads it
    with_null(
        scalar("not", "the negation of the value's truth"),
        OnNull::Keep,
    ),
    numeric(scalar("log", "the natural logarithm"), Takes::Number),
    numeric(scalar("log2", "the base-2 logarithm"), Takes::Number),
    numeric(scalar("log10", "the base-10 logarithm"), Takes::Number),
    numeric(scalar("exp", "e to the power of the number"), Takes::Number),
    numeric(scalar("sqrt", "the square root"), Takes::Number),
    numeric(
        scalar("pow", "the number to the power of the operand"),
        Takes::Number,
    ),
    scalar(
        "loglik",
        "the log-likelihood keyness of a count against a reference",
    ),
    scalar(
        "chi2",
        "the chi-squared keyness of a count against a reference",
    ),
    scalar("mi", "the mutual-information collocation measure"),
    scalar("t_score", "the t-score collocation measure"),
    scalar("log_dice", "the logDice collocation measure"),
    scalar("dice", "the Dice coefficient of a collocation"),
    scalar("haversine", "the great-circle distance to a point"),
    scalar("quantity", "the text read as a quantity with a unit"),
    scalar("convert", "the quantity converted to a unit"),
    whole(scalar(
        "exchange",
        "the currency exchanged by a rates record",
    )),
    scalar(
        "scale",
        "the quantity in the prefix of its unit that brings the magnitude to one or more",
    ),
    scalar(
        "dfmt",
        "the duration as mixed span text, in a locale's designations with (LOCALE), or ISO-8601 with (iso)",
    ),
    scalar(
        "unit",
        "the written unit as unit text; with (U), the topic in U",
    ),
    scalar(
        "magnitude",
        "the number in the written unit; with (U), the number in U",
    ),
    whole(scalar(
        "dimension",
        "the dimension of a quantity over the base dimensions",
    )),
    // The two readings of a table (spec: Command Libraries, "A
    // library value") and the reshapes that need no algorithm.
    with_null(
        both(
            "@",
            "the row reading: a library value as its rows, a record of lists as a list of records",
        ),
        OnNull::Nothing,
    ),
    both(
        "%",
        "the column reading: a library value as its columns, a list of records as a record of lists",
    ),
    both(
        "transpose",
        "a list of lists with its rows and columns exchanged",
    ),
    both(
        "#",
        "the table reading: a list of records as a frame, a list of lists as a headerless table, a list of values as a sample",
    ),
    with_null(
        both(
            "rows",
            "the row reading of a table or a library value, as '| @'",
        ),
        OnNull::Nothing,
    ),
    both(
        "columns",
        "the column reading of a table or a library value, as '| %'",
    ),
    both(
        "header",
        "a table's header, the list of column names (null where the table has none)",
    ),
    both("dim", "a table's shape, @(rows; columns)"),
    both(
        "keys",
        "a record's field names as a list, in order; a table's header",
    ),
    both(
        "fields",
        "the field projections of the topic as a list (:a): a record's fields, a table's columns, a node's core fields",
    ),
    both(
        "values",
        "a record's values as a list, in order; a table's rows as a headerless table, columns and types kept",
    ),
    with_null(
        both(
            "flatten",
            "every nested list opened to any depth (flatten(n): n levels), scalars and nulls in order; a table's cells row by row",
        ),
        OnNull::Keep,
    ),
    with_null(
        both(
            "type",
            "a table's column types, one word per column: boolean, integer, float, instant, duration, period, quantity, text",
        ),
        OnNull::Keep,
    ),
    both(
        "[]",
        "the bracket after a pipe: '@| [cond]' keeps the threads that hold ('| [cond]' is accepted), '@| [n]' and '@| [a..b]' select threads by ordinal; inside a value the bracket is written on it, 'v[n]', '#[a..b]'",
    ),
    both(
        "cell",
        "one cell of a table: cell(i; j), the row by ordinal, the column by ordinal or name",
    ),
    both("row-to-header", "the first row lifted into the header"),
    both(
        "header-to-row",
        "the header lowered into the first row (as text), the table then headerless",
    ),
    both(
        "pivot",
        "long to wide: pivot(row; column; value) makes one record per row key with a field per column key",
    ),
    with_null(
        both(
            "melt",
            "wide to long: melt(id; …) makes one record per other field, as name and value",
        ),
        OnNull::Nothing,
    ),
    // Serializations.
    with_null(
        both("json", "the topic (per thread) or the context (@|) as JSON"),
        OnNull::Keep,
    ),
    with_null(
        both(
            "jsonl",
            "the topic (per thread) or the context (@|) as JSON Lines",
        ),
        OnNull::Keep,
    ),
    with_null(
        both("kaiv", "the topic (per thread) or the context (@|) as kaiv"),
        OnNull::Keep,
    ),
    whole(on_node(scalar("link", "the node's link address"))),
    with_null(
        scalar(
            "graft",
            "the text parsed as the notation named (json, yaml, xml, csv, …), under a reading (text:markdown, corpus:latex, koine:tei, code:rust) or as it declares itself; the thread then stands on the document's root",
        ),
        OnNull::Keep,
    ),
    whole(scalar("xml", "the node as XML")),
    whole(scalar("markdown", "the node as Markdown")),
    whole(scalar("html", "the node as HTML")),
    whole(scalar("atrep", "the node as atrep text")),
    whole(scalar("conllu", "the node as CoNLL-U")),
    scalar("bibref", "the reference parsed into its fields"),
    whole(with_check(
        with_null(
            scalar("record", "retired: the record is %(…)"),
            OnNull::Keep,
        ),
        Check::Record,
    )),
    whole(with_check(
        with_null(scalar("rec", "retired: the record is %(…)"), OnNull::Keep),
        Check::Record,
    )),
    // The temporal fragment.
    scalar("datetime", "the instant read from text"),
    scalar("epoch", "the instant as seconds since the epoch"),
    scalar(
        "truncate",
        "the instant floored to a multiple of a fixed-length duration from the epoch",
    ),
    scalar("isoformat", "the instant in ISO 8601"),
    scalar(
        "offset",
        "the offset the instant is written at, as text; with (O), the instant declared or displayed at O",
    ),
    scalar("year", "the instant's year"),
    scalar("month", "the instant's month"),
    scalar("day", "the instant's day of the month"),
    scalar("hour", "the instant's hour"),
    scalar("minute", "the instant's minute"),
    scalar("second", "the instant's second"),
    scalar("weekday", "the instant's day of the week"),
    scalar("date", "the instant's calendar date"),
    scalar("isodate", "the instant's date in ISO 8601"),
    scalar("isomonth", "the instant's year and month in ISO 8601"),
    scalar("isoweek", "the instant's ISO week"),
    scalar("seconds", "the duration in seconds"),
    scalar("minutes", "the duration in minutes"),
    scalar("hours", "the duration in hours"),
    scalar("days", "the duration in days"),
    scalar(
        "duration",
        "the duration read from text, or from one instant to another with (FROM; TO)",
    ),
    scalar(
        "calendar",
        "the instant or period read in a calendar with (NAME); bare, the name of its reading",
    ),
    scalar(
        "era",
        "the era of the instant's calendar reading, as its CLDR code",
    ),
    scalar(
        "strptime",
        "the instant read under a format, a locale and a calendar",
    ),
    scalar(
        "strftime",
        "the instant written under a format and a locale",
    ),
    with_null(
        scalar("timex", "the time expressions of the text"),
        OnNull::Nothing,
    ),
    whole(scalar(
        "time_anchor",
        "the time expression resolved against an anchor",
    )),
    scalar("period", "the period a time expression denotes"),
    scalar("grain", "the granularity of a time expression"),
    // Encodings and the shell.
    scalar("sha256", "the SHA-256 digest, hex"),
    scalar("base64", "the text in base64"),
    scalar("base64url", "the text in URL-safe base64"),
    scalar("base32", "the text in base32"),
    scalar("crockford32", "the text in Crockford base32"),
    scalar("hex", "the text in hexadecimal"),
    with_check(
        scalar("decode", "the text decoded from a scheme"),
        Check::Decode,
    ),
    // (`sh(cmd)` is retired, 2026-11-02: the shell is the environment
    // mount `sh=shell:`, its programs the commands `sh:tr(…)`.)
    // Reductions.
    reducing(
        "count",
        "how many; --values (-v) the non-null values alone, --nulls (-n) the nulls alone",
    ),
    by_column(reducing("sum", "the sum")),
    reducing(
        "any",
        "true when any element is true (false on an empty list; null counts false)",
    ),
    reducing(
        "all",
        "true when every element is true (true on an empty list; null counts false)",
    ),
    by_column(reducing("prod", "the product")),
    by_column(reducing("min", "the least")),
    by_column(reducing("max", "the greatest")),
    by_column(reducing("mean", "the arithmetic mean")),
    reducing(
        "describe",
        "the summary statistics: count, mean, std, min, the quartiles, max",
    ),
    reducing(
        "nulls",
        "the count of null fields; on a table one count per row",
    ),
    FnSpec {
        ..scalar(
            "session",
            "the session's settings: --pretty=always|structures|off prints the results through pretty, --precision=n sets its digits; alone, the settings as a record",
        )
    },
    whole(scalar(
        "stack",
        "the header's innermost level moved into the index",
    )),
    whole(scalar(
        "unstack",
        "the index's innermost level moved into the header",
    )),
    whole(scalar(
        "autoindex",
        "the implicit index made explicit: a column `index` of consecutive labels, one per row, prepended and named the index; --start=x where to begin (a number, a quantity, an instant), --step=d the step (1 for a number; required for a quantity of the start's dimension, a duration for an instant)",
    )),
    whole(scalar(
        "autocast",
        "the columns typed again from the cells present, by the rule of the build: every undeclared column, or the columns named (autocast(:a; :b)); a declared column stays as declared",
    )),
    whole(scalar(
        "clean",
        "a scraped table's text columns cleaned into values: cells trimmed, footnote marks dropped, the null words null (--null=list; the dashes, n/a, N/A, NA by default), a percent the quantity (12 % → 12_%, the percent unit), a scale suffix applied (330.5 k → 330500; M, G, bn), numbers read under --locale=\"tag\"; every text column, or the columns named (clean(:a; :b)); a text or a list of texts likewise",
    )),
    whole(scalar(
        "correlate",
        "the foreign-key join: the topic's rows with the operand table's columns appended where the topic's key (--on=:col, or its own index) matches the operand's index as = matches; the topic's order and index kept, an unmatched row keeping nulls (--inner drops it), a clashing title landing as title_2; a label repeated in the argument's index refuses unless --first-wins or --last-wins take one row or --many every one",
    )),
    by_column(reducing("median", "the median")),
    by_column(reducing("percentile", "the Nth percentile")),
    by_column(with_check(
        reducing(
            "std",
            "the standard deviation (std(--sample) divides by n−1)",
        ),
        Check::Stat,
    )),
    by_column(with_check(
        reducing("var", "the variance (n − 1 with --sample)"),
        Check::Stat,
    )),
    reducing(
        "entropy",
        "the Shannon entropy, bits: of a stream of counts, or of the \
         distribution of a stream of values",
    ),
    reducing("ttr", "the type-token ratio: distinct values over all"),
    reducing(
        "hapax",
        "the values that occur once, in first-occurrence order",
    ),
    list(
        with_check(
            reducing(
                "skipgrams",
                "the n-grams with up to k skipped positions: skipgrams(n; k)",
            ),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    reducing(
        "jaccard",
        "the Jaccard similarity of the stream's distinct values to a list",
    ),
    reducing("yule_k", "Yule's K over a stream of counts"),
    reducing(
        "mtld",
        "the measure of textual lexical diversity over tokens",
    ),
    list(
        with_check(
            reducing("bigrams", "the adjacent pairs of the stream (ngrams(2))"),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing("trigrams", "the adjacent triples of the stream (ngrams(3))"),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing(
                "frequencies",
                "each distinct value with its count, most frequent first, as \
                 records (value, n); frequencies(K) keeps the top K; --nulls (-n) adds a \
                 row for the nulls",
            ),
            Check::Command,
        ),
        ListAnswer::Kept,
    ),
    with_check(
        reducing(
            "bins",
            "the numbers of the stream binned: n equal-width bins over min..max \
             (10 unless given) as the table #(@(from; to; count)), the nulls a last row",
        ),
        Check::Command,
    ),
    with_check(
        reducing(
            "histogram",
            "the stream drawn as bars, one text value: numbers in n equal-width \
                 bins (10 unless given), other values one bar per distinct value, most \
                 frequent first (n the most shown, the rest one 'other' bar), the nulls \
                 last; --width (-w) the longest bar in cells (40)",
        ),
        Check::Command,
    ),
    list(
        with_check(
            reducing("combinations", "every combination of N threads"),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing(
                "permutations",
                "every ordering of the threads, or of N of them",
            ),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        with_check(reducing("pairs", "every pair of threads"), Check::Command),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing("sample", "N of the threads at random, in their order"),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        reducing("shuffle", "the threads in a random order"),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing("triples", "every triple of threads"),
            Check::Command,
        ),
        ListAnswer::Always,
    ),
    list(
        with_check(
            reducing(
                "sort",
                "the threads sorted by value (sort(LOCALE), sort(-a) a tergo); --desc (-d) descending",
            ),
            Check::Keyed,
        ),
        ListAnswer::Kept,
    ),
    list(reducing("unique", "the distinct values"), ListAnswer::Kept),
    list(
        reducing("reverse", "the threads in reverse order"),
        ListAnswer::Kept,
    ),
    list(
        reducing("first", "the first N (one unless given)"),
        ListAnswer::KeptByCount,
    ),
    list(
        reducing("last", "the last N (one unless given)"),
        ListAnswer::KeptByCount,
    ),
    reducing("join", "the values joined with a separator"),
    // Associations.
    assoc("corr", false, "Pearson correlation of two expressions"),
    assoc(
        "spearman",
        false,
        "Spearman rank correlation of two expressions",
    ),
    assoc("cosine", false, "cosine similarity of two expressions"),
    assoc("delta", false, "Burrows's Delta between two expressions"),
    assoc("dp", false, "Gries's deviation of proportions"),
    assoc(
        "kappa",
        true,
        "Cohen's kappa agreement of two label expressions",
    ),
    assoc(
        "precision",
        true,
        "precision of a prediction against a truth",
    ),
    assoc("recall", true, "recall of a prediction against a truth"),
    assoc("f1", true, "the F1 score of a prediction against a truth"),
    // Whole-context commands.
    context("ungroup", "the windows' members as the context again"),
    with_check(
        context(
            "window",
            "each thread with its neighbours: window(-2..0), window(3)",
        ),
        Check::Command,
    ),
    with_check(
        // after `|` the value form: a list's items, a record's or an
        // indexed table's values moved, the keys and labels kept
        FnSpec {
            scalar: true,
            ..context("shift", "each thread's value from N threads back")
        },
        Check::Command,
    ),
    with_check(
        context("zscore", "each value standardized over the context"),
        Check::Command,
    ),
    with_check(
        context("outline", "the context as a nested outline"),
        Check::Command,
    ),
    with_check(
        context("timeline", "the context ordered on its time anchors"),
        Check::Command,
    ),
    with_check(
        on_node(context(
            "edges",
            "the edges among the context's nodes as a table, the induced subgraph: source, target, label, directed and the edge's properties; operand the collecting step, edges(->road), edges(<-road), edges(--road), edges(~*), bare edges = edges(->*); --weight=UNIT (-w) adds the weight of the unit's dimension",
        )),
        Check::Command,
    ),
    with_check(
        on_node(context(
            "nodes",
            "the context's nodes as a table: node, name, kind",
        )),
        Check::Command,
    ),
    with_check(
        on_node(context(
            "collapse",
            "one thread per distinct node among the context's threads, in order of first arrival: @- the union of their arriving edges, the capsa gathered (equal regulae once, differing ones as lists); collapse(-e) one thread per node and arriving edge",
        )),
        Check::Command,
    ),
    with_check(
        on_node(rendering(
            "tree",
            "the context drawn as a tree, the mount root on top, each node a starting point with its subtree and its crosslinks; after a plain pipe each thread's node drawn as its own tree, the drawing the thread's topic; operands: column expressions; --depth=n (-d=n) the depth; switches --kind (-k), --traits (-t), --props (-p), --record (-r); --sample=n (-s=n) draws the first n children of every node that has more",
        )),
        Check::Command,
    ),
    with_check(
        context(
            "threads",
            "the context's thread tree drawn as text, the lineage the run records when the query holds the command: every step of the expanded query a level printed as its text, a thread's line its cursor after the step as ($$_; $_), the forks children box-drawn as tree draws, alike threads merging marked (N merged) / ⤴ merged, every aggregation pipe or fold a paragraph of its own with its answers as children; --depth=n (-d=n) the steps drawn within a paragraph; --capsa (-c) every leaf's capsa after its cursor",
        ),
        Check::Command,
    ),
    with_check(
        rendering(
            "csv",
            "the records as CSV (closing: the tool renders it); after a table value, the table as CSV",
        ),
        Check::Command,
    ),
    with_check(
        FnSpec {
            ..rendering(
                "pretty",
                "the records as an aligned table (closing: the tool renders it); after a value, the value pretty-printed: a table the grid, a record one field per line, a list one item per line; a float with at most six digits after the point (-p=n sets them), numeric columns right-aligned",
            )
        },
        Check::Command,
    ),
    context(
        "encoding",
        "the output encoding (closing: the tool applies it)",
    ),
    both(
        "copy",
        "the output to the clipboard instead of the screen, exactly as it would have printed, on either pipe (closing: the tool applies it and says what it copied)",
    ),
    // Keyed aggregates.
    keyed(
        "sort_by",
        "the threads sorted by keys; --desc (-d) descending",
    ),
    keyed("unique_by", "the first thread per distinct key"),
    keyed("min_by", "the thread with the least key"),
    keyed("max_by", "the thread with the greatest key"),
    keyed("top", "the N threads with the greatest key"),
    keyed("bottom", "the N threads with the least key"),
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
        "first" | "last" | "top" | "bottom" | "shift" | "window" | "sample" | "frequencies"
        | "bins" | "histogram" | "percentile" | "ngrams" | "combinations" | "permutations"
        | "join" | "mtld" | "flatten" | "jaccard" => place == 0,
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
        "first" | "last" | "top" | "bottom" | "shift" | "window" | "sample" | "frequencies"
        | "bins" | "histogram" | "ngrams" | "combinations" | "permutations" | "flatten" | "pad"
        | "lpad" | "rpad" | "repeat" | "indent" | "round" | "stress" | "choose" => place == 0,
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
            assert!(!s.doc.is_empty(), "{} has no doc", s.name);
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
        "autocast" | "melt" | "clean" | "pivot" => true,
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
        .filter(|s| !s.doc.starts_with("retired:"))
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
