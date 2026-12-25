//! jq importer for Quarb.
//!
//! Translates a jq filter into an equivalent Quarb query over the
//! JSON adapter, following the mapping in the specification's
//! comparative guide. The translatable subset covers jq's
//! navigation, `select` filtering, and array functions; everything
//! else is refused with a [`JqError::Unsupported`] naming the
//! construct, never silently approximated.
//!
//! - Navigation: `.key` (also `."quoted key"` and `.key?`), `.[]`,
//!   `.[n]` (0-based; negative from the end), slices `.[a:b]`, and
//!   pipes between navigation commands (`.a | .b` ≡ `.a.b`).
//! - Filtering: `select(...)` with comparisons over relative paths,
//!   `has("key")`, `and`/`or`, and parenthesized groups.
//! - Functions: `length`, `keys`, `add`, `min`, `max`, `unique`,
//!   `sort`, `reverse`, `first`, `last`, `join(s)`, `map(path)`,
//!   and the array-collect idiom `[EXPR] | fn`.
//! - Not translated, and refused with the hand-written Quarb form
//!   in the refusal: `sort_by`, `min_by`, `max_by`, `group_by`,
//!   `unique_by` (the thread commands `@| sort_by`, `@| min_by`,
//!   `@| max_by`, `@| unique_by`, and a fold by a pushed key).
//!
//! jq emits *values*, so [`translate`] projects the final
//! navigation with `::`; [`translate_nodes`] leaves the result as
//! nodes (locations) instead, which pairs with `jq 'path(...)'`.
//!
//! Known semantic divergences are reported as [`Translation::notes`]
//! rather than errors:
//!
//! - Quarb streams results; jq's `map(...)`, `keys`, and slices box
//!   theirs into arrays.
//! - A missing key is an empty result in Quarb, where jq produces
//!   `null` (and a type error without `?`).
//! - Container results project as empty values (Quarb's JSON
//!   subtree serializes with a following | json); scalar leaves agree.
//!
//! The conditions of `select(...)` are written in the forms that
//! answer as jq does on null and on a missing key (its truthiness,
//! `!=`, `<` and `<=`, a comparison with `null`, two paths compared).
//! A comparison with `null` is exact, written by the node's kind. A
//! comparison of a read with any other literal, or with another
//! read, agrees with jq where both sides are of one scalar kind and
//! is told in a note ([`KINDS_NOTE`]): jq tells the kinds of JSON
//! apart, ranks them, a string above every number, and compares two
//! containers part by part; Quarb compares the values, and a
//! container's is null.

mod export;
pub use export::{KEY_READ_NOTE, export, export_lenient};

use quarb::diagnostic as d;
use std::fmt::Write as _;

/// An error translating a jq filter.
#[derive(Debug, thiserror::Error)]
pub enum JqError {
    #[error("jq syntax error at offset {0}: {1}")]
    Syntax(usize, String),
    /// A Quarb query handed to the exporter that does not parse: the
    /// parser's own error, which is no syntax error of jq.
    #[error("{0}")]
    Query(String),
    #[error("unsupported jq construct: {0}")]
    Unsupported(String),
    /// A construct of jq with no Quarb translation: the diagnostic
    /// code of the reason (`SLICE_NOT_TRANSLATED`; ruling 2026-11-17,
    /// one word per reason) and the reason.
    #[error("unsupported jq construct: {1}")]
    NotTranslated(&'static str, String),
    /// The same, for a construct the strict translator refuses and
    /// the lenient one takes: the refusal's tail may name the flag.
    #[error("unsupported jq construct: {1}")]
    Lenient(&'static str, String),
}

impl JqError {
    /// The code and the reason of a refusal that has a word, and
    /// whether `--lenient` translates what was refused.
    pub fn not_translated(&self) -> Option<(&'static str, &str, bool)> {
        match self {
            JqError::NotTranslated(code, reason) => Some((code, reason, false)),
            JqError::Lenient(code, reason) => Some((code, reason, true)),
            _ => None,
        }
    }
}

/// A successful translation: the Quarb query, plus notes on known
/// semantic divergences that apply to it.
#[derive(Debug)]
pub struct Translation {
    pub query: String,
    pub notes: Vec<String>,
    /// What a lenient translation gives up: one line for each place
    /// where the Quarb construct chosen answers differently from
    /// jq. Empty for a strict translation, and for a lenient one of
    /// a filter that needed no leniency.
    pub warnings: Vec<String>,
}

/// Translate a jq filter to a value-projecting Quarb query (the
/// final navigation gets `::`, matching jq's value output).
pub fn translate(jq: &str) -> Result<Translation, JqError> {
    translate_inner(jq, true, false)
}

/// [`translate`] under `--lenient` (the ruling of 2026-11-17): a
/// construct with no exact Quarb counterpart is translated to the
/// nearest one, and each divergence is named in
/// [`Translation::warnings`]. Today that is the by-key functions:
/// `sort_by`, `min_by`, `max_by`, `unique_by`, and `group_by(KEY) |
/// map(length)`. A filter that needs no leniency translates as it
/// does strictly.
pub fn translate_lenient(jq: &str) -> Result<Translation, JqError> {
    translate_inner(jq, true, true)
}

/// [`translate_nodes`] under `--lenient`.
pub fn translate_nodes_lenient(jq: &str) -> Result<Translation, JqError> {
    translate_inner(jq, false, true)
}

/// Translate a jq filter to a node query (no final projection); the
/// results are node locations, comparable with `jq 'path(...)'`.
pub fn translate_nodes(jq: &str) -> Result<Translation, JqError> {
    translate_inner(jq, false, false)
}

fn translate_inner(jq: &str, project: bool, lenient: bool) -> Result<Translation, JqError> {
    let tokens = lex(jq)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        notes: Vec::new(),
        lenient,
        project,
        warnings: Vec::new(),
        boxed: false,
    };
    let query = parser.program(project)?;
    if parser.pos < parser.tokens.len() {
        let (token, at) = &parser.tokens[parser.pos];
        // what stands after a whole filter is often jq the translator
        // has no form for: the comma, a subtraction
        return Err(match token {
            Tok::Comma => JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "the comma operator (several outputs of one input)".into(),
            ),
            Tok::Minus => JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "arithmetic (the '-' operator)".into(),
            ),
            // (`.books | length > 3` was "unexpected trailing '>'")
            Tok::Cmp(op) => JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                format!(
                    "a comparison outside select (the '{op}' operator: it answers true or \
                     false for each input)"
                ),
            ),
            _ => JqError::Syntax(*at, format!("unexpected trailing '{token}'")),
        });
    }
    let mut notes = parser.notes;
    notes.dedup();
    let mut warnings = parser.warnings;
    warnings.dedup();
    Ok(Translation {
        query,
        notes,
        warnings,
    })
}

// ---------------------------------------------------------------- lexer

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Dot,
    DotDot,
    Pipe,
    LBracket,
    RBracket,
    LParen,
    RParen,
    Colon,
    Comma,
    Question,
    Minus,
    Cmp(&'static str),
    And,
    Or,
    Not,
    Number(String),
    Str(String),
    /// An identifier; `true` when immediately followed by `(`.
    Ident(String, bool),
    Var(String),
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Dot => write!(f, "."),
            Tok::DotDot => write!(f, ".."),
            Tok::Pipe => write!(f, "|"),
            Tok::LBracket => write!(f, "["),
            Tok::RBracket => write!(f, "]"),
            Tok::LParen => write!(f, "("),
            Tok::RParen => write!(f, ")"),
            Tok::Colon => write!(f, ":"),
            Tok::Comma => write!(f, ","),
            Tok::Question => write!(f, "?"),
            Tok::Minus => write!(f, "-"),
            Tok::Cmp(op) => write!(f, "{op}"),
            Tok::And => write!(f, "and"),
            Tok::Or => write!(f, "or"),
            Tok::Not => write!(f, "not"),
            Tok::Number(n) => write!(f, "{n}"),
            Tok::Str(s) => write!(f, "\"{s}\""),
            Tok::Ident(n, _) => write!(f, "{n}"),
            Tok::Var(v) => write!(f, "${v}"),
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The record a jq object construction of plain paths is in Quarb:
/// `{who: .actor.user, id}`'s like, `| %(who = /actor::user; ::id)`.
/// `None` where a value is more than a path of plain names.
fn record_form(body: &str) -> Option<String> {
    let plain =
        |name: &str| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    let read = |path: &str| -> Option<String> {
        let names: Vec<&str> = path.strip_prefix('.')?.split('.').collect();
        let (last, before) = names.split_last()?;
        if !names.iter().all(|n| plain(n)) {
            return None;
        }
        Some(match before {
            [] => format!("::{last}"),
            before => format!("/{}::{last}", before.join("/")),
        })
    };
    let mut fields = Vec::new();
    for pair in body.split(',') {
        fields.push(match pair.split_once(':') {
            Some((key, value)) => {
                let key = key.trim().trim_matches('"');
                if !plain(key) {
                    return None;
                }
                format!("{key} = {}", read(value.trim())?)
            }
            // `{id}` and `{.id}`: the field under its own name
            None => {
                let name = pair.trim().trim_start_matches('.');
                if !plain(name) {
                    return None;
                }
                format!("::{name}")
            }
        });
    }
    Some(format!("| %({})", fields.join("; ")))
}

fn lex(input: &str) -> Result<Vec<(Tok, usize)>, JqError> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at = i;
        match c {
            c if c.is_whitespace() => i += 1,
            '.' => {
                if chars.get(i + 1) == Some(&'.') {
                    tokens.push((Tok::DotDot, at));
                    i += 2;
                } else {
                    tokens.push((Tok::Dot, at));
                    i += 1;
                }
            }
            '|' => {
                tokens.push((Tok::Pipe, at));
                i += 1;
            }
            '[' => {
                tokens.push((Tok::LBracket, at));
                i += 1;
            }
            ']' => {
                tokens.push((Tok::RBracket, at));
                i += 1;
            }
            '(' => {
                tokens.push((Tok::LParen, at));
                i += 1;
            }
            ')' => {
                tokens.push((Tok::RParen, at));
                i += 1;
            }
            '{' => {
                // The message shows the Quarb form, as the code's
                // page says it does (the articles' review of
                // 2026-11-26, 02 X3: it said "Write it in Quarb" and
                // showed nothing): the record of the same fields
                // where each is a plain path, the record in general
                // otherwise.
                let body: String = chars[i + 1..].iter().take_while(|c| **c != '}').collect();
                let form =
                    record_form(&body).unwrap_or_else(|| "| %(name = /path::key)".to_string());
                return Err(JqError::NotTranslated(
                    d::CONSTRUCT_NOT_TRANSLATED,
                    format!(
                        "object construction {{...}}: in a hand-written query it is a record \
                         after a pipe, '{form}'"
                    ),
                ));
            }
            ':' => {
                tokens.push((Tok::Colon, at));
                i += 1;
            }
            ',' => {
                tokens.push((Tok::Comma, at));
                i += 1;
            }
            '?' => {
                tokens.push((Tok::Question, at));
                i += 1;
            }
            '-' => {
                tokens.push((Tok::Minus, at));
                i += 1;
            }
            '=' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push((Tok::Cmp("=="), at));
                    i += 2;
                } else {
                    return Err(JqError::NotTranslated(
                        d::CONSTRUCT_NOT_TRANSLATED,
                        "assignment (=)".into(),
                    ));
                }
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push((Tok::Cmp("!="), at));
                    i += 2;
                } else {
                    return Err(JqError::Syntax(at, "lone '!'".into()));
                }
            }
            '<' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push((Tok::Cmp("<="), at));
                    i += 2;
                } else {
                    tokens.push((Tok::Cmp("<"), at));
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push((Tok::Cmp(">="), at));
                    i += 2;
                } else {
                    tokens.push((Tok::Cmp(">"), at));
                    i += 1;
                }
            }
            '"' => {
                let mut text = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                        match chars.get(i) {
                            Some('"') => text.push('"'),
                            Some('\\') => text.push('\\'),
                            Some('n') => text.push('\n'),
                            Some('t') => text.push('\t'),
                            Some('(') => {
                                return Err(JqError::NotTranslated(
                                    d::CONSTRUCT_NOT_TRANSLATED,
                                    "string interpolation".into(),
                                ));
                            }
                            Some(other) => {
                                return Err(JqError::NotTranslated(
                                    d::LITERAL_NOT_TRANSLATED,
                                    format!("the string escape \\{other}"),
                                ));
                            }
                            None => break,
                        }
                        i += 1;
                    } else {
                        text.push(chars[i]);
                        i += 1;
                    }
                }
                if i == chars.len() {
                    return Err(JqError::Syntax(at, "unterminated string".into()));
                }
                i += 1;
                tokens.push((Tok::Str(text), at));
            }
            '$' => {
                let mut name = String::new();
                i += 1;
                while chars.get(i).is_some_and(|&c| is_ident_char(c)) {
                    name.push(chars[i]);
                    i += 1;
                }
                tokens.push((Tok::Var(name), at));
            }
            c if c.is_ascii_digit() => {
                let mut text = String::new();
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    text.push(chars[i]);
                    i += 1;
                }
                if chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(char::is_ascii_digit)
                {
                    text.push('.');
                    i += 1;
                    while chars.get(i).is_some_and(char::is_ascii_digit) {
                        text.push(chars[i]);
                        i += 1;
                    }
                }
                tokens.push((Tok::Number(text), at));
            }
            c if is_ident_start(c) => {
                let mut text = String::new();
                while chars.get(i).is_some_and(|&c| is_ident_char(c)) {
                    text.push(chars[i]);
                    i += 1;
                }
                let tok = match text.as_str() {
                    "and" => Tok::And,
                    "or" => Tok::Or,
                    "not" => Tok::Not,
                    "reduce" | "foreach" | "as" | "if" | "then" | "elif" | "else" | "end"
                    | "def" | "try" | "catch" | "import" | "include" | "label" => {
                        return Err(JqError::NotTranslated(
                            d::CONSTRUCT_NOT_TRANSLATED,
                            format!("the {text} construct"),
                        ));
                    }
                    _ => Tok::Ident(text, chars.get(i) == Some(&'(')),
                };
                tokens.push((tok, at));
            }
            // Arithmetic and the alternative operator are jq, with no
            // translation: refused by the reason's code, not told as
            // a mistake in the filter ("unexpected '*'").
            '/' if chars.get(i + 1) == Some(&'/') => {
                return Err(JqError::NotTranslated(
                    d::CONSTRUCT_NOT_TRANSLATED,
                    "the alternative operator '//'".into(),
                ));
            }
            '*' | '+' | '/' | '%' => {
                return Err(JqError::NotTranslated(
                    d::CONSTRUCT_NOT_TRANSLATED,
                    format!("arithmetic (the '{c}' operator)"),
                ));
            }
            // (`any(.tags[]; . == "verse")` was "unexpected ';'")
            ';' => {
                return Err(JqError::NotTranslated(
                    d::FUNCTION_NOT_TRANSLATED,
                    "a function of more than one argument (the ';' between them)".into(),
                ));
            }
            other => {
                return Err(JqError::Syntax(at, format!("unexpected '{other}'")));
            }
        }
    }
    Ok(tokens)
}

// --------------------------------------------------------------- parser

/// What the pipeline has produced so far.
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// A node set; navigation may continue.
    Nodes,
    /// The element nodes of a slice. jq boxes a slice into a new
    /// array, so the commands that would consume that array (`map`,
    /// array functions, `length`) must not iterate again.
    Elements,
    /// A value stream still awaiting its `::` projection (after
    /// `map(...)` or an array collect).
    PendingValues,
    /// Projected values (after an aggregate); only further
    /// aggregates may follow.
    Values,
    /// The elements of an array as threads in the order a by-key
    /// function gave them (`--lenient`), their nodes kept: an index,
    /// a slice, `[]`, `length`, `first`, `last` or `map(path)` may
    /// follow.
    Ordered,
    /// One element picked out of an ordered array (the several that
    /// tie, for `min_by` and `max_by`), or its elements iterated: a
    /// path may follow, read as a value.
    Picked,
}

/// jq functions that consume an array and reduce or reorder it,
/// with their Quarb aggregate counterparts (jq's `unique` sorts;
/// Quarb's preserves first-seen order, so it composes with `sort`).
fn array_fn(name: &str) -> Option<&'static str> {
    Some(match name {
        "add" => "sum",
        "unique" => "unique @| sort",
        "sort" => "sort",
        // jq's extremes are by its order of all values: null below
        // false below true below the numbers below the texts, which
        // is the order Quarb's `sort` keeps (probed against jq over
        // the mixed list). Quarb's `min` and `max` compare the values
        // that read as numbers, so they skip a null where jq answers
        // it for the least, and answer null for texts.
        "min" => "sort @| first",
        "max" => "sort @| last",
        "first" => "first",
        "last" => "last",
        "reverse" => "reverse",
        "join" => "join",
        _ => return None,
    })
}

/// jq's `add` over the list the reducer has gathered: the texts
/// joined where one of the items is a text, else their sum.
const ADD: &str = "(\"text\" <<= ($_ $| type) ? ($_ | join(\"\")) : ($_ | sum))";

/// Whether an array function answers an array (the others answer
/// one value of it).
fn answers_an_array(f: &str) -> bool {
    matches!(f, "sort" | "unique" | "reverse")
}

/// Whether the path written so far stands on several nodes: it
/// iterated (`[]`, `/*`), or was filtered or sliced by a bracket.
fn iterated(path: &str) -> bool {
    path.contains("/*") || path.contains('[')
}

/// jq's functions that sort, pick, group or dedup an array by a
/// key.
fn by_key_fn(name: &str) -> bool {
    matches!(
        name,
        "sort_by" | "min_by" | "max_by" | "group_by" | "unique_by"
    )
}

/// The refusal of a by-key function. None of them is translated
/// (ruled 2026-11-17): the refusal names what a hand-written query
/// says and where its answer differs from jq's, over the filter's
/// own array (`array`, the path so far) and key (`key`, the
/// argument as a Quarb key) when they are plain, with the places
/// named otherwise.
fn by_key_refusal(f: &str, array: Option<&str>, key: Option<&str>, flag: bool) -> String {
    let a = array.unwrap_or("ARRAY");
    let k = key.unwrap_or("KEY");
    let way = match f {
        "sort_by" => format!(
            "Quarb sorts the threads and keeps the nodes: {a}/* @| sort_by({k}), then @| [1] \
             for the first element or @| [..3] for the first three; a null key sorts last \
             there, first in jq"
        ),
        "min_by" => format!(
            "{a}/* @| min_by({k}): every thread that ties for the least key answers, where \
             jq answers the first, and a null key does not compete, where jq takes it for \
             the least"
        ),
        "max_by" => format!(
            "{a}/* @| max_by({k}): every thread that ties for the greatest key answers, \
             where jq answers the last"
        ),
        "group_by" => format!(
            "Quarb pushes the key and folds by it: {a}/* | .k({k}) @|{{.k}} count, or \
             another fold in the place of count; one result a group, the groups in the \
             order of first appearance, where jq sorts them by the key"
        ),
        _ => format!(
            "{a}/* @| unique_by({k}): the first thread of each key, in the order of first \
             appearance; jq answers them sorted by the key, which @| sort_by({k}) before \
             it gives"
        ),
    };
    let places = match (array, key) {
        (Some(_), Some(_)) => "",
        (None, Some(_)) => "; ARRAY is the path to the array",
        (Some(_), None) => "; KEY is a value read from the element, as ::price",
        (None, None) => {
            "; ARRAY is the path to the array, KEY a value read from the element, as ::price"
        }
    };
    // What `--lenient` does with it, where the refusal is the
    // strict translator's.
    let lenient = match (flag, f) {
        (false, _) => "",
        (true, "group_by") => {
            "; --lenient translates group_by(KEY) | map(length), the size of each group, \
             with a warning where the result differs from jq's"
        }
        // the refusal's tail names the flag
        (true, _) => "",
    };
    format!("the {f} function (in a hand-written query: {way}{places}){lenient}")
}

struct Parser {
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    notes: Vec<String>,
    /// `--lenient`: translate to the nearest construct and warn.
    lenient: bool,
    /// Whether the result is projected to values (`translate`) or
    /// left as nodes (`translate_nodes`).
    project: bool,
    warnings: Vec<String>,
    /// Whether what the filter read so far answers is ONE ARRAY in
    /// jq, where the Quarb path written for it answers a value for
    /// each item: the array constructor, `map`, a slice, `sort`,
    /// `unique`, `reverse`, `keys`, the by-key functions that answer
    /// an array. A filter that ends so is closed with `@| @`, which
    /// answers one list (ruling 2026-11-24: "Agreed with the boxed jq
    /// array by default"); a reducer or an iteration after it reads
    /// the items as the path gives them, and nothing is made.
    boxed: bool,
}

/// A condition as written, with no `((!` in it: two opening
/// parentheses glued to a `!` are Quarb's node-id anchor, `((!ID))`,
/// and a group around a negation would be read as one (`((!(a >
/// 9)))` answers null). A space parts them.
fn apart(cond: String) -> String {
    cond.replace("((!", "( (!")
}

/// The note of the first tolerated difference (spec: Bridges, "a
/// plain read of a key, where jq answers null for a key that is
/// missing and the container for a key that holds one, and the
/// translation reads a scalar"), with both of its halves: the
/// missing key is the one that changes a count.
const PLAIN_READ: &str = "value projection: scalar leaves agree with jq; a key that is missing \
                          answers nothing here, where jq answers null; a container projects \
                          as empty here \u{2014} pipe it through | json to serialize the \
                          subtree";

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|(t, _)| t)
    }

    fn bump(&mut self) -> Option<Tok> {
        let t = self.tokens.get(self.pos).map(|(t, _)| t.clone());
        self.pos += 1;
        t
    }

    fn expect(&mut self, tok: Tok, what: &str) -> Result<(), JqError> {
        if self.peek() == Some(&tok) {
            self.pos += 1;
            Ok(())
        } else {
            let at = self
                .tokens
                .get(self.pos)
                .map(|(_, at)| *at)
                .unwrap_or_default();
            Err(JqError::Syntax(at, format!("expected {what}")))
        }
    }

    /// The whole program: a pipeline, or the array-collect idiom
    /// `[PIPELINE] | fn | ...`.
    fn program(&mut self, project: bool) -> Result<String, JqError> {
        // `[...]` at the very start is an array collect.
        if self.peek() == Some(&Tok::LBracket) {
            self.pos += 1;
            let mut out = String::new();
            let mut state = self.pipeline(&mut out)?;
            self.expect(Tok::RBracket, "']' to close the array collect")?;
            // The collected values are the projected stream.
            // (the read in the brackets is the plain read, and its
            // tolerated difference is told wherever it is written:
            // "Neither case is told of" speaks of the brackets. A
            // book with no `pages` is a null in jq's array and no
            // item here, so `[.books[].pages] | length` was 4 for
            // jq's 5 with no word. The review of 2026-12-17,
            // bridges-sql B-J1, read by lang on 2026-12-18.)
            match state {
                State::Nodes | State::Elements => {
                    out.push_str("::");
                    self.notes.push(PLAIN_READ.into());
                }
                State::PendingValues => out.push_str("::"),
                State::Ordered | State::Picked => {
                    out.push_str(" | ::");
                    self.notes.push(PLAIN_READ.into());
                }
                State::Values => {}
            }
            state = State::Values;
            self.boxed = true;
            while self.peek() == Some(&Tok::Pipe) {
                self.pos += 1;
                state = self.aggregate_command(&mut out, state)?;
            }
            self.close_box(&mut out, project);
            return Ok(out);
        }

        let mut out = String::new();
        let state = self.pipeline(&mut out)?;
        // A bare `.` navigates nowhere: it is the document root.
        if out.is_empty() && state == State::Nodes {
            out.push('^');
        }
        match state {
            State::Nodes | State::Elements => {
                if project {
                    out.push_str("::");
                    self.notes.push(PLAIN_READ.into());
                }
            }
            State::PendingValues => out.push_str("::"),
            State::Values => {}
            // The ordered elements are nodes still: their values
            // through a pipe, as a step's `::` would give them.
            State::Ordered | State::Picked => {
                if project {
                    out.push_str(" | ::");
                    self.notes.push(PLAIN_READ.into());
                }
            }
        }
        self.close_box(&mut out, project);
        Ok(out)
    }

    /// Close a filter whose whole answer is one array in jq: the
    /// values the path answers, as one list. (A translation that
    /// answers nodes has no values to list.)
    fn close_box(&mut self, out: &mut String, project: bool) {
        if self.boxed && project {
            out.push_str(" @| @");
        }
    }

    /// A pipeline of commands, stopping at `]`, `)`, or end.
    fn pipeline(&mut self, out: &mut String) -> Result<State, JqError> {
        let mut state = self.command(out, State::Nodes)?;
        while self.peek() == Some(&Tok::Pipe) {
            self.pos += 1;
            state = self.command(out, state)?;
        }
        Ok(state)
    }

    /// One pipeline command.
    fn command(&mut self, out: &mut String, state: State) -> Result<State, JqError> {
        // (a command reads what stood before it; whether its own
        // answer is one array is said by the arm that makes one)
        self.boxed = false;
        match self.peek() {
            Some(Tok::Dot) if matches!(state, State::Ordered | State::Picked) => {
                self.ordered_path(out, state)
            }
            Some(Tok::Dot) => {
                if state == State::Elements {
                    return Err(JqError::NotTranslated(
                        d::SLICE_NOT_TRANSLATED,
                        "navigation on a sliced array (iterate the slice with [] first)".into(),
                    ));
                }
                if state != State::Nodes {
                    return Err(JqError::NotTranslated(
                        d::VALUES_NOT_TRANSLATED,
                        "navigation after a value-producing command".into(),
                    ));
                }
                let sliced = self.nav_path(out)?;
                Ok(if sliced {
                    State::Elements
                } else {
                    State::Nodes
                })
            }
            Some(Tok::DotDot) => Err(JqError::NotTranslated(
                d::DESCENT_NOT_TRANSLATED,
                "recursive descent .. (use Quarb's // in a hand-written query)".into(),
            )),
            Some(Tok::Ident(f, true)) if f == "select" => {
                if state == State::Elements {
                    return Err(JqError::NotTranslated(
                        d::SLICE_NOT_TRANSLATED,
                        "select on a sliced array (jq tests the whole array; iterate \
                         the slice with [] first)"
                            .into(),
                    ));
                }
                if state != State::Nodes {
                    return Err(JqError::NotTranslated(
                        d::VALUES_NOT_TRANSLATED,
                        "select after a value-producing command".into(),
                    ));
                }
                self.pos += 1;
                self.expect(Tok::LParen, "'(' after select")?;
                let mut cond = self.cond_or()?;
                while self.peek() == Some(&Tok::Pipe) {
                    cond = self.negated(cond)?;
                }
                self.expect(Tok::RParen, "')' to close select")?;
                // A `select` on the root itself: brackets with no
                // path before them are no query (`. | select(.t ==
                // "x") | .w` came out as `[/t:: = "x"]/w::`). The
                // root's one thread is filtered, and what follows is
                // read below it, as after a pick.
                if out.is_empty() {
                    write!(out, "^ @| [{cond}]").unwrap();
                    return Ok(State::Picked);
                }
                write!(out, "[{cond}]").unwrap();
                Ok(State::Nodes)
            }
            Some(Tok::Ident(f, true)) if f == "map" && state == State::Ordered => {
                self.pos += 1;
                self.expect(Tok::LParen, "'(' after map")?;
                if self.peek() != Some(&Tok::Dot) {
                    return Err(JqError::NotTranslated(
                        d::MAP_NOT_TRANSLATED,
                        "map with a non-path body".into(),
                    ));
                }
                let mut path = String::new();
                if self.nav_path(&mut path)? {
                    return Err(JqError::NotTranslated(
                        d::SLICE_NOT_TRANSLATED,
                        "a slice inside map".into(),
                    ));
                }
                self.expect(Tok::RParen, "')' to close map")?;
                self.value_below(out, &path)?;
                self.boxed = true;
                Ok(State::Values)
            }
            Some(Tok::Ident(f, true)) if f == "map" => {
                if !matches!(state, State::Nodes | State::Elements) {
                    return Err(JqError::NotTranslated(
                        d::VALUES_NOT_TRANSLATED,
                        "map after a value-producing command".into(),
                    ));
                }
                self.pos += 1;
                self.expect(Tok::LParen, "'(' after map")?;
                // A slice already streams its elements; an array node
                // still needs iterating.
                if state == State::Nodes {
                    out.push_str("/*");
                }
                if self.peek() == Some(&Tok::Dot) {
                    if self.nav_path(out)? {
                        return Err(JqError::NotTranslated(
                            d::SLICE_NOT_TRANSLATED,
                            "a slice inside map".into(),
                        ));
                    }
                } else {
                    return Err(JqError::NotTranslated(
                        d::MAP_NOT_TRANSLATED,
                        "map with a non-path body".into(),
                    ));
                }
                self.expect(Tok::RParen, "')' to close map")?;
                self.boxed = true;
                // (`map(.k)` reads the key of each item: the plain
                // read, told as it is anywhere)
                self.notes.push(PLAIN_READ.into());
                Ok(State::PendingValues)
            }
            Some(Tok::Ident(f, false)) if f == "length" => {
                self.pos += 1;
                match state {
                    // jq's `length` by the kind of the value: the
                    // items of an array and the keys of an object,
                    // the characters of a text, the absolute value
                    // of a number, 0 for null. `:::length` answers
                    // the first three and null for a number and for
                    // null, so the longer form is the exact one:
                    // `.n | length` over 3 answered null, and
                    // `.tags | length` over a null `tags` null for
                    // jq's 0. (The review of 2026-12-17, bridges-sql
                    // B-J2; the form is lang's, run on 0.79.0 beside
                    // jq 1.8.2.)
                    State::Nodes => {
                        out.push_str(" | (:::length ?? (:: | abs) ?? 0)");
                        // (the read before it is the plain read: a
                        // key that is missing answers nothing here,
                        // where jq's `length` of its null is 0. The
                        // note stood only where a read ends the
                        // query, so `.nosuch | length` answered
                        // nothing and told nothing. Lang's finding
                        // of 2026-12-18, fix F49.)
                        if !self.notes.iter().any(|n| n == PLAIN_READ) {
                            self.notes.push(PLAIN_READ.into());
                        }
                        Ok(State::Values)
                    }
                    // A slice's length is its element count.
                    State::Elements => {
                        out.push_str(":: @| count");
                        Ok(State::Values)
                    }
                    // Counting a projected stream.
                    State::PendingValues => {
                        out.push_str(":: @| count");
                        Ok(State::Values)
                    }
                    State::Values | State::Ordered => {
                        out.push_str(" @| count");
                        Ok(State::Values)
                    }
                    State::Picked => Err(JqError::NotTranslated(
                        d::VALUES_NOT_TRANSLATED,
                        "length of an element picked after a by-key function".into(),
                    )),
                }
            }
            Some(Tok::Ident(f, false)) if f == "keys" => {
                if state != State::Nodes {
                    return Err(JqError::NotTranslated(
                        d::VALUES_NOT_TRANSLATED,
                        "keys after a value-producing command".into(),
                    ));
                }
                self.pos += 1;
                // (after an iterated path jq answers the keys of
                // each node; the one stream below would mix them)
                if iterated(out) {
                    return Err(JqError::NotTranslated(
                        d::FUNCTION_NOT_TRANSLATED,
                        "keys of each node of an iterated path (jq answers an array for \
                         each; Quarb streams the names: '| (/*:name @| sort)' by hand)"
                            .into(),
                    ));
                }
                self.differs(
                    "keys: of an array jq answers the indices from zero, where Quarb names \
                     the items from one (an object's keys agree)",
                )?;
                // Child names, sorted — jq's keys sorts.
                out.push_str("/*:name @| sort");
                self.boxed = true;
                Ok(State::Values)
            }
            Some(Tok::Ident(f, calls)) if array_fn(f).is_some() => {
                let f = f.clone();
                let fname = array_fn(&f).unwrap();
                let calls = *calls;
                self.pos += 1;
                let arg = if calls {
                    self.expect(Tok::LParen, "'('")?;
                    let Some(Tok::Str(s)) = self.bump() else {
                        return Err(JqError::NotTranslated(
                            d::FUNCTION_NOT_TRANSLATED,
                            format!("{f} with a non-literal argument"),
                        ));
                    };
                    self.expect(Tok::RParen, "')'")?;
                    Some(s)
                } else {
                    None
                };
                let call = match arg {
                    Some(s) => format!("{fname}({})", quarb_literal(&s)?),
                    None => fname.to_string(),
                };
                // jq's `add` joins texts and adds numbers, by what
                // the array holds, where `@| sum` adds what reads as
                // a number and answers null for texts that write
                // none: `.w | add` over ["a","b"] is "ab" in jq and
                // was null here, and over ["3","4"] "34" against 7.
                // The exact form gathers the items and asks their
                // kinds: a text among them joins, else the sum.
                // (Lang's finding J4 of 2026-12-18, the form run on
                // 0.79.0 beside jq 1.8.2.)
                let call = if f == "add" {
                    format!("@ | {ADD}")
                } else {
                    call
                };
                // The items of an array are read by the plain read,
                // whose tolerated difference is told wherever it is
                // written: over an array that holds containers `.v |
                // max` is an object in jq and a scalar here, with no
                // word. (Lang's finding J5 of 2026-12-18; the note of
                // bridges-sql B-J1.)
                if matches!(state, State::Nodes | State::Elements) {
                    self.notes.push(PLAIN_READ.into());
                }
                match state {
                    // jq array functions consume an array node:
                    // iterate it and aggregate the values. A slice
                    // already streams its elements.
                    //
                    // Where the path so far has iterated
                    // (`.books[] | .tags | join(",")`) each of its
                    // nodes is an array of its own and jq reduces
                    // each: the context's reducer joined them all
                    // into one answer, with no note. A function of
                    // one value is written per thread, in
                    // parentheses; one that answers an array has no
                    // such form (Quarb streams the items of every
                    // array), and is refused there.
                    State::Nodes if iterated(out) => {
                        if matches!(f.as_str(), "sort" | "unique" | "reverse") {
                            return Err(JqError::NotTranslated(
                                d::FUNCTION_NOT_TRANSLATED,
                                format!(
                                    "{f} of each array of an iterated path (jq answers an \
                                     array for each; Quarb streams the items: '| (/*:: @| \
                                     {call})' by hand)"
                                ),
                            ));
                        }
                        write!(out, " | (/*:: @| {call})").unwrap()
                    }
                    State::Nodes => write!(out, "/*:: @| {call}").unwrap(),
                    State::Elements | State::PendingValues => write!(out, ":: @| {call}").unwrap(),
                    State::Values => write!(out, " @| {call}").unwrap(),
                    // An ordered array keeps its nodes: its first or
                    // its last element is a thread index.
                    State::Ordered if f == "first" => {
                        out.push_str(" @| [1]");
                        return Ok(State::Picked);
                    }
                    State::Ordered if f == "last" => {
                        out.push_str(" @| [-1]");
                        return Ok(State::Picked);
                    }
                    State::Ordered | State::Picked => {
                        return Err(JqError::NotTranslated(
                            d::FUNCTION_NOT_TRANSLATED,
                            format!(
                                "{f} after a by-key function (index the ordered array, slice it, \
                             iterate it with [] or take its length)"
                            ),
                        ));
                    }
                }
                self.boxed = answers_an_array(&f);
                Ok(State::Values)
            }
            // The by-key functions are not translated (ruled
            // 2026-11-17): the refusal names the Quarb way, over the
            // filter's own array and key where both are plain.
            Some(Tok::Ident(f, _)) if by_key_fn(f) => {
                let f = f.clone();
                if self.lenient {
                    return self.by_key_lenient(out, state, &f);
                }
                let key = self.plain_path_key();
                let array = (state == State::Nodes).then(|| out.clone());
                Err(JqError::Lenient(
                    d::SORT_NOT_TRANSLATED,
                    by_key_refusal(&f, array.as_deref(), key.as_deref(), true),
                ))
            }
            Some(Tok::Ident(f, _)) => Err(JqError::NotTranslated(
                d::FUNCTION_NOT_TRANSLATED,
                format!("the {f} function"),
            )),
            Some(Tok::Var(v)) => Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                format!("the variable ${v}"),
            )),
            Some(Tok::LBracket) => Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "array construction inside a pipeline (only supported at the start)".into(),
            )),
            // Valid jq the translator has no form for, where a
            // command is read, by its name. (Each was "jq syntax
            // error at offset 0: expected a command, found …": a
            // filter in parentheses, a literal as a filter. The
            // review of 2026-12-17, bridges-sql B-M1.)
            Some(Tok::LParen) => Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "a filter in parentheses where a step or a function is read".into(),
            )),
            Some(Tok::Str(_) | Tok::Number(_)) => Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "a literal as a filter (it answers the literal once for each input)".into(),
            )),
            other => {
                let what = other.map(|t| t.to_string()).unwrap_or_else(|| "end".into());
                // (at the place it stands: the offset was written 0)
                let at = self
                    .tokens
                    .get(self.pos)
                    .or(self.tokens.last())
                    .map_or(0, |(_, at)| *at);
                Err(JqError::Syntax(
                    at,
                    format!("expected a command, found {what}"),
                ))
            }
        }
    }

    /// A navigation path starting at `.`: `.a.b[0]["k"][]?[1:3]…`,
    /// emitted as Quarb steps. Returns whether the path ends in a
    /// slice (whose elements Quarb streams where jq boxes an array).
    fn nav_path(&mut self, out: &mut String) -> Result<bool, JqError> {
        self.expect(Tok::Dot, "'.'")?;
        self.nav_segments(out)
    }

    /// The segments of a path after its leading `.`.
    fn nav_segments(&mut self, out: &mut String) -> Result<bool, JqError> {
        let mut sliced = false;
        loop {
            // After a slice, only `[]` (which iterates the boxed
            // array back to the same elements, so the path is the
            // same and its answer is a stream again, no array) or `?`
            // may follow within the path.
            if sliced {
                match self.peek() {
                    Some(Tok::LBracket)
                        if self.tokens.get(self.pos + 1).map(|(t, _)| t)
                            == Some(&Tok::RBracket) =>
                    {
                        self.pos += 2;
                        sliced = false;
                        self.boxed = false;
                        continue;
                    }
                    Some(Tok::Ident(_, false) | Tok::Str(_) | Tok::LBracket | Tok::Dot) => {
                        return Err(JqError::NotTranslated(
                            d::SLICE_NOT_TRANSLATED,
                            "indexing into a slice (iterate it with [] first)".into(),
                        ));
                    }
                    _ => break,
                }
            }
            match self.peek() {
                Some(Tok::Ident(name, false)) => {
                    let name = name.clone();
                    self.pos += 1;
                    write!(out, "/{}", quarb_name(&name)).unwrap();
                }
                Some(Tok::Str(key)) => {
                    // `."quoted key"`
                    let key = key.clone();
                    self.pos += 1;
                    write!(out, "/{}", quarb_name(&key)).unwrap();
                }
                Some(Tok::LBracket) => {
                    self.pos += 1;
                    sliced = self.bracket_segment(out)?;
                }
                Some(Tok::Dot) => {
                    self.pos += 1;
                    continue;
                }
                Some(Tok::Question) => {
                    self.pos += 1;
                    self.notes.push(
                        "?: a missing key is an empty result in Quarb (jq yields null, \
                         or a type error without ?)"
                            .into(),
                    );
                }
                _ => break,
            }
        }
        Ok(sliced)
    }

    /// The inside of a `[...]` path segment (after the `[`):
    /// iterate `[]`, index `[n]` / `[-n]`, slice `[a:b]`, or string
    /// key `["k"]`. Returns whether the segment was a slice.
    fn bracket_segment(&mut self, out: &mut String) -> Result<bool, JqError> {
        // `[]` — iterate.
        if self.peek() == Some(&Tok::RBracket) {
            self.pos += 1;
            out.push_str("/*");
            return Ok(false);
        }
        // `["key"]`.
        if let Some(Tok::Str(key)) = self.peek() {
            let key = key.clone();
            self.pos += 1;
            self.expect(Tok::RBracket, "']'")?;
            write!(out, "/{}", quarb_name(&key)).unwrap();
            return Ok(false);
        }
        // Index or slice, either side possibly negative or absent.
        let start = self.signed_number()?;
        if self.peek() == Some(&Tok::RBracket) {
            self.pos += 1;
            let n = start.ok_or_else(|| JqError::Syntax(0, "empty [] index".into()))?;
            if n >= 0 {
                // An array's items are named by their ordinal from
                // one, so jq's `.[0]` is the name step `/1`.
                write!(out, "/{}", n + 1).unwrap();
            } else {
                write!(out, "/*[{n}]").unwrap();
            }
            return Ok(false);
        }
        self.expect(Tok::Colon, "':' or ']' in a bracket segment")?;
        let end = self.signed_number()?;
        self.expect(Tok::RBracket, "']' to close the slice")?;
        // jq slices are 0-based with an exclusive end; Quarb ranges
        // are 1-based inclusive.
        out.push_str("/*");
        for range in quarb_ranges(start, end)? {
            write!(out, "[{range}]").unwrap();
        }
        self.boxed = true;
        Ok(true)
    }

    /// An optional (possibly negative) integer.
    fn signed_number(&mut self) -> Result<Option<i64>, JqError> {
        let neg = if self.peek() == Some(&Tok::Minus) {
            self.pos += 1;
            true
        } else {
            false
        };
        match self.peek() {
            Some(Tok::Number(n)) => {
                let n = n.clone();
                if n.contains('.') {
                    return Err(JqError::NotTranslated(
                        d::LITERAL_NOT_TRANSLATED,
                        format!("the non-integer index {n}"),
                    ));
                }
                self.pos += 1;
                let v: i64 = n
                    .parse()
                    .map_err(|_| JqError::Syntax(0, format!("bad number {n}")))?;
                Ok(Some(if neg { -v } else { v }))
            }
            _ if neg => Err(JqError::Syntax(0, "expected a number after '-'".into())),
            _ => Ok(None),
        }
    }

    // Conditions inside select(...).

    fn cond_or(&mut self) -> Result<String, JqError> {
        let mut left = self.cond_and()?;
        while self.peek() == Some(&Tok::Or) {
            self.pos += 1;
            let right = self.cond_and()?;
            // (`||`: the bare word `or` is retired, and the
            // translation of every jq `or` was refused by the parser)
            left = format!("{left} || {right}");
        }
        Ok(left)
    }

    fn cond_and(&mut self) -> Result<String, JqError> {
        let mut left = self.cond_cmp()?;
        while self.peek() == Some(&Tok::And) {
            self.pos += 1;
            let right = self.cond_cmp()?;
            left = format!("{left} && {right}");
        }
        Ok(left)
    }

    /// One comparison of a condition, or one operand standing as a
    /// truth test. Each form answers what jq answers on values of
    /// the literal's own kind, on null and on a missing key (ruling
    /// 2026-11-24: where an exact form exists, that form is the
    /// translation and nothing is said):
    ///
    /// - a path alone is jq's truthiness, everything but null and
    ///   false (the read alone, `[/k::]`, also dropped 0 and "");
    /// - `!=` is the negated equality, which holds for a missing key
    ///   as jq's does (`[/k:: != v]` dropped it);
    /// - `<` and `<=` hold for null and a missing key too, which jq
    ///   sorts below every other value;
    /// - a comparison with the literal `null` asks whether the key
    ///   is null or missing, by the node's kind (it was refused, and
    ///   then written by the value, which took an array and an
    ///   object for null);
    /// - two paths are each read as null where the key is missing.
    ///
    /// jq's order ACROSS kinds (a string above every number) is not
    /// reproduced, nor its equality: Quarb answers no for a text
    /// against a number in an order, and a text that writes a number
    /// meets the number. So a read compared with a literal that is
    /// no null, no `true` and no `false` is told in [`KINDS_NOTE`],
    /// once a query (the user's ruling of 2026-11-26: the fifth
    /// tolerated difference). Two reads compared are told the same
    /// (his ruling of the same day, "agreed, 1": the difference
    /// reaches a key compared with another key): each side's value is
    /// read, a container's is null, and so two unlike arrays answered
    /// equal in silence.
    fn cond_cmp(&mut self) -> Result<String, JqError> {
        let literal =
            |t: Option<&Tok>| matches!(t, Some(Tok::Str(_) | Tok::Number(_) | Tok::Minus));
        // a key's value, or the candidate's own (`.`)
        let read = |text: &str, kind: Side| kind == Side::Path || text == "::";
        let left_literal = literal(self.peek());
        let (left, lk) = self.cond_primary()?;
        if let Some(Tok::Cmp(op)) = self.peek() {
            let op = *op;
            self.pos += 1;
            let right_literal = literal(self.peek());
            let (right, rk) = self.cond_primary()?;
            if ((right_literal && read(&left, lk))
                || (left_literal && read(&right, rk))
                || (read(&left, lk) && read(&right, rk)))
                && !self.notes.iter().any(|n| n == KINDS_NOTE)
            {
                self.notes.push(KINDS_NOTE.into());
            }
            return compared(&left, lk, op, &right, rk);
        }
        match lk {
            // A path alone: the node is there, is no null and is not
            // false. An array and an object are truthy to jq, and
            // their value is null here, so the test is of the node
            // and its kind, not of its value alone. (It was written
            // `(P:: != null && P:: != false)`, which dropped a field
            // that holds `[]` or `{}`: found holding `select(.ok |
            // not)` against jq, 2026-11-26.)
            Side::Path if left.is_empty() => Ok(r#"(:kind != "null" && :: != false)"#.to_string()),
            Side::Path => Ok(format!(r#"{left}[:kind != "null" && :: != false]"#)),
            Side::Null => Err(JqError::NotTranslated(
                d::FUNCTION_NOT_TRANSLATED,
                "the literal null alone in a condition".into(),
            )),
            Side::Bool => Err(JqError::NotTranslated(
                d::FUNCTION_NOT_TRANSLATED,
                format!("the literal {left} alone in a condition"),
            )),
            Side::Other => Ok(left),
        }
    }

    /// `COND | not`, the parser standing at the pipe: jq's negation of
    /// a condition's truth. The condition as translated holds exactly
    /// where jq's is truthy (a path alone is everything but null and
    /// false, a missing key among them), so its negation is the
    /// exact form. Any other pipe inside a condition is not
    /// translated. (The articles' review of 2026-11-26, 02 X3: a
    /// test of a boolean field could not be brought across in any
    /// spelling.)
    fn negated(&mut self, cond: String) -> Result<String, JqError> {
        match self.tokens.get(self.pos + 1) {
            Some((Tok::Not, _)) => {
                self.pos += 2;
                Ok(apart(format!("!({cond})")))
            }
            _ => Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                "a pipe inside select's condition".into(),
            )),
        }
    }

    /// A condition operand, and what it is: a bare relative path
    /// (projected with `::` when its value is needed), the literal
    /// `null`, or anything else, written as it stands.
    fn cond_primary(&mut self) -> Result<(String, Side), JqError> {
        match self.peek() {
            Some(Tok::LParen) => {
                self.pos += 1;
                let mut inner = self.cond_or()?;
                // (`(.payload.ok | not)`: valid jq, and it was told
                // as "jq syntax error …: expected ')' to close the
                // group", with no code)
                while self.peek() == Some(&Tok::Pipe) {
                    inner = self.negated(inner)?;
                }
                self.expect(Tok::RParen, "')' to close the group")?;
                Ok((apart(format!("({inner})")), Side::Other))
            }
            Some(Tok::Ident(f, true)) if f == "has" => {
                self.pos += 1;
                self.expect(Tok::LParen, "'(' after has")?;
                let Some(Tok::Str(key)) = self.bump() else {
                    return Err(JqError::NotTranslated(
                        d::FUNCTION_NOT_TRANSLATED,
                        "has with a non-literal key".into(),
                    ));
                };
                self.expect(Tok::RParen, "')' to close has")?;
                Ok((format!("/{}", quarb_name(&key)), Side::Other))
            }
            // the literal `null`: a comparison with it asks whether
            // the key is null or missing
            Some(Tok::Ident(f, _)) if f == "null" => {
                self.pos += 1;
                Ok(("null".into(), Side::Null))
            }
            // (`true` and `false` are literals: the refusal of a
            // comparison with one called it "the true function")
            // (alone in a condition it is refused where the
            // comparison is read, `cond_cmp`; in a comparison with a
            // path it has an exact form)
            Some(Tok::Ident(f, _)) if matches!(f.as_str(), "true" | "false") => {
                let literal = f.clone();
                self.pos += 1;
                Ok((literal, Side::Bool))
            }
            Some(Tok::Ident(f, _)) => Err(JqError::NotTranslated(
                d::FUNCTION_NOT_TRANSLATED,
                format!("the {f} function in a condition"),
            )),
            Some(Tok::Dot) => {
                let mut path = String::new();
                if self.nav_path(&mut path)? {
                    return Err(JqError::NotTranslated(
                        d::SLICE_NOT_TRANSLATED,
                        "a slice inside a condition".into(),
                    ));
                }
                if path.is_empty() {
                    // A bare `.` — the candidate's own value.
                    return Ok(("::".into(), Side::Other));
                }
                Ok((path, Side::Path))
            }
            Some(Tok::Str(s)) => {
                let s = s.clone();
                self.pos += 1;
                Ok((quarb_literal(&s)?, Side::Other))
            }
            Some(Tok::Number(n)) => {
                let n = n.clone();
                self.pos += 1;
                Ok((n, Side::Other))
            }
            Some(Tok::Minus) => {
                self.pos += 1;
                let Some(Tok::Number(n)) = self.bump() else {
                    return Err(JqError::Syntax(0, "expected a number after '-'".into()));
                };
                Ok((format!("-{n}"), Side::Other))
            }
            other => {
                let what = other.map(|t| t.to_string()).unwrap_or_else(|| "end".into());
                Err(JqError::Syntax(
                    0,
                    format!("expected a condition, found {what}"),
                ))
            }
        }
    }

    /// `keys`, whose translation answers differently from jq on an
    /// array and has no exact form (ruling 2026-11-24): refused in
    /// strict mode, the line saying what differs and naming the
    /// flag; under `--lenient` translated, the difference told as
    /// the warning.
    fn differs(&mut self, what: &str) -> Result<(), JqError> {
        if self.lenient {
            self.warnings.push(what.to_string());
            Ok(())
        } else {
            Err(JqError::Lenient(d::KEYS_NOT_TRANSLATED, what.to_string()))
        }
    }

    /// A by-key function under `--lenient`: the nearest Quarb
    /// construct, and a warning for each place its answer differs
    /// from jq's. `sort_by` and `unique_by` leave an ordered array,
    /// `min_by` and `max_by` an element; `group_by` is translated
    /// with the `map(length)` that follows it, an array of arrays
    /// having no thread shape. Anything else is refused as the
    /// strict translator refuses it, without the flag's mention.
    fn by_key_lenient(
        &mut self,
        out: &mut String,
        state: State,
        f: &str,
    ) -> Result<State, JqError> {
        // What the function reads: an array node (iterated here), a
        // slice's elements or an ordered array (streamed already).
        let iter = match state {
            State::Nodes => "/*",
            State::Elements | State::Ordered => "",
            _ => {
                let key = self.plain_path_key();
                return Err(JqError::NotTranslated(
                    d::SORT_NOT_TRANSLATED,
                    by_key_refusal(f, None, key.as_deref(), false),
                ));
            }
        };
        let array = (state == State::Nodes).then(|| out.clone());
        let keys = match self.key_arguments() {
            Some(keys) if f == "sort_by" || keys.len() == 1 => keys,
            _ => {
                return Err(JqError::NotTranslated(
                    d::SORT_NOT_TRANSLATED,
                    by_key_refusal(f, array.as_deref(), None, false),
                ));
            }
        };
        let k = keys.join("; ");
        match f {
            "sort_by" => {
                write!(out, "{iter} @| sort_by({k})").unwrap();
                self.warnings
                    .push("sort_by: a null key sorts last, where jq sorts it first".into());
                self.boxed = true;
                Ok(State::Ordered)
            }
            "min_by" => {
                write!(out, "{iter} @| min_by({k})").unwrap();
                self.warnings.push(
                    "min_by: every element that ties for the least key answers, where jq \
                     answers the first; a null key does not compete, where jq takes it for \
                     the least"
                        .into(),
                );
                Ok(State::Picked)
            }
            "max_by" => {
                write!(out, "{iter} @| max_by({k})").unwrap();
                self.warnings.push(
                    "max_by: every element that ties for the greatest key answers, where jq \
                     answers the last"
                        .into(),
                );
                Ok(State::Picked)
            }
            "unique_by" => {
                // jq answers the first element of each key, the keys
                // sorted: the stable sort, then the first per key.
                write!(out, "{iter} @| sort_by({k}) @| unique_by({k})").unwrap();
                self.warnings
                    .push("unique_by: a null key sorts last, where jq sorts it first".into());
                Ok(State::Ordered)
            }
            _ => {
                // `group_by(KEY) | map(length)` alone: the size of
                // each group, the groups in the keys' order.
                let follows = [
                    Tok::Pipe,
                    Tok::Ident("map".into(), true),
                    Tok::LParen,
                    Tok::Ident("length".into(), false),
                    Tok::RParen,
                ];
                let here = self
                    .tokens
                    .get(self.pos..self.pos + follows.len())
                    .is_some_and(|ts| ts.iter().map(|(t, _)| t).eq(follows.iter()));
                if !here {
                    return Err(JqError::NotTranslated(
                        d::SORT_NOT_TRANSLATED,
                        "the group_by function without map(length) after it (an array of \
                         arrays has no thread shape; --lenient translates group_by(KEY) | \
                         map(length), and a hand-written query folds by the pushed key: \
                         ARRAY/* | .k(KEY) @|{.k} COMMAND)"
                            .into(),
                    ));
                }
                self.pos += follows.len();
                write!(out, "{iter} @| sort_by({k}) | .k({k}) @|{{.k}} count").unwrap();
                self.warnings.push(
                    "group_by: the group of a null key comes last, where jq puts it first".into(),
                );
                self.boxed = true;
                Ok(State::Values)
            }
        }
    }

    /// The arguments of a by-key function as Quarb keys, when each
    /// is one plain path (`sort_by(.a, .b.c)` gives `/a::` and
    /// `/b/c::`), the function's name and parentheses consumed;
    /// `None`, the position and the notes as they were, for anything
    /// else.
    fn key_arguments(&mut self) -> Option<Vec<String>> {
        let (at, notes) = (self.pos, self.notes.len());
        let keys = self.read_key_arguments();
        if keys.is_none() {
            self.pos = at;
            self.notes.truncate(notes);
        }
        keys
    }

    fn read_key_arguments(&mut self) -> Option<Vec<String>> {
        self.pos += 1; // the function's name
        if self.bump()? != Tok::LParen {
            return None;
        }
        let mut keys = Vec::new();
        loop {
            if self.peek() != Some(&Tok::Dot) {
                return None;
            }
            let mut path = String::new();
            if self.nav_path(&mut path).ok()? {
                return None;
            }
            keys.push(format!("{path}::"));
            match self.bump()? {
                Tok::RParen => return Some(keys),
                Tok::Comma => {}
                _ => return None,
            }
        }
    }

    /// A path after a by-key function (`--lenient`). On the ordered
    /// array: an index (the element, a thread index), a slice (the
    /// array still), `[]` (its elements). On an element: a relative
    /// path, read as a value.
    fn ordered_path(&mut self, out: &mut String, mut state: State) -> Result<State, JqError> {
        self.expect(Tok::Dot, "'.'")?;
        while state == State::Ordered {
            match self.peek() {
                Some(Tok::LBracket) => {
                    self.pos += 1;
                    if self.peek() == Some(&Tok::RBracket) {
                        self.pos += 1;
                        state = State::Picked;
                        continue;
                    }
                    let start = self.signed_number()?;
                    if self.peek() == Some(&Tok::RBracket) {
                        self.pos += 1;
                        let n = start.ok_or_else(|| JqError::Syntax(0, "empty [] index".into()))?;
                        // jq counts from zero, a thread index from
                        // one; from the end both count alike
                        let at = if n >= 0 { n + 1 } else { n };
                        write!(out, " @| [{at}]").unwrap();
                        state = State::Picked;
                    } else {
                        self.expect(Tok::Colon, "':' or ']' in a bracket segment")?;
                        let end = self.signed_number()?;
                        self.expect(Tok::RBracket, "']' to close the slice")?;
                        for range in quarb_ranges(start, end)? {
                            write!(out, " @| [{range}]").unwrap();
                        }
                    }
                }
                Some(Tok::Dot | Tok::Question) => self.pos += 1,
                Some(Tok::Ident(_, false) | Tok::Str(_)) => {
                    return Err(JqError::NotTranslated(
                        d::SORT_NOT_TRANSLATED,
                        "a key on an ordered array (index it, slice it or iterate it with [] \
                         first)"
                            .into(),
                    ));
                }
                // a bare `.`, or the path's end after a slice
                _ => return Ok(State::Ordered),
            }
        }
        let mut path = String::new();
        if self.nav_segments(&mut path)? {
            return Err(JqError::NotTranslated(
                d::SLICE_NOT_TRANSLATED,
                "a slice of an element picked after a by-key function".into(),
            ));
        }
        if path.is_empty() {
            return Ok(State::Picked);
        }
        self.value_below(out, &path)?;
        Ok(State::Values)
    }

    /// The value at `path` below each ordered element: after a
    /// thread command a step would be refused (the topic is live),
    /// so the path is read as a value, parenthesized. A result
    /// asked for as nodes cannot go below the elements.
    fn value_below(&mut self, out: &mut String, path: &str) -> Result<(), JqError> {
        if !self.project {
            return Err(JqError::NotTranslated(
                d::SORT_NOT_TRANSLATED,
                "a path below an element after a by-key function, where nodes are asked for \
                 (the ordered elements are the nodes; a path below them is read as a value)"
                    .into(),
            ));
        }
        if path.is_empty() {
            out.push_str(" | ::");
        } else {
            write!(out, " | ({path}::)").unwrap();
        }
        Ok(())
    }

    /// The argument of a by-key function as the key a hand-written
    /// query names, when it is one plain path (`sort_by(.a.b)` gives
    /// `/a/b::`, `sort_by(.)` gives `::`); `None` for anything else.
    /// Read for the refusal's hint only: the position and the notes
    /// are left as they were.
    fn plain_path_key(&mut self) -> Option<String> {
        let (at, notes) = (self.pos, self.notes.len());
        let key = self.path_argument();
        self.pos = at;
        self.notes.truncate(notes);
        key
    }

    fn path_argument(&mut self) -> Option<String> {
        self.pos += 1; // the function's name
        if self.bump()? != Tok::LParen || self.peek() != Some(&Tok::Dot) {
            return None;
        }
        let mut path = String::new();
        let sliced = self.nav_path(&mut path).ok()?;
        (!sliced && self.peek() == Some(&Tok::RParen)).then(|| format!("{path}::"))
    }

    /// A `@|` aggregate command after an array collect.
    fn aggregate_command(&mut self, out: &mut String, state: State) -> Result<State, JqError> {
        debug_assert_eq!(state, State::Values);
        match self.peek() {
            Some(Tok::Ident(f, false)) if f == "length" => {
                self.pos += 1;
                out.push_str(" @| count");
                self.boxed = false;
                Ok(State::Values)
            }
            Some(Tok::Ident(f, calls)) if array_fn(f).is_some() => {
                let f = f.clone();
                let fname = array_fn(&f).unwrap();
                let calls = *calls;
                self.pos += 1;
                if calls {
                    self.expect(Tok::LParen, "'('")?;
                    let Some(Tok::Str(s)) = self.bump() else {
                        return Err(JqError::NotTranslated(
                            d::FUNCTION_NOT_TRANSLATED,
                            format!("{f} with a non-literal argument"),
                        ));
                    };
                    self.expect(Tok::RParen, "')'")?;
                    write!(out, " @| {fname}({})", quarb_literal(&s)?).unwrap();
                } else if f == "add" {
                    // (jq's `add` by what the array holds, as after
                    // a path: the texts joined, else the sum)
                    write!(out, " @| @ | {ADD}").unwrap();
                } else {
                    write!(out, " @| {fname}").unwrap();
                }
                self.boxed = answers_an_array(&f);
                Ok(State::Values)
            }
            other => {
                let what = other.map(|t| t.to_string()).unwrap_or_else(|| "end".into());
                Err(JqError::NotTranslated(
                    d::CONSTRUCT_NOT_TRANSLATED,
                    format!("'{what}' after an array collect (only array functions follow)"),
                ))
            }
        }
    }
}

/// What one side of a comparison in `select(...)` is.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// A bare relative path, `/k`: its value is read with `::`.
    Path,
    /// The literal `null`.
    Null,
    /// A literal, a group, `has(...)`, the candidate's own value:
    /// written as it stands.
    Other,
    /// The literal `true` or `false`.
    Bool,
}

/// The note of a read compared with a literal or with another read:
/// the fifth tolerated difference (spec: Bridges). Told once a query.
pub const KINDS_NOTE: &str = "comparison: jq tells the kinds of JSON apart, ranks them (null, \
     false, true, numbers, strings, arrays, objects) and compares two containers part by part; \
     Quarb compares the values, so a text that writes a number meets the number, unlike kinds \
     answer no and a container reads as null. The two agree where both sides are of one scalar \
     kind";

/// A comparison of `select(...)` as the Quarb condition that answers
/// what jq answers ([`Parser::cond_cmp`]).
fn compared(left: &str, lk: Side, op: &str, right: &str, rk: Side) -> Result<String, JqError> {
    // The key is null or missing, and its negation, EXACTLY: by the
    // node's kind, as the truth test is written. An array and an
    // object are no null to jq, and their value is null here, so a
    // test of the value took both for null: `.v == null` kept a key
    // that holds `[3]`, and `.v != null` dropped it (the user's
    // ruling of 2026-11-26 on lang's table of eight kinds).
    let is_null = |p: &str| match p {
        "" => r#":kind = "null""#.to_string(),
        p => format!(r#"!{p}[:kind != "null"]"#),
    };
    let no_null = |p: &str| match p {
        "" => r#":kind != "null""#.to_string(),
        p => format!(r#"{p}[:kind != "null"]"#),
    };
    // The same of the key's VALUE, where two paths are compared,
    // which is written as it was: a container's value is null, so
    // it counts as one (with the user, 2026-11-26).
    let absent = |p: &str| format!("!({p}:: != null)");
    let present = |p: &str| format!("{p}:: != null");
    // a path read as null where its key is missing
    let read = |p: &str| format!("({p}:: ?? null)");
    let qop = if op == "==" { "=" } else { op };
    Ok(match (lk, rk) {
        // A path against the literal true or false: the node is a
        // boolean and holds it. To jq no number and no text equals a
        // boolean, and the node's kind says which the value is. (It
        // was refused, "the literal true alone in a condition", of a
        // literal that stood in a comparison: the articles' review of
        // 2026-11-26, 02 X3.)
        (Side::Path, Side::Bool) | (Side::Bool, Side::Path) => {
            let (p, b) = if lk == Side::Path {
                (left, right)
            } else {
                (right, left)
            };
            let holds = if p.is_empty() {
                format!(r#"(:kind = "boolean" && :: = {b})"#)
            } else {
                format!(r#"{p}[:kind = "boolean" && :: = {b}]"#)
            };
            match op {
                "==" => holds,
                "!=" => format!("!{holds}"),
                _ => {
                    return Err(JqError::NotTranslated(
                        d::FUNCTION_NOT_TRANSLATED,
                        format!("an order comparison with the literal {b}"),
                    ));
                }
            }
        }
        (Side::Bool, _) | (_, Side::Bool) => {
            return Err(JqError::NotTranslated(
                d::FUNCTION_NOT_TRANSLATED,
                "the literal true or false against a value that is no path".into(),
            ));
        }
        (Side::Null, Side::Null) => format!("null {qop} null"),
        // A path against the literal null; and the candidate's own
        // value against it, `select(. == null)`, which is the
        // candidate's kind (it was refused, "the literal null
        // against a value that is no path").
        (Side::Path | Side::Other, Side::Null) | (Side::Null, Side::Path | Side::Other) => {
            let (p, pk, flipped) = match lk {
                Side::Null => (right, rk, true),
                _ => (left, lk, false),
            };
            // the candidate itself is the empty path
            let p = match (pk, p) {
                (Side::Path, p) => p,
                (_, "::") => "",
                _ => {
                    return Err(JqError::NotTranslated(
                        d::FUNCTION_NOT_TRANSLATED,
                        "the literal null against a value that is no path".into(),
                    ));
                }
            };
            // (`p < null` as written; flipped, `null < p` is `p > null`)
            let op = match (op, flipped) {
                ("<", true) => ">",
                ("<=", true) => ">=",
                (">", true) => "<",
                (">=", true) => "<=",
                (op, _) => op,
            };
            match op {
                "==" | "<=" => is_null(p),
                "!=" | ">" => no_null(p),
                // nothing is below null, and everything is at least it
                "<" => "false".to_string(),
                _ => "true".to_string(),
            }
        }
        // A path against a value written out. Below a value is null
        // too, jq's lowest, and that half is a comparison with null:
        // by the node's kind (it tested the value, and so kept an
        // array and an object below every number and text).
        (Side::Path, Side::Other) => match op {
            "!=" => format!("!({left}:: = {right})"),
            "<" | "<=" => format!("({left}:: {op} {right} || {})", is_null(left)),
            _ => format!("{left}:: {qop} {right}"),
        },
        (Side::Other, Side::Path) => match op {
            "!=" => format!("!({left} = {right}::)"),
            ">" | ">=" => format!("({left} {op} {right}:: || {})", is_null(right)),
            _ => format!("{left} {qop} {right}::"),
        },
        // two paths: each null where its key is missing, and null
        // below every other value
        (Side::Path, Side::Path) => {
            let (a, b) = (read(left), read(right));
            match op {
                "==" => format!("{a} = {b}"),
                "!=" => format!("{a} != {b}"),
                "<" => format!("({a} < {b} || ({} && {}))", absent(left), present(right)),
                "<=" => format!("({a} <= {b} || {})", absent(left)),
                ">" => format!("({a} > {b} || ({} && {}))", absent(right), present(left)),
                _ => format!("({a} >= {b} || {})", absent(right)),
            }
        }
        (Side::Other, Side::Other) => format!("{left} {qop} {right}"),
    })
}

/// A jq slice `[start:end]` (0-based, the end exclusive) as Quarb
/// ranges (1-based, inclusive): one, or two in a chain.
///
/// A closed Quarb range is the ordinals it lists, in their order
/// (ruling 2026-11-24), so a slice is a closed range only between two
/// places counted from one side, and only where it rises. Every
/// other slice is written with the open forms, which name a side:
/// `[1:-1]` is `[2..][..-2]`, all but the first and then all but the
/// last (it was `[2..-2]`, which now lists 2, 1, 0, -1, -2). A slice
/// that is empty whatever the array (`[3:1]`, `[0:0]`) is `[..0]`. A
/// slice from a place counted from the end to one counted from the
/// start (`[-3:2]`) has no Quarb form: which items it keeps depends
/// on the array's length.
fn quarb_ranges(start: Option<i64>, end: Option<i64>) -> Result<Vec<String>, JqError> {
    let from = |a: i64| match a {
        a if a >= 0 => format!("{}..", a + 1),
        a => format!("{a}.."),
    };
    let upto = |b: i64| match b {
        b if b >= 0 => format!("..{b}"),
        b => format!("..{}", b - 1),
    };
    let none = || vec!["..0".to_string()];
    Ok(match (start, end) {
        (None, None) => vec!["..".to_string()],
        (Some(a), None) => vec![from(a)],
        (None, Some(b)) | (Some(0), Some(b)) => vec![upto(b)],
        (Some(a), Some(b)) if a >= 0 && b >= 0 => match a < b {
            true => vec![format!("{}..{b}", a + 1)],
            false => none(),
        },
        (Some(a), Some(b)) if a < 0 && b < 0 => match a < b {
            true => vec![format!("{a}..{}", b - 1)],
            false => none(),
        },
        (Some(a), Some(b)) if a >= 0 => vec![from(a), upto(b)],
        (Some(a), Some(b)) => {
            return Err(JqError::NotTranslated(
                d::CONSTRUCT_NOT_TRANSLATED,
                format!(
                    "the slice [{a}:{b}], from a place counted from the end to one counted \
                     from the start"
                ),
            ));
        }
    })
}

/// A key as a Quarb name segment: the engine's writer of a name
/// ([`quarb::quote_name`]).
fn quarb_name(name: &str) -> String {
    quarb::quote_name(name)
}

/// A string literal as a Quarb literal that reads back as the same
/// text: the engine's writer of a text ([`quarb::quote_text`]).
fn quarb_literal(s: &str) -> Result<String, JqError> {
    Ok(quarb::quote_text(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(jq: &str) -> String {
        translate(jq).unwrap().query
    }

    fn tn(jq: &str) -> String {
        translate_nodes(jq).unwrap().query
    }

    fn unsupported(jq: &str) -> String {
        match translate(jq) {
            Err(JqError::NotTranslated(_, msg) | JqError::Lenient(_, msg)) => msg,
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn navigation() {
        assert_eq!(t("."), "^::");
        assert_eq!(tn("."), "^");
        assert_eq!(t(".users"), "/users::");
        assert_eq!(tn(".users"), "/users");
        assert_eq!(t(".users[0].name"), "/users/1/name::");
        assert_eq!(t(".a.b.c"), "/a/b/c::");
        assert_eq!(t(".a | .b"), "/a/b::");
        assert_eq!(t(".users[]"), "/users/*::");
        assert_eq!(t(".[]"), "/*::");
        assert_eq!(t(".[2]"), "/3::");
        assert_eq!(t(".[-1]"), "/*[-1]::");
        assert_eq!(t(".users[-2]"), "/users/*[-2]::");
        assert_eq!(t(r#"."weird key""#), "/'weird key'::");
        assert_eq!(t(r#".["k"]"#), "/k::");
        assert_eq!(t(".users[0].name?"), "/users/1/name::");
    }

    #[test]
    fn slices() {
        assert_eq!(t(".items[2:4]"), "/items/*[3..4]:: @| @");
        assert_eq!(t(".items[:3]"), "/items/*[..3]:: @| @");
        assert_eq!(t(".items[2:]"), "/items/*[3..]:: @| @");
        assert_eq!(t(".items[-2:]"), "/items/*[-2..]:: @| @");
        // a slice to a place counted from the end names a side: the
        // closed range `[1..-2]` lists 1, 0, -1, -2 (ruling
        // 2026-11-24), and it was what this wrote
        assert_eq!(t(".items[0:-1]"), "/items/*[..-2]:: @| @");
        assert_eq!(t(".items[1:-1]"), "/items/*[2..][..-2]:: @| @");
        assert_eq!(t(".items[-3:-1]"), "/items/*[-3..-2]:: @| @");
        // A slice that is empty whatever the array: `[..0]`, which
        // picks nothing (`[1..0]` lists 1 and 0, and picks the first;
        // `[4..2]` the fourth, the third and the second).
        assert_eq!(t(".items[:0]"), "/items/*[..0]:: @| @");
        assert_eq!(t(".items[0:0]"), "/items/*[..0]:: @| @");
        assert_eq!(t(".items[3:1]"), "/items/*[..0]:: @| @");
        assert_eq!(t(".items[-1:-3]"), "/items/*[..0]:: @| @");
    }

    #[test]
    fn select_conditions() {
        assert_eq!(t(".users[] | select(.age > 30)"), "/users/*[/age:: > 30]::");
        assert_eq!(
            t(r#".users[] | select(.name == "Ada")"#),
            "/users/*[/name:: = \"Ada\"]::"
        );
        // `<` holds for null and a missing key too, which jq sorts
        // below every number
        assert_eq!(
            t(".users[] | select(.age >= 18 and .age < 65)"),
            r#"/users/*[/age:: >= 18 && (/age:: < 65 || !/age[:kind != "null"])]::"#
        );
        // the literal on the left: `65 > .age` is `.age < 65`
        assert_eq!(
            t(".users[] | select(65 >= .age)"),
            r#"/users/*[(65 >= /age:: || !/age[:kind != "null"])]::"#
        );
        assert_eq!(
            t(r#".users[] | select(has("email"))"#),
            "/users/*[/email]::"
        );
        // jq's truthiness: everything but null and false
        assert_eq!(
            t(".users[] | select(.active)"),
            r#"/users/*[/active[:kind != "null" && :: != false]]::"#
        );
        // `| not` negates a condition's truth; a group around a
        // negation never writes `((!`, the node-id anchor
        assert_eq!(
            t(".users[] | select(.active | not)"),
            r#"/users/*[!(/active[:kind != "null" && :: != false])]::"#
        );
        assert_eq!(
            t(".users[] | select(.age >= 18 and (.active | not))"),
            r#"/users/*[/age:: >= 18 && (!(/active[:kind != "null" && :: != false]))]::"#
        );
        assert_eq!(
            t(".users[] | select((.active | not) | not)"),
            r#"/users/*[!( (!(/active[:kind != "null" && :: != false])))]::"#
        );
        // a comparison with the literal true or false
        assert_eq!(
            t(".users[] | select(.active == true)"),
            r#"/users/*[/active[:kind = "boolean" && :: = true]]::"#
        );
        assert_eq!(
            t(".users[] | select(.active != true)"),
            r#"/users/*[!/active[:kind = "boolean" && :: = true]]::"#
        );
        // `!=` holds for a missing key, as the negated equality does
        assert_eq!(
            t(".users[] | select(.age != 30)"),
            "/users/*[!(/age:: = 30)]::"
        );
        // a comparison with null asks whether the key is null or
        // missing, by the node's kind: an array and an object are no
        // null to jq (it was refused; then written by the value,
        // `!(/email:: != null)`, which took both for null)
        assert_eq!(
            t(".users[] | select(.email == null)"),
            r#"/users/*[!/email[:kind != "null"]]::"#
        );
        assert_eq!(
            t(".users[] | select(.email != null)"),
            r#"/users/*[/email[:kind != "null"]]::"#
        );
        // null is jq's lowest value: at most it is it, above it is
        // everything else, nothing is below it; and the literal on
        // the left turns the order around
        assert_eq!(
            t(".users[] | select(.email <= null)"),
            r#"/users/*[!/email[:kind != "null"]]::"#
        );
        assert_eq!(
            t(".users[] | select(.email > null)"),
            r#"/users/*[/email[:kind != "null"]]::"#
        );
        assert_eq!(
            t(".users[] | select(null < .email)"),
            r#"/users/*[/email[:kind != "null"]]::"#
        );
        assert_eq!(
            t(".users[] | select(null == .email)"),
            r#"/users/*[!/email[:kind != "null"]]::"#
        );
        assert_eq!(t(".users[] | select(.email < null)"), "/users/*[false]::");
        assert_eq!(t(".users[] | select(.email >= null)"), "/users/*[true]::");
        // among other conditions, in a group and negated: never `((!`
        assert_eq!(
            t(".users[] | select(.age > 30 and .email == null)"),
            r#"/users/*[/age:: > 30 && !/email[:kind != "null"]]::"#
        );
        assert_eq!(
            t(".users[] | select((.email == null) | not)"),
            r#"/users/*[!( (!/email[:kind != "null"]))]::"#
        );
        assert_eq!(
            t(".users[] | select(.address.city != null)"),
            r#"/users/*[/address/city[:kind != "null"]]::"#
        );
        // the candidate's own value against null is its kind (it was
        // refused, "the literal null against a value that is no
        // path"); null against anything else that is no path still is
        assert_eq!(
            t(".users[].email | select(. == null)"),
            r#"/users/*/email[:kind = "null"]::"#
        );
        assert_eq!(
            t(".users[].email | select(. != null)"),
            r#"/users/*/email[:kind != "null"]::"#
        );
        assert_eq!(
            t(".users[].email | select(null < .)"),
            r#"/users/*/email[:kind != "null"]::"#
        );
        assert!(matches!(
            translate(r#".users[] | select(has("email") == null)"#),
            Err(JqError::NotTranslated(code, _)) if code == d::FUNCTION_NOT_TRANSLATED
        ));
        // two paths: each read as null where its key is missing
        assert_eq!(
            t(".users[] | select(.age == .limit)"),
            "/users/*[(/age:: ?? null) = (/limit:: ?? null)]::"
        );
        assert_eq!(
            t(".users[] | select(.age > 30) | .name"),
            "/users/*[/age:: > 30]/name::"
        );
    }

    #[test]
    fn functions() {
        assert_eq!(
            t(".users | length"),
            "/users | (:::length ?? (:: | abs) ?? 0)"
        );
        // `keys` of an array answers its indices from zero in jq:
        // refused unless `--lenient`, which tells the difference
        assert!(matches!(
            translate(".users[0] | keys"),
            Err(JqError::Lenient(code, _)) if code == d::KEYS_NOT_TRANSLATED
        ));
        let keys = translate_lenient(".users[0] | keys").unwrap();
        assert_eq!(keys.query, "/users/1/*:name @| sort @| @");
        assert!(
            keys.warnings
                .iter()
                .any(|w| w.starts_with("keys: of an array")),
            "{:?}",
            keys.warnings
        );
        assert_eq!(
            t(".nums | add"),
            "/nums/*:: @| @ | (\"text\" <<= ($_ $| type) ? ($_ | join(\"\")) : ($_ | sum))"
        );
        // jq's extremes by its order of all values, which `sort` keeps
        assert_eq!(t(".nums | min"), "/nums/*:: @| sort @| first");
        assert_eq!(t(".nums | max"), "/nums/*:: @| sort @| last");
        assert_eq!(t(".nums | unique"), "/nums/*:: @| unique @| sort @| @");
        assert_eq!(t(".nums | sort | first"), "/nums/*:: @| sort @| first");
        assert_eq!(t(r#".tags | join(", ")"#), "/tags/*:: @| join(\", \")");
        assert_eq!(t(".users | map(.age)"), "/users/*/age:: @| @");
        assert_eq!(
            t(".users | map(.age) | add"),
            "/users/*/age:: @| @ | (\"text\" <<= ($_ $| type) ? ($_ | join(\"\")) : ($_ | sum))"
        );
    }

    #[test]
    fn array_collect() {
        assert_eq!(t("[.users[].age] | length"), "/users/*/age:: @| count");
        assert_eq!(
            t("[.users[].age] | add"),
            "/users/*/age:: @| @ | (\"text\" <<= ($_ $| type) ? ($_ | join(\"\")) : ($_ | sum))"
        );
        assert_eq!(
            t("[.users[] | select(.age > 30)] | length"),
            "/users/*[/age:: > 30]:: @| count"
        );
    }

    #[test]
    fn unsupported_constructs() {
        assert!(unsupported("..").contains("recursive descent"));
        assert!(unsupported(".x = 1").contains("assignment"));
        assert!(unsupported("{a: .b}").contains("object construction"));
        // the message shows the record to write
        assert!(unsupported(".events[] | {who: .actor.user, id}").contains(
            "in a hand-written query it is a record after a pipe, \
                 '| %(who = /actor::user; ::id)'"
        ));
        assert!(unsupported("{n: (.a | length)}").contains("'| %(name = /path::key)'"));
        assert!(unsupported(".users | to_entries").contains("to_entries"));
        assert!(unsupported("reduce .[] as $x (0; .+$x)").contains("reduce"));
        assert!(unsupported(".a | map(length)").contains("non-path"));
        assert!(unsupported(r#""hi \(.name)""#).contains("interpolation"));
    }

    /// The by-key functions are refused, and the refusal names the
    /// Quarb way over the filter's own array and key (ruled
    /// 2026-11-17). Every query form printed here answers on the
    /// engine (probed on 0.67.0).
    #[test]
    fn by_key_functions_name_the_quarb_way() {
        let m = unsupported(".events | sort_by(.payload.duration_ms) | .[0].id");
        assert!(
            m.starts_with("the sort_by function (in a hand-written query: "),
            "{m}"
        );
        assert!(
            m.contains("/events/* @| sort_by(/payload/duration_ms::), then @| [1]"),
            "{m}"
        );
        // the text ends with the Quarb way; the flag is named by the
        // line's tail, since the lenient translator takes the form
        assert!(
            m.ends_with("a null key sorts last there, first in jq)"),
            "{m}"
        );
        assert!(matches!(
            translate(".events | sort_by(.payload.duration_ms) | .[0].id"),
            Err(JqError::Lenient(code, _)) if code == d::SORT_NOT_TRANSLATED
        ));
        // a refusal the flag does not lift has its own word and
        // variant
        assert!(matches!(
            translate(".."),
            Err(JqError::NotTranslated(code, _)) if code == d::DESCENT_NOT_TRANSLATED
        ));

        let m = unsupported(".events | min_by(.ms) | .id");
        assert!(
            m.contains("/events/* @| min_by(/ms::): every thread"),
            "{m}"
        );
        assert!(m.contains("a null key does not compete"), "{m}");
        let m = unsupported(".events | max_by(.ms)");
        assert!(
            m.contains("/events/* @| max_by(/ms::): every thread"),
            "{m}"
        );
        let m = unsupported(".events | group_by(.kind)");
        assert!(
            m.contains("/events/* | .k(/kind::) @|{.k} count, or another fold"),
            "{m}"
        );
        let m = unsupported(".events | unique_by(.kind)");
        assert!(
            m.contains("/events/* @| unique_by(/kind::): the first"),
            "{m}"
        );
        assert!(m.contains("@| sort_by(/kind::) before it gives"), "{m}");

        // after a select the array is the selected elements' path;
        // the root array; the element itself as the key
        let m = unsupported(".events[] | select(.id > 2) | sort_by(.ms)");
        assert!(
            m.contains("/events/*[/id:: > 2]/* @| sort_by(/ms::)"),
            "{m}"
        );
        assert!(unsupported("sort_by(.)").contains(": /* @| sort_by(::), then"));

        // a key that is no plain path: the place is named
        let m = unsupported(".events | sort_by(.a, .b)");
        assert!(m.contains("/events/* @| sort_by(KEY), then"), "{m}");
        assert!(
            m.ends_with("; KEY is a value read from the element, as ::price)"),
            "{m}"
        );
        // an input that is no node set: the array's place is named
        let m = unsupported(".events | map(.ms) | sort_by(.)");
        assert!(m.contains("ARRAY/* @| sort_by(::), then"), "{m}");
        assert!(m.ends_with("; ARRAY is the path to the array)"), "{m}");
        let m = unsupported(".events | map(.ms) | group_by(length)");
        assert!(
            m.ends_with(
                "ARRAY is the path to the array, KEY a value read from the element, as \
                 ::price); --lenient translates group_by(KEY) | map(length), the size of each \
                 group, with a warning where the result differs from jq's"
            ),
            "{m}"
        );

        // elsewhere the function is refused as before
        assert_eq!(
            unsupported(".events[] | select(sort_by(.a))"),
            "the sort_by function in a condition"
        );
    }

    fn lenient(jq: &str) -> (String, Vec<String>) {
        let t = translate_lenient(jq).unwrap();
        (t.query, t.warnings)
    }

    fn lenient_unsupported(jq: &str) -> String {
        match translate_lenient(jq) {
            Err(JqError::NotTranslated(_, msg) | JqError::Lenient(_, msg)) => msg,
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    /// `--lenient` (the ruling of 2026-11-17): a by-key function is
    /// translated to the nearest Quarb construct and each divergence
    /// from jq is a warning. Every query here answers on the engine
    /// (probed on 0.67.0 against jq's answers for the same filters).
    #[test]
    fn lenient_translates_the_by_key_functions() {
        // the article's filter: the sort, an index, a key
        let (q, w) = lenient(".events | sort_by(.payload.duration_ms) | .[0].id");
        assert_eq!(
            q,
            "/events/* @| sort_by(/payload/duration_ms::) @| [1] | (/id::)"
        );
        assert_eq!(
            w,
            ["sort_by: a null key sorts last, where jq sorts it first"]
        );
        // several keys; the whole ordered array, its values
        let (q, _) = lenient(".events | sort_by(.kind, .id)");
        assert_eq!(q, "/events/* @| sort_by(/kind::; /id::) | :: @| @");
        // nodes asked for: the ordered elements themselves
        assert_eq!(
            translate_nodes_lenient(".events | sort_by(.id) | .[-1]")
                .unwrap()
                .query,
            "/events/* @| sort_by(/id::) @| [-1]"
        );
        // slices keep the array; `[]` and map read below each element
        assert_eq!(
            lenient(".events | sort_by(.id) | .[1:3] | .[].kind").0,
            "/events/* @| sort_by(/id::) @| [2..3] | (/kind::)"
        );
        assert_eq!(
            lenient(".events | sort_by(.id) | .[:3] | map(.kind)").0,
            "/events/* @| sort_by(/id::) @| [..3] | (/kind::) @| @"
        );
        assert_eq!(
            lenient(".events | sort_by(.id) | length").0,
            "/events/* @| sort_by(/id::) @| count"
        );
        assert_eq!(
            lenient(".events | sort_by(.id) | first | .kind").0,
            "/events/* @| sort_by(/id::) @| [1] | (/kind::)"
        );
        assert_eq!(
            lenient(".events | sort_by(.id) | last").0,
            "/events/* @| sort_by(/id::) @| [-1] | ::"
        );
        // a slice's elements and the root array are read as they stand
        assert_eq!(
            lenient(".events[1:4] | sort_by(.id) | .[0].id").0,
            "/events/*[2..4] @| sort_by(/id::) @| [1] | (/id::)"
        );
        assert_eq!(lenient("sort_by(.)").0, "/* @| sort_by(::) | :: @| @");

        // min_by, max_by: the thread commands of the same names
        let (q, w) = lenient(".events | min_by(.payload.duration_ms) | .id");
        assert_eq!(q, "/events/* @| min_by(/payload/duration_ms::) | (/id::)");
        assert_eq!(w.len(), 1);
        assert!(w[0].starts_with("min_by: every element that ties"), "{w:?}");
        assert!(w[0].contains("a null key does not compete"), "{w:?}");
        let (q, w) = lenient(".events | max_by(.id)");
        assert_eq!(q, "/events/* @| max_by(/id::) | ::");
        assert!(w[0].starts_with("max_by: every element that ties"), "{w:?}");

        // unique_by: jq's order is the keys', the first of each
        let (q, w) = lenient(".events | unique_by(.kind) | map(.id)");
        assert_eq!(
            q,
            "/events/* @| sort_by(/kind::) @| unique_by(/kind::) | (/id::) @| @"
        );
        assert_eq!(
            w,
            ["unique_by: a null key sorts last, where jq sorts it first"]
        );

        // group_by with the sizes of its groups
        let (q, w) = lenient(".events | group_by(.kind) | map(length)");
        assert_eq!(
            q,
            "/events/* @| sort_by(/kind::) | .k(/kind::) @|{.k} count @| @"
        );
        assert_eq!(
            w,
            ["group_by: the group of a null key comes last, where jq puts it first"]
        );

        // a filter that needs no leniency is the strict translation,
        // and warns of nothing
        let (q, w) = lenient(".users[] | select(.age > 30) | .name");
        assert_eq!(q, t(".users[] | select(.age > 30) | .name"));
        assert!(w.is_empty());
        assert!(translate(".users | length").unwrap().warnings.is_empty());
    }

    /// What stays refused under `--lenient`, each by name.
    #[test]
    fn lenient_refuses_what_has_no_near_construct() {
        // a bare group_by: an array of arrays
        let m = lenient_unsupported(".events | group_by(.kind)");
        assert!(
            m.starts_with("the group_by function without map(length) after it"),
            "{m}"
        );
        // a key that is no plain path; several keys where one is taken
        let m = lenient_unsupported(".events | sort_by(-.id)");
        assert!(m.contains("/events/* @| sort_by(KEY)"), "{m}");
        assert!(!m.contains("--lenient"), "{m}");
        let m = lenient_unsupported(".events | min_by(.a, .b)");
        assert!(m.contains("/events/* @| min_by(KEY)"), "{m}");
        // an input that is no node set
        let m = lenient_unsupported(".events | map(.ms) | sort_by(.)");
        assert!(m.contains("ARRAY/* @| sort_by(::)"), "{m}");
        // a key on the ordered array; a function over it
        assert_eq!(
            lenient_unsupported(".events | sort_by(.id) | .kind"),
            "a key on an ordered array (index it, slice it or iterate it with [] first)"
        );
        assert!(
            lenient_unsupported(".events | sort_by(.id) | add")
                .starts_with("add after a by-key function"),
        );
        assert_eq!(
            lenient_unsupported(".events | min_by(.id) | length"),
            "length of an element picked after a by-key function"
        );
        // nodes asked for, and a path below the element
        match translate_nodes_lenient(".events | sort_by(.id) | .[0].kind") {
            Err(JqError::NotTranslated(_, m)) => {
                assert!(m.starts_with("a path below an element"), "{m}")
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn notes_flag_divergences() {
        assert!(
            translate(".a?")
                .unwrap()
                .notes
                .iter()
                .any(|n| n.contains("missing key"))
        );
        // an array that is the whole answer is one list, and nothing
        // is said of the list (ruling 2026-11-24: "Agreed with the
        // boxed jq array by default"). The read inside it is the
        // plain read, and its tolerated difference is told wherever
        // it is written (bridges-sql B-J1, lang's reading of
        // 2026-12-18): an item with no `b` is a null in jq's array
        // and no item here.
        let boxed = translate(".a | map(.b)").unwrap();
        assert_eq!(boxed.query, "/a/*/b:: @| @");
        assert_eq!(boxed.notes, [PLAIN_READ], "{:?}", boxed.notes);
        // a slice is one array, and `[]` after it opens the array
        // again: the path's own stream, no list
        assert_eq!(translate(".a[1:3]").unwrap().query, "/a/*[2..3]:: @| @");
        assert_eq!(translate(".a[1:3][].b").unwrap().query, "/a/*[2..3]/b::");
        assert_eq!(translate(".a[1:3][]").unwrap().query, "/a/*[2..3]::");
        // on the way to a reducer no list is made, and nothing is
        // said of the brackets; the read in them is the plain read,
        // told as anywhere (an item with no `b` counts in jq)
        let reduced = translate("[.a[].b] | length").unwrap();
        assert_eq!(reduced.query, "/a/*/b:: @| count");
        assert_eq!(reduced.notes, [PLAIN_READ], "{:?}", reduced.notes);
        // `length` after a path: the path is the plain read, and a
        // key that is missing is jq's 0 and nothing here
        let length = translate(".nosuch | length").unwrap();
        assert_eq!(length.query, "/nosuch | (:::length ?? (:: | abs) ?? 0)");
        assert_eq!(length.notes, [PLAIN_READ], "{:?}", length.notes);
        // truthiness is written out, and says nothing
        assert!(
            translate_nodes(".users[] | select(.active)")
                .unwrap()
                .notes
                .is_empty()
        );
        // nor does a comparison with null, true or false, each exact
        // by the node's kind
        for exact in [
            ".users[] | select(.email == null)",
            ".users[] | select(.email != null)",
            ".users[] | select(null < .email)",
            ".users[].email | select(. == null)",
            ".users[] | select(.active == true)",
            ".users[] | select(.active != false)",
            r#".users[] | select(has("email"))"#,
        ] {
            let notes = translate_nodes(exact).unwrap().notes;
            assert!(notes.is_empty(), "{exact}: {notes:?}");
        }
        // A read compared with any other literal, an equality or an
        // order, the literal on either side, a key's value or the
        // candidate's own: jq tells the kinds apart and ranks them,
        // and the translation compares the values. The fifth
        // tolerated difference, told once a query.
        for told in [
            ".users[] | select(.age == 30)",
            ".users[] | select(.age != 30)",
            r#".users[] | select(.name == "Ada")"#,
            ".users[] | select(.age > 30)",
            ".users[] | select(.age <= -1)",
            r#".users[] | select("b" > .name)"#,
            ".users[] | select(30 == .age)",
            ".users[].age | select(. > 30)",
            ".users[] | select(.age >= 18 and .age < 65)",
            ".users[] | select(.age > 30) | select(.age < 65)",
            ".users[] | select((.age > 30) | not)",
            ".users[] | select(.email != null and .age > 30)",
            // two reads compared: the same difference, the same note
            ".users[] | select(.age == .limit)",
            ".users[] | select(.age < .limit)",
            ".users[].age | select(. != .limit)",
            ".users[] | select(.age == .limit and .age > 30)",
        ] {
            let notes = translate_nodes(told).unwrap().notes;
            assert_eq!(notes, [KINDS_NOTE], "{told}");
        }
        // node mode adds no projection note
        assert!(translate_nodes(".users").unwrap().notes.is_empty());
    }
}
