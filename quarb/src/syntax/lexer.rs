//! Lexer for the supported query subset.
//!
//! Recognizes navigation, sibling, and crosslink operators, the
//! proximal/distal suffixes, anchors, projections, predicate
//! operators, pipeline syntax, `~(...)` regex names, and bare or
//! quoted names. Any other operator belongs to a Quarb feature the
//! engine does not implement yet and is rejected with a clear "not
//! yet supported" message.
//!
//! Scanning is index-based so a `-` can serve both as a filename
//! character (`foo-bar`) and as the start of the `->` crosslink.
//!
//! Typing-friendly aliases — the rounded syntax — resolve here, so
//! the parser sees one syntax: the tail-colon arrows `:-` / `:--` /
//! `-:` / `--:` lex as `->` / `-->` / `<-` / `<--`, the semicolon
//! sibling steps `;-` / `-;` (reach forms `;;-` / `-;;`) as `>` / `<`
//! (`>>` / `<<`), the file-system ascent `../` / `..//` as `\` / `\\`,
//! the quantifier `(;m,n)` as `{m,n}`, and the rounded predicate
//! `(?…)` and trait `(:…)` as `[…]` and `<…>` — the lexer keeps a
//! stack of open brackets so the `)` that balances a `(?` or `(:`
//! comes out as `]` or `>`.

use crate::error::{QuarbError, Result};

/// A lexical token.
#[derive(Debug, PartialEq, Eq)]
pub enum Token {
    /// `/`
    Slash,
    /// `/` with white space after it. With white space before it
    /// too (`before`) it is the division where a value stands
    /// before it (`::lines / 2`, the word `div`'s other spelling):
    /// a binary operator of the value grammar stands between white
    /// space on both sides (spec: Spacing). A path's child step is
    /// glued to its name, and written with white space after its
    /// slash it is refused (ruling AS174, 2026-12-08).
    SlashSpace { before: bool },
    /// `//`
    SlashSlash,
    /// `\`
    Backslash,
    /// `\\`
    BackslashBackslash,
    /// `>` — `spaced` when a space (or the end) follows, `before`
    /// when one precedes. Spaced on both sides, it is the
    /// comparison; glued to what follows, the next-sibling step (or
    /// a trait's closer). Spacing alone decides, in every position;
    /// spaced on one side only, it is refused with the pointer.
    Gt { spaced: bool, before: bool },
    /// `;-` — the next-sibling step's rounded spelling. A token of
    /// its own, not `Gt`: the alias names the step only, never the
    /// comparison `>` (which gets its own rounded form).
    NextSibling,
    /// `-;` — the previous-sibling step's rounded spelling (see
    /// [`Token::NextSibling`]).
    PrevSibling,
    /// `>>`, `>>?`, `>>!` — all / proximal / distal following
    /// siblings.
    FollowingSiblings(char),
    /// `<` — see [`Token::Gt`]: spaced, the comparison; glued, the
    /// previous-sibling step or a trait's opener.
    Lt { spaced: bool, before: bool },
    /// `<<`, `<<?`, `<<!` — all / proximal / distal preceding
    /// siblings. The payload is the reach selector (' ', '?', '!').
    PrecedingSiblings(char),
    /// `?` — the proximal suffix, glued to its axis; or, `spaced`
    /// on both sides, the conditional's test marker.
    Question { spaced: bool },
    /// `?=` — the value-match marker inside a parenthesized
    /// conditional: `(x ?= k ? r : else)`.
    QuestionEq,
    /// `??` — the null default: `a ?? b` is `a` unless `a` is null
    /// (spec: The Conditional, "The null default"); spaced on both
    /// sides like every binary operator.
    Coalesce,
    /// `!` — distal suffix.
    Bang,
    /// `^` — root anchor; or its rounded spelling, the empty double
    /// pair `(())`.
    Caret,
    /// `^\` — the metadata step: from the root to what stands beyond
    /// it, the nodes outside the tree. The two characters with
    /// nothing between.
    RootOut,
    /// `#(` — the table literal's sigil (spec: The Table Kind).
    Hash,
    /// `$` — the sigil of what a thread holds (`$.`, `$_`, `$THREAD`),
    /// and the head of the map pipe, `$|`. (After a step it was the
    /// leaf anchor, retired in 0.74.)
    Dollar,
    /// `::` — property projection.
    ColonColon,
    /// `:::` — adapter-metadata projection (draft 157: the ladder
    /// counts from the core, `:name` `::p` `:::k`).
    ColonColonColon,
    /// `|` — pipe / trait alternation.
    Pipe,
    /// `||` — union.
    PipePipe,
    /// `[` — or the rounded predicate opener `(?`, its permanent
    /// typing-friendly alias (canonicalizes on unparse).
    LBracket,
    /// `]` — or the `)` that balances a `(?`.
    RBracket,
    // `Lt` / `Gt` likewise stand for the rounded trait `(:…)`: the
    // opener lexes as `<`, the `)` that balances it as `>`.
    /// `(`
    LParen,
    /// `((` — the node-anchor opener (`$$.name`, `((N))`, `$$.`,
    /// `((@))`, `((@name))`): the paren unit closes both parens as
    /// one `RParen`. Single parentheses are the value side, so a
    /// `(name)` group is never an anchor.
    MarkOpen,
    /// `((!` — the node-id anchor's opener: an
    /// expression yielding a node id follows, then `))`.
    IdAnchorOpen,
    /// `$$0` / `((0))` — the driver of a correlation, inside its join
    /// condition; the join's node zero.
    Driver,
    /// `$$_` / `((_))` — the position: the node the thread stands on.
    Position,
    /// `_` — the cursor: the record of the topic and the position
    /// (spec: The Cursor), `_:topic` and `_:position` its fields.
    Cursor,
    /// `$$__` / `((__))` — the invoking position: the node at the
    /// last query-body invocation.
    Invoking,
    /// `)`
    RParen,
    /// `,`
    Comma,
    /// `=`
    Eq,
    /// The `=` glued to an option's name inside a simple command's
    /// parentheses (`-n=10`, `--locale=ru`, the void `-=`): binds the
    /// value as getopt's long form does, exempt from the spacing
    /// rule a binary `=` obeys.
    OptEq,
    /// `!=`
    Ne,
    /// `<=`
    Le,
    /// `>=`
    Ge,
    /// `<<=` — the containment comparison, within.
    Within,
    /// `>>=` — the containment comparison, encloses.
    Encloses,
    /// `!<<=` — the negated containment, not within (ruling
    /// 2026-11-21).
    NotWithin,
    /// `!>>=` — the negated containment, does not enclose.
    NotEncloses,
    /// `><=` — the overlap comparison (ruling AS222, 2026-12-09).
    Meets,
    /// `!><=` — the negated overlap.
    NotMeets,
    /// `!<` — a negated ordering (the user's ruling of 2026-11-29:
    /// "all comparison operators should have a negative form as
    /// well"; `a !op b` is `!(a op b)`), as `!<=`, `!>` and `!>=`.
    NotLt,
    /// `!<=` — see [`Token::NotLt`].
    NotLe,
    /// `!>` — see [`Token::NotLt`].
    NotGt,
    /// `!>=` — see [`Token::NotLt`].
    NotGe,
    /// `==` — the pattern comparison: a regex literal, a pattern
    /// literal, or a path evaluated as a dynamic pattern.
    MatchEq,
    /// `!==` — the negated pattern comparison.
    NotMatchEq,
    /// `*=` — substring containment.
    Contains,
    /// `!*=` — the negated substring test, text does not contain
    /// (ruling 2026-11-23).
    NotContains,
    /// `->` — outgoing crosslink.
    ArrowOut,
    /// `<-` — incoming crosslink; `rounded` for the tail-colon
    /// spelling `-:` (inside a keyed aggregate's parentheses the
    /// rounded form is the descending core-field key).
    ArrowIn { rounded: bool },
    /// `--` — either-direction crosslink (the headless arrow).
    DashDash,
    /// `~` — the navop star: every edge touching the position, a
    /// tree edge or a crosslink, either direction (spec: The Navop
    /// Star).
    Tilde,
    /// `~~` — the deep navop star: the walk over every edge ending
    /// at a matching one; the reach selectors follow as after `//`.
    TildeTilde,
    /// A lone `-` glued to a `::` / `:::` projection (`-::fare`):
    /// the descending marker on a sort key.
    Desc,
    /// A colon glued on its left to a value and on its right to a
    /// constructor or a register (`v:@(…)`, `v:%(…)`, `t:#(…)`,
    /// `v:(…)`, `t:$.proj`): the projection operator.
    ProjectColon,
    /// `@` — register/aggregation sigil.
    At,
    /// `@` glued to a push name before its body — `.n@(body)`,
    /// `.n@{.x}(body)` — the aggregate push's sigil (ruling
    /// 2026-11-04): the body over the whole context, or over the
    /// partition of the regulae in the braces.
    PushAt,
    /// `@@` glued before a dot, the node-reference views (`@@.`);
    /// a spaced `@ @|` stays the row reading before the
    /// aggregation pipe.
    AtAt,
    /// `@_` — the context's topics as a list (rounded `(*_)`).
    Topics,
    /// `@@_` — the context's positions as node references
    /// (rounded `((*_))`); a glued projection maps over them.
    Positions,
    /// `#.` / `#.*` — the context as a table of the named / of
    /// every value regula.
    Matrix { full: bool },
    /// `##.` / `##.*` — the same of the node regulae.
    NodeMatrix { full: bool },
    /// `#_` — the context table: one row per thread, the columns
    /// `topic` and `position` (spec: The Cursor).
    CtxTable,
    /// `%` — the record sigil (`%.`, the named register view).
    Percent,
    /// `&` — the fragment sigil (`&name` invokes a `def`).
    Amp,
    /// `&&` — trait conjunction.
    AmpAmp,
    /// `:` — the definition separator (`def &name: body;`, glued
    /// to the name), or, `spaced` on both sides, the conditional's
    /// else.
    Colon { spaced: bool },
    /// `:name` — a record's field: the single colon
    /// glued to the field name, the bottom rung of the colon ladder.
    Field,
    /// `:.name` / `:%.` glued after a node path, or standing alone
    /// — the node read (spec: Attached Regulae): the regula
    /// attached to the node, or the record of them. The body is the
    /// accessor as written (`.name`, `%.`); the retired
    /// location-read accessors (`.`, `.N`, `@.`, `%%.`) lex too and
    /// the parser refuses them by name.
    Capsa(String),
    /// `%+` — the named-captures record.
    PercentPlus,
    /// `;` — the statement terminator (after a `def` body).
    Semi,
    /// `<=>` — correlation operator.
    Correlate,
    /// `-->` — cross-reference resolution (`-->` is the deprecated
    /// alias; both lex to this token and unparse canonically).
    Resolve,
    /// `=>` — the value match.
    ValueMatch,
    /// `<--` — reverse cross-reference resolution (`<--` is the
    /// deprecated alias).
    ReverseResolve,
    /// `{n}`, `{m,n}`, `{m,}` — a path-pattern repetition
    /// quantifier. `{n}` carries `(n, Some(n))`; `{m,}` carries
    /// `(m, None)` (open-ended, clamped to the adapter's quantifier
    /// bound at execution).
    Quant {
        min: usize,
        max: Option<usize>,
        /// `{abs:2;3}` — a cost function named before the bounds (spec:
        /// Def. Cost Function); `None` is the signed sum.
        function: Option<String>,
    },
    /// `{.g}` glued to the aggregation pipe: the fold's selector
    /// (spec: The Pipeline, the fold by a regula), its text as
    /// written; `glued` is false when a space stood before it.
    FoldSel { text: String, glued: bool },
    /// `[span]` glued after an aggregate push's sigil: the windowed
    /// push's span, its text between the brackets (`-1..1`, `..0`,
    /// `-1`).
    PushSpan(String),
    /// `{;100_km}` / `{10_km;100_km}` / `{2_h;}` — a budget
    /// quantifier: the floor and the ceiling as written (spec: The
    /// budget quantifier), each a signed quantity; or the star unit
    /// `{*_km}`, the dimension named and no bound (ruling
    /// 2026-11-08: the star is Quarb's "any number of"). A brace
    /// pair alone, never after `+`/`*`.
    Budget {
        floor: Option<String>,
        ceiling: Option<String>,
        /// `{*_km}` — the unit after the star's underscore, no
        /// bounds.
        unit: Option<String>,
        /// `{abs:2_km;3_km}` — a cost function named before the bounds.
        function: Option<String>,
    },
    /// `~(...)` — the inner regex pattern.
    Regex(String),
    /// `s/pat/repl/mods` — a substitution, lexed only in pipeline
    /// position (directly after `|`) and at the head of a call's
    /// body. Elsewhere `s` is an ordinary name character run.
    Subst {
        pattern: String,
        replacement: String,
        mods: String,
    },
    /// A name, with quotes stripped and marked as quoted-literal.
    /// `glued` records that no whitespace separated the name from
    /// the preceding token — a projection's property name must be
    /// glued (`::price`), which is what lets a spaced name act as an
    /// arithmetic operator (`/price:: * /qty::`).
    Name {
        text: String,
        quoted: bool,
        glued: bool,
    },
    /// A double-quoted string with `${...}` holes — an interpolation.
    /// Hole expressions are lexed and parsed at parse time.
    Interp(Vec<InterpPart>),
    /// `${…}` in syntax position — a template expansion (design
    /// paper: the quasiquote): the hole's text, read with the
    /// interpolated string's own brace reader.
    Expansion(String),
}

/// One segment of an interpolated string: literal text, or the raw
/// source of a `${...}` hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterpPart {
    Text(String),
    Hole(String),
    /// `$word` where the word is no accessor and some definition's
    /// header above it wrote that name with a dollar: a parameter
    /// if one of that name is in scope where the string stands,
    /// which the parser knows and the lexer does not (the user's
    /// ruling of 2026-11-29: "only "$col" and "${col}" should
    /// remain"). The word is all the lexer read; the parser takes
    /// the longest head of it that is a parameter
    /// ([`parameter_head`]).
    Word(String),
}

/// The longest head of a `$word` in a string that `is_param` knows,
/// cut at a hyphen: `"$col-1"` is the parameter `col` and the text
/// `-1` where `col-1` is no parameter, as `"$first-name"` is the
/// parameter `first-name` where there is one.
pub(crate) fn parameter_head<'a>(
    word: &'a str,
    is_param: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let mut head = word;
    loop {
        if is_param(head) {
            return Some(head);
        }
        head = &head[..head.rfind('-')?];
    }
}

/// Whether a word so far is the head of a quantity literal: digits
/// (a decimal point allowed, and groups, `1_000`), an underscore,
/// and a unit's first character.
///
/// The underscore that opens the unit is the first that no digit
/// follows: one before a digit groups the magnitude's digits (spec:
/// the quantity literal, "a digit run followed by `_` and a letter
/// opens it, an underscore before a digit grouping digits as
/// before"). (The first underscore of the word was taken for the
/// opener, so `1_000_km` was no quantity and read as a text: `=
/// 1_000_km + 1_km` was null with no word. Fix F42 of the review of
/// 2026-12-17.)
///
/// A unit that only divides opens with a digit, the `1` of `1/h`
/// (the user's ruling of 2026-12-21, L89): there the opener is the
/// underscore that `1/` and a unit's first character follow,
/// `5_1/h`, `1_000_1/h`. The lexer makes such a word where a value
/// may stand ([`lex_name`]); in a path `5_1` is a step's name and
/// the slash the next step.
pub(crate) fn is_quantity_head(text: &str) -> bool {
    let Some(at) = unit_opener(text) else {
        return false;
    };
    let (mag, unit) = (&text[..at], &text[at + 1..]);
    // a signed literal is a quantity, as `-1` is a number
    let mag = mag.strip_prefix(['-', '+']).unwrap_or(mag);
    !mag.is_empty()
        && !mag.starts_with('_')
        && mag
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == '_')
        && mag.chars().any(|c| c.is_ascii_digit())
        // (a group stands between two digits)
        && !mag.contains("._")
        && !mag.contains("__")
        && (unit
            .chars()
            .next()
            .is_some_and(crate::value::quantity::is_name_char)
            || crate::value::quantity::only_divides(unit))
}

/// Where the underscore that opens a quantity literal's unit stands
/// in `text`: the first that no digit follows, or that the `1/` of a
/// unit that only divides follows.
fn unit_opener(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find(|&k| {
        bytes[k] == b'_'
            && (!bytes.get(k + 1).is_some_and(u8::is_ascii_digit)
                || crate::value::quantity::only_divides(&text[k + 1..]))
    })
}

/// Whether the characters at `j`, a slash first, go on a word that
/// ends in `_1` as the unit that only divides, `/h`, `/m^2`, `/m/s`:
/// the whole of the unit's run is divisions by names with their
/// powers ([`only_divides`]), so `5_1/m*s`, `5_1/2` and `5_1/h/2`
/// are no such literal and stay what they were.
///
/// [`only_divides`]: crate::value::quantity::only_divides
fn divides_only_at(chars: &[char], j: usize) -> bool {
    let unit_char = |c: char| {
        crate::value::quantity::is_name_char(c)
            || c.is_ascii_digit()
            || matches!(c, '*' | '/' | '^')
    };
    let run: String = chars
        .get(j..)
        .unwrap_or_default()
        .iter()
        .take_while(|c| unit_char(**c))
        .collect();
    crate::value::quantity::only_divides(&format!("1{run}"))
}

/// Whether the word that comes next is a step's name: it follows a
/// navigation operator, a `>` or a `<` counting where it is glued to
/// the word (spaced, the two compare).
fn names_a_step(tokens: &[Token]) -> bool {
    after_axis(tokens)
        && !matches!(
            tokens.last(),
            Some(Token::Gt { spaced: true, .. } | Token::Lt { spaced: true, .. })
        )
}

/// A quantity literal's text with the groups of its magnitude taken
/// out: `1_000_km` is `1000_km`, `12_345.5_kg` is `12345.5_kg` and
/// the glued `1_000km` is `1000km`, so each is read, and printed, as
/// the number it writes. `None` where the leading number has no
/// group.
pub(crate) fn ungrouped(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let digit_at = |n: usize| chars.get(n).is_some_and(char::is_ascii_digit);
    // (the underscore before the `1/` of a unit that only divides
    // stands between two digits and groups none: `5_1/h` is five per
    // hour. Every character before it is of one byte, so the index
    // is the character's too.)
    let opener = unit_opener(text);
    let mut out = String::with_capacity(text.len());
    let mut k = 0;
    if matches!(chars.first(), Some('-' | '+')) {
        out.push(chars[0]);
        k = 1;
    }
    let mut groups = false;
    while let Some(&c) = chars.get(k) {
        if c.is_ascii_digit() || (c == '.' && digit_at(k + 1)) {
            out.push(c);
        } else if c == '_' && k > 0 && digit_at(k - 1) && digit_at(k + 1) && opener != Some(k) {
            groups = true;
        } else {
            break;
        }
        k += 1;
    }
    groups.then(|| {
        out.extend(&chars[k..]);
        out
    })
}

/// Where a windowed read stands, for the refusal of one written
/// anywhere else (spec: Table Construction, "Windowed reads").
pub(crate) const WINDOWED_READ_PLACES: &str = "a windowed read stands on a read of the row's \
     cell: in an expression item of a table's projector ('t:#(:*; prev = :Fare@[-1])'), in the \
     condition of a table's bracket ('t[:Fare > :Fare@[-1]]') and in the body of 'map' over a \
     table";

/// Characters allowed in a bare name. The middle dot joins a fresh
/// name's parts (`t·1`, a macro template's binder renamed at the
/// graft: design paper, Hygiene), so an expansion's print lexes
/// back.
pub(crate) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+' | '·')
}

/// A regula's name where a READ writes it after its dot: `$.name`,
/// `X:.name` and `:.name`, `${.name}` in a string's braces and a
/// quarq's. One home for what the readers each spelled by hand, and
/// spelled apart (the review of 2026-12-17, syntax R2: the private
/// sigil was unknown to the braces, B2, and the middle dot of a
/// fresh name to every read, B9, so an expansion's own print did not
/// read back).
///
/// - The name OPENS with a letter or an underscore, or with the
///   private sigil and a letter (`.&t`, the user's ruling of
///   2026-11-25): [`opens_regula_name`].
/// - It GOES ON over letters, digits and underscores, and over the
///   middle dot that joins a fresh name's number (`t·1`, what an
///   expansion prints): [`is_regula_name_char`].
/// - A HYPHEN is the place's to say, since it is also the minus.
///   After `$.` the lexer has taken the name whole, hyphens and all
///   (`$.mean-age`), and [`is_regula_name`] judges that word. After
///   `:.` the name ends at a hyphen, as it did (`x:.a-1` subtracts).
///   A string's bare `$.name` ([`bare_expansion`]) is narrower by
///   its own rule: a hyphen counts only between two word characters
///   and the middle dot is punctuation (`"$.a·$.b"`), so the printer
///   writes a fresh name in braces, `${.t·1}`, which the braces read
///   here.
///
/// A fold's selector (`@|{.name}`) keeps its own test in the parser:
/// whether it takes a private regula is asked of the user (IM51).
pub(crate) fn is_regula_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '·'
}

/// Whether a regula's name opens at `first`, the character after the
/// read's dot, `second` the one after it: a letter or an underscore,
/// or the private sigil before a letter. See
/// [`is_regula_name_char`].
pub(crate) fn opens_regula_name(first: Option<char>, second: Option<char>) -> bool {
    match first {
        Some('&') => second.is_some_and(char::is_alphabetic),
        Some(c) => c.is_alphabetic() || c == '_',
        None => false,
    }
}

/// Whether `name` is a regula's name as the lexer hands it over from
/// `$.name`: the private mark and a letter first, or a letter or an
/// underscore, then name characters and hyphens. See
/// [`is_regula_name_char`].
pub(crate) fn is_regula_name(name: &str) -> bool {
    let (private, bare) = match name.strip_prefix(crate::syntax::ast::PRIVATE) {
        Some(bare) => (true, bare),
        None => (false, name),
    };
    let mut chars = bare.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || (c == '_' && !private))
        && chars.all(|c| is_regula_name_char(c) || c == '-')
}

/// Whether `text` is the date-and-time head of an ISO instant —
/// `YYYY-MM-DDT` followed only by time characters. The gate that
/// lets the word lexer keep a time's colons.
fn is_iso_datetime_prefix(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() >= 11
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
        && b[10] == b'T'
        && b[11..]
            .iter()
            .all(|c| c.is_ascii_digit() || matches!(c, b':' | b'.' | b'+' | b'-' | b'Z'))
}

/// An open bracket the lexer is inside, so a `)` knows whether it
/// balances a plain paren or a rounded predicate `(?`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opener {
    /// `(`
    Paren,
    /// `(?` — closes as `]`.
    RoundedPredicate,
    /// `(:` — closes as `>`.
    RoundedTrait,
    /// `[`
    Bracket,
    /// `(` directly after a navigation operator holding the name
    /// algebra (`&&`, `||`, a leading `!`): a bare `/…/` inside is
    /// a regex designator. A nested paren inherits it.
    NameAlgebra,
    /// `(` directly after a navigation operator holding alternatives,
    /// `/(a|b/c)`: a word that opens one is a step's name. A nested
    /// paren inherits it.
    Steps,
}

/// Whether a dash at this point is the edge accessor's own name —
/// glued to a preceding `$` or `@` (`$-`, `@-`) — rather than the
/// start of a rounded arrow or sibling step.
fn after_accessor(tokens: &[Token], glued: bool) -> bool {
    glued && matches!(tokens.last(), Some(Token::Dollar | Token::At))
}

/// Scan a rounded register or anchor unit opening at `i` (ruling
/// #43). Single parentheses hold the value side, double the node
/// side; the content is a run of name characters (or `@`) closed by
/// the matching parens, and any other content leaves the parens
/// ordinary. Returns the pointy token shape and the index past the
/// unit — the parser sees exactly what the sigil spelling lexes to.
fn paren_unit(chars: &[char], i: usize) -> Option<(Vec<Token>, usize)> {
    let name = |t: &str| Token::Name {
        text: t.to_string(),
        quoted: false,
        glued: true,
    };
    let double = chars.get(i + 1) == Some(&'(');
    let start = if double { i + 2 } else { i + 1 };
    let mut j = start;
    // `(=name)` / `(=name!)` / `(,name)` — the fragment sigil and the
    // session read, rounded: a leading `=` or `,`, and a trailing `!`
    // for the macro marker.
    if !double && matches!(chars.get(j), Some('=') | Some(',')) {
        j += 1;
    }
    // `(.=t)` / `((=m))` — the read of a private binder and of a
    // private mark, rounded (rulings 2026-11-25): `=` is the fragment
    // sigil's rounded spelling, here after the dot of a read and at
    // the head of a mark's name.
    let private = if double {
        chars.get(j) == Some(&'=') && chars.get(j + 1).is_some_and(|c| c.is_alphabetic())
    } else {
        chars.get(j) == Some(&'.')
            && chars.get(j + 1) == Some(&'=')
            && chars.get(j + 2).is_some_and(|c| c.is_alphabetic())
    };
    if private {
        let from = if double { j + 1 } else { j + 2 };
        let mut k = from;
        while chars.get(k).is_some_and(|&c| is_name_char(c)) {
            k += 1;
        }
        let closes = chars.get(k) == Some(&')') && (!double || chars.get(k + 1) == Some(&')'));
        if !closes {
            return None;
        }
        let written: String = chars[from..k].iter().collect();
        let marked = format!("{}{written}", crate::syntax::ast::PRIVATE);
        return Some(if double {
            (vec![Token::MarkOpen, name(&marked), Token::RParen], k + 2)
        } else {
            (vec![Token::Dollar, name(&format!(".{marked}"))], k + 1)
        });
    }
    while chars.get(j).is_some_and(|&c| is_name_char(c) || c == '@') {
        j += 1;
    }
    if !double
        && chars.get(start) == Some(&'=')
        && chars.get(j) == Some(&'!')
        && chars.get(j + 1) == Some(&')')
    {
        j += 1;
    }
    let body: String = chars[start..j].iter().collect();
    if double {
        if chars.get(j) != Some(&')') || chars.get(j + 1) != Some(&')') {
            return None;
        }
        let toks = match body.as_str() {
            "" => vec![Token::Caret],
            // `((0))` — the driver, `$$0`; `((_))` the position,
            // `$$_`; `((__))` the invoking position, `$$__`.
            "0" => vec![Token::Driver],
            "_" => vec![Token::Position],
            "__" => vec![Token::Invoking],
            // `((N))` — the join's N-th bound node, `$$N`.
            b if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => {
                vec![Token::Dollar, Token::Dollar, name(b)]
            }
            // `((.N))` — the mark of ordinal N (the push dot, as in
            // `$.N`); `((N))` is its heritage spelling.
            b if b.starts_with('.')
                && b.len() > 1
                && b[1..].bytes().all(|c| c.is_ascii_digit()) =>
            {
                vec![Token::MarkOpen, name(&b[1..]), Token::RParen]
            }
            // `((*_))` — the positions, rounded.
            "*_" => vec![Token::Positions],
            "*" | "@" => vec![Token::MarkOpen, Token::At, Token::RParen],
            b if b.starts_with('*') || b.starts_with('@') => {
                vec![Token::MarkOpen, Token::At, name(&b[1..]), Token::RParen]
            }
            b => vec![Token::MarkOpen, name(b), Token::RParen],
        };
        return Some((toks, j + 2));
    }
    if chars.get(j) != Some(&')') {
        return None;
    }
    let toks = match body.as_str() {
        "_" | "-" | "." => vec![Token::Dollar, name(&body)],
        // `(*_)` — the topics, rounded; `(*)` stays the retired
        // `@*` for the parser's pointer.
        "*_" => vec![Token::Topics],
        "*" => vec![Token::At, name("*")],
        "*." => vec![Token::At, name(".")],
        "*-" => vec![Token::At, name("-")],
        // `(.name)` — the register pushed by `.name`; `(.N)` the
        // N-th register (a float is written `0.5`, never `(.5)`).
        b if b.starts_with('.') => vec![Token::Dollar, name(b)],
        // `(,name)` — the session read `$,name`, rounded (draft 166)
        b if b.starts_with(',') && b.len() > 1 => vec![Token::Dollar, name(b)],
        // `(N)` — the N-th match capture `$N` (a value; the mark at
        // position N is `((N))`).
        b if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => {
            vec![Token::Dollar, name(b)]
        }
        // `(=name)` — the fragment `&name` (`(=3)` the history line
        // `&3`); `(=name!)` the macro marker `&name!`.
        b if b.starts_with('=') && b.len() > 1 => {
            let stem = b[1..].trim_end_matches('!');
            // `(=-2)`: the rounded twin of the hosts' `&-2`, the line
            // two back (ruling 2026-11-11); it lexes as `&-2` does
            let back = stem
                .strip_prefix('-')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
            if stem.is_empty() || !(back || stem.chars().all(|c| c.is_alphanumeric() || c == '_')) {
                return None;
            }
            let mut t = vec![Token::Amp, name(stem)];
            if b.ends_with('!') {
                t.push(Token::Bang);
            }
            t
        }
        // A bare name is a group — the parser's call.
        _ => return None,
    };
    Some((toks, j + 1))
}

/// The length of a compound unit word at `j`, `_km/h`, `_m/s^2`: the
/// underscore, then unit names joined by `/`, `*` and `^` with their
/// exponents, at least one operator among them. `None` for a simple
/// unit (a name already) and for anything else.
fn compound_unit_len(chars: &[char], j: usize) -> Option<usize> {
    if chars.get(j) != Some(&'_') {
        return None;
    }
    let part = |c: char| {
        c.is_alphanumeric() || matches!(c, '_' | '%' | '°' | 'µ' | '/' | '*' | '^' | '-' | '.')
    };
    let len = chars[j..].iter().take_while(|c| part(**c)).count();
    let word = &chars[j..j + len];
    (len > 1 && word.iter().any(|c| matches!(c, '/' | '*' | '^'))).then_some(len)
}

impl Token {
    /// The token as a reader wrote it, for a message: its spelling
    /// in quotes, a name by its text. (A message printed the token's
    /// Rust form, `Some(RBracket)`, `Name { text: "s", … }`.)
    pub fn written(&self) -> String {
        let spelled = |s: &str| format!("'{s}'");
        match self {
            Token::Slash | Token::SlashSpace { .. } => spelled("/"),
            Token::SlashSlash => spelled("//"),
            Token::Backslash => spelled("\\"),
            Token::BackslashBackslash => spelled("\\\\"),
            Token::Gt { .. } => spelled(">"),
            Token::NextSibling => spelled(";-"),
            Token::PrevSibling => spelled("-;"),
            Token::FollowingSiblings(m) => spelled(format!(">>{m}").trim_end()),
            Token::Lt { .. } => spelled("<"),
            Token::PrecedingSiblings(m) => spelled(format!("<<{m}").trim_end()),
            Token::Question { .. } => spelled("?"),
            Token::QuestionEq => spelled("?="),
            Token::Coalesce => spelled("??"),
            Token::Bang => spelled("!"),
            Token::Caret => spelled("^"),
            Token::RootOut => spelled("^\\"),
            // (the sigil as it stands in the query: it was spelled
            // with the parenthesis of a table literal, so a `#` that
            // opens none was quoted as text the query does not hold,
            // "unexpected trailing input at '#('" for
            // `::version#x`. Lang's finding of 2026-12-18, fix F47.)
            Token::Hash => spelled("#"),
            Token::Dollar => spelled("$"),
            Token::ColonColon => spelled("::"),
            Token::ColonColonColon => spelled(":::"),
            Token::Pipe => spelled("|"),
            Token::PipePipe => spelled("||"),
            Token::LBracket => spelled("["),
            Token::RBracket => spelled("]"),
            Token::LParen => spelled("("),
            Token::MarkOpen => spelled("$$."),
            Token::IdAnchorOpen => spelled("((!"),
            Token::Driver => spelled("$$0"),
            Token::Position => spelled("$$_"),
            Token::Cursor => spelled("_"),
            Token::Invoking => spelled("$$__"),
            Token::RParen => spelled(")"),
            Token::Comma => spelled(","),
            Token::Eq | Token::OptEq => spelled("="),
            Token::Ne => spelled("!="),
            Token::Le => spelled("<="),
            Token::Ge => spelled(">="),
            Token::Within => spelled("<<="),
            Token::Encloses => spelled(">>="),
            Token::NotWithin => spelled("!<<="),
            Token::NotEncloses => spelled("!>>="),
            Token::Meets => spelled("><="),
            Token::NotMeets => spelled("!><="),
            Token::NotLt => spelled("!<"),
            Token::NotLe => spelled("!<="),
            Token::NotGt => spelled("!>"),
            Token::NotGe => spelled("!>="),
            Token::MatchEq => spelled("=="),
            Token::NotMatchEq => spelled("!=="),
            Token::Contains => spelled("*="),
            Token::NotContains => spelled("!*="),
            Token::ArrowOut => spelled("->"),
            Token::ArrowIn { .. } => spelled("<-"),
            Token::DashDash => spelled("--"),
            Token::Tilde => spelled("~"),
            Token::TildeTilde => spelled("~~"),
            Token::Desc => spelled("-"),
            Token::ProjectColon | Token::Colon { .. } => spelled(":"),
            Token::At | Token::PushAt => spelled("@"),
            Token::AtAt => spelled("@@"),
            Token::Topics => spelled("@_"),
            Token::Positions => spelled("@@_"),
            Token::Matrix { full: false } => spelled("#."),
            Token::Matrix { full: true } => spelled("#.*"),
            Token::NodeMatrix { full: false } => spelled("##."),
            Token::NodeMatrix { full: true } => spelled("##.*"),
            Token::CtxTable => spelled("#_"),
            Token::Percent => spelled("%"),
            Token::Amp => spelled("&"),
            Token::AmpAmp => spelled("&&"),
            Token::Field => spelled(":"),
            Token::Capsa(name) => spelled(&format!(":{name}")),
            Token::PercentPlus => spelled("%+"),
            Token::Semi => spelled(";"),
            Token::Correlate => spelled("<=>"),
            Token::Resolve => spelled("-->"),
            Token::ValueMatch => spelled("=>"),
            Token::ReverseResolve => spelled("<--"),
            Token::Quant { .. } => "a quantifier".to_string(),
            Token::FoldSel { text, .. } => spelled(&format!("{{{text}}}")),
            Token::PushSpan(text) => spelled(&format!("[{text}]")),
            Token::Budget { .. } => "a budget quantifier".to_string(),
            // (as it is written: `~(…)` is no regex since draft 166)
            Token::Regex(body) => spelled(&format!("(/{body}/)")),
            Token::Subst { .. } => "a substitution".to_string(),
            Token::Name {
                text, quoted: true, ..
            } => format!("\"{text}\""),
            Token::Name { text, .. } => spelled(text),
            Token::Interp(_) => "an interpolated string".to_string(),
            Token::Expansion(body) => spelled(&format!("${{{body}}}")),
        }
    }
}

/// The length of an offset word at `j`, if one stands there: a
/// sign, one or two digits of hours, and two digits of minutes after
/// a colon where they are written (`+2`, `-05`, `+02:00`, `+05:30`).
/// What follows it is the caller's to check.
fn offset_word_len(chars: &[char], j: usize) -> Option<usize> {
    let digit = |k: usize| chars.get(k).is_some_and(char::is_ascii_digit);
    if !matches!(chars.get(j), Some('+' | '-')) || !digit(j + 1) {
        return None;
    }
    let mut len = if digit(j + 2) { 3 } else { 2 };
    // a third digit, or a decimal point, is a number and no offset
    if digit(j + len) || chars.get(j + len) == Some(&'.') {
        return None;
    }
    // the minutes, whatever their count: a wrong one is the
    // parser's to refuse by name
    if chars.get(j + len) == Some(&':') && digit(j + len + 1) {
        len += 1;
        while digit(j + len) {
            len += 1;
        }
    }
    Some(len)
}

/// Whether the tokens end in a push name the aggregate push's sigil
/// glues to: `.n`, or a quoted name glued to its dot (`."n"`, the
/// names a pivot writes; ruling 2026-11-10: a quoted name is allowed
/// on an aggregate push as on a plain one), and not a recall's
/// (`$.n`, `@.n`).
fn ends_in_push_name(tokens: &[Token]) -> bool {
    let n = tokens.len();
    let dot = match tokens.last() {
        Some(Token::Name {
            text,
            quoted: false,
            ..
        }) if text.starts_with('.') => n - 1,
        Some(Token::Name {
            quoted: true,
            glued: true,
            ..
        }) if n >= 2
            && matches!(
                &tokens[n - 2],
                Token::Name { text, quoted: false, .. } if text == "."
            ) =>
        {
            n - 2
        }
        _ => return false,
    };
    !matches!(
        dot.checked_sub(1).map(|k| &tokens[k]),
        Some(Token::Dollar | Token::At | Token::AtAt)
    )
}

/// Whether char position `i` follows a push dot — `.` or `.name` —
/// the record push's glue (`.%(…)`, `.r%(…)`).
fn after_push_dot(chars: &[char], i: usize) -> bool {
    let mut k = i;
    while k > 0 && is_name_char(chars[k - 1]) && chars[k - 1] != '.' {
        k -= 1;
    }
    // a private binder's sigil between the dot and the name
    // (`.&r%(…)`, `.=r%(…)`, ruling 2026-11-25)
    if k > 1 && k < i && matches!(chars[k - 1], '&' | '=') && chars[k - 2] == '.' {
        k -= 1;
    }
    k > 0 && chars[k - 1] == '.' && !(k > 1 && chars[k - 2] == '.')
}

/// Whether `text` so far is a number's digit run — digits with `_`
/// group separators and at most one decimal point (`.` or `,`) —
/// the context in which a following `,digit` is the decimal comma.
fn is_digit_run(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '_' | '.' | ','))
        && !text.ends_with(['_', '.', ','])
}

/// Whether a `>` after `tokens` closes a trait filter: the tokens
/// since a glued `<` are a trait expression's and nothing else (a
/// name, a namespace's colon, the algebra's `!`, `&&`, `||` and its
/// parentheses), at least one of them. What the parser asks of a
/// filter ([`Parser::try_trait`]), asked here of the tokens, so that
/// the closer is one character whatever follows it.
fn closes_a_trait(tokens: &[Token]) -> bool {
    let mut words = 0;
    for t in tokens.iter().rev() {
        match t {
            Token::Lt { spaced: false, .. } => return words > 0,
            Token::Name { .. }
            | Token::Field
            | Token::Colon { spaced: false }
            | Token::Bang
            | Token::AmpAmp
            | Token::PipePipe
            | Token::LParen
            | Token::RParen => words += 1,
            Token::Capsa(c) if c == "." => words += 1,
            _ => return false,
        }
    }
    false
}

fn after_axis(tokens: &[Token]) -> bool {
    let axis = |t: &Token| {
        matches!(
            t,
            Token::Slash
                | Token::SlashSlash
                | Token::Backslash
                | Token::BackslashBackslash
                | Token::RootOut
                | Token::Gt { .. }
                | Token::Lt { .. }
                | Token::NextSibling
                | Token::PrevSibling
                | Token::FollowingSiblings(_)
                | Token::PrecedingSiblings(_)
                | Token::ArrowOut
                | Token::ArrowIn { .. }
                | Token::DashDash
                | Token::Tilde
                | Token::TildeTilde
                | Token::Resolve
                | Token::ReverseResolve
                | Token::ValueMatch
        )
    };
    match tokens.last() {
        Some(t) if axis(t) => true,
        Some(Token::Question { .. } | Token::Bang) => {
            tokens.len() >= 2 && axis(&tokens[tokens.len() - 2])
        }
        _ => false,
    }
}

/// Whether the paren opening at `i`, directly after a navigation
/// operator, holds the name algebra (spec: Name algebra): a `&&` or
/// `||` connective, or a `!` leading a designator (first in the
/// paren or right after a connective), before the balancing `)`,
/// outside any `[…]` predicate or `<…>` trait block and outside
/// quotes. A single `|` keeps the path alternation; the content of
/// brackets is a predicate's own. The lookahead stays on the line.
fn name_algebra_ahead(chars: &[char], i: usize) -> bool {
    let mut depth = 0usize;
    let mut bracket = 0usize;
    let mut in_trait = false;
    let mut prev = '(';
    let mut j = i;
    while let Some(&c) = chars.get(j) {
        match c {
            '\n' => return false,
            '"' | '\'' => {
                // skip the quoted name
                let mut k = j + 1;
                while let Some(&d) = chars.get(k) {
                    if d == '\\' {
                        k += 2;
                        continue;
                    }
                    if d == c {
                        break;
                    }
                    k += 1;
                }
                j = k + 1;
                prev = 'q';
                continue;
            }
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '<' if bracket == 0 => in_trait = true,
            '>' if bracket == 0 => in_trait = false,
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return false;
                }
            }
            '&' if bracket == 0 && !in_trait && chars.get(j + 1) == Some(&'&') => return true,
            '|' if bracket == 0 && !in_trait && chars.get(j + 1) == Some(&'|') => return true,
            '!' if bracket == 0
                && !in_trait
                && depth == 1
                && matches!(prev, '(' | '&' | '|')
                && !matches!(chars.get(j + 1), Some('=' | '~')) =>
            {
                return true;
            }
            _ => {}
        }
        if !c.is_whitespace() {
            prev = c;
        }
        j += 1;
    }
    false
}

/// Read a bare `/…/` regex designator of the name algebra opening
/// at `i`: the body up to the next unescaped slash on the line;
/// `\/` is a literal slash. Returns the body and the index past
/// the closing slash.
fn regex_designator(chars: &[char], i: usize) -> Result<(String, usize)> {
    let mut body = String::new();
    let mut j = i + 1;
    while let Some(&c) = chars.get(j) {
        match c {
            '\n' => break,
            '\\' if chars.get(j + 1) == Some(&'/') => {
                body.push('/');
                j += 2;
            }
            '\\' => {
                body.push('\\');
                if let Some(&n) = chars.get(j + 1) {
                    body.push(n);
                }
                j += 2;
            }
            '/' => return Ok((body, j + 1)),
            _ => {
                body.push(c);
                j += 1;
            }
        }
    }
    Err(QuarbError::lex(
        "a regex designator in a name algebra closes with '/' on its line: \
         '/(/^[a-z]/ && !/_test$/)'",
    ))
}

/// Read a `(/…/)` regex literal opening at `i`: the body up to a
/// closing slash that is followed (when `mods` is allowed) by Perl
/// modifiers and the closing paren; any other slash is literal, and
/// `\/` is a literal slash. Modifiers fold into an inline flag
/// group. Returns the body and the index past the
/// paren, or `None` when no such closer exists (the parens are then
/// ordinary).
///
/// A closing parenthesis that closes nothing the body opened ends
/// the search with `None`: the parentheses are then a group's, which
/// opens with a child step, `(/*)*/book[::id == (/^b/)]`. The search
/// looked for a `/)` anywhere on the line, so a group at a query's
/// head before a regex literal was read as one regex whose body
/// reached the later literal's closer, and the query was a parse
/// error (lang's finding of 2026-11-28: the XPath bridge writes that
/// form for `//book[starts-with(@id, "b")][1]`). A parenthesis in a
/// character class is a character and is not counted.
fn regex_paren(chars: &[char], i: usize, mods: bool) -> Option<(String, usize)> {
    let mut body = String::new();
    let mut j = i + 2;
    let mut depth = 0usize;
    let mut in_class = false;
    while let Some(&c) = chars.get(j) {
        match c {
            // A regex literal sits on one line: the closer search
            // never crosses into the next statement of a defs table
            // or a multi-line session.
            '\n' => return None,
            '\\' if chars.get(j + 1) == Some(&'/') => {
                body.push('/');
                j += 2;
            }
            '\\' => {
                body.push('\\');
                if let Some(&n) = chars.get(j + 1) {
                    body.push(n);
                }
                j += 2;
            }
            '/' => {
                let mut k = j + 1;
                let mut flags = String::new();
                if mods {
                    while let Some(&m @ ('i' | 'm' | 's' | 'x')) = chars.get(k) {
                        flags.push(m);
                        k += 1;
                    }
                }
                if chars.get(k) == Some(&')') {
                    let body = if flags.is_empty() {
                        body
                    } else {
                        format!("(?{flags}){body}")
                    };
                    return Some((body, k + 1));
                }
                body.push('/');
                j += 1;
            }
            // a character class: its first `]` is a character
            // (`[]a]`, `[^]a]`), and so is every parenthesis in it
            '[' if !in_class => {
                in_class = true;
                body.push(c);
                j += 1;
                if chars.get(j) == Some(&'^') {
                    body.push('^');
                    j += 1;
                }
                if chars.get(j) == Some(&']') {
                    body.push(']');
                    j += 1;
                }
            }
            ']' if in_class => {
                in_class = false;
                body.push(c);
                j += 1;
            }
            '(' if !in_class => {
                depth += 1;
                body.push(c);
                j += 1;
            }
            ')' if !in_class => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                body.push(c);
                j += 1;
            }
            _ => {
                body.push(c);
                j += 1;
            }
        }
    }
    None
}

/// Whether an opening paren here belongs to what precedes it — a
/// glued name (a call: `now()`, `sh()`) or a glued sigil (`%()`,
/// `&f()`) — rather than opening something of its own.
/// Whether `(:` opens a rounded trait. A trait body is the trait
/// algebra alone — names, the boolean words and operators (`&&`,
/// `||`, `!`), nested parens — up to the balancing `)`. A single
/// pipe or a value operator in the body makes the paren a value
/// group opening on the topic's field instead (`(:t | ngrams(3))`,
/// `(:n * 2)`, `(:n > 3)`). With no balancing `)` at all the trait
/// reading stays, so a mismatched closer is reported as such.
fn trait_body_ahead(chars: &[char], from: usize) -> bool {
    let mut depth = 0usize;
    let mut end = None;
    for (j, &c) in chars.iter().enumerate().skip(from) {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => {
                end = Some(j);
                break;
            }
            ')' => depth -= 1,
            _ => {}
        }
    }
    let Some(end) = end else { return true };
    let mut j = from;
    while j < end {
        match chars[j] {
            '|' if chars.get(j + 1) == Some(&'|') => j += 2,
            // a spaced dash is subtraction; glued, it is part of a
            // name (`stage-direction`)
            '-' if j > from && chars[j - 1].is_whitespace() => return false,
            // a spaced star is multiplication; glued to a colon, a
            // bang, a paren or a name it is the segment wildcard
            // (`(:tag:*)`, `(:a || *:draft)`) or a name character
            '*' if j > from
                && chars[j - 1].is_whitespace()
                && chars.get(j + 1).is_some_and(|c| c.is_whitespace()) =>
            {
                return false;
            }
            '|' | '+' | '/' | '=' | '<' | '>' | '$' | '"' | '\'' | ',' | ';' | '[' | ']' | '{'
            | '}' | '@' | '%' | '^' | '~' | '?' | '#' => return false,
            _ => j += 1,
        }
    }
    true
}

fn after_call_head(tokens: &[Token], glued: bool) -> bool {
    glued
        && (matches!(
            tokens.last(),
            // a name expansion heads a push or a call too: `.${…}(1)`
            Some(
                Token::Name { .. }
                    | Token::Percent
                    | Token::Amp
                    | Token::Dollar
                    | Token::At
                    | Token::Expansion(_)
            )
        )
            // a macro's marker: `&tok!(…)`, `(=tok!)(…)`
            || (matches!(tokens.last(), Some(Token::Bang))
                && matches!(tokens.get(tokens.len().wrapping_sub(2)), Some(Token::Name { .. }))))
}

/// The spacing rule (spec: Lexical Disambiguation): a binary
/// operator of the value grammar is written with whitespace on both
/// sides — glued, the same characters are path grammar or a
/// literal. `glued` says no space preceded the operator; `next` is
/// the character after it (`None` at the end). Spaced on one side
/// only, or on neither, the operator is refused with the spaced
/// spelling, never read as something else.
/// Whether the tokens end in an option's name as a simple command
/// spells one: a dash-led word (`-n`, the lone `-` of the void
/// option) or `--` with a glued word (`--locale`).
fn option_name_before(tokens: &[Token]) -> bool {
    match tokens.last() {
        Some(Token::Name {
            text,
            quoted: false,
            glued,
        }) => {
            if text == "-" || is_option_word(text) {
                return true;
            }
            *glued
                && matches!(
                    tokens.get(tokens.len().wrapping_sub(2)),
                    Some(Token::DashDash)
                )
        }
        _ => false,
    }
}

/// A short option's spelling: a dash, then a letter, then word
/// characters (`-n`, `-casefold`). A dash before a digit is minus.
pub fn is_option_word(text: &str) -> bool {
    // `-inf` is the float literal (spec: Numbers, draft 166)
    if text == "-inf" {
        return false;
    }
    let mut chars = text.chars();
    chars.next() == Some('-')
        && chars.next().is_some_and(|c| c.is_alphabetic())
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

fn binary(op: &str, glued: bool, next: Option<char>) -> Result<()> {
    if glued || !next.is_none_or(char::is_whitespace) {
        return Err(QuarbError::lex(format!(
            "'{op}' is an operator and takes a space on both sides: write ' {op} '"
        )));
    }
    Ok(())
}

/// Tokenize `input` into the subset's token stream.
/// The name the tokens end with, as it is written, where a
/// parenthesis glued to it would open an argument list: a push's
/// (`.x`, `."x"`, the aggregate `.n@`, `.n@{.g}`), a fragment's or a
/// macro's (`&f`), a command's (`round`, a bare `count` too), a
/// library's or an environment's (`u:tr`). A comment glued there
/// (`.x(!!0)`, `round(!!0)`) is refused: the reader wrote a double
/// negation as an argument, the parentheses held a comment, and the
/// push filed its topic, the command ran on its default, with no
/// word said (the user's ruling of 2026-11-28, relayed by lang:
/// "Agreed, refuse at parse time"). Anything else keeps the rule of
/// 2026-11-06, a comment wherever it stands: a step's name
/// (`/row(!! … )[…]`), a property's, a field's, a trait's, a
/// recall's, a number, a text, and a bare word that is no command.
fn takes_arguments(tokens: &[Token]) -> Option<String> {
    // the name read off a node or a value, never a callee: a step's,
    // a property's, a label's, a trait's, an option's, a sigil's
    fn reads(t: Option<&Token>) -> bool {
        matches!(
            t,
            Some(
                Token::Slash
                    | Token::SlashSlash
                    | Token::Backslash
                    | Token::BackslashBackslash
                    | Token::RootOut
                    | Token::ArrowOut
                    | Token::ArrowIn { .. }
                    | Token::ColonColon
                    | Token::ColonColonColon
                    | Token::Field
                    | Token::Lt { .. }
                    | Token::Gt { .. }
                    | Token::DashDash
                    | Token::Dollar
                    | Token::At
                    | Token::AtAt
                    | Token::MarkOpen
            )
        )
    }
    let before = |back: usize| tokens.len().checked_sub(back).and_then(|i| tokens.get(i));
    match before(1)? {
        // `.n@(…)`, `.n@{.g}(…)`
        Token::PushAt => Some("@".to_string()),
        Token::FoldSel { text, .. } if matches!(before(2), Some(Token::PushAt)) => {
            Some(format!("@{{{text}}}"))
        }
        // `."x"(…)`
        Token::Name {
            text, quoted: true, ..
        } if matches!(before(2), Some(Token::Name { text: dot, quoted: false, .. }) if dot == ".")
            && !reads(before(3)) =>
        {
            Some(format!(".\"{text}\""))
        }
        Token::Name {
            text,
            quoted: false,
            ..
        } => {
            // `.x(…)`: a push, where no sigil makes it a recall
            if text.starts_with('.') {
                return (!reads(before(2))).then(|| text.clone());
            }
            match before(2) {
                // `&f(…)`
                Some(Token::Amp) => Some(format!("&{text}")),
                // `u:tr(…)`: the alias stands where a command does
                Some(Token::Field) => match before(3) {
                    Some(Token::Name {
                        text: alias,
                        quoted: false,
                        ..
                    }) if !alias.starts_with('.') && !reads(before(4)) => {
                        Some(format!("{alias}:{text}"))
                    }
                    _ => None,
                },
                // a command's own name, where it is no read
                other if !reads(other) => {
                    crate::syntax::registry::spec(crate::syntax::registry::canonical(text))
                        .map(|_| text.clone())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The end of the block comment opening at `open` (`(!!`): the
/// index past the `)` that balances it, every `(` inside counted,
/// strings and all — the rule every rounded bracket follows. An
/// opener no `)` balances is refused at its position.
fn skip_comment(chars: &[char], open: usize) -> Result<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < chars.len() {
        match chars[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(QuarbError::lex("unterminated comment ((!!…): no ')' balances its opener").at(open))
}

pub fn lex(input: &str) -> Result<Vec<Token>> {
    lex_spanned(input).map(|(tokens, _)| tokens)
}

/// [`lex`] for a text that stands inside a definition's body and is
/// lexed apart from it (a hole's source): `scope` names the
/// parameters in scope there, so a string in it splices one as
/// `"$col"` though no header stands in this text.
pub(crate) fn lex_in(input: &str, scope: &[String]) -> Result<Vec<Token>> {
    lex_spanned_in(input, scope).map(|(tokens, _)| tokens)
}

/// [`lex`] with each token's span — the character offsets
/// `(start, end)` of the input it came from — so a parse error can
/// say where it stopped. Tokens produced together (one glued
/// sequence) share a span.
pub fn lex_spanned(input: &str) -> Result<(Vec<Token>, Vec<(usize, usize)>)> {
    lex_spanned_in(input, &[])
}

fn lex_spanned_in(input: &str, scope: &[String]) -> Result<(Vec<Token>, Vec<(usize, usize)>)> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut dollars = DollarNames::default();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut openers: Vec<Opener> = Vec::new();
    let mut i = 0;

    let at = |j: usize| chars.get(j).copied();

    let mut spaced = true;
    let mut start = 0;
    while i < chars.len() {
        // The tokens the last round produced span from where it
        // began to where it stopped.
        while spans.len() < tokens.len() {
            spans.push((start, i));
        }
        start = i;
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            spaced = true;
            continue;
        }
        // `(!! … )` — the block comment (ruling 2026-11-06): whitespace
        // to the parser, closed by the `)` that balances its opener
        // (comments nest, commented-out code works), refused at the
        // opener when no `)` balances it, as an unterminated string is.
        if c == '(' && at(i + 1) == Some('!') && at(i + 2) == Some('!') {
            // glued to the name of a push, of a command or of a
            // fragment, it stands where the argument list would
            // open: refused (the user's ruling of 2026-11-28)
            if !spaced && let Some(name) = takes_arguments(&tokens) {
                return Err(QuarbError::lex(format!(
                    "'(!!' opens a comment, so the parentheses after '{name}' hold no \
                     argument: a double negation there is written '(!(!x))', and a comment \
                     after the name takes a space before it"
                ))
                .at(i));
            }
            i = skip_comment(&chars, i)?;
            spaced = true;
            continue;
        }
        let glued = !spaced;
        // an operator right after an opening parenthesis opens a
        // command (`map(= null)`, `map(> 0 ? …)`, `(?? 0)`): nothing
        // before it to be spaced from; right after an opening bracket
        // it opens the short comparison (`[> 10]`, `[!= null]`,
        // ruling 2026-11-21)
        let opens = i > 0 && matches!(chars[i - 1], '(' | '[');
        spaced = false;
        match c {
            // `<+02:00>`, `<+2>`, `<-5>` — the offset trait's word
            // (ruling 2026-11-10), glued to what it declares: a sign,
            // the hours, the minutes after a colon, closed by `>`. One
            // name token, so the sign is no operator, the colon no
            // projection, and `<-` no incoming link.
            '<' if glued
                && let Some(len) = offset_word_len(&chars, i + 1)
                && at(i + 1 + len) == Some('>') =>
            {
                tokens.push(Token::Lt {
                    spaced: false,
                    before: false,
                });
                tokens.push(Token::Name {
                    text: chars[i + 1..i + 1 + len].iter().collect(),
                    quoted: false,
                    glued: true,
                });
                i += 1 + len;
            }
            // `<_km/h>`, `<_m/s^2>`, `<_t/a>` — a compound unit as the
            // unit trait's word (the review of 2026-11-10, syntax B13):
            // one name token, so the slash is no step and the caret no
            // anchor. `header` answers `:Speed<_km/h>`, and that text
            // was refused ("close with '>': '<_km>'"). A simple unit,
            // `<_km>`, is a name already.
            '<' if glued
                && at(i + 1) == Some('_')
                && let Some(len) = compound_unit_len(&chars, i + 1)
                && at(i + 1 + len) == Some('>') =>
            {
                tokens.push(Token::Lt {
                    spaced: false,
                    before: false,
                });
                tokens.push(Token::Name {
                    text: chars[i + 1..i + 1 + len].iter().collect(),
                    quoted: false,
                    glued: true,
                });
                i += 1 + len;
            }
            // `offset(+02:00)`, `offset(-5)` — the same word as the
            // operand of the `offset` command.
            '+' | '-'
                if matches!(
                    tokens.as_slice(),
                    [.., Token::Name { text, quoted: false, .. }, Token::LParen] if text == "offset"
                ) && let Some(len) = offset_word_len(&chars, i)
                    && chars[i + len..]
                        .iter()
                        .find(|c| !c.is_whitespace())
                        .is_some_and(|c| matches!(c, ')' | ';' | ',')) =>
            {
                tokens.push(Token::Name {
                    text: chars[i..i + len].iter().collect(),
                    quoted: false,
                    glued: true,
                });
                i += len;
            }
            // `s/pat/repl/mods` directly after a pipe — the
            // substitution command — or at the head of a call's body,
            // after its `(` or an operand separator (`map(s/, m$//)`,
            // `map(s/a/b/; --to=:::keys)`; 2026-11-09). `\/` escapes a
            // literal slash.
            // And at the head of a field, after its name and `=`:
            // "The head of each field and of each item is head
            // position, as if the command there stood right after
            // the pipe the constructor follows" (spec: The
            // Structured Command). `%(b = s/a/A/)` was refused in the
            // division's words, where `@(s/a/A/)` and `%(b =
            // (s/a/A/))` answered, and the second prints as the
            // first. (The review of 2026-12-17, syntax B11.)
            's' if at(i + 1) == Some('/')
                && (matches!(
                    tokens.last(),
                    Some(Token::Pipe | Token::LParen | Token::Semi | Token::Comma)
                ) || matches!(
                    tokens.as_slice(),
                    [
                        ..,
                        Token::LParen | Token::Semi | Token::Comma,
                        Token::Name { quoted: false, .. },
                        Token::Eq
                    ]
                )) =>
            {
                i = lex_subst(&chars, i, &mut tokens)?
            }
            // A regex designator of the name algebra: `/…/` bare in
            // designator position, closing at the next unescaped
            // slash on the line.
            '/' if matches!(openers.last(), Some(Opener::NameAlgebra))
                && matches!(
                    tokens.last(),
                    Some(Token::LParen | Token::Bang | Token::AmpAmp | Token::PipePipe)
                ) =>
            {
                let (body, next) = regex_designator(&chars, i)?;
                tokens.push(Token::Regex(body));
                i = next;
            }
            '/' if at(i + 1) == Some('/') => {
                tokens.push(Token::SlashSlash);
                i += 2;
            }
            // `/..` — the parent, `/...` — the ancestors (`/...?` the
            // proximal, `/...!` the distal): the rounded ascent, a
            // step in name position like the filesystem's `..`. A
            // longer dotted run (`/..x`, `/.git`) is a name.
            '/' if at(i + 1) == Some('.')
                && at(i + 2) == Some('.')
                && at(i + 3) == Some('.')
                && !(at(i + 4).is_some_and(is_name_char)
                    && !matches!((at(i + 4), at(i + 5)), (Some('-'), Some('>' | '-')))) =>
            {
                tokens.push(Token::BackslashBackslash);
                i += 4;
            }
            '/' if at(i + 1) == Some('.')
                && at(i + 2) == Some('.')
                && !(at(i + 3).is_some_and(is_name_char)
                    && !matches!((at(i + 3), at(i + 4)), (Some('-'), Some('>' | '-')))) =>
            {
                tokens.push(Token::Backslash);
                i += 3;
            }
            // (a slash before white space is the division's, and
            // what follows it is read as an operand, no step's name)
            '/' if at(i + 1).is_some_and(char::is_whitespace) => {
                let before = i > 0 && at(i - 1).is_some_and(char::is_whitespace);
                tokens.push(Token::SlashSpace { before });
                i += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '\\' if at(i + 1) == Some('\\') => {
                tokens.push(Token::BackslashBackslash);
                i += 2;
            }
            '\\' => {
                tokens.push(Token::Backslash);
                i += 1;
            }
            // `->` before `-` as a name char.
            '-' if at(i + 1) == Some('>') => {
                tokens.push(Token::ArrowOut);
                i += 2;
            }
            // `-->` — resolution, canonical spelling: one dash
            // more than the direct edge, for the extra step through
            // the value. Longest match: before `--`.
            '-' if at(i + 1) == Some('-') && at(i + 2) == Some('>') => {
                tokens.push(Token::Resolve);
                i += 3;
            }
            // `__` — the pipe, lying down: a standalone
            // double underscore is `|`; glued to name characters it
            // stays a name (`x__y`, `__init__`). `*__` and `,__` are
            // the aggregation and map pipes
            // — whole spellings, since `@` and `$` are not on the
            // layouts that lack `|`.
            // `_%`: the suffix form of the percent unit (`<_%>`,
            // `-c=:col<_%>`), a name as `_km` is
            '_' if at(i + 1) == Some('%') && !at(i + 2).is_some_and(is_name_char) => {
                tokens.push(Token::Name {
                    text: "_%".to_string(),
                    quoted: false,
                    glued,
                });
                i += 2;
            }
            '_' if at(i + 1) == Some('_') && !at(i + 2).is_some_and(is_name_char) => {
                tokens.push(Token::Pipe);
                i += 2;
            }
            '*' if at(i + 1) == Some('_')
                && at(i + 2) == Some('_')
                && !at(i + 3).is_some_and(is_name_char) =>
            {
                tokens.push(Token::At);
                tokens.push(Token::Pipe);
                i += 3;
            }
            // `+|` / `+|!` / `+|^` and the rounded `+__` / `+__!` —
            // the append pipe, retired (draft 163): concatenation is
            // the binary operator `++` (spec: Concatenation).
            '+' if at(i + 1) == Some('|')
                || (at(i + 1) == Some('_')
                    && at(i + 2) == Some('_')
                    && !at(i + 3).is_some_and(|c| is_name_char(c) && c != '!')) =>
            {
                return Err(QuarbError::lex(
                    "'+|' is retired: write '| ++ x' (one item: '| +@+ x'; overwrite: '| ++! x')",
                ));
            }
            // `+@+` — the element append (spec: Concatenation): a
            // binary operator at the additive level, handed over as
            // the word the parser reads beside `++`.
            '+' if at(i + 1) == Some('@') && at(i + 2) == Some('+') => {
                tokens.push(Token::Name {
                    text: "+@+".to_string(),
                    quoted: false,
                    glued: false,
                });
                i += 3;
            }
            // `*(a; b)` — the rounded list literal (`*` stands in for
            // `@`, as in `*__` and `(*)`). A list literal follows
            // whitespace (rulings #52/#53), so after an axis the star
            // is the wildcard (`/*(?…)`) and glued to anything it is
            // what it was.
            '*' if at(i + 1) == Some('(') && !glued => {
                tokens.push(Token::At);
                i += 1;
            }
            // `#.` / `#.*` / `##.` / `##.*` — the context as a table
            // of the named or of every value or node regula (spec:
            // Context Accessors); `#*` / `##*` are retired.
            '#' if at(i + 1) == Some('#')
                && at(i + 2) == Some('.')
                && at(i + 3) == Some('*')
                && !at(i + 4).is_some_and(is_name_char) =>
            {
                tokens.push(Token::NodeMatrix { full: true });
                i += 4;
            }
            '#' if at(i + 1) == Some('#')
                && at(i + 2) == Some('.')
                && !at(i + 3).is_some_and(is_name_char) =>
            {
                tokens.push(Token::NodeMatrix { full: false });
                i += 3;
            }
            '#' if at(i + 1) == Some('.')
                && at(i + 2) == Some('*')
                && !at(i + 3).is_some_and(is_name_char) =>
            {
                tokens.push(Token::Matrix { full: true });
                i += 3;
            }
            '#' if at(i + 1) == Some('.') && !at(i + 2).is_some_and(is_name_char) => {
                tokens.push(Token::Matrix { full: false });
                i += 2;
            }
            '#' if (at(i + 1) == Some('*') && !at(i + 2).is_some_and(is_name_char))
                || (at(i + 1) == Some('#')
                    && at(i + 2) == Some('*')
                    && !at(i + 3).is_some_and(is_name_char)) =>
            {
                return Err(QuarbError::lex(
                    "'#*' and '##*' are retired: the matrix of every regula is '#.*' (the node \
                     face '##.*'), of the named ones '#.' ('##.')",
                ));
            }
            // `#_` — the context table, the cursor's plural.
            '#' if at(i + 1) == Some('_') && !at(i + 2).is_some_and(is_name_char) => {
                tokens.push(Token::CtxTable);
                i += 2;
            }
            // `#(…)` — the table literal: a header list and rows;
            // bare after a pipe, the table reading of the stream.
            '#' => {
                tokens.push(Token::Hash);
                i += 1;
            }
            // `.n@(body)` / `.n@{.x}(body)` — the aggregate push's
            // sigil, glued to the push name (ruling 2026-11-04)
            '@' if !matches!(at(i + 1), Some('@' | '_' | '.' | '*' | '|'))
                && glued
                && ends_in_push_name(&tokens) =>
            {
                tokens.push(Token::PushAt);
                i += 1;
            }
            // `:Fare@{:Pclass}[-1]`, `:Fare@[..0]` — the windowed
            // read (spec: Table Construction, "Windowed reads"): the
            // `@` glued to a read's name, its selector or its span
            // glued after it. The push's sigil token, after which the
            // selector and the span lex as the windowed push's do;
            // the parser reads them on the column read before.
            '@' if glued
                && matches!(at(i + 1), Some('{' | '['))
                && matches!(tokens.as_slice(), [.., Token::Field, Token::Name { .. }]) =>
            {
                tokens.push(Token::PushAt);
                i += 1;
            }
            // (on a property of a node, `::name@[…]`, it is refused)
            '@' if glued
                && matches!(at(i + 1), Some('{' | '['))
                && matches!(
                    tokens.as_slice(),
                    [
                        ..,
                        Token::ColonColon | Token::ColonColonColon,
                        Token::Name { .. }
                    ]
                ) =>
            {
                return Err(QuarbError::lex(format!(
                    "{}: a property of a node is none of them",
                    WINDOWED_READ_PLACES
                )));
            }
            // `@(a; b)` — the list literal — follows whitespace.
            '@' if at(i + 1) == Some('(') => {
                // The node-id anchor's opener glues to its list
                // (`((!@(2; 3)))`), as whitespace would.
                if glued
                    && !matches!(
                        tokens.last(),
                        Some(
                            Token::IdAnchorOpen
                                | Token::LParen
                                | Token::LBracket
                                | Token::Semi
                                | Token::Comma
                                | Token::OptEq
                                | Token::ProjectColon
                        )
                    )
                {
                    return Err(QuarbError::lex(
                        "a list literal follows whitespace: write ' @(…)'",
                    ));
                }
                tokens.push(Token::At);
                i += 1;
            }
            // `%(…)` / `%%(…)` — the record sigil — follows whitespace
            // or the push dot (`.%(…)`, `.name%(…)`); glued to anything
            // else it is refused. The paren lexes on its
            // own, as for any call.
            '%' if matches!(
                (at(i + 1), at(i + 2)),
                (Some('('), _) | (Some('%'), Some('('))
            ) =>
            {
                // A row of a table literal, or an argument, glues to
                // the opener or the separator before it, as a list
                // literal does; the record array's `@%(` glues to
                // its `@`; an option's value to its `=`
                // (`#(--header=%(a = "int"))`).
                if glued
                    && !after_push_dot(&chars, i)
                    && !matches!(
                        tokens.last(),
                        Some(
                            Token::LParen
                                | Token::Semi
                                | Token::Comma
                                | Token::At
                                | Token::OptEq
                                | Token::ProjectColon
                        )
                    )
                {
                    return Err(QuarbError::lex(
                        "a record sigil follows whitespace or a push dot: write ' %(…)' or '.name%(…)'",
                    ));
                }
                tokens.push(Token::Percent);
                i += 1;
                if at(i) == Some('%') {
                    tokens.push(Token::Percent);
                    i += 1;
                }
            }
            ',' if at(i + 1) == Some('_')
                && at(i + 2) == Some('_')
                && !at(i + 3).is_some_and(is_name_char) =>
            {
                tokens.push(Token::Dollar);
                tokens.push(Token::Pipe);
                i += 3;
            }
            // `:=:` — the correlation operator's rounded spelling,
            // mirrored like the arrows (`:=:?` for the outer form:
            // the mark follows as its own token, as after `<=>`).
            ':' if at(i + 1) == Some('=') && at(i + 2) == Some(':') => {
                tokens.push(Token::Correlate);
                i += 3;
            }
            // `--:` / `-:` — the tail-colon spellings of `<--` and
            // `<-` (the colon marks the arrow's tail, mirrored):
            // permanent typing-friendly aliases. Two guards: after
            // the edge accessors `$-` / `@-` the dash is the
            // accessor's own name (`$-::prop`, `$-;`), and a colon
            // run (`-::`) is a projection after a name that ends in
            // a dash — an arrow's label is never a colon.
            '-' if at(i + 1) == Some('-')
                && at(i + 2) == Some(':')
                && at(i + 3) != Some(':')
                && !after_accessor(&tokens, glued) =>
            {
                tokens.push(Token::ReverseResolve);
                i += 3;
            }
            // `--` — the headless arrow — carved out of the dash
            // run like `->`; the name lexer breaks on it too, so a
            // glued `/posts/5--ip` reads as row 5 then the step.
            '-' if at(i + 1) == Some('-') => {
                tokens.push(Token::DashDash);
                i += 2;
            }
            '-' if at(i + 1) == Some(':')
                && at(i + 2) != Some(':')
                && !after_accessor(&tokens, glued) =>
            {
                tokens.push(Token::ArrowIn { rounded: true });
                i += 2;
            }
            // `-;;` / `-;` — the preceding-siblings reach and the
            // previous-sibling step, rounded: the sibling steps live
            // in the semicolon family (the dash points at the
            // sibling, the semicolon marks the axis). Same accessor
            // guard as the arrows.
            '-' if at(i + 1) == Some(';')
                && at(i + 2) == Some(';')
                && !after_accessor(&tokens, glued) =>
            {
                let mark = match at(i + 3) {
                    Some(m @ ('?' | '!')) => {
                        i += 1;
                        m
                    }
                    _ => ' ',
                };
                tokens.push(Token::PrecedingSiblings(mark));
                i += 3;
            }
            '-' if at(i + 1) == Some(';') && !after_accessor(&tokens, glued) => {
                tokens.push(Token::PrevSibling);
                i += 2;
            }
            // `<<=` / `>>=` — the containment comparisons; longest
            // match, before the sibling steps and `<=` / `>=`.
            '<' if at(i + 1) == Some('<') && at(i + 2) == Some('=') => {
                binary("<<=", glued && !opens, at(i + 3))?;
                tokens.push(Token::Within);
                i += 3;
            }
            '<' if at(i + 1) == Some('<') => {
                let mark = match at(i + 2) {
                    Some(m @ ('?' | '!')) => {
                        i += 1;
                        m
                    }
                    _ => ' ',
                };
                tokens.push(Token::PrecedingSiblings(mark));
                i += 2;
            }
            // `<--` — reverse resolution, canonical spelling.
            // Longest match: before `<-`; the digit guard mirrors
            // `<-`'s so `<--3` stays a comparison shape, not a step.
            '<' if at(i + 1) == Some('-')
                && at(i + 2) == Some('-')
                && !at(i + 3).is_some_and(|c| c.is_ascii_digit()) =>
            {
                tokens.push(Token::ReverseResolve);
                i += 3;
            }
            // `<-` is the incoming crosslink, but `<-<digit>` is a
            // less-than against a negative literal (`::a<-3`),
            // matching the spaced `< -3`. A digit is never a
            // crosslink target, so only a non-digit keeps `<-`.
            '<' if at(i + 1) == Some('-') && !at(i + 2).is_some_and(|c| c.is_ascii_digit()) => {
                tokens.push(Token::ArrowIn { rounded: false });
                i += 2;
            }
            '<' if at(i + 1) == Some('~') => {
                return Err(QuarbError::lex("'<~' is retired: write '<--'"));
            }
            '<' if at(i + 1) == Some('=') && at(i + 2) == Some('>') => {
                tokens.push(Token::Correlate);
                i += 3;
            }
            '<' if at(i + 1) == Some('=') => {
                binary("<=", glued && !opens, at(i + 2))?;
                tokens.push(Token::Le);
                i += 2;
            }
            '<' => {
                let spaced = at(i + 1).is_none_or(char::is_whitespace);
                tokens.push(Token::Lt {
                    spaced,
                    before: !glued,
                });
                i += 1;
            }
            // A trait filter's closing `>` ends the filter wherever it
            // stands, at the top level and inside a predicate alike,
            // and the character after it is read anew (the user's
            // ruling of 2026-11-29, relayed by lang: "A trait's
            // closing `>` ends the trait everywhere"; spec: Spacing):
            // `//token<word>>token<word>` is a filtered step, the
            // next-sibling step and a filtered step. The two `>`
            // made one token, the following siblings, so the filter
            // was never closed and the query read as a previous
            // sibling `word` and the siblings after it: an answer of
            // nothing, in silence, and the printer's own spelling of
            // two such steps.
            '>' if matches!(at(i + 1), Some('>' | '=')) && closes_a_trait(&tokens) => {
                tokens.push(Token::Gt {
                    spaced: false,
                    before: !glued,
                });
                i += 1;
            }
            '>' if at(i + 1) == Some('>') && at(i + 2) == Some('=') => {
                binary(">>=", glued && !opens, at(i + 3))?;
                tokens.push(Token::Encloses);
                i += 3;
            }
            // `><=` — the overlap comparison (ruling AS222,
            // 2026-12-09): one operator beside `<<=` and `>>=`. The
            // three characters lexed as nothing before it.
            '>' if at(i + 1) == Some('<') && at(i + 2) == Some('=') => {
                binary("><=", glued && !opens, at(i + 3))?;
                tokens.push(Token::Meets);
                i += 3;
            }
            '>' if at(i + 1) == Some('>') => {
                let mark = match at(i + 2) {
                    Some(m @ ('?' | '!')) => {
                        i += 1;
                        m
                    }
                    _ => ' ',
                };
                tokens.push(Token::FollowingSiblings(mark));
                i += 2;
            }
            '>' if at(i + 1) == Some('=') => {
                binary(">=", glued && !opens, at(i + 2))?;
                tokens.push(Token::Ge);
                i += 2;
            }
            '>' => {
                if matches!(openers.last(), Some(Opener::RoundedTrait)) {
                    return Err(QuarbError::lex("a '(:' trait closes with ')', not '>'"));
                }
                let spaced = at(i + 1).is_none_or(char::is_whitespace);
                tokens.push(Token::Gt {
                    spaced,
                    before: !glued,
                });
                i += 1;
            }
            '?' => {
                if chars.get(i + 1) == Some(&'?') {
                    // after an opening parenthesis the operator opens
                    // the command (`map(?? 0)`): nothing before it to
                    // be spaced from
                    binary("??", glued && !opens, at(i + 2))?;
                    tokens.push(Token::Coalesce);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'=') {
                    binary("?=", glued && !opens, at(i + 2))?;
                    tokens.push(Token::QuestionEq);
                    i += 2;
                } else {
                    let spaced = !glued && at(i + 1).is_none_or(char::is_whitespace);
                    tokens.push(Token::Question { spaced });
                    i += 1;
                }
            }
            '!' if at(i + 1) == Some('=') && at(i + 2) == Some('=') => {
                binary("!==", glued && !opens, at(i + 3))?;
                tokens.push(Token::NotMatchEq);
                i += 3;
            }
            '!' if at(i + 1) == Some('=') => {
                binary("!=", glued && !opens, at(i + 2))?;
                tokens.push(Token::Ne);
                i += 2;
            }
            // `!<<=` / `!>>=` — the negated containments (ruling
            // 2026-11-21: "a !>>= b should be supported, it's a
            // natural variant of !(a >>= b) however long that operator
            // is"), each one operator, as `!=` stands beside `=`
            // `!><=` — the negated overlap, one operator likewise
            '!' if at(i + 1) == Some('>') && at(i + 2) == Some('<') && at(i + 3) == Some('=') => {
                binary("!><=", glued && !opens, at(i + 4))?;
                tokens.push(Token::NotMeets);
                i += 4;
            }
            '!' if matches!(at(i + 1), Some('<' | '>'))
                && at(i + 2) == at(i + 1)
                && at(i + 3) == Some('=') =>
            {
                let within = at(i + 1) == Some('<');
                binary(
                    if within { "!<<=" } else { "!>>=" },
                    glued && !opens,
                    at(i + 4),
                )?;
                tokens.push(if within {
                    Token::NotWithin
                } else {
                    Token::NotEncloses
                });
                i += 4;
            }
            // `!*=` — the negated substring test (ruling 2026-11-23:
            // "add !*="), one operator, as `!<<=` stands beside `<<=`.
            // Nothing that lexed held the three characters: `*=`
            // takes a space on both sides, so `!` before it was an
            // error.
            '!' if at(i + 1) == Some('*') && at(i + 2) == Some('=') => {
                binary("!*=", glued && !opens, at(i + 3))?;
                tokens.push(Token::NotContains);
                i += 3;
            }
            // `!<`, `!<=`, `!>`, `!>=` — the negated orderings (the
            // user's ruling of 2026-11-29: "all comparison operators
            // should have a negative form as well"; "having !> as
            // syntactic sugar ... (a !op b) === !(a op b)"), each one
            // operator with a space on both sides, as the orderings
            // themselves are spaced, or opening a bracket or a
            // parenthesis as the short comparison does (`[!> 10]`).
            // `!<=` and `!>=` are nothing else, so a missing space
            // beside one is told as beside `!=` (`!<=>`, a negated
            // correlation, is not one of them).
            '!' if matches!(at(i + 1), Some('<' | '>'))
                && at(i + 2) == Some('=')
                && at(i + 3) != Some('>') =>
            {
                let less = at(i + 1) == Some('<');
                binary(if less { "!<=" } else { "!>=" }, glued && !opens, at(i + 3))?;
                tokens.push(if less { Token::NotLe } else { Token::NotGe });
                i += 3;
            }
            // `!<` and `!>` glued to what follows stay what the two
            // characters were: the negation, then a sibling step
            // (`[!>next]`, no following sibling); the parser tells a
            // comparison that lacks a space on one side.
            '!' if matches!(at(i + 1), Some('<' | '>'))
                && (!glued || opens)
                && at(i + 2).is_none_or(char::is_whitespace) =>
            {
                tokens.push(if at(i + 1) == Some('<') {
                    Token::NotLt
                } else {
                    Token::NotGt
                });
                i += 2;
            }
            '!' if at(i + 1) == Some('~') => {
                return Err(QuarbError::lex(
                    "'!~' is retired: the pattern comparison is '!==' ('!== (/…/)')",
                ));
            }
            '!' => {
                tokens.push(Token::Bang);
                i += 1;
            }
            // `^\` — the metadata step, one token: the root, and
            // beyond it. `^ \name` with a space and the rounded
            // `^/..name` are the root's parent, as they were (and
            // answer nothing, the root having none).
            '^' if at(i + 1) == Some('\\') => {
                tokens.push(Token::RootOut);
                i += 2;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            // `$$` is the node-side sigil: `$$_` the driver (the
            // invoking node — the node topic, as `$_` is the value
            // topic), `$.name` / `$.N` / `$$.` the marks by name,
            // position, and latest, `$$N` the join's N-th node. The
            // marks lex as their anchors; `$$_` as the bare `$$` the
            // parser steps out with (`_::id` stays as heritage).
            // `$$__` — the invoking position; `$$_` — the position
            // (spec: The Cursor). A bare `$$` before a projection or
            // a path stays retired.
            '$' if at(i + 1) == Some('$')
                && at(i + 2) == Some('_')
                && at(i + 3) == Some('_')
                && !at(i + 4).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') =>
            {
                tokens.push(Token::Invoking);
                i += 4;
            }
            '$' if at(i + 1) == Some('$')
                && at(i + 2) == Some('_')
                && !at(i + 3).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') =>
            {
                tokens.push(Token::Position);
                i += 3;
            }
            '$' if at(i + 1) == Some('$') && matches!(at(i + 2), Some(':' | '/')) => {
                return Err(QuarbError::lex(
                    "a bare '$$' is retired: the position is '$$_' ('$$_::prop'), the invoking position '$$__'",
                ));
            }
            '$' if at(i + 1) == Some('$')
                && at(i + 2) == Some('_')
                && at(i + 3).is_some_and(|c| c.is_ascii_digit()) =>
            {
                return Err(QuarbError::lex(
                    "'$$_N' is retired: the join's N-th node is '$$N'",
                ));
            }
            // `_` — the cursor (the record of the topic and the
            // position; the pre-153 driver spelling, reused). Glued
            // after `$` or `@` it is the topic's or the context's
            // sigil body, read with them.
            '_' if !at(i + 1).is_some_and(|c| is_name_char(c) || c == '(')
                && !(glued && matches!(tokens.last(), Some(Token::Dollar | Token::At))) =>
            {
                tokens.push(Token::Cursor);
                i += 1;
            }
            // `_p` — a definition's parameter `$p`, rounded (draft 166:
            // the cursor's underscore before the name, a parameter
            // being the fragment's cursor): at a token's start, never
            // glued to a name, a path, a colon or the trait brackets
            // (`/_x`, `::_id`, `x_y` stay names; `<_h>` is the unit
            // trait, ruling 2026-11-08, its word lexed whole)
            '_' if at(i + 1).is_some_and(|c| c.is_alphabetic())
                // a unit in its suffix form as an option's value
                // (`--unit:Weight=_lb`) is a name, not a parameter (the
                // header-units round); after a comparison or a record
                // field's `=` the parameter form stands (`[::level =
                // _l]`), the readers taking `$lb` with no such
                // parameter as the unit
                && !matches!(tokens.last(), Some(Token::OptEq))
                && (i == 0
                    || !(is_name_char(chars[i - 1])
                        || matches!(
                            chars[i - 1],
                            '/' | ':' | '\\' | '>' | '<' | '-' | '\'' | '"' | '@' | '$'
                        ))) =>
            {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let text: String = chars[i + 1..j].iter().collect();
                tokens.push(Token::Dollar);
                tokens.push(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                });
                i = j;
            }
            '$' if at(i + 1) == Some('$') && at(i + 2) == Some('.') => {
                // `$$.&m` — the read of a private mark (ruling
                // 2026-11-25): the sigil is the name's private mark
                let private =
                    at(i + 3) == Some('&') && at(i + 4).is_some_and(|c| c.is_alphabetic());
                let from = if private { i + 4 } else { i + 3 };
                let mut k = from;
                // A hyphen belongs to the name unless it opens an
                // arrow glued to the anchor (`$$.e->boss`,
                // `$$.e-->ref`, `$$.e--`).
                while at(k).is_some_and(is_name_char)
                    && !(at(k) == Some('-') && matches!(at(k + 1), Some('>' | '-')))
                {
                    k += 1;
                }
                let mut spec: String = chars[from..k].iter().collect();
                if private {
                    spec.insert(0, crate::syntax::ast::PRIVATE);
                }
                // `$$.` the latest mark, `$$..` the penultimate.
                let body = match spec.as_str() {
                    "" => ".".to_string(),
                    "." => "..".to_string(),
                    _ => spec,
                };
                tokens.push(Token::MarkOpen);
                tokens.push(Token::Name {
                    text: body,
                    quoted: false,
                    glued: true,
                });
                tokens.push(Token::RParen);
                i = k;
            }
            // `${…}` outside a string: a template expansion, lexed as
            // one token holding the hole's text (design paper: the
            // quasiquote); the parser decides from the position what
            // kind of expansion it is, and refuses it outside a quarq
            '$' if at(i + 1) == Some('{') => {
                let (hole, next) = read_hole(&chars, i + 2)?;
                tokens.push(Token::Expansion(hole));
                i = next;
            }
            '$' => {
                tokens.push(Token::Dollar);
                i += 1;
            }
            // ':-' / ':--' — the tail-colon spellings of '->' and
            // '-->' (the colon marks the arrow's tail): permanent
            // typing-friendly aliases, canonicalizing on unparse.
            // The digit guard mirrors '<-': a conditional's glued
            // else-branch negative (': -3') stays a colon + number.
            ':' if at(i + 1) == Some('-')
                && at(i + 2) == Some('-')
                && !at(i + 3).is_some_and(|c| c.is_ascii_digit()) =>
            {
                tokens.push(Token::Resolve);
                i += 3;
            }
            ':' if at(i + 1) == Some('-')
                && at(i + 2) != Some('-')
                && !at(i + 2).is_some_and(|c| c.is_ascii_digit()) =>
            {
                tokens.push(Token::ArrowOut);
                i += 2;
            }
            // `v:@(…)`, `v:%(…)`, `t:#(…)`, `v:(…)`, `t:$.proj` — the
            // projection operator (draft 166): a colon glued on its
            // left to a value, on its right to a constructor or a
            // register. (`:(*.)` is the rounded accessor below;
            // `:%provenance` / `:@origin`, a name after the sigil,
            // stay the core fields.)
            ':' if i > 0
                && (is_name_char(chars[i - 1])
                    || matches!(chars[i - 1], ')' | ']' | '}' | '"' | '\''))
                && ((matches!(at(i + 1), Some('@' | '%' | '#')) && at(i + 2) == Some('('))
                    || (at(i + 1) == Some('(')
                        && !(at(i + 2) == Some('*')
                            && at(i + 3) == Some('.')
                            && at(i + 4) == Some(')')))
                    || (at(i + 1) == Some('$') && at(i + 2) == Some('.'))) =>
            {
                tokens.push(Token::ProjectColon);
                i += 1;
            }
            // `:%provenance`, `:@origin` — the shaped reads of a
            // value's or a node's provenance (spec: Record Fields,
            // draft 157): the sigil rides in the field's name.
            // The list sigil takes a field's name as well (spec: The
            // Table, "List columns", `:@marks`), and a column is not
            // always named by a word: a headerless table's are its
            // ordinals, `:@2`, and a name may begin with an
            // underscore. (Neither was read, so a list column so
            // named had no read at all: its plain read is refused,
            // naming this one.)
            ':' if (matches!(at(i + 1), Some('%' | '@'))
                && at(i + 2).is_some_and(|c| c.is_alphabetic()))
                || (at(i + 1) == Some('@')
                    && at(i + 2).is_some_and(|c| c.is_alphanumeric() || c == '_')) =>
            {
                tokens.push(Token::Field);
                let start = i + 1;
                i += 2;
                while at(i).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                    i += 1;
                }
                tokens.push(Token::Name {
                    text: chars[start..i].iter().collect(),
                    quoted: false,
                    glued: true,
                });
            }
            // `:@"my tags"`, `:@'my tags'` — the list read of a field
            // whose name is quoted: the sigil stands before the
            // quotes as it stands before a bare name, and the name
            // is handed on as the bare form hands it, the sigil in
            // the token's text. (The sign inside the quotes,
            // `:"@type"`, is a field so named, as it was.)
            ':' if at(i + 1) == Some('@') && matches!(at(i + 2), Some('"' | '\'')) => {
                let (text, next) = match chars[i + 2] {
                    '\'' => read_quoted(&chars, i + 3, '\'')?,
                    _ => {
                        let (parts, next) = read_interpolated(&chars, i + 3)?;
                        let parts = settle_words(parts, &tokens, scope, &mut dollars);
                        match parts.as_slice() {
                            [] => (String::new(), next),
                            [InterpPart::Text(text)] => (text.clone(), next),
                            _ => {
                                return Err(QuarbError::lex(
                                    "a list column is named by a plain text after its sigil, \
                                     ':@\"my tags\"': an interpolated name is no column's",
                                ));
                            }
                        }
                    }
                };
                tokens.push(Token::Field);
                tokens.push(Token::Name {
                    text: format!("@{text}"),
                    quoted: false,
                    glued: true,
                });
                i = next;
            }
            // `:*` — the rest item of a projector (ruling 2026-11-05:
            // the columns or fields the projector neither keeps nor
            // renames elsewhere): the field token and the star as its
            // name, the star standing alone.
            ':' if at(i + 1) == Some('*')
                && !at(i + 2).is_some_and(|c| is_name_char(c) || matches!(c, '"' | '\'' | '(')) =>
            {
                tokens.push(Token::Field);
                tokens.push(Token::Name {
                    text: "*".to_string(),
                    quoted: false,
                    glued: true,
                });
                i += 2;
            }
            // `.:&name` / `.:=name` — the attaching push under a
            // private name (ruling 2026-11-25): the colon of the
            // attaching push, then the name with its private mark,
            // as `.&name` reads it into a push's.
            ':' if i > 0
                && chars[i - 1] == '.'
                && matches!(at(i + 1), Some('&' | '='))
                && at(i + 2).is_some_and(|c| c.is_alphabetic()) =>
            {
                let mut k = i + 2;
                while at(k).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    k += 1;
                }
                let written: String = chars[i + 2..k].iter().collect();
                tokens.push(Token::Field);
                tokens.push(Token::Name {
                    text: format!("{}{written}", crate::syntax::ast::PRIVATE),
                    quoted: false,
                    glued: true,
                });
                i = k;
            }
            // `:name` — a record's field, or on a node the core
            // property (`/a:name`, draft 157: the ladder counts
            // from the core): a single colon glued to a name on
            // its right. Spaced on the right, a colon is the else
            // of a conditional or a definition's separator, as
            // ever (`? 2 : 0`, `: -3`).
            ':' if at(i + 1).is_some_and(|c| {
                c.is_alphabetic() || c == '_' || c.is_ascii_digit() || c == '"' || c == '\''
            }) =>
            {
                // A digit after the colon is a column of the array
                // face (`t:2`, `| :2`); the else of a conditional is
                // spaced on both sides, so `:3` is never that. A
                // quoted name is a keyword-spelled key (`:"not"`).
                tokens.push(Token::Field);
                i += 1;
            }
            // `X:(*.)` — the rounded twin of `X:@.`: the one
            // accessor with a sigil to round (`(*.)` for `@.`); the
            // others carry no `$` and are rounded already.
            ':' if i > 0
                && (is_name_char(chars[i - 1])
                    || matches!(chars[i - 1], ')' | ']' | '}' | '"' | '\'' | '\\'))
                && at(i + 1) == Some('(')
                && at(i + 2) == Some('*')
                && at(i + 3) == Some('.')
                && at(i + 4) == Some(')') =>
            {
                tokens.push(Token::Capsa("@.".to_string()));
                i += 5;
            }
            // `X:.r` — the node read (spec: Attached Regulae): a
            // colon glued on the left to a node path and on the
            // right to a register accessor (`.name`, `%.`; the
            // retired location-read accessors `.`, `.N`, `@.`,
            // `%%.` still lex, so the parser can refuse them by
            // name). Spaced on the left it stays the conditional's
            // else (`? 1 : .5`).
            ':' if i > 0
                && (is_name_char(chars[i - 1])
                    || matches!(chars[i - 1], ')' | ']' | '}' | '"' | '\'' | '\\'))
                && (at(i + 1) == Some('.')
                    || ((at(i + 1) == Some('@') || at(i + 1) == Some('%'))
                        && (at(i + 2) == Some('.')
                            || (at(i + 2) == at(i + 1) && at(i + 3) == Some('.'))))) =>
            {
                let start = i + 1;
                let mut j = start;
                while j < chars.len() && matches!(chars[j], '@' | '%') {
                    j += 1;
                }
                // The dot — then the star of a full view (`:%.*`,
                // `:%%.*`), the second dot of the penultimate
                // (`:..`) or of the retired full view, the minus of
                // a count back (`:.-2`), or a name.
                j += 1;
                if j > start + 1 && at(j) == Some('*') {
                    j += 1;
                } else if at(j) == Some('.') {
                    j += 1;
                } else if at(j) == Some('-') && at(j + 1).is_some_and(|c| c.is_ascii_digit()) {
                    j += 1;
                }
                // `X:.&name` — the read of a private attached
                // regula (ruling 2026-11-25)
                let private = j == start + 1
                    && at(j) == Some('&')
                    && at(j + 1).is_some_and(|c| c.is_alphabetic());
                if private {
                    j += 1;
                }
                let named = j;
                while j < chars.len() && is_regula_name_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::Capsa(if private {
                    let name: String = chars[named..j].iter().collect();
                    format!(".{}{name}", crate::syntax::ast::PRIVATE)
                } else {
                    chars[start..j].iter().collect()
                }));
                i = j;
            }
            // `:.name`, `:%.` with nothing glued on the left — the
            // node read of the current node (`[:.l = $$.V:.l]`,
            // `%(l = :.l)`). The dot must open a name: `:.5` after
            // a conditional's `?` is still the else of `.5`.
            ':' if (at(i + 1) == Some('.')
                && (at(i + 2).is_some_and(|c| c.is_alphabetic() || c == '_')
                    || (at(i + 2) == Some('&')
                        && at(i + 3).is_some_and(|c| c.is_alphabetic()))))
                || (at(i + 1) == Some('%') && at(i + 2) == Some('.')) =>
            {
                let start = i + 1;
                // (`:.&name`: the private one, as above)
                let private = at(i + 1) == Some('.') && at(i + 2) == Some('&');
                let named = if private {
                    i + 3
                } else if at(i + 1) == Some('%') {
                    i + 3
                } else {
                    i + 2
                };
                let mut j = named;
                while j < chars.len() && is_regula_name_char(chars[j]) {
                    j += 1;
                }
                tokens.push(Token::Capsa(if private {
                    let name: String = chars[named..j].iter().collect();
                    format!(".{}{name}", crate::syntax::ast::PRIVATE)
                } else {
                    chars[start..j].iter().collect()
                }));
                i = j;
            }
            ':' => i = lex_colons(&chars, i, glued, &mut tokens)?,
            '|' if at(i + 1) == Some('|') => {
                binary("||", glued && !opens, at(i + 2))?;
                tokens.push(Token::PipePipe);
                i += 2;
            }
            '|' => {
                tokens.push(Token::Pipe);
                i += 1;
            }
            // `*=` is the substring operator. A `*` beginning a name or
            // glob is handled by the name-char arm below; `=` cannot
            // appear unescaped in a name, so this never steals one.
            '*' if at(i + 1) == Some('=') => {
                binary("*=", glued && !opens, at(i + 2))?;
                tokens.push(Token::Contains);
                i += 2;
            }
            // `==` / `!==` — the pattern comparisons. A bare `/…/`
            // after them is a path (the dynamic-pattern operand),
            // never a regex literal: `(/…/)` is the one regex
            // spelling there.
            '=' if at(i + 1) == Some('=') => {
                binary("==", glued && !opens, at(i + 2))?;
                tokens.push(Token::MatchEq);
                i += 2;
            }
            '=' if at(i + 1) == Some('~') => {
                return Err(QuarbError::lex(
                    "'=~' is retired: the pattern comparison is '==' ('== (/…/)')",
                ));
            }
            // `=>` — the scalar pattern-search step (spec: Search
            // Operators). Not implemented yet; recognized here so it
            // yields the pointed message rather than lexing as `=` `>`.
            // `=>` — the value match: the nodes of a scope whose
            // property equals the current node's (spec: Value Match).
            '=' if at(i + 1) == Some('>') => {
                tokens.push(Token::ValueMatch);
                i += 2;
            }
            // The expression head `= expr` opens the query and is no
            // binary operator; everywhere else `=` is one.
            '=' => {
                // Glued to an option's name (`-n=`, `--locale=`, the
                // void `-=`), the `=` binds the option's value.
                if glued && option_name_before(&tokens) {
                    tokens.push(Token::OptEq);
                    i += 1;
                    continue;
                }
                if !tokens.is_empty() {
                    binary("=", glued && !opens, at(i + 1))?;
                }
                tokens.push(Token::Eq);
                i += 1;
            }
            // `.n@[span](body)` / `.n*[span](body)` — the windowed
            // push's span (ruling 2026-11-25), glued to the push's
            // sigil: the offsets of the neighbours, read by the parser
            '[' if matches!(
                tokens.as_slice(),
                [.., Token::PushAt] | [.., Token::PushAt, Token::FoldSel { .. }]
            ) =>
            {
                let Some(len) = chars[i + 1..].iter().position(|&c| c == ']') else {
                    return Err(QuarbError::lex(
                        "'[' after a push's '@' opens the windowed push's span and needs its ']'",
                    ));
                };
                let text: String = chars[i + 1..i + 1 + len].iter().collect();
                tokens.push(Token::PushSpan(text));
                i += len + 2;
            }
            '[' => {
                openers.push(Opener::Bracket);
                tokens.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                match openers.last() {
                    Some(Opener::Bracket) => {
                        openers.pop();
                    }
                    // `(?…]` would otherwise pass the parser as a
                    // well-formed predicate; the two spellings do
                    // not mix within one pair.
                    Some(Opener::RoundedPredicate) => {
                        return Err(QuarbError::lex("a '(?' predicate closes with ')', not ']'"));
                    }
                    Some(Opener::RoundedTrait) => {
                        return Err(QuarbError::lex("a '(:' trait closes with ')', not ']'"));
                    }
                    _ => {}
                }
                tokens.push(Token::RBracket);
                i += 1;
            }
            // `(?` — the rounded predicate: a permanent typing-
            // friendly alias of `[` for keyboard layouts where the
            // square brackets are costly (the Russian layout has
            // none). The digraph lexes as `[` and the `)` that
            // balances it as `]`, so the parser sees one predicate
            // syntax and unparse prints the canonical brackets —
            // the index forms included: an index is an ordinal
            // predicate, one bracket family. The digraph is never
            // two tokens today: no expression
            // begins with `?`, and the conditional's `?=` always
            // follows an operand. Regex bodies (`~(?i)…`) never
            // reach this arm — `read_balanced` takes them raw.
            // The rounded register and anchor families (ruling
            // #43): a parenthesized symbol is the value side —
            // `*__(.g; .h)` / `@|(.g)` — the fold's selector in its
            // rounded form (ruling 2026-11-04): the references in one
            // pair of parentheses glued to the aggregation pipe, as
            // `(.who)` is the rounded `$.who`. Spaced, `@| (.g)`, it is
            // the selector unglued, refused by the parser naming the
            // glued form.
            '(' if matches!(tokens.as_slice(), [.., Token::At, Token::Pipe])
                && at(i + 1) == Some('.') =>
            {
                let Some(len) = chars[i + 1..].iter().position(|&c| c == ')') else {
                    return Err(QuarbError::lex(
                        "'(' after '@|' opens the fold's selector and needs its ')'",
                    ));
                };
                let text: String = chars[i + 1..i + 1 + len].iter().collect();
                let glued = i > 0 && matches!(chars[i - 1], '|' | '_');
                tokens.push(Token::FoldSel { text, glued });
                i += len + 2;
            }
            // `.n*(.x)(body)` / `.n@(.x)(body)` — the partition push's
            // selector in its rounded form: the parenthesis after the
            // sigil whose content is a thread reference and which a
            // second parenthesis, the body's, follows
            '(' if matches!(tokens.as_slice(), [.., Token::PushAt])
                && at(i + 1) == Some('.')
                && chars[i + 1..]
                    .iter()
                    .position(|&c| c == ')')
                    .is_some_and(|len| at(i + 1 + len + 1) == Some('(')) =>
            {
                let len = chars[i + 1..]
                    .iter()
                    .position(|&c| c == ')')
                    .expect("checked above");
                let text: String = chars[i + 1..i + 1 + len].iter().collect();
                tokens.push(Token::FoldSel { text, glued: true });
                i += len + 2;
            }
            // `(_)` `(.)` `(.name)` `(*)` `(*.)` `(*-)` `(-)`
            // for `$_` `$.` `$.name` `@*` `@.` `@-` `$*N` `$-` —
            // and double parentheses the node side — `(())` the
            // root, `_` the driver `$$`, `$$.name` `((N))`
            // `$$.` `((@))` `((@name))` the mark anchors (also
            // `((*))` `((*name))`). Glued to a call head the outer
            // paren is the call's (`f((_))` passes the topic).
            '(' if at(i + 1) == Some('(')
                && at(i + 2) == Some('_')
                && at(i + 3).is_some_and(|c| c.is_ascii_digit())
                && {
                    let k = i
                        + 3
                        + chars[i + 3..]
                            .iter()
                            .take_while(|c| c.is_ascii_digit())
                            .count();
                    at(k) == Some(')') && at(k + 1) == Some(')')
                } =>
            {
                return Err(QuarbError::lex(
                    "'((_N))' is retired: the joined node is '((N))', the driver '((0))'",
                ));
            }
            // `(a && !b)` directly after a navigation operator — the
            // name algebra (spec: Name algebra): designators joined
            // by `&&`, `||` and a leading `!`. Inside it a bare
            // `/…/` is a regex designator, so
            // `/(/^[a-z]/ && !/_test$/)` is two regexes and not one
            // literal closing at its last `/)`. A nested paren stays
            // in the algebra. A single `|` between subpaths is the
            // path alternation and takes none of this. Before the
            // id anchor: `/((!a || b) && c)` opens a nested clause,
            // and an anchor never follows an operator.
            '(' if matches!(openers.last(), Some(Opener::NameAlgebra))
                || (after_axis(&tokens)
                    && !after_call_head(&tokens, glued)
                    && name_algebra_ahead(&chars, i)) =>
            {
                openers.push(Opener::NameAlgebra);
                tokens.push(Token::LParen);
                i += 1;
            }
            // `((!expr))` — the node-id anchor: the
            // node whose id the expression yields (`((!7))`,
            // `((!$.v:%origin:id))`), stood on; a list forks.
            '(' if !after_call_head(&tokens, glued)
                && at(i + 1) == Some('(')
                && at(i + 2) == Some('!') =>
            {
                tokens.push(Token::IdAnchorOpen);
                i += 3;
            }
            // `/(*)` — the degenerate name list after a navigation
            // operator is the wildcard, `*` (spec: Name algebra),
            // never the rounded register: ordinary parentheses.
            '(' if after_axis(&tokens) && at(i + 1) == Some('*') && at(i + 2) == Some(')') => {
                tokens.push(Token::LParen);
                tokens.push(Token::Name {
                    text: "*".to_string(),
                    quoted: false,
                    glued: true,
                });
                tokens.push(Token::RParen);
                i += 3;
            }
            '(' if !after_call_head(&tokens, glued)
                && let Some((unit, next)) = paren_unit(&chars, i) =>
            {
                // `(*)` was the rounded spelling of the retired
                // `@*`, and is told as it was written: the pointer
                // named `@*`, which the query never wrote where a
                // step to the children was meant, `((*) @| count)`
                // (lang's note of 2026-12-22).
                if matches!(
                    unit.as_slice(),
                    [Token::At, Token::Name { text, .. }] if text == "*"
                ) {
                    return Err(QuarbError::lex(
                        "'(*)' is retired, the rounded spelling of '@*': the context is \
                         '@_' (the topics), '@@_' (the positions; '@@_::prop' maps over \
                         them), '#.*' (the table of the value regulae) or '##.*' (of the \
                         node regulae), and a step to the children is written '/*', \
                         '(/* @| count)'",
                    )
                    .at(i));
                }
                tokens.extend(unit);
                i = next;
            }
            // `(/…/)` — the regex literal, canonical in
            // both positions. In name position it closes strictly
            // with `/)` (flags inline: `(/(?i)^foo/)`), so a pattern
            // group ending in a step named i/m/s/x is never misread;
            // in operand position the Perl modifiers follow the
            // closing slash (`(/^bob/i)`). `\/` is a literal slash.
            // Glued to a call head the paren is the call's (`f(/x/)`
            // passes a path). The bare `/…/` after `=~` / `!~` and
            // the tilde wrapper `~(…)` remain as sugar and alias.
            // `(//…` is a descendant path in a group, never an empty
            // regex — without this the closer search below could
            // run into a later line's `(/…/i)` and swallow both.
            '(' if at(i + 1) == Some('/')
                && at(i + 2) != Some('/')
                && !after_call_head(&tokens, glued)
                && let Some((body, next)) = regex_paren(&chars, i, !after_axis(&tokens)) =>
            {
                tokens.push(Token::Regex(body));
                i = next;
            }
            // `.n*(?-1..1)(body)` — the windowed push's span in the
            // rounded bracket, after the push's sigil or its selector
            '(' if at(i + 1) == Some('?')
                && matches!(
                    tokens.as_slice(),
                    [.., Token::PushAt] | [.., Token::PushAt, Token::FoldSel { .. }]
                ) =>
            {
                let Some(len) = chars[i + 2..].iter().position(|&c| c == ')') else {
                    return Err(QuarbError::lex(
                        "'(?' after a push's sigil opens the windowed push's span and needs its ')'",
                    ));
                };
                let text: String = chars[i + 2..i + 2 + len].iter().collect();
                tokens.push(Token::PushSpan(text));
                i += len + 3;
            }
            '(' if at(i + 1) == Some('?') && at(i + 2) != Some('?') => {
                openers.push(Opener::RoundedPredicate);
                tokens.push(Token::LBracket);
                i += 2;
            }
            // `(:` — the rounded trait, `<…>`'s alias on the same
            // model: the digraph lexes as `<`, the balancing `)` as
            // `>`. A trait body never begins with a colon or a dash,
            // so `(::a = 1)` stays a group opening on a projection
            // and `(:-p|…)` a group opening on the `:-` arrow. A
            // trait sits on a step name — one that follows an axis —
            // so glued to any other call head (`sort_by(:size)`,
            // `%(:name)`) the paren is the call's, opening on a
            // field of the topic record; and spaced (`= (:name)`,
            // `| (:index)`) it is a value group on the core read
            // or the topic's field, never a trait, since a trait is
            // glued to its step.
            '(' if at(i + 1) == Some(':')
                && glued
                // `#(:A)` after the projection operator holds columns
                && !(i > 0 && chars[i - 1] == '#')
                // a trait sits on a step name: glued to an opener
                // (`((:year div 2) | …)`, `[(:n > 1)]`) or a separator
                // the paren is a value group on the topic's field
                && !(i > 0 && matches!(chars[i - 1], '(' | '[' | '{' | '=' | ';' | ',' | '|'))
                && !matches!(at(i + 2), Some(':' | '-'))
                && trait_body_ahead(&chars, i + 2)
                && !(after_call_head(&tokens, glued)
                    && !after_axis(&tokens[..tokens.len() - 1])) =>
            {
                openers.push(Opener::RoundedTrait);
                tokens.push(Token::Lt {
                    spaced: false,
                    before: !glued,
                });
                i += 2;
            }
            // `(+m;n)` — the rounded quantifier, `{m;n}`'s alias:
            // the plus is the pattern algebra's own repetition
            // mark, and the semicolon is always written (`{2}` is
            // `(+2;2)`), which is what tells the form from unary
            // plus in a value group (`(+2)`) in any position.
            '(' if at(i + 1) == Some('+') && quantifier_body(&chars, i + 2, ')') => {
                let (min, max, next) = read_quantifier(&chars, i + 2, ')')?;
                tokens.push(Token::Quant {
                    min,
                    max,
                    function: None,
                });
                i = next;
            }
            // `(;cmd)` — the rounded shell literal, the backtick's
            // alias: the body runs to the balancing `)` (shell
            // quotes protect a paren, `\)` is a literal one) and
            // interpolates exactly like the backtick.
            '(' if at(i + 1) == Some(';') && !after_call_head(&tokens, glued) => {
                let (body, _) = read_shell_paren(&chars, i + 2)?;
                if body.iter().any(|c| c.is_ascii_digit())
                    && body.iter().all(|c| c.is_ascii_digit() || *c == ';')
                {
                    return Err(QuarbError::lex(
                        "the rounded quantifier is (+m;n) — (;…) was the shell literal, retired",
                    ));
                }
                // Retired with `sh(cmd)` and the backtick (ruling
                // 2026-11-02): the shell is an environment mount.
                return Err(QuarbError::lex(
                    "the rounded shell literal (;cmd) is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)",
                ));
            }
            // `sh(cmd)` — the one call whose parentheses hold no
            // Quarb syntax: the body runs raw to the balancing `)`
            // under the rounded literal's rules (shell quotes shield
            // a paren, `\)` is a literal one) and interpolates like
            // the backtick; the three are one lexeme. A body that is
            // one quoted word is the retired `sh('cmd')`: its quotes
            // would reach the shell, so it is refused with the hint.
            // `sh(cmd)` — retired (ruling 2026-11-02): the shell joins a
            // query only as an environment mount, `sh=shell:`, its
            // programs the commands `sh:tr(a-z; A-Z)`.
            // (a command only: `sh` as a step's name, `/bin/sh(/b|/c)`,
            // and as a fragment's, `&sh($x)`, is a name like any
            // other; the review of 2026-11-10, syntax B12)
            // A program named `sh` of a mounted environment,
            // `u:sh("-c"; "wc -c")` under `u=exec:/usr/bin`, is that
            // environment's command, as `u:wc("-c")` is: the rule saw
            // no prefix and refused it as the retired call (M13 of
            // lang's manual review). The retired call stays a lex
            // error under `SYNTAX`, as every retired spelling is and
            // as its two sugars are, the backtick command and the
            // rounded `(;cmd)`.
            '(' if after_call_head(&tokens, glued)
                && matches!(tokens.last(), Some(Token::Name { text, quoted: false, .. }) if text == "sh")
                && !after_axis(&tokens[..tokens.len() - 1])
                && !matches!(
                    tokens.get(tokens.len().wrapping_sub(2)),
                    // (`&sh(`, a fragment's name; `u:sh(`, whose colon
                    // is glued to the name on its right and lexes as
                    // a field's)
                    Some(Token::Amp | Token::Field | Token::Colon { spaced: false })
                ) =>
            {
                return Err(QuarbError::lex(
                    "the sh(cmd) command is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)",
                ));
            }
            '(' => {
                // (the alternatives of a group after a navigation
                // operator are steps, `/(a|b/c)`: the name lexer reads
                // no value's word there)
                let steps = names_a_step(&tokens)
                    || (matches!(openers.last(), Some(Opener::Steps))
                        && !after_call_head(&tokens, glued));
                openers.push(if steps { Opener::Steps } else { Opener::Paren });
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                // Balance the innermost paren-family opener; a
                // rounded predicate closes as `]`. A `)` with no
                // paren open (or a `[` on top) stays a plain `)`
                // for the parser to report.
                match openers.last() {
                    Some(Opener::RoundedPredicate) => {
                        openers.pop();
                        tokens.push(Token::RBracket);
                    }
                    Some(Opener::RoundedTrait) => {
                        openers.pop();
                        tokens.push(Token::Gt {
                            spaced: false,
                            before: false,
                        });
                    }
                    Some(Opener::Paren | Opener::NameAlgebra | Opener::Steps) => {
                        openers.pop();
                        tokens.push(Token::RParen);
                    }
                    _ => tokens.push(Token::RParen),
                }
                i += 1;
            }
            // The comma is separator sugar for `;` and stands
            // before whitespace: `f(a, b)` — a glued `a,b` is not a
            // separator (in a digit run it is the decimal comma).
            // `,name` — the session memory's sigil (draft 166): after a
            // pipe the session push, after `$` the session read, glued
            // to its name; `%,` the memory as a record (the name token
            // is the lone comma)
            ',' if at(i + 1).is_some_and(|c| c.is_alphabetic() || c == '_')
                || (matches!(tokens.last(), Some(Token::Percent))
                    && at(i + 1).is_none_or(|c| !c.is_alphanumeric())) =>
            {
                let mut j = i + 1;
                while j < chars.len()
                    && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '-'))
                {
                    j += 1;
                }
                let text: String = chars[i..j].iter().collect();
                tokens.push(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                });
                i = j;
            }
            // A comma right after an option's `=` is the option's value:
            // `sh:cut(--delimiter=, --fields=5)` and `sh:cut(-d=, -f=5)`
            // reach cut as `--delimiter=,` and `-d ,`. A comma glued to
            // the option's NAME is not: a short option is one character
            // and takes its value through `=`, so `sort(-d, ::k)` keeps
            // the spaced-comma separator sugar (getopt's `-d,` is the
            // utility's grammar, written quoted here: `"-d,"`).
            ',' if glued && matches!(tokens.last(), Some(Token::OptEq)) => {
                tokens.push(Token::Name {
                    text: ",".to_string(),
                    quoted: true,
                    glued: true,
                });
                i += 1;
            }
            ',' => {
                if at(i + 1).is_some_and(|c| !c.is_whitespace()) {
                    return Err(QuarbError::lex(
                        "a comma separator is followed by a space — 'f(a, b)' — \
                         or write the separator ';' ('f(a; b)')",
                    ));
                }
                tokens.push(Token::Comma);
                i += 1;
            }
            // An `@` directly after a navigation operator, before a
            // name character, is part of the step name (kaiv array
            // namespaces like `/@servers`). The register/context
            // sigils (`@.`, `@|`, `@*`) never follow a navigation
            // operator, so there is no clash.
            '@' if matches!(
                tokens.last(),
                Some(
                    Token::Slash | Token::SlashSlash | Token::Backslash | Token::BackslashBackslash
                )
            ) && at(i + 1).is_some_and(is_name_char) =>
            {
                let mut text = String::from("@");
                i += 1;
                while let Some(ch) = at(i) {
                    if ch == '-' && matches!(at(i + 1), Some('>') | Some('-')) {
                        break;
                    }
                    if is_name_char(ch) {
                        text.push(ch);
                        i += 1;
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Name {
                    text,
                    quoted: false,
                    glued,
                });
            }
            // The context family (spec: Context Accessors): `@_` the
            // topics, `@@_` the positions, each glued and not run
            // into a name.
            '@' if at(i + 1) == Some('@')
                && at(i + 2) == Some('_')
                && !at(i + 3).is_some_and(is_name_char) =>
            {
                tokens.push(Token::Positions);
                i += 3;
            }
            '@' if at(i + 1) == Some('_') && !at(i + 2).is_some_and(is_name_char) => {
                tokens.push(Token::Topics);
                i += 2;
            }
            // `@@*` was reserved for the context trace and is retired
            // with the other star spellings (ruling 2026-11-11): said
            // by name, where the two signs would else read as a pipe
            '@' if at(i + 1) == Some('@') && at(i + 2) == Some('*') => {
                return Err(QuarbError::lex(
                    "'@@*' is retired: the context's positions are '@@_' ('@@_::prop' maps \
                     over them), the context's topics '@_'",
                ));
            }
            // `@@.` — the node references view: the two signs glued
            // and the dot right after. `| @ @| f` (the row reading,
            // then the aggregation pipe) keeps its space and its two
            // separate signs.
            '@' if at(i + 1) == Some('@') && at(i + 2) == Some('.') => {
                tokens.push(Token::AtAt);
                i += 2;
            }
            '@' => {
                tokens.push(Token::At);
                i += 1;
            }
            '%' if at(i + 1) == Some('+') => {
                tokens.push(Token::PercentPlus);
                i += 2;
            }
            // the percent unit as a call's argument (`convert(%)`,
            // `unit(%)`): a lone `%` closing the argument is the unit's
            // name, not the record sigil (the percent unit, ruling
            // 2026-11-09)
            '%' if at(i + 1) == Some(')')
                && matches!(
                    tokens.last(),
                    Some(Token::LParen | Token::Semi | Token::Comma)
                ) =>
            {
                tokens.push(Token::Name {
                    text: "%".to_string(),
                    quoted: false,
                    glued: true,
                });
                i += 1;
            }
            '%' => {
                tokens.push(Token::Percent);
                i += 1;
            }
            '&' if at(i + 1) == Some('&') => {
                binary("&&", glued && !opens, at(i + 2))?;
                tokens.push(Token::AmpAmp);
                i += 2;
            }
            '&' => {
                tokens.push(Token::Amp);
                i += 1;
            }
            ';' if at(i + 1) == Some(';') && at(i + 2) == Some(';') => {
                return Err(QuarbError::lex(
                    "';;;' is retired: adapter metadata is ':::'",
                ));
            }
            // `;;-` / `;-` — the following-siblings reach and the
            // next-sibling step, rounded (`>>` / `>`).
            ';' if at(i + 1) == Some(';') && at(i + 2) == Some('-') => {
                let mark = match at(i + 3) {
                    Some(m @ ('?' | '!')) => {
                        i += 1;
                        m
                    }
                    _ => ' ',
                };
                tokens.push(Token::FollowingSiblings(mark));
                i += 3;
            }
            ';' if at(i + 1) == Some('-') => {
                tokens.push(Token::NextSibling);
                i += 2;
            }
            ';' => {
                tokens.push(Token::Semi);
                i += 1;
            }
            '~' if at(i + 1) == Some('>') => {
                return Err(QuarbError::lex("'~>' is retired: write '-->'"));
            }
            // The navop star: the wildcard of the operator slot, as
            // the glob star is of the name slot. `~~` is its deep
            // form; the reach selectors lex on their own, as after `//`.
            '~' if at(i + 1) == Some('~') => {
                tokens.push(Token::TildeTilde);
                i += 2;
            }
            '~' => {
                tokens.push(Token::Tilde);
                i += 1;
            }
            '\'' => {
                let (text, next) = read_quoted(&chars, i + 1, c)?;
                tokens.push(Token::Name {
                    text,
                    quoted: true,
                    glued,
                });
                i = next;
            }
            // Double quotes are interpolated: `${expr}` holes evaluate
            // in the current scope. A hole-free string stays a plain
            // quoted name.
            // The backtick command — retired with `sh(cmd)`.
            '`' => {
                return Err(QuarbError::lex(
                    "the backtick command is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)",
                ));
            }
            '"' => {
                let (parts, next) = read_interpolated(&chars, i + 1)?;
                let parts = settle_words(parts, &tokens, scope, &mut dollars);
                match parts.as_slice() {
                    [] => tokens.push(Token::Name {
                        text: String::new(),
                        quoted: true,
                        glued,
                    }),
                    [InterpPart::Text(text)] => tokens.push(Token::Name {
                        text: text.clone(),
                        quoted: true,
                        glued,
                    }),
                    _ => tokens.push(Token::Interp(parts)),
                }
                i = next;
            }
            // `../` / `..//` — the file-system idiom for the
            // ascending steps `\` / `\\` (the reach selectors `?` / `!`
            // follow as their own tokens, as after `\\`). A dot run
            // is otherwise a name (`..3` in a range, `...` the
            // spread), so only `..` directly before `/` is the step;
            // the name lexer breaks on the same shape.
            c if is_name_char(c) => {
                // Whether the word stands where a value may, for the
                // quantity literal whose unit opens with `1/`
                // (`5_1/h`): after white space, or glued to an
                // opening parenthesis or bracket or to a separator;
                // never as a step's name, after a navigation operator
                // or opening an alternative of its group, where
                // `/2024_1/total` is two steps as it ever was.
                let opens_alternative = match openers.last() {
                    Some(Opener::NameAlgebra) => true,
                    Some(Opener::Steps) => {
                        matches!(tokens.last(), Some(Token::LParen | Token::Pipe))
                    }
                    _ => false,
                };
                let value_word = (!glued
                    || matches!(
                        tokens.last(),
                        Some(Token::LParen | Token::LBracket | Token::Semi | Token::Comma)
                    ))
                    && !names_a_step(&tokens)
                    && !opens_alternative;
                i = lex_name(&chars, i, glued, value_word, &mut tokens)?;
                // `.n*(body)` / `.n*(.x)(body)` — the rounded aggregate
                // push's sigil, `*` for `@` (ruling 2026-11-04), read
                // into the push name by the name lexer: split it off
                let after_sigil: bool = matches!(
                    tokens.len().checked_sub(2).map(|k| &tokens[k]),
                    Some(
                        Token::Slash
                            | Token::SlashSlash
                            | Token::Backslash
                            | Token::BackslashBackslash
                            | Token::Dollar
                            | Token::At
                            | Token::AtAt
                    )
                );
                if let Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) = tokens.last_mut()
                    && text.starts_with('.')
                    && text.len() >= 2
                    && text.ends_with('*')
                    && matches!(at(i), Some('(' | '['))
                    && !after_sigil
                {
                    text.pop();
                    tokens.push(Token::PushAt);
                }
            }
            // `.n@[..0]{.g}(body)` — the selector written after the
            // span: it stands before it (the partition first, the
            // offsets counted inside it)
            '{' if matches!(tokens.as_slice(), [.., Token::PushSpan(_)]) => {
                let Some(Token::PushSpan(span)) = tokens.last() else {
                    unreachable!("matched above");
                };
                let sel: String = chars[i..]
                    .iter()
                    .take_while(|&&c| c != '}')
                    .chain(std::iter::once(&'}'))
                    .collect();
                return Err(QuarbError::lex(format!(
                    "a windowed push's selector stands before its span: write '@{sel}[{span}]', \
                     the partition first and the offsets counted inside it"
                )));
            }
            // `@|{.g}` — the fold's selector on the aggregation pipe
            // (`*__{.g}` after the rounded pipe); glued to the pipe's
            // last character, or refused by the parser.
            '{' if matches!(
                tokens.as_slice(),
                [.., Token::At, Token::Pipe] | [.., Token::PushAt]
            ) =>
            {
                let Some(len) = chars[i + 1..].iter().position(|&c| c == '}') else {
                    return Err(QuarbError::lex(
                        "'{' after '@|' opens the fold's selector and needs its '}'",
                    ));
                };
                let text: String = chars[i + 1..i + 1 + len].iter().collect();
                let glued = i > 0 && matches!(chars[i - 1], '|' | '_' | '@');
                tokens.push(Token::FoldSel { text, glued });
                i += len + 2;
            }
            // `|{:k}` — the selector of the fold over the rows, on
            // the plain pipe (spec: Table Construction, "The fold
            // over the rows"; `__{:k}` after the rounded pipe): the
            // columns it names, as written; glued to the pipe's last
            // character, or refused by the parser. A quoted name may
            // hold a closing brace. The map pipe takes no selector,
            // and a brace after it is the quantifier it was.
            '{' if matches!(tokens.as_slice(), [.., Token::Pipe])
                && !matches!(tokens.as_slice(), [.., Token::Dollar, Token::Pipe]) =>
            {
                let mut quoted = false;
                let mut len = None;
                let mut k = i + 1;
                while k < chars.len() {
                    match chars[k] {
                        '\\' if quoted => k += 1,
                        '"' => quoted = !quoted,
                        '}' if !quoted => {
                            len = Some(k - i - 1);
                            break;
                        }
                        _ => {}
                    }
                    k += 1;
                }
                let Some(len) = len else {
                    return Err(QuarbError::lex(
                        "'{' after '|' opens the selector of the fold over the rows and \
                         needs its '}': t |{:k} count",
                    ));
                };
                let text: String = chars[i + 1..i + 1 + len].iter().collect();
                let glued = i > 0 && matches!(chars[i - 1], '|' | '_');
                tokens.push(Token::FoldSel { text, glued });
                i += len + 2;
            }
            '{' => {
                // a cost function named before the bounds: `{abs:2_km;3_km}`
                // (spec: Def. Cost Function)
                let (function, body) = read_cost_function(&chars, i + 1)?;
                if let Some((unit, next)) = read_star_unit(&chars, body, '}', function.as_deref())?
                {
                    // the star-unit brace `{*_km}` / `{min:*_m}` (ruling
                    // 2026-11-08): the dimension named, no bounds
                    tokens.push(Token::Budget {
                        floor: None,
                        ceiling: None,
                        unit: Some(unit),
                        function,
                    });
                    i = next;
                } else if budget_body(&chars, body, '}') {
                    let (floor, ceiling, next) = read_budget(&chars, body, '}')?;
                    tokens.push(Token::Budget {
                        floor,
                        ceiling,
                        unit: None,
                        function,
                    });
                    i = next;
                } else {
                    let (min, max, next) = read_quantifier(&chars, body, '}')?;
                    tokens.push(Token::Quant { min, max, function });
                    i = next;
                }
            }
            // (a character the language has no reading of: it was
            // "not yet supported", the words of a feature on its way)
            other => {
                return Err(QuarbError::lex(format!(
                    "'{other}' is no character of the query language: quote it inside a string"
                )));
            }
        }
    }
    while spans.len() < tokens.len() {
        spans.push((start, i));
    }

    Ok((tokens, spans))
}

/// A name (or a number, an instant, a decimal-comma literal): the longest run of name characters, with the operators that end one (`->`, `--`, `-:`, `-;`, `../`, `*=`) and the dot and colon rules.
///
/// `value_word`: the word stands where a value may and is no step's
/// name, so a quantity literal may open its unit with `1/` (`5_1/h`).
fn lex_name(
    chars: &[char],
    mut i: usize,
    glued: bool,
    value_word: bool,
    tokens: &mut Vec<Token>,
) -> Result<usize> {
    let at = |j: usize| chars.get(j).copied();
    let mut text = String::new();
    while let Some(ch) = at(i) {
        // `.&name` — a private binder (ruling 2026-11-25): the
        // fragment sigil after a binder's dot is read into the name
        // as its private mark, for a push, a mark and a read alike
        // (`.&t`, `.&t(…)`, `$.&t`). Only where the name so far is
        // the dot alone and a letter follows the sigil: `$.&$.f`
        // stays the latest regula glued to a held quarq.
        if ch == '&' && text == "." && at(i + 1).is_some_and(|c| c.is_alphabetic()) {
            text.push(crate::syntax::ast::PRIVATE);
            i += 1;
            continue;
        }
        // `.=name` — the same binder under the sigil's rounded
        // spelling, for a push and a mark (`.=t`, `.=t(…)`). The
        // read's rounded spelling is the parenthesized `(.=t)`, so
        // the dot of a read, which follows its `$`, takes no `=`.
        if ch == '='
            && text == "."
            && at(i + 1).is_some_and(|c| c.is_alphabetic())
            && !matches!(tokens.last(), Some(Token::Dollar))
        {
            text.push(crate::syntax::ast::PRIVATE);
            i += 1;
            continue;
        }
        // `-` ends the name if it starts a `->` or `--`
        // crosslink. A name with a literal double hyphen
        // stays reachable quoted, as with `->`.
        if ch == '-' && matches!(at(i + 1), Some('>') | Some('-')) {
            break;
        }
        // Likewise the rounded `-:` (arrow) and `-;`
        // (sibling step) — but a dash before a colon run
        // stays a name character (`x-::prop`), and a
        // leading dash is the accessor case the arms
        // above already settled (`$-::prop`).
        if ch == '-'
            && !text.is_empty()
            && (at(i + 1) == Some(';') || (at(i + 1) == Some(':') && at(i + 2) != Some(':')))
        {
            break;
        }
        // `..` before `/` ends a name: the ascending
        // step `../` (`a../b` is `a\b`). A longer dot run
        // (`.../`) is the spread, kept whole.
        if ch == '.'
            && !text.is_empty()
            && !text.ends_with('.')
            && at(i + 1) == Some('.')
            && at(i + 2) == Some('/')
        {
            break;
        }
        // `*` ends the name if it starts a `*=` contains
        // operator, so a glued `::Name*='x'` reads as key
        // `Name` + Contains rather than key `Name*` + `=`.
        // A leading `*=` is caught by the top-level arm.
        if ch == '*' && at(i + 1) == Some('=') {
            break;
        }
        // A glued dot is a name character, always
        // (`/x.rs(...)` keeps its filename, `b.m` is a
        // name): the push dot stands after whitespace
        //, so no `.(` or `.name(` ever
        // splits a name.
        // A full ISO instant keeps its colons: once the
        // text reads `YYYY-MM-DDT…`, a `:` followed by a
        // digit is a time separator, not a projection —
        // so `[::at > 2026-07-25T14:16:10Z]` lexes as one
        // literal (the temporal reading does the rest).
        if ch == ':'
            && is_iso_datetime_prefix(&text)
            && at(i + 1).is_some_and(|c| c.is_ascii_digit())
        {
            text.push(ch);
            i += 1;
            continue;
        }
        // The decimal comma: in a digit run, `,` followed
        // by a digit is the decimal point (`1,5` is 1.5),
        // taking precedence over the operand separator —
        // which is therefore written with a space after
        // it. A second one is a thousands separator, and
        // those are spelled `_` (`1_000_000`).
        if ch == ',' && is_digit_run(&text) && at(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            if text.contains(['.', ',']) {
                return Err(QuarbError::lex(format!(
                    "'{text},…': a thousands separator is written '_' (1_000_000); '.' and ',' are the decimal point"
                )));
            }
            text.push(ch);
            i += 1;
            continue;
        }
        if is_name_char(ch) {
            text.push(ch);
            i += 1;
        } else {
            break;
        }
    }
    // A quantity literal (spec: Physical Quantities): a digit run,
    // `_`, and the unit as written, continuing through letters,
    // digits, `*`, `/` and `^` to the next space or bracket, so
    // `100_km/h` and `12_EUR/kg` are one token and a printed
    // quantity pastes back. `1_000` stays a number: the underscore
    // opens a unit only before a letter or a currency symbol.
    //
    // A unit that only divides opens with `1/`, `5_1/h`, the form a
    // quotient prints (`4_m/s div 2_m` is `2_1/s`), so that it reads
    // back (the user's ruling of 2026-12-21, L89: "agreed: 1(a)").
    // The name so far ends in `_1` there, its underscore between two
    // digits, and the slash that follows is the unit's own where the
    // word stands as a value. (`= 5_1/h` was refused as a division
    // written without its spaces.)
    let opens = is_quantity_head(&text)
        || (text.ends_with('_')
            && is_quantity_head(&format!("{text}x"))
            && at(i).is_some_and(crate::value::quantity::is_name_char))
        || (value_word
            && text
                .strip_suffix("_1")
                .is_some_and(|mag| is_quantity_head(&format!("{mag}_x")))
            && divides_only_at(chars, i));
    if opens {
        while let Some(ch) = at(i) {
            if crate::value::quantity::is_name_char(ch)
                || ch.is_ascii_digit()
                || matches!(ch, '*' | '/' | '^')
            {
                text.push(ch);
                i += 1;
            } else {
                break;
            }
        }
    }
    // A push dot is never glued to a name character
    //: `x.(…)` reads as the name `x.` and
    // a paren, which is never meant — refuse it with the
    // fix. (`x.m` and `x.rs(` are names, as ever.)
    if text.len() > 1 && text.ends_with('.') && !text.ends_with("..") && at(i) == Some('(') {
        return Err(QuarbError::lex(format!(
            "a push dot is never glued to a name: write `{} .(…)` (glued, the dot is part of the name)",
            &text[..text.len() - 1]
        )));
    }
    // `:props...` — a trailing spread on a name is its own token
    // (the record item's spread suffix, draft 166).
    if text.len() > 3 && text.ends_with("...") && !text.ends_with("....") {
        let stem = text[..text.len() - 3].to_string();
        tokens.push(Token::Name {
            text: stem,
            quoted: false,
            glued,
        });
        tokens.push(Token::Name {
            text: "...".to_string(),
            quoted: false,
            glued: true,
        });
        return Ok(i);
    }
    // A lone dash glued to a projection rung (`-::fare`) is the
    // descending key marker; spaced (`- ::n`) it stays the minus.
    // (`-:name` is the rounded incoming arrow, lexed above.)
    if text == "-"
        && at(i) == Some(':')
        && at(i + 1) == Some(':')
        && !matches!(tokens.last(), Some(Token::Dollar | Token::At))
    {
        tokens.push(Token::Desc);
        return Ok(i);
    }
    // A column-scoped option (the header-units round, ruling
    // 2026-11-09): `--null:Price=…`, `--unit:"Quay, m"=…` — the scope
    // glued to the option's name through a colon, a bare name or a
    // quoted title, is one name token (`null:Price`), so the `=` that
    // follows binds the option's value as ever; the readers split
    // the scope off.
    if glued
        && matches!(tokens.last(), Some(Token::DashDash))
        && text.chars().next().is_some_and(char::is_alphabetic)
        && at(i) == Some(':')
        && at(i + 1).is_some_and(|c| c == '"' || c.is_alphanumeric() || c == '_')
    {
        let mut j = i + 1;
        let mut scope = String::new();
        if at(j) == Some('"') {
            j += 1;
            while let Some(c) = at(j) {
                j += 1;
                if c == '"' {
                    break;
                }
                scope.push(c);
            }
        } else {
            while let Some(c) = at(j) {
                if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                    scope.push(c);
                    j += 1;
                } else {
                    break;
                }
            }
        }
        // only an option takes a scope: the value's `=` must follow
        if !scope.is_empty() && at(j) == Some('=') {
            text.push(':');
            text.push_str(&scope);
            i = j;
        }
    }
    tokens.push(Token::Name {
        text,
        quoted: false,
        glued,
    });
    Ok(i)
}

/// The colon ladder: `:` the definition separator, `::` / `:::` / `::::` the projections, `:::%key` / `:::@key` the shaped core keys; `::;` is refused as retired.
fn lex_colons(chars: &[char], mut i: usize, glued: bool, tokens: &mut Vec<Token>) -> Result<usize> {
    let at = |j: usize| chars.get(j).copied();
    // A single ':' is the definition separator
    // (`def &name: body;`); '::' and ':::' are the projection
    // ladder's data and adapter rungs (the core rung is the
    // glued ':name', lexed as a field above); '::::' and ';;;'
    // are retired and refuse with a pointer to ':::'.
    if at(i + 1) != Some(':') {
        let spaced = !glued && at(i + 1).is_none_or(char::is_whitespace);
        tokens.push(Token::Colon { spaced });
        i += 1;
        return Ok(i);
    }
    match at(i + 2) {
        // '::::' — retired (draft 157): the ladder counts from
        // the core, so adapter metadata is ':::'.
        Some(':') if at(i + 3) == Some(':') => {
            return Err(QuarbError::lex(
                "'::::' is retired: adapter metadata is ':::' (the ladder counts from \
                 the core: ':name' the core property, '::p' the data property, \
                 ':::k' the adapter metadata)",
            ));
        }
        // ':::' — adapter metadata. The shaped core reads moved
        // to the single colon (':%provenance', ':@origin').
        Some(':') => {
            if matches!(at(i + 3), Some('%' | '@')) && at(i + 4).is_some_and(|c| c.is_alphabetic())
            {
                return Err(QuarbError::lex(
                    "':::%provenance' is retired: the shaped reads are ':%provenance', \
                     ':@provenance', ':%origin' and ':@origin'",
                ));
            }
            tokens.push(Token::ColonColonColon);
            i += 3;
        }
        // The deprecated alias claims '::;' only when a
        // metadata key follows; otherwise the ';' is a
        // def separator after a bare '::' projection
        // (`def &f: /x::; &f`).
        Some(';')
            if at(i + 3)
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'' || c == '"') =>
        {
            return Err(QuarbError::lex(
                "'::;' is retired: adapter metadata is ':::'",
            ));
        }
        _ => {
            tokens.push(Token::ColonColon);
            i += 2;
        }
    }
    Ok(i)
}

/// The substitution command `s/pat/repl/mods` after a pipe.
fn lex_subst(chars: &[char], mut i: usize, tokens: &mut Vec<Token>) -> Result<usize> {
    let at = |j: usize| chars.get(j).copied();
    i += 2;
    let mut parts: Vec<String> = vec![String::new()];
    loop {
        match at(i) {
            Some('\\') if at(i + 1) == Some('/') => {
                parts.last_mut().expect("nonempty").push('/');
                i += 2;
            }
            Some('/') => {
                i += 1;
                // The third `/` terminates the form.
                if parts.len() == 2 {
                    break;
                }
                parts.push(String::new());
            }
            Some(ch) => {
                parts.last_mut().expect("nonempty").push(ch);
                i += 1;
            }
            None => {
                return Err(QuarbError::lex("unterminated substitution 's/pat/repl/'"));
            }
        }
    }
    // The modifiers are the letters glued to the closing slash,
    // drawn from the pattern literal's `i m s x` plus `g`; the first
    // other character ends the form, and a letter outside the set
    // is refused rather than silently dropped.
    let mut mods = String::new();
    while let Some(ch) = at(i) {
        if matches!(ch, 'g' | 'i' | 'm' | 's' | 'x') {
            mods.push(ch);
            i += 1;
        } else if ch.is_ascii_alphabetic() {
            return Err(QuarbError::lex(format!(
                "'{ch}' is not a substitution modifier: s/pattern/replacement/ \
                 takes g, i, m, s and x"
            )));
        } else {
            break;
        }
    }
    let replacement = parts.pop().expect("two parts");
    let pattern = parts.pop().expect("two parts");
    tokens.push(Token::Subst {
        pattern,
        replacement,
        mods,
    });
    Ok(i)
}

/// The regex flag group a substitution's modifiers fold into:
/// `i m s x` are the pattern literal's flags, `g` is the
/// replacement's reach and stays out of the pattern.
pub(crate) fn subst_flags(mods: &str) -> String {
    let flags: String = mods.chars().filter(|c| "imsx".contains(*c)).collect();
    if flags.is_empty() {
        String::new()
    } else {
        format!("(?{flags})")
    }
}

/// Read a `{n}` / `{m;n}` / `{m;}` / `{;n}` repetition quantifier
/// after the opening brace at `start`, up to `close` (`}` — or `)`
/// for the rounded `(+m;n)`). Returns `(min, max, index past the
/// closer)`; `max` is `None` for the open-ended `{m;}` form, and an
/// absent floor is zero — `{;n}` is `{0;n}`, the start included, as
/// regex's `{,n}` (spec draft.178). Interior spaces are tolerated
/// (`{ 1 ; 3 }`).
fn read_quantifier(
    chars: &[char],
    start: usize,
    close: char,
) -> Result<(usize, Option<usize>, usize)> {
    let malformed = || {
        QuarbError::lex(if close == ')' {
            "malformed quantifier '(+…)': write (+n), (+m;n), (+m;), or (+;n)"
        } else {
            "malformed quantifier '{…}': write {n}, {m;n}, {m;}, or {;n}"
        })
    };
    let mut i = start;
    // Optional whitespace, optional digit run, optional whitespace.
    // `None` when no digits were present; a run of digits too long
    // for a count is refused. (It read as absent, so
    // `{99999999999999999999999;3}` was `{0;3}` and
    // `{1;99999999999999999999999}` was `+`.)
    let number = |i: &mut usize| -> Result<Option<usize>> {
        while chars.get(*i).is_some_and(|c| c.is_whitespace()) {
            *i += 1;
        }
        let mut digits = String::new();
        while let Some(c) = chars.get(*i).filter(|c| c.is_ascii_digit()) {
            digits.push(*c);
            *i += 1;
        }
        while chars.get(*i).is_some_and(|c| c.is_whitespace()) {
            *i += 1;
        }
        if digits.is_empty() {
            return Ok(None);
        }
        digits.parse().map(Some).map_err(|_| {
            QuarbError::lex(format!(
                "a quantifier's bound is a count, and {digits} is past any count a walk can make"
            ))
        })
    };
    // An absent floor before `;` is zero: the ceiling-only form.
    let min = match number(&mut i)? {
        Some(m) => m,
        None if chars.get(i) == Some(&';') => 0,
        None => return Err(malformed()),
    };
    match chars.get(i) {
        Some(&c) if c == close => Ok((min, Some(min), i + 1)),
        Some(',') => Err(QuarbError::lex(
            "the comma is retired in a quantifier: write {m;n} (rounded (+m;n))",
        )),
        // `;` separates the bounds.
        Some(';') => {
            i += 1;
            let max = number(&mut i)?;
            match chars.get(i) {
                // `{m,}` (max `None`) is the open-ended form.
                Some(&c) if c == close => Ok((min, max, i + 1)),
                _ => Err(malformed()),
            }
        }
        _ => Err(malformed()),
    }
}

/// Read a double-quoted, interpolated string after the opening quote
/// at `start`: `${...}` opens a hole holding an expression (lexed and
/// parsed later, at parse time); `\$`, `\"`, `\(` and `\\` escape. Returns
/// the alternating text/hole parts and the index past the closing
/// quote.
fn read_interpolated(chars: &[char], start: usize) -> Result<(Vec<InterpPart>, usize)> {
    read_interpolated_until(chars, start, '"')
}

/// The star-unit brace's body (ruling 2026-11-08): a star, an
/// underscore and a unit's name up to `close`, `{*_km}`, `{min:*_t}`
/// — the dimension the brace measures and the unit its costs print
/// in, no bounds, every walk admitted (the star is Quarb's "any
/// number of", as in `(->road)*`). Returns the unit and the index
/// past the closer; `None` for any other body. Refused, with the
/// pointer: the bare unit of draft.219 (`{_km}` → `{*_km}`; with
/// `function`, `{min:_m}` → `{min:*_m}`), the star alone (`{*}` is the
/// step's star), a star beside a `;` (a star takes no bound, since a
/// bound's own unit names the dimension), and a star naming no unit.
fn read_star_unit(
    chars: &[char],
    start: usize,
    close: char,
    function: Option<&str>,
) -> Result<Option<(String, usize)>> {
    let mut k = start;
    let mut body = String::new();
    while let Some(&c) = chars.get(k) {
        if c == close {
            break;
        }
        body.push(c);
        k += 1;
    }
    if chars.get(k) != Some(&close) {
        return Ok(None);
    }
    let sides: Vec<&str> = body.split(';').map(str::trim).collect();
    let opens = |s: &&str| s.starts_with('*') || s.starts_with('_');
    if !sides.iter().any(opens) {
        return Ok(None);
    }
    let prefix = function.map(|r| format!("{r}:")).unwrap_or_default();
    let starred = sides.iter().find(|s| s.starts_with('*'));
    let Some(star) = starred else {
        // `{_km}` — the bare unit of draft.219, respelled
        let bare = sides
            .iter()
            .find(|s| s.starts_with('_'))
            .expect("one side opens with '_'");
        return Err(QuarbError::lex(format!(
            "a budget without bounds is written with the star, '{{{prefix}*{bare}}}': the star \
             admits every walk and names the unit of the total; '{{{prefix}{bare}}}' is no \
             longer a brace"
        )));
    };
    if sides.len() > 1 {
        return Err(QuarbError::lex(format!(
            "a star takes no bound: '{{{prefix}{star}}}' admits every walk and names the unit of \
             the total; bounds are a budget, '{{{prefix};20{}}}'",
            star.trim_start_matches('*')
        )));
    }
    if *star == "*" {
        return Err(QuarbError::lex(
            "'{*}' is no quantifier: the star is the step's, '(->x)*'; a budget without bounds \
             names its dimension, '{*_km}'",
        ));
    }
    let Some(unit) = star.strip_prefix("*_") else {
        return Err(QuarbError::lex(format!(
            "the star names a unit after its underscore, '{{{prefix}*_km}}': '{{{prefix}{star}}}' \
             writes none"
        )));
    };
    if unit.is_empty()
        || !unit
            .chars()
            .next()
            .is_some_and(crate::value::quantity::is_name_char)
        || !unit.chars().all(|c| {
            crate::value::quantity::is_name_char(c)
                || c.is_ascii_digit()
                || matches!(c, '*' | '/' | '^')
        })
    {
        return Err(QuarbError::lex(format!(
            "the star names a unit after its underscore, '{{{prefix}*_km}}': '{{{prefix}{star}}}' \
             names none"
        )));
    }
    Ok(Some((unit.to_string(), k + 1)))
}

/// Whether a brace body up to `close` is a budget: one `;` at most,
/// and a quantity literal — digits, a sign before them allowed, then
/// `_` or a space and a unit's letters — on at least one side,
/// nothing else (`;100_km`, `10_km;100_km`, `2_h;`, `-200_m;`). A
/// bare count body is not.
/// A cost function's name and colon at the start of a brace body
/// (`abs:`, `rise:`, `fall:`, `max:`, `min:`): the function and where the
/// bounds begin; no function, the body as it stands. `::` is a projection,
/// never a function.
fn read_cost_function(chars: &[char], start: usize) -> Result<(Option<String>, usize)> {
    let mut k = start;
    let mut name = String::new();
    while let Some(&c) = chars.get(k) {
        if c.is_ascii_lowercase() {
            name.push(c);
            k += 1;
        } else {
            break;
        }
    }
    if name.is_empty() || chars.get(k) != Some(&':') || chars.get(k + 1) == Some(&':') {
        return Ok((None, start));
    }
    if crate::syntax::ast::CostFunction::parse(&name).is_none() {
        return Err(QuarbError::lex(format!(
            "'{name}:' names no cost function: a brace takes abs (the total variation), rise (the \
             total ascent), fall (the total descent), max or min before its bounds, \
             '{{abs:2_km;3_km}}'; the signed sum needs no name"
        )));
    }
    Ok((Some(name), k + 1))
}

fn budget_body(chars: &[char], start: usize, close: char) -> bool {
    let mut k = start;
    let mut unit_letter = false;
    let mut semis = 0;
    // each side opens with a digit (a quantity's magnitude), or is
    // empty
    let mut side_open = true;
    while let Some(&c) = chars.get(k) {
        if c == close {
            return unit_letter && semis <= 1;
        }
        match c {
            ';' => {
                semis += 1;
                side_open = true;
            }
            ' ' | '-' | '+' if side_open => {}
            c if c.is_ascii_digit() => side_open = false,
            _ if side_open => return false,
            '.' | '_' | ' ' => {}
            c if c.is_alphabetic()
                || matches!(c, '/' | '^' | '*' | '%' | '$' | '€' | '£' | '¥') =>
            {
                unit_letter = true
            }
            _ => return false,
        }
        k += 1;
    }
    false
}

/// Read a budget quantifier's body after the opener at `start`, up
/// to `close`: `floor;ceiling`, either side absent, each the signed
/// quantity text as written (spaces trimmed, `_` kept). An exact
/// form `{Q}` — no `;` — is refused with a pointer at the ceiling.
fn read_budget(
    chars: &[char],
    start: usize,
    close: char,
) -> Result<(Option<String>, Option<String>, usize)> {
    let mut k = start;
    let mut body = String::new();
    while let Some(&c) = chars.get(k) {
        if c == close {
            break;
        }
        body.push(c);
        k += 1;
    }
    if chars.get(k) != Some(&close) {
        return Err(QuarbError::lex("a budget quantifier closes with '}'"));
    }
    let Some((floor, ceiling)) = body.split_once(';') else {
        return Err(QuarbError::lex(format!(
            "a budget quantifier bounds a sum, so it has no exact form: write a ceiling \
             '{{;{t}}}', a floor '{{{t};}}', or both",
            t = body.trim()
        )));
    };
    let side = |s: &str| {
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_string())
    };
    Ok((side(floor), side(ceiling), k + 1))
}

/// Digits around one `;` up to `close`, with at least one digit —
/// the shape of a rounded quantifier body (`m;n`, `m;`, `;n`).
fn quantifier_body(chars: &[char], start: usize, close: char) -> bool {
    let mut k = start;
    let mut digit = false;
    let mut semis = 0;
    while let Some(&c) = chars.get(k) {
        if c == close {
            return digit && semis == 1;
        }
        if c.is_ascii_digit() {
            digit = true;
        } else if c == ';' {
            semis += 1;
        } else {
            return false;
        }
        k += 1;
    }
    false
}

/// The body of a `(;…)` shell literal up to its balancing `)`:
/// bare parens nest, shell quotes protect a paren, `\)` is a
/// literal one. Returns the body and the index past the closer.
fn read_shell_paren(chars: &[char], start: usize) -> Result<(Vec<char>, usize)> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut k = start;
    while let Some(&c) = chars.get(k) {
        if let Some(q) = quote {
            out.push(c);
            if c == q {
                quote = None;
            }
            k += 1;
            continue;
        }
        match c {
            '\\' if chars.get(k + 1) == Some(&')') => {
                out.push(')');
                k += 2;
            }
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
                k += 1;
            }
            '(' => {
                depth += 1;
                out.push(c);
                k += 1;
            }
            ')' if depth == 0 => return Ok((out, k + 1)),
            ')' => {
                depth -= 1;
                out.push(c);
                k += 1;
            }
            _ => {
                out.push(c);
                k += 1;
            }
        }
    }
    Err(QuarbError::lex(
        "unterminated shell command: no balancing ')'",
    ))
}

/// What a `$` at `chars[i]` of a double-quoted string opens without
/// braces, as in the shell (the user's ruling of 2026-11-29: "yes,
/// "$.n" without braces, "$_" as well as "$THREAD" etc"): the hole's
/// text and the index past it.
///
/// - `$.name`, a regula: the name runs over letters, digits and
///   underscores, a hyphen counting only between two of them, so
///   `"$.mean-age."` is the regula `mean-age` and a full stop. The
///   hole is `.name`, the form the braces take too (`${.name}`).
/// - `$_`, the topic, where no letter, digit or underscore follows.
/// - `$word`, where the word is an accessor: `$THREAD`, `$thread`,
///   `$ord`, `$STEPS` and a quantifier's facts, `$iter`, `$steps`,
///   `$total` with their numbers.
///
/// A `$` before anything else is literal (a digit, any other word, a
/// mark), so a price and a shell's own text stand as written. The
/// printer asks here which `$` of a text it must escape, so the two
/// never part.
pub(crate) fn bare_expansion(chars: &[char], i: usize) -> Option<(String, usize)> {
    let at = |j: usize| chars.get(j).copied();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    match at(i + 1)? {
        '.' if at(i + 2).is_some_and(|c| c.is_alphabetic() || c == '_') => {
            let mut k = i + 2;
            loop {
                match at(k) {
                    Some(c) if word(c) => k += 1,
                    Some('-') if at(k + 1).is_some_and(word) => k += 1,
                    _ => break,
                }
            }
            Some((chars[i + 1..k].iter().collect(), k))
        }
        c if c.is_alphabetic() || c == '_' => {
            let mut k = i + 1;
            while at(k).is_some_and(word) {
                k += 1;
            }
            let w: String = chars[i + 1..k].iter().collect();
            // the topic keeps its dollar in the braces too (`${$_}`);
            // an accessor's word stands there alone (`${THREAD}`), and
            // the hole is what the braces hold
            if w == "_" {
                return Some(("$_".to_string(), k));
            }
            is_accessor_word(&w).then_some((w, k))
        }
        _ => None,
    }
}

/// Whether a word is an accessor's, as a string and an expansion's
/// braces take it: `THREAD`, `thread`, `ord`, `STEPS`, the two
/// counts `NTHREADS` and `nthreads`, and a quantifier's facts with
/// their numbers (`iter`, `steps`, `total`).
pub(crate) fn is_accessor_word(w: &str) -> bool {
    matches!(
        w,
        "THREAD" | "thread" | "ord" | "STEPS" | "NTHREADS" | "nthreads"
    ) || matches!(crate::syntax::ast::WalkFact::of_name(w), Ok(Some(_)))
}

fn read_interpolated_until(
    chars: &[char],
    start: usize,
    close: char,
) -> Result<(Vec<InterpPart>, usize)> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut i = start;
    while let Some(&ch) = chars.get(i) {
        match ch {
            c if c == close => {
                if !text.is_empty() {
                    parts.push(InterpPart::Text(text));
                }
                return Ok((parts, i + 1));
            }
            // Four escapes (ruling 2026-11-10): `\$`, `\"`, `\(`, `\\`.
            // Every other backslash stays as written, the one before
            // a backtick included (it escaped the retired backtick
            // command's quote).
            '\\' if matches!(chars.get(i + 1), Some('$' | '"' | '\\' | '(')) => {
                text.push(chars[i + 1]);
                i += 2;
            }
            // `(_expr)` — the rounded hole (draft 166: the cursor's
            // underscore before the expression), closed by the
            // balancing `)` (nested parens and single-quoted strings
            // honored); `\(` escapes a literal.
            '(' if chars.get(i + 1) == Some(&'_') => {
                if !text.is_empty() {
                    parts.push(InterpPart::Text(std::mem::take(&mut text)));
                }
                let mut hole = String::new();
                i += 2;
                let mut depth = 0usize;
                loop {
                    match chars.get(i) {
                        Some(')') if depth == 0 => break,
                        Some(')') => {
                            depth -= 1;
                            hole.push(')');
                            i += 1;
                        }
                        Some('(') => {
                            depth += 1;
                            hole.push('(');
                            i += 1;
                        }
                        Some('\'') => {
                            hole.push('\'');
                            i += 1;
                            loop {
                                match chars.get(i) {
                                    Some('\'') => {
                                        hole.push('\'');
                                        i += 1;
                                        break;
                                    }
                                    Some(&c) => {
                                        hole.push(c);
                                        i += 1;
                                    }
                                    None => {
                                        return Err(QuarbError::lex(
                                            "unterminated interpolation '(_…' (missing ')')",
                                        ));
                                    }
                                }
                            }
                        }
                        Some(&c) => {
                            hole.push(c);
                            i += 1;
                        }
                        None => {
                            return Err(QuarbError::lex(
                                "unterminated interpolation '(_…' (missing ')')",
                            ));
                        }
                    }
                }
                parts.push(InterpPart::Hole(hole));
                i += 1;
            }
            '$' if chars.get(i + 1) == Some(&'{') => {
                if !text.is_empty() {
                    parts.push(InterpPart::Text(std::mem::take(&mut text)));
                }
                let (hole, next) = read_hole(chars, i + 2)?;
                i = next;
                parts.push(InterpPart::Hole(hole));
            }
            // a mark is literal, both its signs (`$$.m` holds no
            // regula `m`)
            '$' if chars.get(i + 1) == Some(&'$') => {
                text.push_str("$$");
                i += 2;
            }
            // `$.name`, `$_`, `$THREAD` — the expansions without
            // braces
            '$' if bare_expansion(chars, i).is_some() => {
                let (hole, next) = bare_expansion(chars, i).expect("asked above");
                if !text.is_empty() {
                    parts.push(InterpPart::Text(std::mem::take(&mut text)));
                }
                parts.push(InterpPart::Hole(hole));
                i = next;
            }
            // `$word`, any other word: a parameter's splice if one
            // of that name is in scope (the caller asks the tokens so
            // far, the parser the scope), the text it is otherwise.
            // The word runs as a regula's name does, a hyphen
            // counting between two of its characters.
            '$' if chars
                .get(i + 1)
                .is_some_and(|c| c.is_alphabetic() || *c == '_') =>
            {
                let word = |c: &char| c.is_alphanumeric() || *c == '_';
                let mut k = i + 1;
                loop {
                    match chars.get(k) {
                        Some(c) if word(c) => k += 1,
                        Some('-') if chars.get(k + 1).is_some_and(word) => k += 1,
                        _ => break,
                    }
                }
                if !text.is_empty() {
                    parts.push(InterpPart::Text(std::mem::take(&mut text)));
                }
                parts.push(InterpPart::Word(chars[i + 1..k].iter().collect()));
                i = k;
            }
            _ => {
                text.push(ch);
                i += 1;
            }
        }
    }
    Err(QuarbError::lex("unterminated quoted name (\"…)"))
}

/// The names written with a dollar among the tokens of one text,
/// gathered as they come. The tokens of a text only grow, and a name
/// after a dollar is never changed once pushed, so each token is read
/// once. (Every string that holds a `$word` no header wrote, `$HOME`
/// in a shell line, asked every token lexed so far again: 32,000 such
/// strings in one definition took 5.4 s where the same without the
/// dollar took 0.05 s. The review of 2026-12-17, syntax B7.)
#[derive(Default)]
struct DollarNames {
    /// How many of the tokens have been read.
    upto: usize,
    names: std::collections::HashSet<String>,
}

impl DollarNames {
    fn gather(&mut self, tokens: &[Token]) {
        // (from the last token read, whose pair with the next was not
        // there to see)
        for pair in tokens[self.upto.saturating_sub(1)..].windows(2) {
            if let [
                Token::Dollar,
                Token::Name {
                    text,
                    quoted: false,
                    ..
                },
            ] = pair
            {
                self.names.insert(text.clone());
            }
        }
        self.upto = tokens.len();
    }
}

/// A string's parts with each `$word` settled as far as the lexer
/// can: a word no header so far wrote with a dollar, nor the scope
/// the caller lexes in holds, is the text it was written as, and
/// the texts beside it are one text again. So a string without a
/// parameter's name is the token it always was.
fn settle_words(
    parts: Vec<InterpPart>,
    tokens: &[Token],
    scope: &[String],
    dollars: &mut DollarNames,
) -> Vec<InterpPart> {
    if !parts.iter().any(|p| matches!(p, InterpPart::Word(_))) {
        return parts;
    }
    dollars.gather(tokens);
    let written = |name: &str| scope.iter().any(|p| p == name) || dollars.names.contains(name);
    let mut out: Vec<InterpPart> = Vec::new();
    for part in parts {
        let part = match part {
            InterpPart::Word(w) if parameter_head(&w, written).is_none() => {
                InterpPart::Text(format!("${w}"))
            }
            other => other,
        };
        match (out.last_mut(), part) {
            (Some(InterpPart::Text(before)), InterpPart::Text(t)) => before.push_str(&t),
            (_, part) => out.push(part),
        }
    }
    out
}

/// Read a `${…}` hole's text after the opening brace at `start`:
/// scan to the matching `}`, honoring nested braces (a `{n}`
/// quantifier inside the hole) and single-quoted strings (where
/// `{`, `}`, and `'` are literal), so a legal value expression is
/// not truncated at the first inner brace or quoted `}`. Answers
/// the text and the index past the closing brace.
fn read_hole(chars: &[char], start: usize) -> Result<(String, usize)> {
    let mut hole = String::new();
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match chars.get(i) {
            Some('}') if depth == 0 => break,
            Some('}') => {
                depth -= 1;
                hole.push('}');
                i += 1;
            }
            Some('{') => {
                depth += 1;
                hole.push('{');
                i += 1;
            }
            Some('\'') => {
                hole.push('\'');
                i += 1;
                loop {
                    match chars.get(i) {
                        Some('\'') => {
                            hole.push('\'');
                            i += 1;
                            break;
                        }
                        Some(&c) => {
                            hole.push(c);
                            i += 1;
                        }
                        None => {
                            return Err(QuarbError::lex(
                                "unterminated interpolation '${…' (missing '}')",
                            ));
                        }
                    }
                }
            }
            Some(&c) => {
                hole.push(c);
                i += 1;
            }
            None => {
                return Err(QuarbError::lex(
                    "unterminated interpolation '${…' (missing '}')",
                ));
            }
        }
    }
    i += 1;
    if hole.trim().is_empty() {
        return Err(QuarbError::lex("empty interpolation '${}'"));
    }
    Ok((hole, i))
}

/// Read a quoted name after the opening quote at `start`, up to the
/// matching `quote`. Returns the text and the index past the quote.
fn read_quoted(chars: &[char], start: usize, quote: char) -> Result<(String, usize)> {
    let mut text = String::new();
    let mut i = start;
    while let Some(&ch) = chars.get(i) {
        i += 1;
        if ch == quote {
            return Ok((text, i));
        }
        text.push(ch);
    }
    Err(QuarbError::lex(format!(
        "unterminated quoted name ({quote}…)"
    )))
}

#[cfg(test)]
mod comment_tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        lex(src).unwrap().iter().map(|t| format!("{t:?}")).collect()
    }

    #[test]
    fn a_comment_is_whitespace_wherever_it_stands() {
        assert_eq!(texts("= 1 (!! one ) + 2"), texts("= 1 + 2"));
        assert_eq!(texts("(!! leading )= 1 + 2"), texts("= 1 + 2"));
        assert_eq!(texts("= 1 + 2(!! trailing )"), texts("= 1 + 2"));
        assert_eq!(texts("/a(!! between )/b"), texts("/a /b"));
    }

    #[test]
    fn comments_nest_and_hold_code() {
        assert_eq!(
            texts("= 1 (!! (!! inner ) and (a; (b)) ) + 2"),
            texts("= 1 + 2")
        );
        assert_eq!(texts("= 1 (!! | map(> 0 ? 1 : 2) ) + 2"), texts("= 1 + 2"));
    }

    #[test]
    fn an_unbalanced_comment_is_refused_at_its_opener() {
        let e = lex("= 1 (!! open (x ) + 2").unwrap_err().to_string();
        assert!(e.contains("unterminated comment"), "{e}");
        assert!(e.contains("(at character 5)"), "{e}");
        let e = lex("= 1 + (!!").unwrap_err().to_string();
        assert!(e.contains("(at character 7)"), "{e}");
    }

    #[test]
    fn a_double_negation_is_written_with_two_groups() {
        // glued to a push's, a command's or a fragment's name it is
        // refused (the user's ruling of 2026-11-28): the reader
        // wrote a double negation as the argument
        for (query, name) in [
            ("= 5 | .x(!!0) | $.x", ".x"),
            ("= 5 | .\"x\"(!!0)", ".\"x\""),
            ("= 5 | .1(!!0)", ".1"),
            ("= 5 | .n@(!!0)", "@"),
            ("/a | .x@{.g}(!!sum)", "@{.g}"),
            ("= 5.7 | round(!!0)", "round"),
            ("= upper(trim(!!::x))", "trim"),
            ("/a | count(!! the rows )", "count"),
            ("/a | u:tr(!!a; b)", "u:tr"),
            ("/a | text:span(!!->start; ->end)", "text:span"),
            ("/a | &f(!!1)", "&f"),
            ("/a[::n = round(!!::m)]", "round"),
        ] {
            let e = lex(query).unwrap_err().to_string();
            assert!(
                e.contains(&format!(
                    "'(!!' opens a comment, so the parentheses after '{name}' hold no argument"
                )),
                "{query}: {e}"
            );
        }
        // with a space it is a comment, as anywhere else
        assert_eq!(texts("= 5 | .x (!! none ) | $.x"), texts("= 5 | .x | $.x"));
        assert_eq!(texts("/a | count (!! the rows )"), texts("/a | count"));
        // and what takes no argument list keeps its glued comment: a
        // step's name, a property's, a field's, a trait's, a
        // label's, a recall's, a number, a text, a bare word that is
        // no command, a step named as a command is
        for (glued, plain) in [
            ("/row(!! every row )[::a = 1]", "/row[::a = 1]"),
            ("/a(!! one )/b", "/a/b"),
            ("/count(!! a step )", "/count"),
            ("/a::price(!! in EUR )", "/a::price"),
            ("= $_:name(!! its field )", "= $_:name"),
            ("/a<verse(!! a trait )>", "/a<verse >"),
            ("/a->label(!! an edge )", "/a->label"),
            ("/a | $.x(!! a recall )", "/a | $.x"),
            ("= 2(!! two ) + 1", "= 2 + 1"),
            ("= \"x\"(!! a text )", "= \"x\""),
            ("/a[::lang = en(!! english )]", "/a[::lang = en]"),
        ] {
            assert_eq!(texts(glued), texts(plain), "{glued}");
        }
        // `(!!x)` opens a comment now; `(!(!x))` negates twice
        assert_eq!(texts("= (!!x)"), texts("="));
        assert!(lex("= (!(!x))").is_ok());
    }
}

#[cfg(test)]
mod quant_tests {
    use super::*;

    #[test]
    fn quantifier_forms() {
        let quant = |src: &str| match lex(src).unwrap().as_slice() {
            [Token::Quant { min, max, .. }] => (*min, *max),
            other => panic!("expected a single Quant, got {other:?}"),
        };
        assert_eq!(quant("{2}"), (2, Some(2)));
        assert_eq!(quant("{1;3}"), (1, Some(3)));
        // the ceiling-only form: an absent floor is zero
        assert_eq!(quant("{;3}"), (0, Some(3)));
        // a budget: the bounds as written (spec: The budget quantifier)
        assert!(matches!(
            lex("{;100_km}").unwrap().as_slice(),
            [Token::Budget { floor: None, ceiling: Some(c), .. }] if c == "100_km"
        ));
        assert!(matches!(
            lex("{2_h;}").unwrap().as_slice(),
            [Token::Budget { floor: Some(f), ceiling: None, .. }] if f == "2_h"
        ));
        assert!(
            lex("{5_km}")
                .unwrap_err()
                .to_string()
                .contains("no exact form")
        );
        // a bound is a signed quantity (ruling 2026-11-07)
        assert!(matches!(
            lex("{min:-200_m;}").unwrap().as_slice(),
            [Token::Budget { floor: Some(f), ceiling: None, unit: None, function: Some(r) }]
                if f == "-200_m" && r == "min"
        ));
        assert!(matches!(
            lex("{max:;-100_m}").unwrap().as_slice(),
            [Token::Budget { floor: None, ceiling: Some(c), unit: None, .. }] if c == "-100_m"
        ));
        // the star-unit brace: the dimension and the printing unit,
        // no bounds; a star beside a bound, the bare unit of
        // draft.219 and the star alone are refused with pointers
        assert!(matches!(
            lex("{*_km}").unwrap().as_slice(),
            [Token::Budget { floor: None, ceiling: None, unit: Some(u), function: None }] if u == "km"
        ));
        assert!(matches!(
            lex("{min:*_t}").unwrap().as_slice(),
            [Token::Budget { floor: None, ceiling: None, unit: Some(u), function: Some(r) }]
                if u == "t" && r == "min"
        ));
        assert!(matches!(
            lex("{ *_m/s }").unwrap().as_slice(),
            [Token::Budget { unit: Some(u), .. }] if u == "m/s"
        ));
        for src in ["{*_m;20_km}", "{*_m;}", "{;*_m}"] {
            let e = lex(src).unwrap_err().to_string();
            assert!(e.contains("a star takes no bound"), "{src}: {e}");
        }
        assert!(lex("{*_}").unwrap_err().to_string().contains("names none"));
        assert!(lex("{*km}").unwrap_err().to_string().contains("'{*_km}'"));
        assert!(lex("{*}").unwrap_err().to_string().contains("'(->x)*'"));
        let e = lex("{_km}").unwrap_err().to_string();
        assert!(e.contains("written with the star, '{*_km}'"), "{e}");
        let e = lex("{min:_m}").unwrap_err().to_string();
        assert!(e.contains("'{min:*_m}'"), "{e}");
        assert!(lex("{1,3}").unwrap_err().to_string().contains("retired"));
        assert_eq!(quant("{2;}"), (2, None));
        assert_eq!(quant("{ 1 ; 3 }"), (1, Some(3)));
        assert_eq!(quant("{0;4}"), (0, Some(4)));
    }

    #[test]
    fn quantifier_in_context() {
        let toks = lex("/{2}").unwrap();
        assert_eq!(
            toks,
            vec![
                Token::Slash,
                Token::Quant {
                    min: 2,
                    max: Some(2),
                    function: None
                }
            ]
        );
        // `+` and `*` after `)` stay name characters — the parser
        // reads them as quantifier suffixes by position, not the
        // lexer.
        let toks = lex("(/a)+?").unwrap();
        assert!(matches!(
            toks.as_slice(),
            [
                Token::LParen,
                Token::Slash,
                Token::Name { .. },
                Token::RParen,
                Token::Name { text, glued: true, .. },
                Token::Question { .. },
            ] if text == "+"
        ));
    }

    #[test]
    fn malformed_quantifiers() {
        for src in ["{}", "{a}", "{1,2", "{1;2", "{1:2}", "{;a}"] {
            assert!(lex(src).is_err(), "{src} should !lex");
        }
        // A stray closing brace stays unsupported.
        assert!(lex("}").is_err());
    }
}

#[cfg(test)]
mod subst_tests {
    use super::*;

    #[test]
    fn subst_lexes_in_pipeline_position() {
        let toks = lex("| s/foo/bar/g").unwrap();
        assert!(
            matches!(
                &toks[1],
                Token::Subst { pattern, replacement, mods }
                    if pattern == "foo" && replacement == "bar" && mods == "g"
            ),
            "got {toks:?}"
        );
        // escaped slash
        let toks = lex(r"| s/a\/b/x/").unwrap();
        assert!(matches!(&toks[1], Token::Subst { pattern, .. } if pattern == "a/b"));
        // not in path position
        let toks = lex("/s/x").unwrap();
        assert!(toks.iter().all(|t| !matches!(t, Token::Subst { .. })));
    }

    /// At the head of a field, after its name and `=`, as at the head
    /// of an item.
    #[test]
    fn subst_lexes_at_a_fields_head() {
        for query in [
            "| %(b = s/a/A/)",
            "| %(u = upper; b = s/a/A/g)",
            "| @(s/a/A/)",
        ] {
            let toks = lex(query).unwrap();
            assert!(
                toks.iter()
                    .any(|t| matches!(t, Token::Subst { pattern, .. } if pattern == "a")),
                "{query}: {toks:?}"
            );
        }
        // a comparison's `=` opens none, nor does the head's
        for query in ["/*[::name = s/a/A/]", "= s/a/A/"] {
            if let Ok(toks) = lex(query) {
                assert!(
                    toks.iter().all(|t| !matches!(t, Token::Subst { .. })),
                    "{query}: {toks:?}"
                );
            }
        }
    }

    #[test]
    fn subst_modifiers_come_from_gimsx() {
        let toks = lex("| s/a.b/x/gimsx").unwrap();
        assert!(matches!(&toks[1], Token::Subst { mods, .. } if mods == "gimsx"));
        // The first non-letter ends the form.
        let toks = lex("| s/a/b/g | upper").unwrap();
        assert!(matches!(&toks[1], Token::Subst { mods, .. } if mods == "g"));
        // A letter outside the set is refused, naming the set.
        let err = lex("| s/o/0/gz").unwrap_err().to_string();
        assert!(err.contains("'z' is not a substitution modifier"), "{err}");
        assert!(err.contains("g, i, m, s and x"), "{err}");
        assert_eq!(subst_flags("g"), "");
        assert_eq!(subst_flags("gxi"), "(?xi)");
    }
}

#[cfg(test)]
mod glued_operator_tests {
    use super::*;

    #[test]
    fn lt_before_negative_number_is_not_crosslink() {
        // Glued `<-3` is `< -3` (a less-than against a negative
        // literal), matching the spaced form, not the incoming
        // crosslink `<-`.
        let toks = lex("[::a<-3]").unwrap();
        assert!(
            matches!(
                toks.as_slice(),
                [
                    Token::LBracket,
                    Token::ColonColon,
                    Token::Name { text: a, .. },
                    Token::Lt { .. },
                    Token::Name { text: n, .. },
                    Token::RBracket,
                ] if a == "a" && n == "-3"
            ),
            "got {toks:?}"
        );
        // A non-digit target still lexes as the crosslink.
        assert!(
            lex("a<-b")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::ArrowIn { rounded: false }))
        );
    }

    #[test]
    fn glued_contains_after_projection_key() {
        // `::Name *= 'x'` is key `Name` + Contains; the glued
        // spelling is refused with the pointer, never read as key
        // `Name*` + Eq.
        let toks = lex("[::Name *= 'Countess']").unwrap();
        assert!(
            matches!(
                toks.as_slice(),
                [
                    Token::LBracket,
                    Token::ColonColon,
                    Token::Name { text: k, .. },
                    Token::Contains,
                    Token::Name { text: v, .. },
                    Token::RBracket,
                ] if k == "Name" && v == "Countess"
            ),
            "got {toks:?}"
        );
        let e = lex("[::Name*='Countess']").unwrap_err().to_string();
        assert!(e.contains("write ' *= '"), "{e}");
        // A `*` mid-name that is not part of `*=` stays a name char.
        let toks = lex("a*b").unwrap();
        assert!(matches!(toks.as_slice(), [Token::Name { text, .. }] if text == "a*b"));
    }

    #[test]
    fn operators_take_a_space_on_both_sides() {
        // The spacing rule (spec: Lexical Disambiguation): every
        // binary operator of the value grammar is spaced on both
        // sides; glued or spaced on one side only, it is refused
        // with the spaced spelling — never read as a name.
        for (q, op) in [
            ("[::v=2]", "="),
            ("[::v =2]", "="),
            ("[::v= 2]", "="),
            ("[::n!=1]", "!="),
            ("[::n<=1]", "<="),
            ("[::n>=1]", ">="),
            ("[::n<<=1]", "<<="),
            ("[::n>>=1]", ">>="),
            ("[::n==\"x\"]", "=="),
            ("[::n!==\"x\"]", "!=="),
            ("[::v = 2&&::n = 1]", "&&"),
            ("[::v = 2 ||::n = 1]", "||"),
            ("%(k=::n)", "="),
            ("(::n ?=1 ? 2 : 3)", "?="),
        ] {
            let e = lex(q).unwrap_err().to_string();
            assert!(e.contains(&format!("write ' {op} '")), "{q}: {e}");
        }
        // The expression head is no binary operator.
        assert!(lex("= 1 + 2").is_ok());
        // Glued, the characters are names, steps and literals.
        assert!(lex("/chapter-02.md").is_ok());
        assert!(lex("//h2>p").is_ok());
        assert!(lex("[::d = 2024-02-15]").is_ok());
        assert!(lex("[::n = -1]").is_ok());
    }

    #[test]
    fn rounded_predicate_lexes_as_brackets() {
        // `(?…)` is `[…]`: the digraph opens, the balancing `)`
        // closes as `]`, and inner parens stay parens.
        let toks = lex("/x(?(::a > 1 || ::b) && ::c)").unwrap();
        assert_eq!(
            toks.iter()
                .filter(|t| matches!(
                    t,
                    Token::LBracket | Token::RBracket | Token::LParen | Token::RParen
                ))
                .collect::<Vec<_>>(),
            vec![
                &Token::LBracket,
                &Token::LParen,
                &Token::RParen,
                &Token::RBracket
            ],
            "got {toks:?}"
        );
        // Nested the other way round: a square predicate inside a
        // paren group inside a rounded predicate.
        let toks = lex("(?(/a[1]))").unwrap();
        assert_eq!(
            toks,
            vec![
                Token::LBracket,
                Token::LParen,
                Token::Slash,
                Token::Name {
                    text: "a".into(),
                    quoted: false,
                    glued: true,
                },
                Token::LBracket,
                Token::Name {
                    text: "1".into(),
                    quoted: false,
                    glued: true,
                },
                Token::RBracket,
                Token::RParen,
                Token::RBracket,
            ]
        );
        // The spellings do not mix within one pair.
        assert!(lex("/x(?::a = 1]").is_err());
        // An index is an ordinal predicate: the alias covers it.
        assert_eq!(lex("(?1)").unwrap().len(), 3);
        // A regex body is raw: `(?i)` is an inline flag, not a
        // predicate.
        assert!(matches!(
            lex("(/?i/)bob").unwrap().first(),
            Some(Token::Regex(r)) if r == "?i"
        ));
        // A spaced `( ?` is still two tokens.
        assert!(lex("( ?").unwrap().contains(&Token::LParen));
    }

    #[test]
    fn the_shell_spellings_are_retired_with_the_pointer() {
        // The shell joins a query only as an environment mount
        // (ruling 2026-11-02): the three literal spellings refuse,
        // each naming the mount and the command form.
        for q in [
            "sh(tr a-z A-Z)",
            "sh('tr a-z A-Z')",
            "`tr a-z A-Z`",
            "(;tr a-z A-Z)",
        ] {
            let e = lex(q).unwrap_err().to_string();
            assert!(e.contains("is retired"), "{q}: {e}");
            assert!(
                e.contains("sh=shell:") && e.contains("sh:tr(a-z; A-Z)"),
                "{q}: {e}"
            );
        }
        // a spaced `sh (` is not the call
        assert!(matches!(
            lex("sh (x)").unwrap().first(),
            Some(Token::Name { .. })
        ));
        // the environment command keeps its colon spelling
        assert!(lex("sh:tr(a-z; A-Z)").is_ok());
        // and a program named `sh` of a mounted environment is its
        // command: the prefix before it makes it no retired call
        assert!(lex(r#"= "hello" | u:sh("-c"; "wc -c")"#).is_ok());
        assert!(lex(r#"= "hello" | sh:sh("-c"; "wc -c")"#).is_ok());
        // the retired call is a refusal, under its own code
        assert_eq!(lex("= 1 | sh(echo hi)").unwrap_err().code(), "SYNTAX");
        // a comma glued to an option's `=` is its value
        for q in ["sh:cut(--delimiter=, --fields=5)", "sh:cut(-d=, -f=5)"] {
            let toks = lex(q).unwrap();
            assert!(
                toks.iter()
                    .any(|t| matches!(t, Token::Name { text, quoted: true, .. } if text == ",")),
                "{q}: {toks:?}"
            );
            assert!(!toks.contains(&Token::Comma), "{q}: {toks:?}");
        }
        // the spaced comma after a value stays the separator sugar,
        // after an option's name too: a short option takes its value
        // through `=`, never glued
        assert!(lex("f(a, b)").unwrap().contains(&Token::Comma));
        assert!(lex("f(-1, 2)").unwrap().contains(&Token::Comma));
        assert!(lex("sh:cut(-d, -f5)").unwrap().contains(&Token::Comma));
        assert!(lex("sort(-d, ::k)").unwrap().contains(&Token::Comma));
    }

    #[test]
    fn projection_operator_lexes() {
        for q in [
            "$_:$.p",
            "$.t:$.p",
            "$_:#(:A)",
            "$_:@(:A; 1)",
            "t:%(:A)",
            "//x:$.cols",
            "$_[..2]:#(:A)",
        ] {
            let toks = lex(q).unwrap();
            eprintln!("{q}: {toks:?}");
            assert!(
                toks.iter().any(|t| matches!(t, Token::ProjectColon)),
                "{q} lexes no ProjectColon: {toks:?}"
            );
        }
    }

    #[test]
    fn rounded_family_lexes() {
        let name = |t: &str| Token::Name {
            text: t.into(),
            quoted: false,
            glued: true,
        };
        // reverse arrows: `-:` / `--:` are `<-` / `<--`
        assert!(
            lex("/a-:b")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::ArrowIn { rounded: true }))
        );
        assert!(lex("/a--:b").unwrap().contains(&Token::ReverseResolve));
        // the edge accessors keep their dash
        assert_eq!(
            lex("$-::w").unwrap(),
            vec![Token::Dollar, name("-"), Token::ColonColon, name("w")]
        );
        assert_eq!(lex("@-;").unwrap(), vec![Token::At, name("-"), Token::Semi]);
        // a name ending in a dash before a colon run is a projection
        assert_eq!(
            lex("/x-::p").unwrap(),
            vec![Token::Slash, name("x-"), Token::ColonColon, name("p")]
        );
        // sibling steps and reaches
        assert!(lex("/a;-b").unwrap().contains(&Token::NextSibling));
        assert!(lex("/a-;b").unwrap().contains(&Token::PrevSibling));
        assert!(
            lex("/a;;-?b")
                .unwrap()
                .contains(&Token::FollowingSiblings('?'))
        );
        assert!(
            lex("/a-;;!b")
                .unwrap()
                .contains(&Token::PrecedingSiblings('!'))
        );
        // ascent
        assert_eq!(
            lex("/../x").unwrap(),
            vec![Token::Backslash, Token::Slash, name("x")]
        );
        assert_eq!(lex("/..").unwrap(), vec![Token::Backslash]);
        assert_eq!(lex("/...").unwrap(), vec![Token::BackslashBackslash]);
        assert_eq!(
            lex("/..->lbl").unwrap(),
            vec![Token::Backslash, Token::ArrowOut, name("lbl")]
        );
        assert_eq!(lex("/..x").unwrap(), vec![Token::Slash, name("..x")]);
        assert_eq!(
            lex("/a/b/...?c").unwrap(),
            vec![
                Token::Slash,
                name("a"),
                Token::Slash,
                name("b"),
                Token::BackslashBackslash,
                Token::Question { spaced: false },
                name("c")
            ]
        );
        // dot runs that are not the step
        assert_eq!(
            lex("| ...").unwrap(),
            vec![
                Token::Pipe,
                Token::Name {
                    text: "...".into(),
                    quoted: false,
                    glued: false
                }
            ]
        );
        assert_eq!(
            lex("[2..3]").unwrap(),
            vec![Token::LBracket, name("2..3"), Token::RBracket]
        );
        // traits: `(:` opens as `<`, the balancing `)` closes as `>`
        assert_eq!(
            lex("/x(:admin && !banned)").unwrap(),
            vec![
                Token::Slash,
                name("x"),
                Token::Lt {
                    spaced: false,
                    before: false
                },
                name("admin"),
                Token::AmpAmp,
                Token::Bang,
                name("banned"),
                Token::Gt {
                    spaced: false,
                    before: false
                }
            ]
        );
        assert!(matches!(
            lex("(::a = 1)").unwrap().as_slice(),
            [Token::LParen, Token::ColonColon, ..]
        ));
        assert!(matches!(
            lex("(:-p)").unwrap().as_slice(),
            [Token::LParen, Token::ArrowOut, ..]
        ));
        // a trait is glued to its step; at the start of a query the
        // paren opens a value group, so the unbalanced trait is
        // tested on a step
        assert!(lex("//x(:a>").is_err());
        assert!(lex("//x(:a]").is_err());
        // a pipe or an operator after the name: a value group on
        // the topic's field, not a trait
        assert!(matches!(
            lex("(:t | ngrams(3))").unwrap().as_slice(),
            [
                Token::LParen,
                Token::Field,
                Token::Name { .. },
                Token::Pipe,
                ..
            ]
        ));
        assert!(matches!(
            lex("(:n * 2)").unwrap().as_slice(),
            [Token::LParen, Token::Field, Token::Name { .. }, ..]
        ));
        assert!(matches!(
            lex("(:n - :back)").unwrap().as_slice(),
            [Token::LParen, Token::Field, Token::Name { .. }, ..]
        ));
        // glued to a step, a dashed or worded body is the trait
        assert!(matches!(
            lex("//x(:stage-direction)").unwrap().as_slice(),
            [
                _,
                Token::Name { .. },
                Token::Lt { spaced: false, .. },
                Token::Name { .. },
                ..
            ]
        ));
        assert!(matches!(
            lex("//x(:word and not punct)").unwrap().as_slice(),
            [
                _,
                Token::Name { .. },
                Token::Lt { spaced: false, .. },
                Token::Name { .. },
                ..
            ]
        ));
        // root anchor: `(())` is `^`; a glued `()` stays a call's parens
        assert_eq!(
            lex("(())/x").unwrap(),
            vec![Token::Caret, Token::Slash, name("x")]
        );
        assert_eq!(lex("| (())").unwrap(), vec![Token::Pipe, Token::Caret]);
        assert_eq!(
            lex("now()").unwrap(),
            vec![
                Token::Name {
                    text: "now".into(),
                    quoted: false,
                    glued: false
                },
                Token::LParen,
                Token::RParen
            ]
        );
        assert_eq!(
            lex("%()").unwrap(),
            vec![Token::Percent, Token::LParen, Token::RParen]
        );
        // quantifier
        assert_eq!(
            lex("(+2;3)").unwrap(),
            vec![Token::Quant {
                min: 2,
                max: Some(3),
                function: None
            }]
        );
        assert_eq!(
            lex("(+2;2)").unwrap(),
            vec![Token::Quant {
                min: 2,
                max: Some(2),
                function: None
            }]
        );
        assert_eq!(
            lex("(+2;)").unwrap(),
            vec![Token::Quant {
                min: 2,
                max: None,
                function: None
            }]
        );
        assert!(lex("(+2;3}").is_err());
        // the old `(;…)` quantifier is the shell literal now
        let e = lex("(;2;3)").unwrap_err().to_string();
        assert!(e.contains("(+m;n)"), "{e}");
        // `(+2)` is unary plus — not a quantifier in any position
        assert!(matches!(
            lex("(+2)").unwrap().as_slice(),
            [Token::LParen, ..]
        ));
        // the rounded shell literal is retired with the pointer
        let e = lex("| (;wc -l)").unwrap_err().to_string();
        assert!(e.contains("is retired") && e.contains("sh=shell:"), "{e}");
    }

    #[test]
    fn node_reads_lex() {
        // The accessor glued to a path, the bare form for the
        // current node, and the retired location-read accessors
        // (lexed, refused by the parser); spaced, the colon is the
        // else.
        for (q, body) in [
            ("<-link:.v", ".v"),
            ("/*:.", "."),
            ("/*:.3", ".3"),
            ("\\/*:@.", "@."),
            ("\\/*:(*.)", "@."),
            ("->ref:%.", "%."),
            ("->ref:%%.", "%%."),
            ("(->ref):.v", ".v"),
            ("/a[1]:.v", ".v"),
            ("[:.l = 1]", ".l"),
            ("%(l = :.l)", ".l"),
            ("| :%.", "%."),
            ("$$.V:.l", ".l"),
        ] {
            let toks = lex(q).unwrap();
            assert!(
                toks.iter()
                    .any(|t| matches!(t, Token::Capsa(b) if b == body)),
                "{q}: {toks:?}"
            );
        }
        assert!(
            !lex("(::x ? 1 : .5)")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::Capsa(_)))
        );
        assert!(
            !lex("? 1 :.5")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::Capsa(_)))
        );
    }

    #[test]
    fn rounded_registers_pipes_and_correlation_lex() {
        let name = |t: &str| Token::Name {
            text: t.into(),
            quoted: false,
            glued: true,
        };
        // the value side, single parens: exactly the sigil's tokens
        for (rounded, pointy) in [
            ("(_)", "$_"),
            ("(.)", "$."),
            ("(.name)", "$.name"),
            ("(.my-reg)", "$.my-reg"),
            ("(*_)", "@_"),
            ("(*.)", "@."),
            ("(*-)", "@-"),
            ("((2))", "$$2"),
            ("((2))::x", "$$2::x"),
            ("(1)", "$1"),
            ("(12)", "$12"),
            ("(-)", "$-"),
            ("(_)::name", "$_::name"),
        ] {
            assert_eq!(lex(rounded).unwrap(), lex(pointy).unwrap(), "{rounded}");
        }
        // the node side, double parens: the mark anchors and the driver
        for (rounded, pointy) in [
            ("$$.m/x", "$$.m/x"),
            ("((2))::x", "((2))::x"),
            ("((@))/e", "((@))/e"),
            ("((*))/e", "((@))/e"),
            ("((@m))/f", "((@m))/f"),
            ("((*m))/f", "((@m))/f"),
            ("((__))::id", "$$__::id"),
            ("((_))::id", "$$_::id"),
            ("(())//x", "^//x"),
        ] {
            assert_eq!(
                lex(rounded).unwrap(),
                lex(pointy).unwrap(),
                "{rounded} vs {pointy}"
            );
        }
        // `$$.` is the most recent mark — `(.)` itself is now `$.`
        assert_eq!(
            lex("$$./d").unwrap(),
            vec![
                Token::MarkOpen,
                name("."),
                Token::RParen,
                Token::Slash,
                name("d")
            ]
        );
        // ordinary parens are untouched
        assert!(matches!(
            lex("((::a = 1 || ::b = 2) && ::c)").unwrap().as_slice(),
            [Token::LParen, Token::LParen, Token::ColonColon, ..]
        ));
        assert!(matches!(
            lex("(-3)").unwrap().as_slice(),
            [Token::LParen, Token::Name { .. }, Token::RParen]
        ));
        assert_eq!(lex("(.5)").unwrap(), lex("$.5").unwrap());
        assert!(lex("f(((0)))").unwrap().contains(&Token::Driver));
        // pipes: standalone `__`, `*__`, `,__`
        assert_eq!(lex("/a __ count").unwrap(), lex("/a | count").unwrap());
        assert_eq!(lex("/a *__ max").unwrap(), lex("/a @| max").unwrap());
        // the fold's selector: braces or parentheses, glued to
        // either pipe spelling (ruling 2026-11-04)
        for q in ["*__(.g; .h) count", "@|(.g; .h) count", "*__{.g; .h} count"] {
            assert_eq!(lex(q).unwrap(), lex("@|{.g; .h} count").unwrap(), "{q}");
        }
        // a field group glued to an opener is no trait: `((:year div
        // 2) | round(6))` in a record field (finding 2026-11-04)
        assert!(
            !lex("%(r = ((:year div 2) | round(6)))")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::Lt { .. }))
        );
        assert!(
            lex("/a(:b)")
                .unwrap()
                .iter()
                .any(|t| matches!(t, Token::Lt { .. }))
        );
        // the aggregate push's sigil and selector, rounded
        for (rounded, sigil) in [
            ("| .n*(count)", "| .n@(count)"),
            ("| .n*(.x)(count)", "| .n@{.x}(count)"),
            ("| .n@(.x; .y)(count)", "| .n@{.x; .y}(count)"),
            ("| .*(count)", "| .@(count)"),
        ] {
            assert_eq!(lex(rounded).unwrap(), lex(sigil).unwrap(), "{rounded}");
        }
        assert!(matches!(
            lex("@| (.g) count").unwrap().as_slice(),
            [
                Token::At,
                Token::Pipe,
                Token::FoldSel { glued: false, .. },
                ..
            ]
        ));
        assert_eq!(lex("/a ,__ upper").unwrap(), lex("/a $| upper").unwrap());
        assert_eq!(lex("__ ...").unwrap(), lex("| ...").unwrap());
        assert!(
            matches!(lex("x__y").unwrap().as_slice(), [Token::Name { text, .. }] if text == "x__y")
        );
        assert!(
            matches!(lex("__init__").unwrap().as_slice(), [Token::Name { text, .. }] if text == "__init__")
        );
        // correlation
        assert_eq!(lex("/a :=: /b").unwrap(), lex("/a <=> /b").unwrap());
        assert_eq!(lex("/a :=:? /b").unwrap(), lex("/a <=>? /b").unwrap());
    }

    #[test]
    fn angle_brackets_carry_their_spacing() {
        // `>` spaced is the comparison, glued the step: the lexer
        // records which, the parser decides nothing.
        assert!(lex("[::n > 3]").unwrap().contains(&Token::Gt {
            spaced: true,
            before: true
        }));
        assert!(lex("//h2>p").unwrap().contains(&Token::Gt {
            spaced: false,
            before: false
        }));
        assert!(lex("[::n>3]").unwrap().contains(&Token::Gt {
            spaced: false,
            before: false
        }));
        assert!(lex("//a<b").unwrap().contains(&Token::Lt {
            spaced: false,
            before: false
        }));
        assert!(lex("[::n < 3]").unwrap().contains(&Token::Lt {
            spaced: true,
            before: true
        }));
        assert!(lex("/*<function>").unwrap().contains(&Token::Lt {
            spaced: false,
            before: false
        }));
    }

    #[test]
    fn descendant_group_is_never_a_regex() {
        // `(//page …)` opens a group; a regex literal two lines
        // later must not become its closer (the session re-parses
        // its defs table before every line).
        let toks = lex("def &1: //dir | %(n = (//page @| count)) ;\n//p[:: == (/a.*b/i)]").unwrap();
        let regexes: Vec<&Token> = toks
            .iter()
            .filter(|t| matches!(t, Token::Regex(_)))
            .collect();
        assert!(
            matches!(regexes.as_slice(), [Token::Regex(r)] if r == "(?i)a.*b"),
            "{toks:?}"
        );
        // and a regex literal never spans a line break
        assert!(matches!(
            lex("(/a\nb/)").unwrap().as_slice(),
            [Token::LParen, ..]
        ));
    }

    #[test]
    fn a_group_before_a_regex_is_a_group() {
        // A group at a query's head opens with a child step, and its
        // own closing parenthesis ends the search for a regex's
        // closer: the search ran on to the later literal's `/)`, and
        // the group with all between was one regex (lang's finding
        // of 2026-11-28, the XPath bridge's own output).
        let toks = lex("(/*)*/book[::id == (/^b/)]").unwrap();
        assert!(
            matches!(toks.as_slice(), [Token::LParen, Token::Slash, ..]),
            "{toks:?}"
        );
        assert!(
            matches!(toks.as_slice(), [.., Token::Regex(r), Token::RBracket] if r == "^b"),
            "{toks:?}"
        );
        // a parenthesis the body opens is its own to close, one in a
        // character class is a character, an escaped one too
        for (text, body) in [
            ("[::a == (/^(b|c)1/)]", "^(b|c)1"),
            ("[::a == (/^b[)(]?1/)]", "^b[)(]?1"),
            ("[::a == (/[]\\)]x/)]", "[]\\)]x"),
            ("[::a == (/a\\)b/)]", "a\\)b"),
        ] {
            let toks = lex(text).unwrap();
            assert!(
                matches!(toks.as_slice(), [.., Token::Regex(r), Token::RBracket] if r == body),
                "{text}: {toks:?}"
            );
        }
    }

    #[test]
    fn regex_literal_in_parens_lexes() {
        // name position: strict `/)` closer, flags inline
        assert_eq!(lex("//(/^foo/)").unwrap(), lex("//(/^foo/)").unwrap());
        // `~` is the navop star now (spec: The Navop Star): the old
        // `~(…)` regex spelling reads as the star and a group
        assert!(lex("/a~x").unwrap().contains(&Token::Tilde));
        assert!(lex("/a~~?x").unwrap().contains(&Token::TildeTilde));
        // a group ending in a step named x stays a group
        assert!(matches!(
            lex("/a(/src/x)+").unwrap().as_slice(),
            [
                Token::Slash,
                Token::Name { .. },
                Token::LParen,
                Token::Slash,
                Token::Name { .. },
                Token::Slash,
                Token::Name { .. },
                Token::RParen,
                ..
            ]
        ));
        assert!(matches!(
            lex("/(/a|/b)").unwrap().as_slice(),
            [Token::Slash, Token::LParen, ..]
        ));
        // operand position: Perl modifiers, same token as the sugar
        assert_eq!(
            lex("[::a == (/^bob/i)]").unwrap(),
            lex("[::a == (/^bob/i)]").unwrap()
        );
        assert!(
            matches!(lex("[::a == (/x/)]").unwrap().as_slice(), [Token::LBracket, Token::ColonColon, Token::Name { .. }, Token::MatchEq, Token::Regex(r), Token::RBracket] if r == "x")
        );
        // an escaped slash is literal; an unescaped one before non-closer text too
        assert!(
            matches!(lex("//(/a\\/b/)").unwrap().as_slice(), [Token::SlashSlash, Token::Regex(r)] if r == "a/b")
        );
        assert!(
            matches!(lex("[::p == (/a/b/)]").unwrap().as_slice(), [.., Token::Regex(r), Token::RBracket] if r == "a/b")
        );
        // glued to a call head the paren is the call's
        assert!(matches!(
            lex("f(/x/)").unwrap().as_slice(),
            [Token::Name { .. }, Token::LParen, Token::Slash, ..]
        ));
    }

    #[test]
    fn push_dot_stands_after_whitespace() {
        // glued, a dot is a name character
        assert!(
            matches!(lex("/x.rs(?::n = 1)").unwrap().as_slice(), [Token::Slash, Token::Name { text, .. }, Token::LBracket, ..] if text == "x.rs")
        );
        assert!(
            matches!(lex("/a/b.m").unwrap().as_slice(), [.., Token::Name { text, .. }] if text == "b.m")
        );
        assert!(
            matches!(lex("/e.q(::x)").unwrap().as_slice(), [Token::Slash, Token::Name { text, .. }, Token::LParen, ..] if text == "e.q")
        );
        // spaced, it is the push / mark / subcontext
        assert!(
            matches!(lex("/a/b .m").unwrap().as_slice(), [.., Token::Name { text, glued: false, .. }] if text == ".m")
        );
        assert!(
            matches!(lex("/x .(::y)").unwrap().as_slice(), [Token::Slash, Token::Name { .. }, Token::Name { text, .. }, Token::LParen, ..] if text == ".")
        );
        // a name ending in a dot before a paren is refused, with the fix
        for q in ["CONTAINS.(::qty)", "/a(->e.($-::qty))+"] {
            assert!(
                lex(q).unwrap_err().to_string().contains("never glued"),
                "{q}"
            );
        }
        // after a bracket, paren, or pipe there is nothing to glue to
        for q in [
            "/a[1].m",
            "(.(::q))+",
            "/a | .m",
            "$.name",
            "@.",
            "%.",
            "::.hidden",
            "/.git",
            "//?.git",
            "[::x = .5]",
            "[..3]",
            "| ...",
            "/a/b../c",
        ] {
            assert!(lex(q).is_ok(), "{q}: {:?}", lex(q));
        }
    }

    #[test]
    fn field_colon_and_named_captures_lex() {
        assert!(
            matches!(lex("$.r:a").unwrap().as_slice(), [Token::Dollar, Token::Name { .. }, Token::Field, Token::Name { text, .. }] if text == "a")
        );
        assert!(matches!(
            lex("| :a").unwrap().as_slice(),
            [Token::Pipe, Token::Field, Token::Name { .. }]
        ));
        assert!(matches!(
            lex("%+:year").unwrap().as_slice(),
            [Token::PercentPlus, Token::Field, Token::Name { .. }]
        ));
        // spaced on the right, a colon is the else / the separator
        assert!(matches!(
            lex("? 2 : 0").unwrap().as_slice(),
            [
                Token::Question { .. },
                Token::Name { .. },
                Token::Colon { .. },
                Token::Name { .. }
            ]
        ));
        assert!(matches!(
            lex("def &f: /x").unwrap().as_slice(),
            [
                Token::Name { .. },
                Token::Amp,
                Token::Name { .. },
                Token::Colon { .. },
                ..
            ]
        ));
        // the ladder and the tail-colon arrows are untouched
        assert!(lex("::a").unwrap().contains(&Token::ColonColon));
        assert!(lex("/a:-b").unwrap().contains(&Token::ArrowOut));
    }

    #[test]
    fn constructor_sigils_follow_whitespace() {
        // Ruling #53: `%(`, `@(`, `*(` stand after whitespace (or the
        // push dot for the record); glued, `*` is the wildcard and
        // `%(` / `@(` refuse.
        assert!(lex("/a | %(::x)").is_ok());
        assert!(lex("/a | .r%(::x)").is_ok());
        assert!(lex("/a | .%%(::x)").is_ok());
        // A record glues to a call's opener and follows a separator
        // (a table literal's rows: `#(%(…); %(…))`), like a list.
        assert!(lex("/a | f(%(::x))").is_ok());
        assert!(lex("#(@(a; b); %(1; 2))").is_ok());
        assert!(
            lex("/a | f(x%(::x))")
                .unwrap_err()
                .to_string()
                .contains("whitespace")
        );
        assert!(lex("/a | @(1; 2)").is_ok());
        // A list literal glues to a call's opener and follows an
        // operand separator; after a name it is still a stray.
        assert!(lex("/a | f(@(1))").is_ok());
        assert!(lex("/a | f(1; @(1))").is_ok());
        assert!(
            lex("/a | f(x@(1))")
                .unwrap_err()
                .to_string()
                .contains("whitespace")
        );
        assert!(lex("/a | *(1; 2)").unwrap().contains(&Token::At));
        // char-indexed: a non-ASCII character earlier in the text
        // must not shift the whitespace check (article 18's `·`)
        assert!(lex("/a[:: == (/x · y/)] | %(::n)").is_ok());
        assert!(lex("/a[:: = 'é'] | @(1)").is_ok());
        // glued after an axis: the wildcard, then a rounded predicate
        let toks = lex("/*(?::x = 1)").unwrap();
        assert!(
            !toks.contains(&Token::At) && toks.contains(&Token::LBracket),
            "{toks:?}"
        );
    }

    #[test]
    fn rounded_hole_in_a_string() {
        // `(_expr)` is `${expr}` inside a double-quoted string (draft
        // 166); nested parens and quotes ride along; `\(` escapes a
        // literal.
        assert_eq!(
            lex(r#""a (_::n) b""#).unwrap(),
            lex(r#""a ${::n} b""#).unwrap()
        );
        assert_eq!(
            lex(r#""(_(::n | upper)) x""#).unwrap(),
            lex(r#""${(::n | upper)} x""#).unwrap()
        );
        // the hole's text is kept verbatim and re-lexed at parse time
        assert!(
            matches!(lex(r#""(_(.n))""#).unwrap().as_slice(), [Token::Interp(parts)] if matches!(parts.as_slice(), [InterpPart::Hole(h)] if h == "(.n)"))
        );
        // escaped, no hole opens: an ordinary (hole-less) literal
        let t = lex(r#""\(_see""#).unwrap();
        assert!(t.len() == 1 && !matches!(t[0], Token::Interp(_)), "{t:?}");
        assert!(lex(r#""(_::n""#).is_err());
    }

    #[test]
    fn decimal_comma_and_group_underscores() {
        // `1,5` is one number; `1, 5` two; `1,000,000` refuses at the
        // second comma with the `_` pointer.
        assert!(
            matches!(lex("1,5").unwrap().as_slice(), [Token::Name { text, .. }] if text == "1,5")
        );
        assert!(
            matches!(lex("f(1, 5)").unwrap().as_slice(), [Token::Name { .. }, Token::LParen, Token::Name { text, .. }, Token::Comma, Token::Name { .. }, Token::RParen] if text == "1")
        );
        assert!(
            matches!(lex("1_000,5").unwrap().as_slice(), [Token::Name { text, .. }] if text == "1_000,5")
        );
        let e = lex("1,000,000").unwrap_err().to_string();
        assert!(e.contains("1_000_000"), "{e}");
        // a comma after a name or a decimal-less non-number stays a comma
        // a glued comma is never a separator (`f(a, b)` or `f(a; b)`)
        assert!(lex("x,1").is_err());
        assert!(lex("x, 1").unwrap().contains(&Token::Comma));
        assert!(matches!(
            lex("f(a; b)").unwrap().as_slice(),
            [
                Token::Name { .. },
                Token::LParen,
                Token::Name { .. },
                Token::Semi,
                Token::Name { .. },
                Token::RParen
            ]
        ));
        assert!(lex("(+2;5)").is_ok());
    }

    #[test]
    fn fragment_and_parameter_units() {
        // `(=name)` is `&name`, `(=name!)` the macro marker, `(=3)` a
        // history line, `_col` a definition's parameter, `(,col)` the
        // session read.
        assert!(
            matches!(lex("| (=load)").unwrap().as_slice(), [Token::Pipe, Token::Amp, Token::Name { text, .. }] if text == "load")
        );
        assert!(matches!(
            lex("| (=tok!)(1)").unwrap().as_slice(),
            [
                Token::Pipe,
                Token::Amp,
                Token::Name { .. },
                Token::Bang,
                Token::LParen,
                ..
            ]
        ));
        assert!(
            matches!(lex("| (=3)").unwrap().as_slice(), [Token::Pipe, Token::Amp, Token::Name { text, .. }] if text == "3")
        );
        assert!(
            matches!(lex("| _col").unwrap().as_slice(), [Token::Pipe, Token::Dollar, Token::Name { text, .. }] if text == "col")
        );
        assert!(
            matches!(lex("| (,col)").unwrap().as_slice(), [Token::Pipe, Token::Dollar, Token::Name { text, .. }] if text == ",col")
        );
        // the node anchors open with their own token; a single-paren
        // name is a plain group
        assert!(lex("$$.m/x").unwrap().starts_with(&[Token::MarkOpen]));
        assert!(lex("(m)/x").unwrap().starts_with(&[Token::LParen]));
    }

    #[test]
    fn call_head_paren_is_not_a_trait() {
        // `f(:x)` — a call whose first argument is a field of the
        // topic record; the trait opener needs a step name.
        assert!(matches!(
            lex("| sort_by(:size)").unwrap().as_slice(),
            [
                Token::Pipe,
                Token::Name { .. },
                Token::LParen,
                Token::Field,
                Token::Name { .. },
                Token::RParen
            ]
        ));
        assert!(matches!(
            lex("@| top(:name)").unwrap().as_slice(),
            [
                Token::At,
                Token::Pipe,
                Token::Name { .. },
                Token::LParen,
                Token::Field,
                ..
            ]
        ));
        assert!(matches!(
            lex("| %(:name, 'x')").unwrap().as_slice(),
            [Token::Pipe, Token::Percent, Token::LParen, Token::Field, ..]
        ));
        // a step name keeps its trait, on every axis
        for q in [
            "//user(:admin)",
            "/*(:admin)",
            "//?user(:admin)",
            "/a/'my node'(:t)",
        ] {
            assert!(
                lex(q)
                    .unwrap()
                    .iter()
                    .any(|t| matches!(t, Token::Lt { .. })),
                "{q}"
            );
        }
    }

    #[test]
    fn interpolation_hole_honors_braces_and_quotes() {
        let hole = |src: &str| match lex(src).unwrap().as_slice() {
            [Token::Interp(parts)] => match parts.as_slice() {
                [InterpPart::Hole(h)] => h.clone(),
                other => panic!("expected a single hole, got {other:?}"),
            },
            other => panic!("expected a single Interp, got {other:?}"),
        };
        // A `{2}` quantifier inside the hole must not close it early.
        assert_eq!(hole("\"${(/a){2}::v}\""), "(/a){2}::v");
        // A `}` inside a single-quoted string is literal, not a close.
        assert_eq!(hole("\"${(::t = '}' ? 1 : 0)}\""), "(::t = '}' ? 1 : 0)");
    }

    #[test]
    fn a_word_after_a_dollar_is_a_part_where_a_header_wrote_it() {
        // a string that names no parameter is the token it always
        // was, whatever its dollars stand before
        for q in [r#""costs $USD and $col""#, r#"$n | "costs $USD""#] {
            let t = lex(q).unwrap();
            assert!(
                matches!(t.last(), Some(Token::Name { quoted: true, text, .. }) if text.contains("$USD")),
                "{q}: {t:?}"
            );
        }
        // after a header that wrote the name, the word is a part,
        // read whole (the parser cuts it at a hyphen); the texts
        // beside a word of no header are one text
        let parts = |q: &str| match lex(q).unwrap().last() {
            Some(Token::Interp(parts)) => parts.clone(),
            other => panic!("{q}: {other:?}"),
        };
        assert_eq!(
            parts(r#"def &f($col): | "a $col-1 $USD \$col b""#),
            [
                InterpPart::Text("a ".to_string()),
                InterpPart::Word("col-1".to_string()),
                InterpPart::Text(" $USD $col b".to_string()),
            ]
        );
        // a text lexed apart from its definition is told the scope
        assert!(matches!(
            lex_in(r#""$col!""#, &["col".to_string()]).unwrap().as_slice(),
            [Token::Interp(parts)] if parts[0] == InterpPart::Word("col".to_string())
        ));
        assert_eq!(
            parameter_head("first-name-2", |n| n == "first-name"),
            Some("first-name")
        );
        assert_eq!(parameter_head("first", |n| n == "first-name"), None);
    }

    #[test]
    fn regex_honors_escapes_and_char_classes() {
        let body = |src: &str| match lex(src).unwrap().as_slice() {
            [Token::Regex(b)] => b.clone(),
            other => panic!("expected a regex, got {other:?}"),
        };
        // An escaped `)` does not close the group early.
        assert_eq!(body("(/.*\\)/)"), ".*\\)");
        // A `)` inside a character class is literal.
        assert_eq!(body("(/[)]/)"), "[)]");
        // A plain nested group still balances as before.
        assert_eq!(body("(/(ab)+/)"), "(ab)+");
    }
}

#[cfg(test)]
mod regex_and_search_tests {
    use super::*;

    #[test]
    fn regex_modifiers_fold_into_inline_flags() {
        // `/pat/imsx` after `=~` folds the trailing modifier letters
        // into an inline flag group, so every regex flavor honors them
        // without a separate build path.
        let toks = lex("[::x == (/admin/i)]").unwrap();
        assert!(
            toks.contains(&Token::Regex("(?i)admin".into())),
            "got {toks:?}"
        );
        let toks = lex("[::x == (/a.b/ms)]").unwrap();
        assert!(
            toks.contains(&Token::Regex("(?ms)a.b".into())),
            "got {toks:?}"
        );
        // No modifiers: the body is left bare.
        let toks = lex("[::x == (/plain/)]").unwrap();
        assert!(toks.contains(&Token::Regex("plain".into())), "got {toks:?}");
    }

    #[test]
    fn a_spaced_paren_on_a_colon_is_a_group_not_a_trait() {
        // `//user(:admin)` glued is the rounded trait; `= (:name)`
        // spaced is a value group on the core read.
        let toks = lex("//user(:admin)").unwrap();
        assert!(
            toks.iter().any(|t| matches!(t, Token::Lt { .. })),
            "got {toks:?}"
        );
        let toks = lex("/a | %(n = (:name); :::size)").unwrap();
        assert!(
            !toks.iter().any(|t| matches!(t, Token::Lt { .. })),
            "got {toks:?}"
        );
        assert!(toks.contains(&Token::Field), "got {toks:?}");
    }

    #[test]
    fn double_at_is_one_token_only_when_glued_before_a_dot() {
        // `@@.` is the node-reference view; `| @ @| f` is the row
        // reading followed by the aggregation pipe, two signs apart.
        let toks = lex("/x | @@.").unwrap();
        assert!(toks.contains(&Token::AtAt), "got {toks:?}");
        let toks = lex("/x | @ @| first(2)").unwrap();
        assert!(!toks.contains(&Token::AtAt), "got {toks:?}");
        assert_eq!(
            toks.iter().filter(|t| **t == Token::At).count(),
            2,
            "got {toks:?}"
        );
    }

    #[test]
    fn value_match_lexes_as_one_token() {
        // `=>` is the value match, one token, never `=` then `>`.
        let toks = lex("//a::x=>(/b/*::y)").unwrap();
        assert!(toks.contains(&Token::ValueMatch), "got {toks:?}");
        assert!(!toks.contains(&Token::Eq), "got {toks:?}");
    }
}

#[cfg(test)]
mod iso_instant_tests {
    use super::*;

    /// Full ISO instants lex as one name token — the colons are
    /// time separators once the `YYYY-MM-DDT` head is seen — and
    /// nothing else's colons are affected.
    #[test]
    fn full_iso_instants_lex_whole() {
        let toks = lex("[::at > 2026-07-25T14:16:10Z]").unwrap();
        assert!(toks.iter().any(|t| matches!(
            t, Token::Name { text, .. } if text == "2026-07-25T14:16:10Z")));
        // Offsets and fractional seconds ride along.
        let toks = lex("[::at > 2026-07-25T14:16:10.500+02:00]").unwrap();
        assert!(toks.iter().any(|t| matches!(
            t, Token::Name { text, .. } if text == "2026-07-25T14:16:10.500+02:00")));
        // Bare dates unchanged; projections unchanged.
        let toks = lex("/x[::born > 2026-01-01]::name").unwrap();
        assert!(toks.iter().any(|t| matches!(
            t, Token::Name { text, .. } if text == "2026-01-01")));
        assert!(
            toks.iter()
                .filter(|t| matches!(t, Token::ColonColon))
                .count()
                >= 2
        );
        // A name that merely starts with digits keeps ending at ':'.
        assert!(lex("/entry[::k = 'a:b']").is_ok());
    }
}

#[cfg(test)]
mod inverse_unit_tests {
    use super::*;

    /// The bare words of a query, in order.
    fn words(src: &str) -> Vec<String> {
        lex(src)
            .unwrap()
            .iter()
            .filter_map(|t| match t {
                Token::Name {
                    text,
                    quoted: false,
                    ..
                } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// A quantity literal's unit opens with `1/` where the unit only
    /// divides (the user's ruling of 2026-12-21, L89 1(a)): one word
    /// where a value stands.
    #[test]
    fn a_unit_that_only_divides_is_one_word_where_a_value_stands() {
        assert_eq!(words("= 5_1/h"), ["5_1/h"]);
        assert_eq!(words("5_1/h"), ["5_1/h"]);
        assert_eq!(words("= 5_1/m^2 + 1_1/m/s"), ["5_1/m^2", "+", "1_1/m/s"]);
        assert_eq!(words("= -5.5_1/h"), ["-5.5_1/h"]);
        assert_eq!(words("= 1_000_1/h"), ["1_000_1/h"]);
        assert_eq!(words("= 5_1/€"), ["5_1/€"]);
        assert_eq!(words("= (5_1/h)"), ["5_1/h"]);
        assert_eq!(
            words("= @(5_1/h;2_1/h, 3_1/h)"),
            ["5_1/h", "2_1/h", "3_1/h"]
        );
        assert_eq!(words("/x[5_1/h < ::r]"), ["x", "5_1/h", "r"]);
        assert_eq!(words("/x[::r > 5_1/h]"), ["x", "r", "5_1/h"]);
        assert_eq!(words("/x[::r < 5_1/h]"), ["x", "r", "5_1/h"]);
        assert_eq!(words("/x | 5_1/h"), ["x", "5_1/h"]);
        assert!(is_quantity_head("5_1/h"));
        assert!(is_quantity_head("1_000_1/h"));
        assert!(!is_quantity_head("5_1"));
        assert!(!is_quantity_head("5_1/2"));
        assert!(!is_quantity_head("5_1/m*s"));
        // the opener groups no digits
        assert_eq!(ungrouped("5_1/h"), None);
        assert_eq!(ungrouped("1_000_1/h").as_deref(), Some("1000_1/h"));
        assert_eq!(ungrouped("1_000_km").as_deref(), Some("1000_km"));
    }

    /// In a path the word is a step's name and the slash the next
    /// step, as before; and what is no such unit is no such word.
    #[test]
    fn a_steps_name_keeps_its_slash() {
        assert_eq!(words("/x/2024_1/total"), ["x", "2024_1", "total"]);
        assert_eq!(words("//5_1/h"), ["5_1", "h"]);
        assert_eq!(words("/x->5_1/h"), ["x", "5_1", "h"]);
        assert_eq!(words("/x >5_1/h"), ["x", "5_1", "h"]);
        assert_eq!(words("/x~5_1/h"), ["x", "5_1", "h"]);
        assert_eq!(words("/x//!5_1/h"), ["x", "5_1", "h"]);
        assert_eq!(words("/x[/5_1/h = 1]"), ["x", "5_1", "h", "1"]);
        // the alternatives of a group after a navigation operator
        assert_eq!(words("/x/(5_1/h|z)"), ["x", "5_1", "h", "z"]);
        assert_eq!(words("/x/( z | 5_1/h )"), ["x", "z", "5_1", "h"]);
        assert_eq!(
            words("/x/(a/(5_1/h|c)|d)"),
            ["x", "a", "5_1", "h", "c", "d"]
        );
        // a condition inside an alternative holds values
        assert_eq!(
            words("/x/(a[::r > 5_1/h]|5_1/h)"),
            ["x", "a", "r", "5_1/h", "5_1", "h"]
        );
        // glued to a projection's colons it is a property's name
        assert_eq!(words("/x::5_1/h"), ["x", "5_1", "h"]);
        // no such unit: a product, a fraction, a number that goes on,
        // a unit that goes on in a number
        assert_eq!(words("= 5_1/m*s"), ["5_1", "m*s"]);
        assert_eq!(words("= 5_1/2"), ["5_1", "2"]);
        assert_eq!(words("= 5_10/h"), ["5_10", "h"]);
        assert_eq!(words("= 5_1/h/2"), ["5_1", "h", "2"]);
        assert_eq!(words("= x_1/h"), ["x_1", "h"]);
        // a command's operand is the unit's text, as before
        assert_eq!(words("= 2_Hz | unit(1/s)"), ["2_Hz", "unit", "1", "s"]);
        // the literal that opens with a letter is one word in a path
        // too, as before
        assert_eq!(words("/x/5_km/h"), ["x", "5_km/h"]);
    }
}
