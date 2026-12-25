//! The unparser: render a parsed (and expanded) [`Query`] back to
//! canonical query text.
//!
//! This is the synthesis half of reflection — the parser reads
//! queries into arbors, the unparser writes them back out — and the
//! engine of `qua --expand` (LISP's *macroexpand*: show the query
//! the fragments wrote). The output round-trips: parsing it yields a
//! query with the same meaning, and unparsing is a fixpoint
//! (`unparse(parse(unparse(q))) == unparse(q)`).

use crate::syntax::ast::{
    Arg, ArithOp, Axis, Branch, CmpOp, Command, Group, InterpSeg, Matcher, Operand, PatSeg,
    PathElem, PredExpr, Predicate, Projection, PushBody, Quant, Query, Reach, RefProp, RegRef,
    Step, TraitClause,
};
use crate::value::Value;

/// Render `query` as canonical query text. Driver-first: the
/// query's own branches lead, each joined expression follows its
/// `<=>` (the outer marker glued to the operator), and the driving
/// pipeline closes the text.
pub fn unparse(query: &Query) -> String {
    // The expression head prints as it was written, `= expr`: the
    // tree says which query opens with one (`Query::head`, 0.78).
    // The printer knew a head by its shape, one branch at the root
    // with no step and an expression as the first command, which is
    // `^ | expr` as well: `^ | ::title` printed as `= ::title`, a
    // text the parser refuses, and `^ | 1` as `= 1`, which stands on
    // no node where the query stood at the root.
    if query.head
        && let Some((Command::Expr(head), rest)) = query.pipeline.split_first()
    {
        let mut out = format!("= {}", operand(head));
        for command_ast in rest {
            out.push(' ');
            out.push_str(&command(command_ast));
        }
        return out;
    }
    // The head whose expression is left out, `= .f(0) | …`: its
    // first command stands after the sign with no pipe of its own
    // (the user's ruling of 2026-12-18, AS169). It printed
    // `^ | .f(0) | …`, the query that stands at the root.
    if query.head && query.correlations.is_empty() && !query.pipeline.is_empty() {
        return format!("= {}", headless(&query.pipeline));
    }
    // (A projector glued to a path, `//x:%(::a)`,
    // `/plays/*::("title")`, is the first command of the pipeline
    // since AS177 and prints after the pipe, `//x | %(::a)`. While
    // the parser read the path as the operand of an expression on
    // the root's thread, a case here printed that tree as it was
    // written. The tree is still what `^ | /plays/*::("title")`
    // parses to, a thread at the root, and it prints as that.)
    // A body that is one read from the node it stands on, with the
    // commands after it: `.a(::age<int>)`, `.a(::age<int> | abs)`.
    // The trait glued to a projection is parsed to the read of the
    // projection over the pipe, on a path that walks nowhere; the
    // read's own pipe is then the body's opening and is not written
    // (it printed `.a( | ::age<int>)`, which is no body).
    if let [branch] = query.branches.as_slice()
        && branch.steps.is_empty()
        && branch.projection.is_none()
        && branch.fields.is_empty()
        && matches!(branch.anchor, crate::syntax::ast::Anchor::Current)
        && query.correlations.is_empty()
        && matches!(
            query.pipeline.first(),
            Some(Command::Expr(Operand::Typed { .. }))
        )
    {
        return headless(&query.pipeline);
    }
    // `session(--pretty=always) | …` — the session command heads the
    // query on the root (draft 166), its words bare, its settings
    // with a space between them as every command's options have
    // (L125)
    if let [branch] = query.branches.as_slice()
        && branch.steps.is_empty()
        && branch.projection.is_none()
        && matches!(branch.anchor, crate::syntax::ast::Anchor::Root)
        && query.correlations.is_empty()
        && let Some((Command::Func(call), rest)) = query.pipeline.split_first()
        && call.name == "session"
    {
        let opts: Vec<String> = call
            .args
            .iter()
            .map(|a| match a {
                Arg::Opt {
                    name,
                    value: Some(Operand::Lit(Value::Str(w))),
                } => format!("{name}={}", name_text(w)),
                Arg::Opt {
                    name,
                    value: Some(Operand::Lit(v)),
                } => format!("{name}={}", v.to_quarb()),
                Arg::Opt { name, value: None } => name.clone(),
                Arg::Opt {
                    name,
                    value: Some(v),
                } => format!("{name}={}", operand(v)),
                other => format!("{other:?}"),
            })
            .collect();
        let mut out = if opts.is_empty() {
            "session".to_string()
        } else {
            format!("session({})", opts.join(" "))
        };
        for command_ast in rest {
            out.push(' ');
            out.push_str(&command(command_ast));
        }
        return out;
    }
    let n = query.correlations.len();
    // The join prints where it binds: the driver's commands before
    // `join_at` precede the `<=>` entries, the rest follow them.
    let at = if n == 0 {
        0
    } else {
        query.join_at.min(query.pipeline.len())
    };
    let (pre, post) = query.pipeline.split_at(at);
    let mut out = branches_join(query);
    for command_ast in pre {
        out.push(' ');
        out.push_str(&command(command_ast));
    }
    for corr in &query.correlations {
        out.push_str(match (corr.every, corr.outer) {
            (false, false) => " <=> ",
            (false, true) => " <=>? ",
            (true, false) => " <=>* ",
            (true, true) => " <=>*? ",
        });
        out.push_str(&branches_join(corr));
        // A non-final entry may retain its own pre-join pipeline.
        for command_ast in &corr.pipeline {
            out.push(' ');
            out.push_str(&command(command_ast));
        }
    }
    for command_ast in post {
        out.push(' ');
        out.push_str(&command(command_ast));
    }
    out
}

/// The union of a query's branches.
fn branches_join(q: &Query) -> String {
    let parts: Vec<String> = q.branches.iter().map(branch).collect();
    parts.join(" || ")
}

pub(crate) fn branch(b: &Branch) -> String {
    // Anchors are semantic (the root differs from the current
    // node inside a subcontext body; marks are the thread's own),
    // so they reprint whenever set.
    let mut out = String::new();
    if !universal_head(&b.anchor, &b.steps) {
        out.push_str(&anchor_before(&b.anchor, &b.steps));
    }
    for e in &b.steps {
        glue(&mut out, &elem(e));
    }
    if let Some(p) = &b.projection {
        out.push_str(&projection(p));
    }
    // the branch's own chain after its projection (`::head:year`,
    // `::tags[1]`): each read of the topic, written on the
    // projection without the topic's own spelling
    for c in &b.fields {
        if let Command::Expr(read) = c {
            // (the record constructor glued to the branch, `/a:%(n =
            // count)`: the record after the pipe on the thread)
            if let Operand::Piped { expr, commands } = read
                && matches!(**expr, Operand::Seed)
                && let [Command::Func(call)] = commands.as_slice()
                && is_record_call(&call.name)
            {
                out.push_str(&format!(":%{}", record_args(call, "; ")));
                continue;
            }
            let text = operand(read);
            out.push_str(text.strip_prefix("$_").unwrap_or(&text));
        }
    }
    // A final mark (or named push) prints with a trailing space
    // for lexing; at the branch end the joiner supplies its own
    // spacing.
    out.truncate(out.trim_end().len());
    out
}

/// Whether the operand is a command applied to the thread with
/// brackets (and the fields of what they read) written on it, the
/// form `| transpose[1]` parses to.
fn command_with_brackets(o: &Operand) -> bool {
    let mut at = o;
    let mut read = false;
    loop {
        at = match at {
            Operand::Index { base, .. }
            | Operand::LabelIndex { base, .. }
            | Operand::Field { base, .. }
            | Operand::ValueMeta { base, .. } => {
                read = true;
                spread_item(base).unwrap_or(base)
            }
            Operand::Piped { expr, commands } => {
                return read
                    && matches!(**expr, Operand::Seed)
                    && matches!(commands.as_slice(), [Command::Func(_)]);
            }
            _ => return false,
        };
    }
}

/// The command a bracket is written on, where the parser stood its
/// answer as the one item of a list (a command that always spreads,
/// `words[1]`): the item, so the command prints as it was written.
fn spread_item(o: &Operand) -> Option<&Operand> {
    match o {
        Operand::List(items) => match items.as_slice() {
            [item @ Operand::Piped { commands, .. }]
                if matches!(commands.last(), Some(Command::Func(call))
                    if crate::syntax::man::always_spreads(&call.name)) =>
            {
                Some(item)
            }
            _ => None,
        },
        _ => None,
    }
}

/// `*//` is root-anchored by construction and spells its own
/// head: the `^` is not reprinted before it.
fn universal_head(a: &crate::syntax::ast::Anchor, steps: &[PathElem]) -> bool {
    matches!(a, crate::syntax::ast::Anchor::Root)
        && matches!(
            steps.first(),
            Some(PathElem::Step(s)) if matches!(s.axis, crate::syntax::ast::Axis::Universal)
        )
}

/// An anchor before its steps. The root's `^` and a parent step's
/// `\` written together are the metadata step, and with the
/// ancestors' `\\` a spelling that is refused, so a path that
/// climbs from the root keeps a space between the two: `^ \name`,
/// which reaches nothing, as the root has no parent (spec: the
/// Metadata Step, "the parent operator means nothing after the
/// anchor").
///
/// (They were written together: `^ \footnote` and `^/..` printed
/// `^\footnote` and `^\`, the first another query with another
/// answer and the second one that does not parse. The review of
/// 2026-12-17, syntax B3.)
fn anchor_before(a: &crate::syntax::ast::Anchor, steps: &[PathElem]) -> String {
    use crate::syntax::ast::{Anchor, Axis};
    let mut out = anchor(a);
    if matches!(a, Anchor::Root)
        && matches!(
            steps.first(),
            Some(PathElem::Step(s)) if matches!(s.axis, Axis::Parent | Axis::Ancestor(_))
        )
    {
        out.push(' ');
    }
    out
}

/// An anchor's canonical spelling; empty for the default.
fn anchor(a: &crate::syntax::ast::Anchor) -> String {
    use crate::syntax::ast::Anchor;
    match a {
        Anchor::Current => String::new(),
        Anchor::Root => "^".to_string(),
        // Double parentheses are the node side.
        // `$$.name` / `$$.N` / `$$.` — the marks, node-side; the
        // rounded spellings are the double-paren anchors.
        // (the name as its binder prints it: a fresh one as `m·1`,
        // a private one awaiting its fresh name with its sigil)
        Anchor::Mark(m) => format!("$$.{}", push_name(m)),
        Anchor::MarkIndex(n) => format!("$$.{n}"),
        Anchor::MarkTop => "$$.".to_string(),
        Anchor::MarkBack(n) => format!("$$.-{n}"),
        Anchor::MarksAll => "((@))".to_string(),
        Anchor::MarksNamed(m) => format!("((@{}))", push_name(m)),
        Anchor::EdgeEnd(end) => format!("$-:{}", end.name()),
        Anchor::Id(op) => format!("((!{}))", operand(op)),
    }
}

/// Append a path element's text to the run before it. A step up
/// with no name before another step up keeps its wildcard, `\*\`:
/// glued, two parent steps read back as the ancestor axis, another
/// query (`/../..` and `\*\*` printed `\\`, which answers every
/// ancestor: lang's finding of 2026-11-28). A lone one stays the
/// bare axis, the canonical spelling.
pub(crate) fn glue(out: &mut String, text: &str) {
    if out.ends_with('\\') && text.starts_with('\\') {
        out.push('*');
    }
    out.push_str(text);
}

/// A run of path elements as written ([`glue`]).
pub(crate) fn elems(es: &[PathElem]) -> String {
    let mut out = String::new();
    for e in es {
        glue(&mut out, &elem(e));
    }
    out
}

pub(crate) fn elem(e: &PathElem) -> String {
    match e {
        // A mark prints spaced for the same lexing reason as the
        // named push below; the anonymous mark is a lone dot.
        PathElem::Hole(h) => format!("${{{}}}", h.text),
        PathElem::Param(p) => format!("${p}"),
        PathElem::Mark(Some(name)) => format!(" .{} ", push_name(name)),
        PathElem::Mark(None) => " . ".to_string(),
        PathElem::Step(s) => step(s),
        PathElem::Group(g) => group(g),
        PathElem::Push { name, body } => {
            // A push prints spaced: the push dot stands after
            // whitespace; glued, it would be a name
            // character.
            let lead = " .";
            let n = name.as_deref().unwrap_or("");
            match body {
                PushBody::Query(q) => format!("{lead}{n}({})", unparse(q)),
                PushBody::Expr(e) => format!("{lead}{n}({})", operand(e)),
            }
        }
    }
}

/// A path-pattern group in canonical (strict) form: every
/// alternative spells its nav-ops, `{2,2}` reprints as `{2}`, and
/// the open-ended forms reprint as `+` / `*`.
pub(crate) fn group(g: &Group) -> String {
    let alts: Vec<String> = g.alts.iter().map(|alt| elems(alt)).collect();
    // A count before a further brace prints as its brace: `{1}`
    // printed as nothing and `{1;}` as `+`, so `(->x){1}{;5_km}`,
    // one step within five kilometres, came back as any number of
    // steps, and `(->x){1;}{;5_km}` as `+{;5_km}`, which the parser
    // refuses ("a brace never follows '+' or '*'").
    let mut quant = if g.more.is_empty() {
        quant_text(&g.quant)
    } else {
        quant_brace(&g.quant)
    };
    // a reach selector written directly after a brace before the last
    // (`{…}?{…}`), where the group has any
    for (i, q) in g.more.iter().enumerate() {
        if let Some(selector) = g.selectors.get(i) {
            quant.push_str(reach_selector(selector));
        }
        quant.push_str(&quant_text(q));
    }
    let preds: String = g.predicates.iter().map(predicate).collect();
    // (a group whose first alternative is a path with a regex literal
    // after it takes the space that keeps `(/` from opening one, as
    // a parenthesis around an operand does: [`needs_gap`])
    let inner = alts.join("|");
    let gap = if path_before_a_regex(&inner) { " " } else { "" };
    format!(
        "({gap}{}){}{}{}{}",
        inner,
        quant,
        trait_suffix(&g.traits),
        preds,
        reach_selector(&g.reach)
    )
}

/// One brace as written: the cost function before the bounds where it
/// names one (spec: Def. Cost Function).
pub(crate) fn quant_text(q: &Quant) -> String {
    let function = q
        .function
        .map(|r| format!("{}:", r.name()))
        .unwrap_or_default();
    match (q.min, q.max) {
        _ if q.budget.is_some() => {
            let b = q.budget.as_ref().expect("checked");
            match &b.unit {
                Some(u) => format!("{{{function}*_{u}}}"),
                None => format!(
                    "{{{function}{};{}}}",
                    b.floor.as_deref().unwrap_or(""),
                    b.ceiling.as_deref().unwrap_or("")
                ),
            }
        }
        (1, Some(1)) => String::new(),
        (1, None) => "+".to_string(),
        (0, None) => "*".to_string(),
        (m, Some(n)) if m == n => format!("{{{m}}}"),
        (m, Some(n)) => format!("{{{m};{n}}}"),
        (m, None) => format!("{{{m};}}"),
    }
}

/// [`quant_text`] where the brace must stand: the count forms that
/// print as nothing, `+` or `*` on their own print as `{1}`, `{1;}`
/// and `{0;}`.
fn quant_brace(q: &Quant) -> String {
    if q.budget.is_some() {
        return quant_text(q);
    }
    let function = q
        .function
        .map(|r| format!("{}:", r.name()))
        .unwrap_or_default();
    match (q.min, q.max) {
        (m, Some(n)) if m == n => format!("{{{function}{m}}}"),
        (m, Some(n)) => format!("{{{function}{m};{n}}}"),
        (m, None) => format!("{{{function}{m};}}"),
    }
}

pub(crate) fn step(s: &Step) -> String {
    let mut out = String::new();
    match &s.axis {
        Axis::Child => out.push('/'),
        Axis::Descendant(Reach::All) => out.push_str("//"),
        Axis::Descendant(Reach::Proximal) => out.push_str("//?"),
        Axis::Descendant(Reach::Distal) => out.push_str("//!"),
        Axis::Universal => out.push_str("*//"),
        // (`^\`: the anchor before it prints the `^`)
        Axis::Metadata => out.push('\\'),
        Axis::Parent => out.push('\\'),
        Axis::Ancestor(Reach::All) => out.push_str("\\\\"),
        Axis::Ancestor(Reach::Proximal) => out.push_str("\\\\?"),
        Axis::Ancestor(Reach::Distal) => out.push_str("\\\\!"),
        Axis::NextSibling => out.push('>'),
        Axis::PrevSibling => out.push('<'),
        Axis::FollowingSiblings(r) => out.push_str(&format!(">>{}", reach_selector(r))),
        Axis::PrecedingSiblings(r) => out.push_str(&format!("<<{}", reach_selector(r))),
        Axis::OutLink => out.push_str("->"),
        Axis::InLink => out.push_str("<-"),
        Axis::BothLink => out.push_str("--"),
        Axis::Any => out.push('~'),
        Axis::AnyDeep(r) => out.push_str(&format!("~~{}", reach_selector(r))),
        Axis::Resolve {
            property,
            label: hint,
        } => {
            if let Some(p) = property {
                out.push_str("::");
                out.push_str(&name_text(p));
            }
            out.push_str("-->");
            if let Some(h) = hint {
                out.push_str(&name_text(h));
            }
            // A resolution step carries no matcher of its own.
            return out + &step_suffix(s);
        }
        Axis::ReverseResolve {
            label,
            scope,
            property,
        } => {
            out.push_str("<--");
            if let Some(h) = label {
                out.push_str(&name_text(h));
            }
            if scope.is_some() || *property != RefProp::Default {
                out.push('(');
                if let Some(sp) = scope {
                    for e in &sp.0 {
                        glue(&mut out, &elem(e));
                    }
                }
                match property {
                    RefProp::Named(p) => {
                        out.push_str("::");
                        out.push_str(&name_text(p));
                    }
                    RefProp::Any => out.push_str("::*"),
                    RefProp::Default => {}
                }
                out.push(')');
            }
            return out + &step_suffix(s);
        }
        Axis::ValueMatch {
            property,
            scope,
            target,
        } => {
            out.push_str("::");
            out.push_str(&name_text(property));
            out.push_str("=>(");
            if let Some(sp) = scope {
                for e in &sp.0 {
                    glue(&mut out, &elem(e));
                }
            }
            out.push_str("::");
            out.push_str(&name_text(target));
            out.push(')');
            return out + &step_suffix(s);
        }
    }
    // The parent and the ancestors take no name: the wildcard is
    // implied, and the bare axis is the canonical spelling.
    let m = if !s.labels.is_empty() {
        labels(&s.labels)
    } else if matches!(s.axis, Axis::Parent | Axis::Ancestor(_))
        && matches!(s.matcher, Matcher::Any)
    {
        String::new()
    } else {
        matcher(&s.matcher)
    };
    // The lexer reads `<-3` as less-than-minus-three and `<-x` as
    // an incoming crosslink, so a digit-leading matcher after `<-`
    // needs a separating space to keep its axis on reparse; the
    // space is meaning-preserving there. A dash-leading name after
    // the sibling step `<` cannot take a space (spaced, `<` is the
    // comparison) and reprints quoted instead: `<"-x"`. A glob led
    // by a dash has no spelling after `<` at all (quoting would make
    // it a literal name); it prints as it is and does not reparse.
    let m = if matches!(s.axis, Axis::PrevSibling)
        && matches!(s.matcher, Matcher::Name(_))
        && m.starts_with('-')
    {
        crate::value::quarb_string(&m)
    } else {
        m
    };
    let glue_breaks = match &s.axis {
        Axis::InLink => m.starts_with(|c: char| c.is_ascii_digit()),
        // `--` then a dash-leading matcher would fuse into a longer
        // dash run on reparse.
        Axis::BothLink => m.starts_with('-'),
        _ => false,
    };
    if glue_breaks {
        out.push(' ');
    }
    out.push_str(&m);
    out + &step_suffix(s)
}

fn reach_selector(r: &Reach) -> &'static str {
    match r {
        Reach::All => "",
        Reach::Proximal => "?",
        Reach::Distal => "!",
    }
}

/// `<...>` trait clauses, CNF-shaped: clauses joined by `&&`,
/// each a `||`-disjunction, parenthesized when both dimensions are
/// in play. Empty for no traits.
pub(crate) fn trait_suffix(traits: &[TraitClause]) -> String {
    let mut out = String::new();
    if !traits.is_empty() {
        let many = traits.len() > 1;
        let clauses: Vec<String> = traits
            .iter()
            .map(|t| {
                let body = t
                    .alts
                    .iter()
                    .map(|a| trait_lit(a))
                    .collect::<Vec<_>>()
                    .join(" || ");
                if many && t.alts.len() > 1 {
                    format!("({body})")
                } else {
                    body
                }
            })
            .collect();
        out.push('<');
        out.push_str(&clauses.join(" && "));
        out.push('>');
    }
    out
}

fn step_suffix(s: &Step) -> String {
    let mut out = trait_suffix(&s.traits);
    for p in &s.predicates {
        out.push_str(&predicate(p));
    }
    out
}

/// The canonical regex literal: `(/body/mods)`. In
/// operand position a leading inline-flag group splits out as
/// trailing modifiers; in name position (`mods` false) it stays
/// inline, the closer there being strictly `/)`. A slash in the body
/// escapes.
pub(crate) fn regex_literal(pat: &str, mods: bool) -> String {
    let split = || {
        let rest = pat.strip_prefix("(?")?;
        let k = rest.find(')')?;
        let flags = &rest[..k];
        (!flags.is_empty() && flags.chars().all(|c| matches!(c, 'i' | 'm' | 's' | 'x')))
            .then(|| (flags.to_string(), rest[k + 1..].to_string()))
    };
    let (flags, body) = if mods { split() } else { None }.unwrap_or_default_with(pat);
    format!("(/{}/{})", body.replace('/', "\\/"), flags)
}

trait OrPat {
    fn unwrap_or_default_with(self, pat: &str) -> (String, String);
}
impl OrPat for Option<(String, String)> {
    fn unwrap_or_default_with(self, pat: &str) -> (String, String) {
        self.unwrap_or_else(|| (String::new(), pat.to_string()))
    }
}

/// A crosslink label selection in its parentheses: the conjuncts
/// joined by `&&`, a conjunct of several alternatives by `||` in
/// its own parentheses, a negated alternative led by `!`.
pub(crate) fn labels(clauses: &[crate::syntax::ast::LabelClause]) -> String {
    let clause = |c: &crate::syntax::ast::LabelClause| -> String {
        c.alts
            .iter()
            .map(|a| {
                // a regex designator stands bare inside the algebra
                let m = match &a.matcher {
                    Matcher::Regex(r) => format!("/{}/", r.as_str().replace('/', "\\/")),
                    m => matcher(m),
                };
                format!("{}{}", if a.neg { "!" } else { "" }, m)
            })
            .collect::<Vec<_>>()
            .join(" || ")
    };
    let body = if clauses.len() == 1 {
        clause(&clauses[0])
    } else {
        clauses
            .iter()
            .map(|c| {
                if c.alts.len() > 1 {
                    format!("({})", clause(c))
                } else {
                    clause(c)
                }
            })
            .collect::<Vec<_>>()
            .join(" && ")
    };
    format!("({body})")
}

pub(crate) fn matcher(m: &Matcher) -> String {
    match m {
        Matcher::Name(n) => name_text(n),
        Matcher::Glob(g) => g.glob().glob().to_string(),
        Matcher::Regex(r) => regex_literal(r.as_str(), false),
        Matcher::Any => "*".to_string(),
        Matcher::Dot => ".".to_string(),
    }
}

/// A CNF trait literal (`name` / `!name`): the negation mark stays
/// bare; the name quotes when it would not lex back as one name
/// token (a trait named "my trait" must reprint as `<'my trait'>`).
/// The bare set is the lexer's name characters — wider than
/// [`name_text`]'s, since `<*>`-style wildcards are bare traits.
fn trait_lit(lit: &str) -> String {
    // bare when every colon-joined segment is a bare name (the
    // segment wildcards `.` and `*` included): `tag:pandas`,
    // `tag:.`, `*:draft`; an empty segment or any other sign
    // quotes the whole literal
    let quote = |n: &str| {
        let bare = !n.is_empty()
            && n.split(':').all(|seg| {
                !seg.is_empty()
                    && seg
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+'))
            });
        if bare {
            n.to_string()
        } else {
            crate::value::quarb_string(n)
        }
    };
    match lit.strip_prefix('!') {
        Some(name) => format!("!{}", quote(name)),
        None => quote(lit),
    }
}

/// A name in a query's canonical text, quoted when it does not lex
/// as a bare name. The canonical text is the stricter writer: beside
/// what the parser reads as a bare step it keeps to letters, digits
/// and `. - _ + ·`, and quotes a name that opens with a dot.
/// A list column's name as it stands after the list sigil: bare,
/// `:@marks`, or quoted, `:@"my tags"`
/// ([`crate::syntax::ast::bare_after_list_sigil`]). The bare names
/// are fewer than a step's: a dot ends the name there.
pub(crate) fn list_name_text(n: &str) -> String {
    match crate::syntax::ast::bare_after_list_sigil(n) {
        true => n.to_string(),
        false => crate::value::quarb_string(n),
    }
}

pub(crate) fn name_text(n: &str) -> String {
    // a name expansion prints as written (design paper: the
    // quasiquote)
    if let Some((_, t)) = crate::syntax::ast::name_hole(n) {
        return format!("${{{t}}}");
    }
    let bare = !n.is_empty()
        && n.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '·'))
        && !n.starts_with('.')
        // The characters allow more than a bare step spells:
        // `/"a--b"/x` was written back as `/a--b/x`, which reads as
        // an edge; `/"5_km"/x` as `/5_km/x`, which reads as one step
        // named "5_km/x"; `/"_"/x` as `/_/x`, which does not parse.
        // A name of letters and digits alone is spelled bare; any
        // other is asked of the parser.
        && (n.chars().all(char::is_alphanumeric) || crate::bare_step_spells(n));
    if bare {
        n.to_string()
    } else {
        crate::value::quarb_string(n)
    }
}

/// A name of the DATA as a path step writes it, so that the step
/// reads back as that name (spec: Data Provenance, `:path`: "quoted
/// where a bare step would not spell it"): bare wherever the parser
/// reads the bare step as that one name ([`crate::bare_step_spells`],
/// the rule itself and nothing narrower), in quotes otherwise. So a
/// kaiv array is `/@hosts/0` and a directory's `/.git/config`, as a
/// query writes them, and `/"shelf name"`, `/"x:y"`, `/"5_km"` take
/// the quotes. A name that a source holds is never an expansion,
/// whatever it looks like.
pub(crate) fn written_name(n: &str) -> String {
    // (the rule asks the lexer and the parser, and a path asks it of
    // every step: a name is asked once a thread, and one of letters
    // and digits alone never, which the parser reads bare always)
    thread_local! {
        static WRITTEN: std::cell::RefCell<std::collections::HashMap<String, String>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    if !n.is_empty() && n.chars().all(|c| c.is_alphanumeric()) {
        return n.to_string();
    }
    if let Some(held) = WRITTEN.with(|w| w.borrow().get(n).cloned()) {
        return held;
    }
    let written = if crate::bare_step_spells(n) {
        n.to_string()
    } else {
        crate::value::quarb_string(n)
    };
    WRITTEN.with(|w| {
        let mut w = w.borrow_mut();
        // (a source of a million distinct names does not grow the
        // memo without end)
        if w.len() >= 4096 {
            w.clear();
        }
        w.insert(n.to_string(), written.clone());
    });
    written
}

/// A projection key. Like [`name_text`], but also quotes the
/// predicate keywords `and`/`or`/`not`: `opt_projection_name` refuses
/// them unquoted (a bare `::and` is the default projection followed by
/// the connective keyword), so a field with one of those names must
/// reprint quoted (`::'and'`) to round-trip.
fn proj_name(k: &str) -> String {
    if matches!(k, "and" | "or" | "not") {
        crate::value::quarb_string(k)
    } else {
        name_text(k)
    }
}

pub(crate) fn projection(p: &Projection) -> String {
    match p {
        Projection::Property(None) => "::".to_string(),
        Projection::Property(Some(k)) => format!("::{}", proj_name(k)),
        Projection::CoreMeta(k) => format!(":{}", proj_name(k)),
        Projection::AdapterMeta(k) => format!(":::{}", proj_name(k)),
    }
}

pub(crate) fn predicate(p: &Predicate) -> String {
    match p {
        Predicate::Index(n) => format!("[{n}]"),
        Predicate::Range(from, to, stride) => format!("[{}]", range_text(*from, *to, *stride)),
        Predicate::Expr(e) => format!("[{}]", pred_expr(e)),
        Predicate::Positions(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|p| predicate(p).trim_matches(['[', ']']).to_string())
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Predicate::Computed(o) => format!("[{}]", operand(o)),
        Predicate::RangeForm(a, b) => format!("[{}..{}]", bound(a), bound(b)),
    }
}

/// A range of ordinals as the brackets write it: `2..4`, `..3`,
/// `5..1..-2`.
fn range_text(from: Option<i64>, to: Option<i64>, stride: Option<i64>) -> String {
    let end = |v: Option<i64>| v.map(|v| v.to_string()).unwrap_or_default();
    match stride {
        Some(s) => format!("{}..{}..{s}", end(from), end(to)),
        None => format!("{}..{}", end(from), end(to)),
    }
}

fn bound(b: &crate::syntax::ast::Bound) -> String {
    use crate::syntax::ast::Bound;
    match b {
        Bound::Open => String::new(),
        Bound::Int(n) => n.to_string(),
        Bound::Param(p) => format!("${p}"),
    }
}

pub(crate) fn pred_expr(e: &PredExpr) -> String {
    match e {
        // A connective chain is left-associative, so a left operand
        // of the same connective needs no parentheses: `a || b || c`
        // prints as written.
        PredExpr::Or(a, b) => {
            let left = match a.as_ref() {
                PredExpr::Or(..) => pred_expr(a),
                _ => pred_term(a),
            };
            format!("{left} || {}", pred_term(b))
        }
        PredExpr::And(a, b) => {
            let left = match a.as_ref() {
                PredExpr::And(..) => pred_expr(a),
                _ => pred_term(a),
            };
            format!("{left} && {}", pred_term(b))
        }
        // `!` binds tightest, to the atom after it: a negated
        // comparison or connective prints with its parentheses so
        // the text re-parses as written, and so does negated
        // arithmetic (`!(::n + 1)`: printed bare, `!::n + 1` reads
        // as the negation of `::n`, with one added).
        PredExpr::Not(a) => match a.as_ref() {
            PredExpr::Truthy(Operand::Arith { .. } | Operand::Concat { .. }) => {
                format!("!{}", parens(&pred_expr(a)))
            }
            PredExpr::Truthy(_) | PredExpr::Not(_) => format!("!{}", pred_expr(a)),
            _ => format!("!{}", parens(&pred_expr(a))),
        },
        PredExpr::Compare(l, op, r, _) => {
            // a side that is a coalescence keeps its parentheses: `??`
            // holds looser than a comparison, so `(::m ?? "-") = "-"`
            // printed as `::m ?? "-" = "-"`, which does not read back
            // (met by the corpus of 2026-11-10)
            let side = |o: &Operand| held(o, ARITH);
            // Ruling #33: the canonical spelling of a literal
            // substring test is the pattern form — `*= "x"` prints
            // as `== *"x"*`. A dynamic right operand keeps `*=`
            // (patterns are literal syntax only).
            // The negative follows it: `!*= "x"` prints as
            // `!== *"x"*` (ruling 2026-11-23).
            if matches!(op, CmpOp::Contains | CmpOp::NotContains)
                && let Operand::Lit(Value::Str(t)) = r
            {
                let pat =
                    Operand::Pattern(vec![PatSeg::Star, PatSeg::Lit(t.clone()), PatSeg::Star]);
                let eq = if matches!(op, CmpOp::Contains) {
                    "=="
                } else {
                    "!=="
                };
                return format!("{} {} {}", side(l), eq, operand(&pat));
            }
            // A pattern literal is a pattern comparison however it
            // was spelled (`= *"x"*` is heritage): `==` / `!==`.
            if let Operand::Pattern(_) = r
                && matches!(op, CmpOp::Eq | CmpOp::Ne)
            {
                let eq = if matches!(op, CmpOp::Eq) { "==" } else { "!==" };
                return format!("{} {} {}", side(l), eq, operand(r));
            }
            // A match's literal pattern prints as `== (/x/i)` /
            // `!== (/x/i)`; a dynamic pattern (a non-literal right
            // operand) prints its operand.
            if matches!(op, CmpOp::Match | CmpOp::NotMatch)
                && let Operand::Lit(Value::Str(t)) = r
            {
                return format!("{} {} {}", side(l), op.symbol(), regex_literal(t, true));
            }
            format!("{} {} {}", side(l), op.symbol(), side(r))
        }
        // (a chain's operands and a bare condition keep the
        // parentheses of a coalescence, as a comparison's sides do:
        // `(1 < (null ?? 2) < 3)` printed `1 < null ?? 2 < 3`, which
        // answers otherwise, and `[(::zz ?? ::n)]` printed a bracket
        // that is not read)
        PredExpr::Chain(operands, ops, _) => {
            let mut out = held(&operands[0], ARITH);
            for (op, o) in ops.iter().zip(&operands[1..]) {
                out.push(' ');
                out.push_str(op.symbol());
                out.push(' ');
                out.push_str(&held(o, ARITH));
            }
            out
        }
        PredExpr::Truthy(o) => held(o, ARITH),
    }
}

/// A sub-expression of a connective: parenthesized when it is itself
/// a binary connective, so precedence survives the round-trip.
/// `!` binds tightest, so a negation never needs wrapping.
fn pred_term(e: &PredExpr) -> String {
    match e {
        PredExpr::Or(..) | PredExpr::And(..) => parens(&pred_expr(e)),
        _ => pred_expr(e),
    }
}

/// `inner` in parentheses — with a space after the opening one
/// when the text starts with a lone `:` or `;` (a register field
/// `:name`, a shell word), since `(:name` is the rounded sibling
/// step and `(;…)` the shell literal to the lexer; `(::` lexes as
/// itself.
fn parens(inner: &str) -> String {
    if needs_gap(inner) {
        format!("( {inner})")
    } else {
        format!("({inner})")
    }
}

fn needs_gap(inner: &str) -> bool {
    (inner.starts_with(':') && !inner.starts_with("::"))
        || (inner.starts_with(';') && !inner.starts_with(";;"))
        // a group that opens with a negated group: `((!` opens the
        // node-id anchor (`[( (!::x) ?? true)]` printed without the
        // space did not read back)
        || inner.starts_with("(!")
        || path_before_a_regex(inner)
}

/// A path that opens a parenthesis with a regex literal anywhere
/// after it: `(/` to the regex's own `/)` would lex as one regex
/// literal, and a space after the parenthesis keeps the path a
/// path. (The rule stood in the piped operand's arm alone and looked
/// at its head: a comparison, a null default, a concatenation, a
/// conditional, a command's expression and a path group over such a
/// path printed without the space and did not read back. The review
/// of 2026-12-17, syntax B10.) The parentheses written by hand ask
/// this alone, so their canonical text moves nowhere else.
fn path_before_a_regex(inner: &str) -> bool {
    inner.starts_with('/') && inner.contains("/)")
}

/// `#(--width=3)` / `#(--header=@(a; b; c))` — the reshape's
/// option, long, the header's names bare.
fn reshape_text(call: &crate::syntax::ast::FnCall) -> String {
    let index = call.args.iter().find_map(|a| match a {
        Arg::Opt {
            name,
            value: Some(v),
        } if name == "--index" => Some(format!("--index={}", operand(v))),
        _ => None,
    });
    let main = call.args.iter().find(|a| !matches!(a, Arg::Opt { .. }));
    let head = match main {
        Some(Arg::Lit(Value::List(names))) => Some(format!(
            "--header=@({})",
            names
                .iter()
                .map(|n| match n {
                    p @ Value::Projection { .. } => p.to_quarb(),
                    n => name_text(&n.to_string()),
                })
                .collect::<Vec<_>>()
                .join("; ")
        )),
        Some(Arg::Lit(v)) => Some(format!("--width={}", v.to_quarb())),
        Some(_) => return fn_call(call),
        None => None,
    };
    // `--name=word` — the header's name (draft 166), bare where a word
    let name = call.args.iter().find_map(|a| match a {
        Arg::Opt {
            name,
            value: Some(Operand::Lit(Value::Str(s))),
        } if name == "--name" => Some(format!("--name={}", name_text(s))),
        _ => None,
    });
    // every other option as any call prints its options: `-a`,
    // `--cast`, `--null`, `--locale`, `--autounits`, `--slugs`,
    // `--units` and the scoped ones were dropped, so
    // `#(--autounits; --slugs)` printed as `#()`, an empty table, and
    // two quarqs differing in an option compared equal
    // (a string value quoted: the reshape's options read no bare
    // word, `--locale=de` is "'de' is not a command" there)
    let option = |a: &Arg| match a {
        Arg::Opt {
            name,
            value: Some(Operand::Lit(Value::Str(s))),
        } => format!("{name}={}", crate::value::quarb_string(s)),
        other => arg_text(other),
    };
    let rest = call.args.iter().filter_map(|a| match a {
        Arg::Opt { name, .. } if name != "--index" && name != "--name" => Some(option(a)),
        Arg::Opt {
            name,
            value: Some(v),
        } if name == "--name" && !matches!(v, Operand::Lit(Value::Str(_))) => Some(option(a)),
        _ => None,
    });
    let parts: Vec<String> = head
        .into_iter()
        .chain(index)
        .chain(name)
        .chain(rest)
        .collect();
    format!("#({})", parts.join("; "))
}

/// The canonical text of one operand form (macro argument splicing
/// and the expansion arbor's `::form` property).
pub(crate) fn operand_text(o: &Operand) -> String {
    operand(o)
}

pub(crate) fn operand(o: &Operand) -> String {
    // as deep as a flat chain is long: the stack grows where it runs
    // short (see `eval_operand`)
    stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || operand_in(o))
}

fn operand_in(o: &Operand) -> String {
    match o {
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => {
            let head = operand(scrutinee);
            let gap = if needs_gap(&head) { " " } else { "" };
            let mut out = format!("({gap}{head} ?=");
            for (test, regex, result) in arms {
                if *regex {
                    let Operand::Lit(Value::Str(pat)) = test else {
                        unreachable!("regex arms hold their pattern literal");
                    };
                    out.push(' ');
                    out.push_str(&regex_literal(pat, true));
                } else {
                    out.push_str(&format!(" {}", operand(test)));
                }
                out.push_str(&format!(" ? {} :", operand(result)));
            }
            out.push_str(&format!(" {})", operand(other)));
            out
        }
        Operand::Rel {
            steps,
            projection: p,
            anchor: a,
        } => {
            let mut out = String::new();
            if !universal_head(a, steps) {
                out.push_str(&anchor_before(a, steps));
            }
            for e in steps {
                glue(&mut out, &elem(e));
            }
            if let Some(p) = p {
                out.push_str(&projection(p));
            }
            out
        }
        Operand::Lit(v) => literal(v),
        // The canonical tight spelling: stars outside the quotes,
        // no whitespace inside the chain.
        Operand::Pattern(segs) => segs
            .iter()
            .map(|seg| match seg {
                PatSeg::Star => "*".to_string(),
                PatSeg::Lit(t) => literal(&Value::Str(t.clone())),
            })
            .collect::<String>(),
        Operand::Arith { op, left, right } => {
            format!(
                "{} {} {}",
                arith_term(left, *op, false),
                op.symbol(),
                arith_term(right, *op, true)
            )
        }
        // The concatenation stands at the additive level: a looser
        // operand under it is parenthesized, and so is one of the
        // same level on its right (the parse is left-associative).
        Operand::Concat { mode, left, right } => format!(
            "{} {} {}",
            arith_term(left, ArithOp::Add, false),
            mode.symbol(),
            arith_term(right, ArithOp::Add, true)
        ),
        Operand::Row(items) => {
            let inner: Vec<String> = items
                .iter()
                .map(|(n, e)| match n {
                    Some(n) => format!("{} = {}", n.written(), held_body(e, ITEM)),
                    None => held_body(e, ITEM),
                })
                .collect();
            format!("%({})", inner.join("; "))
        }
        Operand::Desc(inner) => format!("-{}", held(inner, UNARY)),
        // (the name as a projection spells it anywhere: it printed
        // bare whatever it held, `$.x::a b`)
        Operand::Through {
            base,
            projection: read,
        } => format!("{}{}", held(base, POSTFIX), projection(read)),
        Operand::Spread(inner) => format!("{}...", held(inner, POSTFIX)),
        // the item the star leaves out, the minus glued to its colon
        Operand::MinusItem { name, list: false } => format!("-:{}", name_text(name)),
        Operand::MinusItem { name, list: true } => format!("-:@{}", list_name_text(name)),
        // `:Fare@{:Pclass}[-1]` — the windowed read: the selector,
        // then the span, each where it is written
        Operand::WindowedRead { column, keys, span } => {
            let selector = match keys.is_empty() {
                true => String::new(),
                false => format!("{{{}}}", row_fold_selector(keys)),
            };
            let span = span
                .as_ref()
                .map_or_else(String::new, |s| format!("[{}]", s.spelling()));
            format!(":{}@{selector}{span}", name_text(column))
        }
        // `v&$.f`, `v&$.f!`, `v&$.f!!` — the glued recall
        Operand::Apply { base, reg: r, shot } => {
            let b = held(base, POSTFIX);
            let suffix = match shot {
                Some(true) => "!!",
                Some(false) => "!",
                None => "",
            };
            format!("{b}&{}{}", reg(r), suffix)
        }
        Operand::Projected { base, shape } => {
            let b = held(base, POSTFIX);
            match shape {
                // a key held after two or three colons: a regula and
                // an interpolated name stand as written, anything
                // else in its parentheses
                crate::syntax::ast::ProjShape::Key { level, key } => {
                    let colons = if *level == 2 { "::" } else { ":::" };
                    match &**key {
                        Operand::Recall(_) | Operand::Interp(_) => {
                            format!("{b}{colons}{}", operand(key))
                        }
                        other => format!("{b}{colons}({})", operand(other)),
                    }
                }
                crate::syntax::ast::ProjShape::Value(v) => match &**v {
                    Operand::List(_) | Operand::Recall(_) => format!("{b}:{}", operand(v)),
                    // the record shape prints as the constructor it
                    // was written as, on its base. The bare form,
                    // `| %(:a; :b)`, the pipe spelling of `$_:%(:a;
                    // :b)` (ruling 2026-11-01), is the whole command
                    // alone and is printed by `command`: inside an
                    // expression the bare text read back as a row
                    // (`$_:%(:a) * 2` printed `%(:a) * 2`, which does
                    // not parse).
                    // A record with no projection among its items
                    // keeps the parenthesis it was written in,
                    // `v:(%(n = count))`: bare after the colon it is
                    // the record after the pipe (AS204), the
                    // constructor on the value as a whole, where the
                    // projection operator reads each item of a list
                    // of records.
                    Operand::Piped { expr, commands }
                        if matches!(**expr, Operand::Topic)
                            && let [Command::Func(c)] = commands.as_slice()
                            && c.name == "rec" =>
                    {
                        match has_projection_item(c) {
                            true => format!("{b}:%{}", record_args(c, "; ")),
                            false => format!("{b}:(%{})", record_args(c, "; ")),
                        }
                    }
                    other => format!("{b}:({})", operand(other)),
                },
                crate::syntax::ast::ProjShape::Columns {
                    items,
                    index,
                    autoindex,
                    casts,
                } => format!(
                    "{b}:#({})",
                    items
                        .iter()
                        .map(|(k, o)| match k {
                            // (a column's name as a key: `my col`
                            // printed bare)
                            Some(k) => {
                                format!(
                                    "{} = {}",
                                    crate::value::header_spelling(k, false),
                                    operand(o)
                                )
                            }
                            None => operand(o),
                        })
                        .chain(index.iter().map(|i| format!("--index={}", operand(i))))
                        .chain(autoindex.then(|| "-a".to_string()))
                        .chain(casts.iter().map(|c| format!("--cast={}", operand(c))))
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            }
        }
        Operand::Neg(inner) => format!("- {}", held(inner, UNARY)),
        // a deprecated doubled form is written as the operand it
        // reads; the braces around it choose the form
        Operand::Doubled { inner, .. } => operand(inner),
        // the bare negation before an operator, as it was written
        Operand::Not(inner, _) => format!("!{}", held(inner, UNARY)),
        Operand::Gathered(inner) => operand(inner),
        Operand::Deref(inner) => format!("&{}", operand(inner)),
        Operand::Group(e) => parens(&pred_expr(e)),
        Operand::Recall(r) => reg(r),
        Operand::Topic => "$_".to_string(),
        Operand::Cursor => "_".to_string(),
        // The seed never stands alone in parsed text; a headless
        // body pipeline prints without it (see `body_text`).
        Operand::Seed => "$_".to_string(),
        // a field's name quoted where it is no bare name (`:"a b"`,
        // `:"Draught, m"`)
        Operand::Field { base, name, bare } => match **base {
            Operand::Topic if *bare => format!(":{}", name_text(name)),
            _ => format!(
                "{}:{}",
                read_base(base, held(base, POSTFIX)),
                name_text(name)
            ),
        },
        Operand::LabelIndex { base, labels } => {
            let base = spread_item(base).unwrap_or(base);
            format!(
                "{}[[{}]]",
                read_base(base, chain_base(base)),
                labels.iter().map(body_text).collect::<Vec<_>>().join("; ")
            )
        }
        // `:A<int>`; the bare trait body of `map` is the brackets alone
        // (a trait and a value's own field glue to what stands
        // before them, as the other postfixes do: `(1 ??
        // 2):%provenance:text` printed without its parentheses and
        // read the field of the 2)
        Operand::Typed { inner, typing } => match **inner {
            Operand::Topic => typing.spelling(),
            _ => format!("{}{}", held(inner, POSTFIX), typing.spelling()),
        },
        Operand::InUnit { inner, unit } => format!("{}<_{unit}>", held(inner, POSTFIX)),
        Operand::InOffset { inner, minutes } => format!(
            "{}<{}>",
            held(inner, POSTFIX),
            crate::value::offset_spelling(*minutes)
        ),
        // (a list read under its items' type, `:@marks<int>`: the
        // sigil says the list, the bracket the items)
        Operand::InType {
            inner,
            ty: crate::ColumnType::List(item),
            ..
        } if matches!(
            &**inner,
            Operand::ValueMeta { key, .. } if crate::syntax::ast::list_read_key(key).is_some()
        ) =>
        {
            format!("{}<{}>", held(inner, POSTFIX), item.trait_word())
        }
        Operand::InType { inner, ty, .. } => {
            format!("{}<{}>", held(inner, POSTFIX), ty.trait_word())
        }
        // (the list read of the topic's field stands bare, `:@marks`,
        // as the field's plain read does; a value's own layer keeps
        // its topic, `$_:@provenance`)
        Operand::ValueMeta { base, key }
            if matches!(**base, Operand::Topic)
                && crate::syntax::ast::list_read_key(key).is_some() =>
        {
            let plain = crate::syntax::ast::list_read_key(key).expect("a list read");
            format!(":@{}", list_name_text(plain))
        }
        Operand::ValueMeta { base, key } => {
            format!("{}:{key}", read_base(base, held(base, POSTFIX)))
        }
        Operand::PeerReg { at, reg: r } => match at {
            Some(at) => format!("{}:{}", operand(at), reg(r).trim_start_matches('$')),
            None => format!(":{}", reg(r).trim_start_matches('$')),
        },
        Operand::NamedCaptures => "%+".to_string(),
        Operand::List(items) => {
            let inner: Vec<String> = items.iter().map(|i| grouped(field_body(i, ITEM))).collect();
            format!("@({})", inner.join("; "))
        }
        Operand::Coalesce { left, right } => {
            // (a side prints headless, `cc ?? 0`; a head call with
            // operands is written with its input here too, since the
            // whole is read back in a parenthesis: `| round(1) ?? 0`
            // printed `| (round(1) ?? 0)`, which rounds 1)
            let side = |o: &Operand| match reads_the_pipe_with_operands(o)
                || head_chain_base(o).is_some()
            {
                true => operand(o),
                false => body_text(o),
            };
            format!("{} ?? {}", side(left), side(right))
        }
        Operand::Index { base, rows, cols } => {
            fn spec(s: &crate::syntax::ast::IndexSpec) -> String {
                match s {
                    crate::syntax::ast::IndexSpec::At(n) => n.to_string(),
                    crate::syntax::ast::IndexSpec::Range(a, b, s) => range_text(*a, *b, *s),
                    crate::syntax::ast::IndexSpec::Name(n) => literal(&Value::Str(n.clone())),
                    crate::syntax::ast::IndexSpec::List(items)
                    | crate::syntax::ast::IndexSpec::Coords(items) => {
                        items.iter().map(spec).collect::<Vec<_>>().join("; ")
                    }
                    // (a coalescence there keeps its parentheses:
                    // `[1 ?? 2]` is not read)
                    crate::syntax::ast::IndexSpec::Expr(o) => held(o, ARITH),
                    crate::syntax::ast::IndexSpec::Unit(u) => format!("<_{u}>"),
                    crate::syntax::ast::IndexSpec::Cond(e) => pred_expr(e),
                }
            }
            // (a spread answer the parser stood in a list prints as
            // the command it was written on, `words[1]`)
            let base = spread_item(base).unwrap_or(base);
            let read = read_base(base, chain_base(base));
            match cols {
                Some(c) => format!("{read}[{}; {}]", spec(rows), spec(c)),
                None => format!("{read}[{}]", spec(rows)),
            }
        }
        Operand::Range { from, to, step } => {
            // (a bound that is absent is the open side, written as
            // nothing: `..($.n)`)
            let bound = |e: &Option<Box<Operand>>| match e.as_deref() {
                None => String::new(),
                Some(Operand::Lit(Value::Int(n))) => n.to_string(),
                Some(other) => format!("({})", body_text(other)),
            };
            match step {
                Some(_) => format!("{}..{}..{}", bound(from), bound(to), bound(step)),
                None => format!("{}..{}", bound(from), bound(to)),
            }
        }
        Operand::RecordArray { header, rows } => {
            // (the header's names as keys, as the table literal
            // spells them: `my col` printed bare)
            let names: Vec<String> = header
                .iter()
                .map(|n| match n.parse::<f64>() {
                    Ok(_) => n.clone(),
                    Err(_) => crate::value::header_spelling(n, false),
                })
                .collect();
            let mut parts: Vec<String> = vec![format!("@({})", names.join("; "))];
            for row in rows {
                let inner: Vec<String> = row
                    .iter()
                    .map(|(n, e)| match n {
                        Some(n) => format!("{} = {}", n.written(), body_text(e)),
                        None => body_text(e),
                    })
                    .collect();
                parts.push(format!("%({})", inner.join("; ")));
            }
            format!("@%({})", parts.join("; "))
        }
        Operand::Table {
            header,
            declared,
            rows,
            levels,
            lists,
        } => {
            // A table shape nested in another constructor
            // (`%(t = #(::Name; ::Age))`) is read as a table with the
            // header its items name and their one row; it prints as
            // it was written. Printed as the literal, `#(@(Name;
            // Age); %(::Name; ::Age))`, it read back with the row's
            // items named, and the text settled only on the second
            // print. An unnamed item marks the shape: a written
            // literal's record row names every item.
            if let Some(h) = header
                && declared.iter().all(Option::is_none)
                && let [crate::syntax::ast::TableRow::Record(items)] = rows.as_slice()
                && items.len() == h.len()
                && items.iter().any(|(n, _)| n.is_none())
                && items.iter().zip(h).all(|((n, e), column)| {
                    n.as_ref()
                        .map(|n| n.text.as_str())
                        .or_else(|| crate::syntax::ast::auto_field_name(e))
                        == Some(column.as_str())
                })
            {
                let inner: Vec<String> = items
                    .iter()
                    .map(|(n, e)| match n {
                        Some(n) => format!("{} = {}", n.written(), held_body(e, ITEM)),
                        None => held_body(e, ITEM),
                    })
                    .collect();
                return format!("#({})", inner.join("; "));
            }
            let mut parts: Vec<String> = Vec::new();
            if let Some(h) = header {
                let names: Vec<String> = h
                    .iter()
                    .enumerate()
                    .map(|(j, n)| {
                        // a path of levels as written, any other name
                        // as a key: a name that is no bare word printed
                        // bare (`Time (HH:MM)`) and read back as
                        // something else
                        // (a number names its column by its text, and
                        // prints as the number it was written)
                        let raw = n;
                        let n = if n.parse::<f64>().is_ok() {
                            n.clone()
                        } else {
                            crate::value::header_spelling(n, *levels)
                        };
                        // a list column is written as its projector,
                        // the sigil on the name and the items' type
                        // in the bracket: `:@marks<int>`
                        // (a list column is written as its name
                        // behind the sigil, the trait on the name:
                        // `@marks<int>`, ruling AS234; the name as
                        // every name stands after the sigil)
                        if lists.get(j).copied().unwrap_or(false) {
                            let n = list_name_text(raw);
                            return match declared.get(j) {
                                Some(Some(crate::ColumnType::List(item))) => {
                                    format!("@{n}<{}>", item.trait_word())
                                }
                                _ => format!("@{n}"),
                            };
                        }
                        match declared.get(j) {
                            Some(Some(t)) => format!("{n}<{}>", t.trait_word()),
                            _ => n,
                        }
                    })
                    .collect();
                parts.push(format!("@({})", names.join("; ")));
            }
            for row in rows {
                parts.push(match row {
                    crate::syntax::ast::TableRow::List(items) => {
                        let inner: Vec<String> = items.iter().map(body_text).collect();
                        format!("@({})", inner.join("; "))
                    }
                    crate::syntax::ast::TableRow::Record(items) => {
                        let inner: Vec<String> = items
                            .iter()
                            .map(|(n, e)| match n {
                                // (a quoted key prints in its
                                // quotes: its marker was once printed
                                // raw, a NUL byte in the text)
                                Some(n) => format!("{} = {}", n.written(), body_text(e)),
                                None => body_text(e),
                            })
                            .collect();
                        format!("%({})", inner.join("; "))
                    }
                });
            }
            format!("#({})", parts.join("; "))
        }
        Operand::Now => "now()".to_string(),
        Operand::Edge { projection: p } => match p {
            Some(p) => format!("$-{}", projection(p)),
            None => "$-".to_string(),
        },
        Operand::Edges { projection: p } => match p {
            Some(p) => format!("@-{}", projection(p)),
            None => "@-".to_string(),
        },
        Operand::Topics => "@_".to_string(),
        Operand::Positions { projection: p } => match p {
            Some(p) => format!("@@_{}", projection(p)),
            None => "@@_".to_string(),
        },
        Operand::Matrix {
            node: false,
            full: false,
        } => "#.".to_string(),
        Operand::Matrix {
            node: false,
            full: true,
        } => "#.*".to_string(),
        Operand::Matrix {
            node: true,
            full: false,
        } => "##.".to_string(),
        Operand::Matrix {
            node: true,
            full: true,
        } => "##.*".to_string(),
        Operand::CtxTable => "#_".to_string(),
        // A call with operands that reads the seed (a call in head
        // position, `r = round(1)`, `| round(1) + 1`) is written
        // bare where it is a whole body (`body_text`). Inside an
        // expression its parentheses alone would make it the call
        // form on reading, `(round(1))` being 1 rounded, so the
        // input is written out: `($_ | round(1))`. A library's or an
        // environment's call in head position
        // (`| sh:tr(a-z; A-Z) ++ "!"`, `up = sh:tr(a-z; A-Z) ++ "!"`)
        // is written so too: read in a parenthesis its first operand
        // would fill the slot, `(sh:tr(a-z; A-Z))` handing the
        // program `a-z`.
        Operand::Piped { commands, .. } if reads_the_pipe_with_operands(o) => {
            format!(
                "($_ {})",
                commands.iter().map(command).collect::<Vec<_>>().join(" ")
            )
        }
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Seed) => {
            parens(&headless(commands))
        }
        // `value:::key` — the glued descriptor (draft 166)
        Operand::Piped { expr, commands }
            if let [
                Command::Expr(Operand::Rel {
                    steps,
                    projection: Some(Projection::AdapterMeta(key)),
                    anchor: crate::pipeline::Anchor::Current,
                }),
            ] = commands.as_slice()
                && steps.is_empty()
                && !matches!(**expr, Operand::Seed) =>
        {
            format!("{}:::{key}", operand(expr))
        }
        // the path, and each read glued to it as it was written:
        // the read's own text is a command on the topic (`$_[2]`,
        // `:year`), and the glued spelling leaves the topic out
        Operand::RelRead { rel, reads } => {
            let mut text = operand(rel);
            for read in reads {
                let read = command(read);
                let read = read.strip_prefix("| ").unwrap_or(&read);
                text.push_str(read.strip_prefix("$_").unwrap_or(read));
            }
            text
        }
        // A reducer's call, `count(/rows/*)`, `join(::tags; "+")`:
        // the call it was written as. Its first operand is gathered
        // into one list for the command, which the pipe form does
        // not say of a path: printed `(/rows/* | count)` it read
        // back as a count on each node, 1 for every thread where the
        // call answers their number.
        Operand::Piped { expr, commands }
            if let Operand::Gathered(first) = expr.as_ref()
                && let [Command::Func(call)] = commands.as_slice() =>
        {
            let half = fn_call(call);
            let rest = half
                .strip_prefix(call.name.as_str())
                .and_then(|r| r.strip_prefix('('))
                .and_then(|r| r.strip_suffix(')'))
                .unwrap_or("");
            match rest {
                "" => format!("{}({})", call.name, operand(first)),
                rest => format!("{}({}; {rest})", call.name, operand(first)),
            }
        }
        Operand::Piped { expr, commands } => {
            // (a thread filter right after a written list kept the
            // plain pipe it was written with here, since its
            // canonical form was refused there and the plain one was
            // not; both are refused now, ruling 2026-11-24)
            let tail: Vec<String> = commands.iter().map(command).collect();
            let head = operand(expr);
            // a path that opens the parentheses and holds a regex
            // would lex as one regex literal from `(/` to the regex's
            // own `/)`: a space after the parenthesis keeps the path
            // a path
            // (the regex may stand in the tail: the whole text is
            // asked)
            let inner = format!("{head} {}", tail.join(" "));
            let gap = if path_before_a_regex(&inner) { " " } else { "" };
            format!("({gap}{inner})")
        }
        Operand::Cond { cond, then, other } => {
            let inner = format!(
                "{} ? {} : {}",
                pred_expr(cond),
                operand(then),
                operand(other)
            );
            let gap = if path_before_a_regex(&inner) { " " } else { "" };
            format!("({gap}{inner})")
        }
        Operand::ThreadOrdinal => "$THREAD".to_string(),
        Operand::GroupOrdinal => "$thread".to_string(),
        Operand::ThreadCount => "$NTHREADS".to_string(),
        Operand::GroupCount => "$nthreads".to_string(),
        Operand::LocalOrdinal => "$ord".to_string(),
        Operand::WalkFact { fact, level } => fact.spelling(*level),
        Operand::StepsTaken => "$STEPS".to_string(),
        Operand::Param(name) => format!("${name}"),
        Operand::Hole(h) => format!("${{{}}}", h.text),
        Operand::Capture(n) => format!("${n}"),
        // The outer-scope wrapper prefixes one more `$` to the inner
        // spelling (`$.x` → `$$.x`).
        // Each `Outer` wrap adds one `$`. Thread-scope inners
        // (`$.name`, `$_`) already start with a dollar; the node
        // form (`::prop`, `/child::x`) needs the full `$$` spelled.
        // `$$_` is the driver; its register `$$_.name`, its node
        // form `$$_::prop` / `$$_/kid`; one `$` more per scope out.
        // `_` — the invoking position, projected or navigated.
        Operand::Invoking(inner) => format!("$$__{}", operand(inner)),
        Operand::Position(inner) => format!("$$_{}", operand(inner)),
        Operand::Driver(inner) => format!("$$0{}", operand(inner)),
        // An interpolated string reprints double-quoted, with its
        // escapes restored and each hole's expression unparsed.
        Operand::Interp(segs) => {
            // what the braces hold where the body is one name: a
            // regula in the dot form, by name or by ordinal
            // (`${.n:-none}`, `${.2}`), a parameter and an accessor's
            // word without their dollar (`${col}`, `${THREAD}`);
            // anything else as it is. A deprecated doubled form is
            // the name it reads.
            fn named(e: &Operand) -> &Operand {
                match e {
                    Operand::Doubled { inner, .. } => inner,
                    other => other,
                }
            }
            fn in_braces(e: &Operand) -> Option<String> {
                let written = operand(e);
                let lone = match e {
                    Operand::Recall(RegRef::Named(_) | RegRef::Index(_) | RegRef::Top) => {
                        written.starts_with("$.")
                    }
                    Operand::Param(_)
                    | Operand::ThreadOrdinal
                    | Operand::GroupOrdinal
                    | Operand::ThreadCount
                    | Operand::GroupCount
                    | Operand::LocalOrdinal
                    | Operand::StepsTaken
                    | Operand::WalkFact { .. } => written.starts_with('$'),
                    _ => false,
                };
                lone.then(|| written[1..].to_string())
            }
            let braced = |e: &Operand| {
                let e = named(e);
                in_braces(e).unwrap_or_else(|| operand(e))
            };
            let mut out = String::from("\"");
            for (at, seg) in segs.iter().enumerate() {
                match seg {
                    InterpSeg::Text(t) => {
                        for c in t.chars() {
                            if matches!(c, '"' | '\\' | '$') {
                                out.push('\\');
                            }
                            out.push(c);
                        }
                    }
                    // A regula, the topic and an accessor are written
                    // without braces where the text after them does
                    // not run into the name (the lexer says where the
                    // name ends); a regula that needs its braces takes
                    // the dot form inside them. The deprecated doubled
                    // form, `${$.n}`, is the regula it reads: one
                    // expansion has one canonical spelling, and the
                    // lens shows its writer the form that replaces
                    // theirs. (It printed as it was written, so two
                    // quarqs that differed in that alone were two
                    // sources; lang's remark on pin 53.)
                    InterpSeg::Expr(e) => {
                        let e = named(e);
                        let written = operand(e);
                        let after: String = match segs.get(at + 1) {
                            Some(InterpSeg::Text(t)) => t.chars().take(2).collect(),
                            _ => String::new(),
                        };
                        let chars: Vec<char> = written.chars().chain(after.chars()).collect();
                        let whole = written.chars().count();
                        let bare = matches!(
                            crate::syntax::lexer::bare_expansion(&chars, 0),
                            Some((hole, end))
                                if end == whole && (hole == written || hole == written[1..])
                        );
                        if bare {
                            out.push_str(&written);
                        } else {
                            // (a parameter is written in its braces:
                            // the printer does not know a
                            // definition's scope, and the braces
                            // read the same in every one)
                            out.push_str("${");
                            out.push_str(&in_braces(e).unwrap_or(written));
                            out.push('}');
                        }
                    }
                    InterpSeg::Strict(e, msg) => {
                        out.push_str("${");
                        out.push_str(&braced(e));
                        out.push_str(":?");
                        if let Some(m) = msg {
                            out.push_str(m);
                        }
                        out.push('}');
                    }
                    InterpSeg::Default(e, f) => {
                        out.push_str("${");
                        out.push_str(&braced(e));
                        out.push_str(":-");
                        out.push_str(&operand(f));
                        out.push('}');
                    }
                }
            }
            out.push('"');
            out
        }
        Operand::Ctx {
            index,
            steps,
            projection: p,
        } => {
            let mut out = match index {
                Some(k) => format!("$${k}"),
                // (the candidate: `$*` is retired, and the parser
                // builds the position for it)
                None => "$$_".to_string(),
            };
            for e in steps {
                glue(&mut out, &elem(e));
            }
            if let Some(p) = p {
                out.push_str(&projection(p));
            }
            out
        }
    }
}

/// An arithmetic sub-expression under `parent`: parenthesized
/// where the parse would group it otherwise — a looser operator
/// below a tighter one, or, on the right, the same precedence
/// (the parse is left-associative). A long left-leaning chain
/// `1 + 1 + 1 + …` therefore prints flat, within the nesting the
/// parser accepts.
fn arith_term(o: &Operand, parent: ArithOp, right: bool) -> String {
    let inner = strength(o);
    let outer = ARITH + arith_precedence(parent);
    if inner < outer || (right && inner == outer) {
        parens(&operand(o))
    } else {
        operand(o)
    }
}

/// How tightly an operand's text holds together, loosest first: the
/// coalescence, the additive forms (the concatenation with them),
/// the multiplicative ones, the unary minus, and everything else,
/// which is a primary or prints its own parentheses. The parser
/// strips the group around any of the first four; a context that
/// binds tighter puts it back ([`held`]). The printer knew this for
/// arithmetic under arithmetic alone, so `(1 ?? 2) * 3` printed as
/// `1 ?? 2 * 3`, which answers 1, `-(null ?? 5)` as `- null ?? 5`,
/// and `(@(1) ++ @(2))[2]` as `@(1) ++ @(2)[2]`.
fn strength(o: &Operand) -> u8 {
    match o {
        Operand::Coalesce { .. } => COALESCE,
        Operand::Arith { op, .. } => ARITH + arith_precedence(*op),
        Operand::Concat { .. } => ARITH + arith_precedence(ArithOp::Add),
        Operand::Neg(_) | Operand::Not(..) | Operand::Desc(_) => UNARY,
        Operand::Doubled { inner, .. } => strength(inner),
        _ => PRIMARY,
    }
}

const COALESCE: u8 = 1;
/// An item of a list, a row or a record: anything but a bare
/// coalescence, whose `??` the item's separator would not close.
const ITEM: u8 = 2;
const ARITH: u8 = 2;
const UNARY: u8 = 5;
/// What a postfix glues to: a field, an index, a projection, an
/// applied quarq.
const POSTFIX: u8 = 6;
const PRIMARY: u8 = 9;

/// `o` as it stands in a context that binds at `min`: parenthesized
/// where it holds together more loosely.
/// The text of a read's base, the read written glued after it. A
/// path that walks and projects keeps its parenthesis there,
/// `(//speech::cite)[3]`: glued to the projection the read would be
/// each node's own ([`Operand::RelRead`]), and the text must read
/// back as what it was.
fn read_base(base: &Operand, text: String) -> String {
    match base.reads_each_node() {
        true => parens(&operand(base)),
        false => text,
    }
}

fn held(o: &Operand, min: u8) -> String {
    if strength(o) < min {
        parens(&operand(o))
    } else {
        operand(o)
    }
}

/// [`held`] where a headless body prints headless (`body_text`): an
/// item, a value, an index's base.
fn held_body(o: &Operand, min: u8) -> String {
    if strength(o) < min {
        parens(&operand(o))
    } else {
        body_text(o)
    }
}

/// Whether an operand is a call with operands that reads the seed: a
/// call in head position (`r = round(1)`, `| round(1) + 1`, `up =
/// sh:tr(a-z; A-Z)`). A whole body prints it bare (`body_text`), and
/// inside an expression it is written with its input.
fn reads_the_pipe_with_operands(o: &Operand) -> bool {
    matches!(
        o,
        Operand::Piped { expr, commands }
            if matches!(**expr, Operand::Seed)
                && matches!(
                    commands.first(),
                    Some(Command::Func(call))
                        if call.args.iter().any(|a| !matches!(a, Arg::Opt { .. }))
                            && (!call.headless
                                || call.name.chars().all(|c| c.is_alphanumeric() || c == '_'))
                )
    )
}

/// Whether a record's call holds a projection among its items, as
/// the parser's look-ahead sees one (`projector_items_ahead`): an
/// item that opens with one colon or two, `:name`, `::prop`, the
/// rest `:*`. Such a record after a pipe or a colon is the projector
/// applied, and any other the constructor.
fn has_projection_item(call: &crate::syntax::ast::FnCall) -> bool {
    let mut i = 0;
    while i < call.args.len() {
        match &call.args[i] {
            Arg::Lit(Value::Str(_)) | Arg::Key(_) if i + 1 < call.args.len() => i += 2,
            item => {
                let text = arg_text(item);
                let opens = match text.strip_prefix("::") {
                    Some(rest) => !rest.starts_with(':'),
                    None => text.strip_prefix(':').is_some_and(|rest| {
                        rest.starts_with(|c: char| {
                            c.is_alphabetic() || matches!(c, '_' | '*' | '"')
                        })
                    }),
                };
                if opens {
                    return true;
                }
                i += 1;
            }
        }
    }
    false
}

/// [`held_body`] for the value of a record's field or of a list's
/// item, which may stand in head position. A library's or an
/// environment's call written bare there is the stage it would be
/// after the pipe (0.79), so one that takes its first operand for
/// its input (`headless`: it was written in a parenthesis, or in a
/// structure that follows no pipe) keeps a parenthesis, in which it
/// reads back as it was read: `up = (sh:tr($_; a-z; A-Z))`.
fn field_body(o: &Operand, min: u8) -> String {
    if takes_its_first_operand(o) {
        parens(&body_text(o))
    } else {
        held_body(o, min)
    }
}

/// Whether a whole body is a library's or an environment's call with
/// operands that was read in an operand position ([`field_body`]).
fn takes_its_first_operand(o: &Operand) -> bool {
    matches!(
        o,
        Operand::Piped { expr, commands }
            if matches!(**expr, Operand::Seed)
                && matches!(
                    commands.first(),
                    Some(Command::Func(call))
                        if call.headless
                            && crate::syntax::registry::split_env(&call.name).is_some()
                            && call.args.iter().any(|a| !matches!(a, Arg::Opt { .. }))
                )
    )
}

fn arith_precedence(op: ArithOp) -> u8 {
    match op {
        ArithOp::Add | ArithOp::Sub | ArithOp::Monus => 1,
        _ => 2,
    }
}

pub(crate) fn literal(v: &Value) -> String {
    match v {
        // The one string-literal rule, shared with the display form.
        Value::Str(s) => crate::value::quarb_string(s),
        // Null displays as empty text; as a literal it must spell
        // its keyword or the round-trip drops it.
        Value::Null => "null".to_string(),
        // A projector displays as its bare key (the text coercion);
        // as a literal it is spelled as written, `::a`, or the
        // round-trip reads a word.
        Value::Projection {
            ladder,
            key,
            typing,
        } => Value::projector_spelling(*ladder, key, typing.as_ref()),
        // A structure prints as the literal that reads back: its
        // display form, `12, 12` for `@(12; 12)`, read back as two
        // operands (the comma is separator sugar), and a record as
        // loose words.
        Value::List(_) | Value::Record(_) | Value::Table(_) => v.to_quarb(),
        other => other.to_string(),
    }
}

/// A stage's expression as the operator that opens the stage, the
/// topic left out (the user's ruling of 2026-12-09, IM25: "drop the
/// $_"): `| div 2`, `| * 2 + 1`, `| ++ "x"`, `| ?? 0`, `| > 3`,
/// `| > 3 ? "a" : "b"`. Until 0.79 the printer wrote the topic out,
/// `| $_ div 2`, and a comparison in parentheses, `| ($_ > 3)`.
///
/// `None` where the expression is no opener's: its left end is not
/// the bare topic, or the text without it would read back as another
/// tree. An arithmetic opener goes on at its own level alone, so
/// `$_ + 1 > 3`, a comparison over an arithmetic, keeps its
/// parentheses; a comparison opener compares the topic itself.
fn opener_text(e: &Operand) -> Option<String> {
    // the left end of an arithmetic or a concatenation, through
    // operators of those two kinds alone
    fn left_end(e: &Operand) -> &Operand {
        match e {
            Operand::Arith { left, .. } | Operand::Concat { left, .. } => left_end(left),
            other => other,
        }
    }
    // the first comparison of a condition, through its conjunctions
    fn first(p: &PredExpr) -> &PredExpr {
        match p {
            PredExpr::Or(l, _) | PredExpr::And(l, _) => first(l),
            other => other,
        }
    }
    let on_the_topic = |p: &PredExpr| match first(p) {
        PredExpr::Compare(l, ..) => matches!(l, Operand::Topic),
        PredExpr::Chain(operands, _, _) => matches!(operands.first(), Some(Operand::Topic)),
        _ => false,
    };
    let text = match e {
        Operand::Arith { .. } | Operand::Concat { .. } if matches!(left_end(e), Operand::Topic) => {
            operand(e)
        }
        Operand::Coalesce { left, .. } if matches!(**left, Operand::Topic) => operand(e),
        Operand::Group(cond) if on_the_topic(cond) => pred_expr(cond),
        // (the conditional prints in its own parentheses as an
        // operand: the stage writes it without them)
        Operand::Cond { cond, .. } if on_the_topic(cond) => {
            let text = operand(e);
            text.strip_prefix('(')
                .and_then(|t| t.strip_suffix(')'))
                .map(str::to_string)?
        }
        _ => return None,
    };
    text.strip_prefix("$_ ").map(str::to_string)
}

pub(crate) fn command(st: &Command) -> String {
    match st {
        // `s/pat/repl/mods` keeps its substitution spelling.
        Command::Func(call)
            if call.name == "s"
                && call.args.len() == 3
                && call.args.iter().all(|a| matches!(a, Arg::Lit(_))) =>
        {
            let lit = |a: &Arg| match a {
                Arg::Lit(v) => v.to_string(),
                _ => unreachable!("matched literals"),
            };
            // A literal `/` in the pattern or replacement must be
            // re-escaped as `\/`: the lexer unescaped `\/` to `/` when
            // it read the substitution, and a bare `/` would relex as a
            // section delimiter. The mods are `[a-z]` only — no escaping.
            format!(
                "| s/{}/{}/{}",
                lit(&call.args[0]).replace('/', "\\/"),
                lit(&call.args[1]).replace('/', "\\/"),
                lit(&call.args[2])
            )
        }
        // The sh command canonicalizes to its backtick sugar when it
        // has the sugarable shape (one literal or interpolated
        // command).
        Command::Func(call)
            if call.name == "sh"
                && call.args.len() == 1
                && matches!(
                    call.args[0],
                    Arg::Lit(Value::Str(_)) | Arg::Expr(Operand::Interp(_))
                ) =>
        {
            let mut out = String::from("| `");
            let escape = |out: &mut String, t: &str| {
                for c in t.chars() {
                    if matches!(c, '`' | '\\' | '$') {
                        out.push('\\');
                    }
                    out.push(c);
                }
            };
            match &call.args[0] {
                Arg::Lit(Value::Str(t)) => escape(&mut out, t),
                Arg::Expr(Operand::Interp(segs)) => {
                    for seg in segs {
                        match seg {
                            InterpSeg::Text(t) => escape(&mut out, t),
                            InterpSeg::Expr(e) => {
                                out.push_str("${");
                                out.push_str(&operand(e));
                                out.push('}');
                            }
                            InterpSeg::Strict(e, msg) => {
                                out.push_str("${");
                                out.push_str(&operand(e));
                                out.push_str(":?");
                                if let Some(m) = msg {
                                    out.push_str(m);
                                }
                                out.push('}');
                            }
                            InterpSeg::Default(e, f) => {
                                out.push_str("${");
                                out.push_str(&operand(e));
                                out.push_str(":-");
                                out.push_str(&operand(f));
                                out.push('}');
                            }
                        }
                    }
                }
                _ => unreachable!("guarded above"),
            }
            out.push('`');
            out
        }
        // `%(...)` is the record constructor's canonical spelling
        //; `rec` / `record` are its aliases.
        Command::Func(call) if is_record_call(&call.name) => {
            format!("| %{}", record_args(call, "; "))
        }
        // `| #(--width=3)` / `| #(--header=@(a; b; c))` — the
        // reshape, its option long, its header bare.
        Command::Func(call) if call.name == "#" && !call.args.is_empty() => {
            format!("| {}", reshape_text(call))
        }
        // `| [$.pos]` — the bracket command prints as its brackets
        // (the written ordinals `| [2]`, `| [2..4]` are retired and
        // no longer parse to it).
        Command::Func(call) if call.name == "[]" => format!(
            "| [{}]",
            call.args
                .iter()
                .map(|a| match a {
                    crate::syntax::ast::Arg::Lit(v) => literal(v),
                    crate::syntax::ast::Arg::Range(f, t) => format!(
                        "{}..{}",
                        f.map(|x| x.to_string()).unwrap_or_default(),
                        t.map(|x| x.to_string()).unwrap_or_default()
                    ),
                    crate::syntax::ast::Arg::Expr(e) => operand(e),
                    other => arg_text(other),
                })
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Command::Func(call) => format!("| {}", fn_call(call)),
        // `%%(...)`: the record sigil's enriched register view.
        Command::RecordWith(call) => format!("| %%{}", record_args(call, "; ")),
        // `.%(...)` / `.name%(...)`: the record push, sigil-spelled.
        Command::RecordPush {
            name,
            call,
            enriched,
        } => {
            let sigil = if *enriched { "%%" } else { "%" };
            format!(
                "| .{}{sigil}{}",
                name.as_deref().map(push_name).unwrap_or_default(),
                record_args(call, "; ")
            )
        }
        Command::Agg(call) if call.name == "#" && !call.args.is_empty() => {
            format!("@| {}", reshape_text(call))
        }
        Command::Agg(call) => format!("@| {}", fn_call(call)),
        Command::Spread { outer: false } => "| ...".to_string(),
        Command::Spread { outer: true } => "| ...?".to_string(),
        Command::Repeat {
            command: inner,
            min,
            max,
        } => {
            let quant = match max {
                Some(n) if n == min => format!("{{{min}}}"),
                Some(n) => format!("{{{min};{n}}}"),
                None => format!("{{{min};}}"),
            };
            format!("{}{quant}", command(inner))
        }
        Command::MapPipe(inner) => {
            let body = command(inner);
            let body = body
                .strip_prefix("@| ")
                .or_else(|| body.strip_prefix("| "))
                .unwrap_or(&body)
                .to_string();
            format!("$| {body}")
        }
        Command::Nav(b) => format!("| {}", branch(b)),
        // `.:name…` — the attaching push: the push it wraps, the
        // colon after the dot.
        Command::Attach { command: inner, .. } => command(inner).replacen("| .", "| .:", 1),
        Command::Push(None) => "| .".to_string(),
        Command::Push(Some(n)) => format!("| .{}", push_name(n)),
        Command::FieldsPush => "| .%".to_string(),
        Command::Subcontext { name, body } => match name {
            Some(n) => format!("| .{}({})", push_name(n), unparse(body)),
            None => format!("| .({})", unparse(body)),
        },
        // Only some operand spellings are self-delimiting after `|`
        // (the starts pipe_item's expression arms accept: a paren,
        // a quoted string, a projection, the `$` family, `@-`);
        // everything else — `(3)`, `(now())`, `(@*)`, `(^/a)` —
        // must keep parens, or the reparse reads it as a command
        // name. A bare PATH must keep parens too: unparenthesized
        // it would reparse as a navigation command.
        // A literal stands bare after a pipe (draft 164): `| 0`,
        // never `| (0)`, which is the rounded register.
        Command::Expr(e) => {
            // `| div 2`, `| > 3` — an operator that opens the stage
            // is written as it opens it, the topic left out
            if let Some(opener) = opener_text(e) {
                return format!("| {opener}");
            }
            let text = operand(e);
            // `| transpose[1]`, `| #[..3]` — a command with the
            // brackets written on it stands bare, as it was written
            if command_with_brackets(e) {
                return format!("| {}", bare_head_chain(e).unwrap_or(text));
            }
            // the projector on the topic, as the whole command,
            // prints bare
            if let Operand::Projected { base, .. } = e
                && matches!(**base, Operand::Topic)
                && let Some(bare) = text.strip_prefix("$_:")
                && bare.starts_with("%(")
            {
                return format!("| {bare}");
            }
            // and so does the record constructor on the topic,
            // `| $_:%(n = count)`, which is the record after the
            // pipe (AS204)
            if let Operand::Piped { expr, commands } = e
                && matches!(**expr, Operand::Seed)
                && let [record @ Command::Func(call)] = commands.as_slice()
                && is_record_call(&call.name)
            {
                return command(record);
            }
            // (the totals list, `@total`, stands bare as it is
            // written: it printed in parentheses)
            let delimited = text.starts_with(['(', '\'', '"', ':', ';', '$', '%', '_'])
                || text.starts_with("@-")
                || text.starts_with("@(")
                || matches!(e, Operand::Lit(_) | Operand::WalkFact { .. });
            if delimited {
                format!("| {text}")
            } else {
                // (a path here with a regex after it takes the
                // space that keeps it a path)
                let gap = if path_before_a_regex(&text) { " " } else { "" };
                format!("| ({gap}{text})")
            }
        }
        Command::ExprPush { name, expr } => match name {
            Some(n) => format!("| .{}({})", push_name(n), body_text(expr)),
            None => format!("| .({})", body_text(expr)),
        },
        // `| .n@(body)` / `| .n@{.x}(body)` — the aggregate push, the
        // sigil glued to the name, the partition's selector in braces
        // `@| .n(body)` — the aggregation pipe's push, one thread
        Command::AggPush {
            name,
            body,
            keep: false,
            ..
        } => match name {
            Some(n) => format!("@| .{}({})", push_name(n), body_text(body)),
            None => format!("@| .({})", body_text(body)),
        },
        Command::AggPush {
            name,
            body,
            regs,
            window,
            ..
        } => {
            let mut sel = if regs.is_empty() {
                String::new()
            } else {
                format!("{{{}}}", fold_selector(regs))
            };
            // `| .name@{sel}[span][cond](body)` — the windowed push
            if let Some(w) = window {
                sel.push_str(&format!("[{}]", w.span.spelling()));
                if let Some(cond) = &w.cond {
                    sel.push_str(&format!("[{}]", pred_expr(cond)));
                }
            }
            match name {
                Some(n) => format!("| .{}@{sel}({})", push_name(n), body_text(body)),
                None => format!("| .@{sel}({})", body_text(body)),
            }
        }
        Command::AggRecord { call, enriched } => format!(
            "@| {}{}",
            if *enriched { "%%" } else { "%" },
            record_args(call, "; ")
        ),
        Command::AggExpr(e) => {
            let text = operand(e);
            let delimited = text.starts_with(['(', '\'', '"', '$', '%', '#'])
                || text.starts_with("@(")
                || text.starts_with("@%(")
                || matches!(e, Operand::Lit(_));
            if delimited {
                format!("@| {text}")
            } else {
                format!("@| ({text})")
            }
        }
        Command::AggRecall(r) => format!("@| {}", reg(r)),
        Command::Select(p) => format!("@| {}", predicate(p)),
        // the thread filter prints in its canonical form whichever
        // pipe it was written after (ruling 2026-11-21: "make @| [...]
        // the canonical form … and accept | [...] as well")
        Command::Filter(e) => format!("@| [{}]", pred_expr(e)),
        Command::Recall(r) => format!("| {}", reg(r)),
        // `@|{.g} count` — the fold by a regula: the selector glued to
        // the pipe, the command as it prints after a bare `@|`
        Command::Fold {
            regs,
            command: inner,
        } => {
            let text = command(inner);
            let rest = text.strip_prefix("@| ").unwrap_or(&text);
            format!("@|{{{}}} {rest}", fold_selector(regs))
        }
        // `|{:k} count` — the fold over the rows: the selector glued
        // to the plain pipe, the command as it prints after a bare
        // `|` (a thread filter prints after `@|`, its canonical pipe,
        // and the parser refuses a bracket here, so none arrives)
        Command::RowFold {
            keys,
            command: inner,
        } => {
            let text = command(inner);
            let rest = text.strip_prefix("| ").unwrap_or(&text);
            format!("|{{{}}} {rest}", row_fold_selector(keys))
        }
        Command::Splice(r) => format!("| &{}", reg(r)),
        Command::SpliceAs { reg: r, shot } => {
            format!("| &{}{}", reg(r), if *shot { "!!" } else { "!" })
        }
        Command::Param { name, agg } => format!("{}${name}", if *agg { "@| " } else { "" }),
        Command::Hole { hole, agg } => {
            format!("{}${{{}}}", if *agg { "@| " } else { "| " }, hole.text)
        }
        Command::SessionPush(name) => format!("| ,{name}"),
    }
}

fn is_record_call(name: &str) -> bool {
    matches!(name, "rec" | "record")
}

/// A push name prints bare when it is an identifier, quoted
/// otherwise (`."3"`, a pivot's data-driven column).
fn push_name(n: &str) -> String {
    if let Some((_, t)) = crate::syntax::ast::name_hole(n) {
        return format!("${{{t}}}");
    }
    let shown = crate::syntax::ast::display_name(n);
    // a private binder is written with its sigil until it has its
    // fresh name (a template shown unexpanded: `.&t`, `$.&t`)
    let sigil = if crate::syntax::ast::awaits_fresh_name(n) {
        "&"
    } else {
        ""
    };
    let n = shown.as_str();
    if n.chars().next().is_some_and(|c| c.is_alphabetic())
        && n.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '·')
    {
        format!("{sigil}{n}")
    } else {
        format!("{sigil}{}", crate::value::quarb_string(n))
    }
}

/// The value printer's rule: a key prints bare where the
/// constructor reads it bare (`in-degree`), quoted otherwise.
/// A key of the record convention prints bare when it is an
/// identifier (`[A-Za-z_][A-Za-z0-9_]*`, and not a boolean word),
/// quoted otherwise — the canonical display of a record.
fn is_bare_key(k: &str) -> bool {
    crate::value::is_bare_key(k)
}

/// The record convention's argument list: a literal
/// string is a key and prints as `key = value` — bare when it is an
/// identifier, quoted otherwise — with `sep` between the items; an
/// auto-named value prints alone. The kaiv form, which the record
/// is emitted as.
fn record_args(call: &crate::syntax::ast::FnCall, sep: &str) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < call.args.len() {
        match &call.args[i] {
            // a text key bare or quoted, a typed key as its literal;
            // a declared field prints its trait on the key
            Arg::Lit(Value::Str(_)) | Arg::Key(_) if i + 1 < call.args.len() => {
                let key = match &call.args[i] {
                    Arg::Lit(Value::Str(k)) if is_bare_key(k) => k.clone(),
                    Arg::Lit(Value::Str(k)) => literal(&Value::Str(k.clone())),
                    Arg::Key(k) => k.to_quarb(),
                    _ => unreachable!(),
                };
                match &call.args[i + 1] {
                    Arg::Expr(Operand::Typed { inner, typing }) => {
                        out.push(format!("{key}{} = {}", typing.spelling(), body_text(inner)));
                    }
                    Arg::Expr(e) => out.push(format!("{key} = {}", field_body(e, ITEM))),
                    value => out.push(format!("{key} = {}", arg_text(value))),
                }
                i += 2;
            }
            Arg::Expr(e) if takes_its_first_operand(e) => {
                out.push(parens(&body_text(e)));
                i += 1;
            }
            a => {
                out.push(grouped(arg_text(a)));
                i += 1;
            }
        }
    }
    format!("({})", out.join(sep))
}

/// A field's text, in the path group when it is dash-led (`-x`,
/// `--author`, `--`): the group keeps the operand reading, where the
/// bare field would open the option segment (draft 164). A negative
/// number is no dash-led word.
fn grouped(text: String) -> String {
    let head = text.split([' ', '=', '/', ':', '[']).next().unwrap_or("");
    if text.starts_with("--") || crate::syntax::lexer::is_option_word(head) {
        format!("({text})")
    } else {
        text
    }
}

/// A quarq's canonical spelling: its body headless in `q(…)`.
pub(crate) fn quarq_source(commands: &[crate::syntax::ast::Command]) -> String {
    // the view at the head with a command after it keeps the body's
    // own pipe, `q(| @ | count)`: without it `@` before a pipe is the
    // aggregation pipe, and the text would read back as another body
    if let [Command::Func(view), _, ..] = commands
        && view.name == "@"
        && view.args.is_empty()
    {
        let tail: Vec<String> = commands.iter().map(command).collect();
        return format!("q({})", tail.join(" "));
    }
    format!("q({})", headless(commands))
}

/// A headless body pipeline's text: the commands with the first
/// one's pipe dropped (`cc`, `unique @| count`).
fn headless(commands: &[crate::syntax::ast::Command]) -> String {
    let tail: Vec<String> = commands.iter().map(command).collect();
    let text = tail.join(" ");
    // a body that opens with the thread filter stands on its bracket,
    // `q([::level = "senior"] | ::name)`: the filter's pipe, which
    // prints in its canonical form, is the body's own opening
    match commands.first() {
        Some(Command::Filter(_)) => text.strip_prefix("@| ").unwrap_or(&text).to_string(),
        _ => text.trim_start_matches("| ").to_string(),
    }
}

/// An operand standing as a whole body — a push's, a record
/// field's, a list item's: a headless pipeline prints bare, since
/// the body's own parentheses delimit it (`.n(cc)`, not `.n((cc))`,
/// which the reparse would read as a path group).
pub(crate) fn body_text(op: &Operand) -> String {
    match op {
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Seed) => headless(commands),
        _ => bare_head_chain(op).unwrap_or_else(|| operand(op)),
    }
}

/// The base of a bracket's read, written before it: a headless body
/// bare (`words[1]`), but a head call with operands with its input,
/// `($_ | split(","))[1]`, since the read may stand anywhere in an
/// expression and the bare call would be the nested form on reading
/// (`(split(",")[1] ++ "!")` split the comma). A whole command and a
/// whole field print the call bare again ([`bare_head_chain`]).
fn chain_base(base: &Operand) -> String {
    match reads_the_pipe_with_operands(base) {
        true => operand(base),
        false => held_body(base, POSTFIX),
    }
}

/// The head call a chain of brackets and fields is written on,
/// where it is a call with operands that reads the seed.
fn head_chain_base(o: &Operand) -> Option<&Operand> {
    let mut at = o;
    let mut read = false;
    loop {
        at = match at {
            Operand::Index { base, .. }
            | Operand::LabelIndex { base, .. }
            | Operand::Field { base, .. }
            | Operand::ValueMeta { base, .. } => {
                read = true;
                spread_item(base).unwrap_or(base)
            }
            other => return (read && reads_the_pipe_with_operands(other)).then_some(other),
        };
    }
}

/// A chain of reads on a head call, as a whole command or a whole
/// field's value, where it stands in head position: the call bare,
/// `split(",")[1]`, as it was written.
fn bare_head_chain(o: &Operand) -> Option<String> {
    let base = head_chain_base(o)?;
    let Operand::Piped { commands, .. } = base else {
        return None;
    };
    let with_input = operand(o);
    let head = operand(base);
    with_input
        .strip_prefix(&head)
        .map(|rest| format!("{}{rest}", headless(commands)))
}

pub(crate) fn arg_text(a: &Arg) -> String {
    match a {
        Arg::Hole(h) => format!("${{{}}}", h.text),
        Arg::Lit(v) => literal(v),
        // a record's typed key prints as the literal it is
        Arg::Key(v) => literal(v),
        Arg::Expr(e) => body_text(e),
        Arg::Range(a, b) => format!(
            "{}..{}",
            a.map(|n| n.to_string()).unwrap_or_default(),
            b.map(|n| n.to_string()).unwrap_or_default()
        ),
        // `captures((/(?<w>[a-z]+)/))`: the regex literal as written
        Arg::Named {
            name,
            value: Value::Str(pat),
        } if name == "regex" => regex_literal(pat, false),
        Arg::Named { name, value } => format!("{name} = {}", literal(value)),
        Arg::Pairs { keys, values } => format!("{} = {}", body_text(keys), body_text(values)),
        // An option's string value prints bare when the shell
        // spelling admits it (`--locale=ru`), quoted otherwise.
        Arg::Opt { name, value } => match value {
            Some(Operand::Lit(Value::Str(s)))
                if !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
                    && !s.starts_with(|c: char| c.is_ascii_digit() || c == '-')
                    && !matches!(s.as_str(), "true" | "false" | "null") =>
            {
                format!("{name}={s}")
            }
            Some(v) => format!("{name}={}", operand(v)),
            None => name.clone(),
        },
    }
}

/// [`fn_call`] for the parser: its tests, and a refusal that spells
/// the call it refuses.
pub(crate) fn fn_call_text(call: &crate::syntax::ast::FnCall) -> String {
    fn_call(call)
}

/// The call form whose first operand `first` was taken for the
/// command's input, as it was written, and as it is written with the
/// input first: `join("+")` and `join($_; "+")`; `join(" "; --of=$.t)`
/// and `join($_; " "; --of=$.t)`. `call` is the command the call
/// form left, its first operand gone.
pub(crate) fn call_form_spellings(
    call: &crate::syntax::ast::FnCall,
    first: &Value,
) -> (String, String) {
    let half = fn_call(call);
    let rest = half
        .strip_prefix(call.name.as_str())
        .and_then(|r| r.strip_prefix('('))
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or("");
    let first = first.to_quarb();
    let tail = if rest.is_empty() {
        String::new()
    } else {
        format!("; {rest}")
    };
    (
        format!("{}({first}{tail})", call.name),
        format!("{}($_; {first}{tail})", call.name),
    )
}

fn fn_call(call: &crate::syntax::ast::FnCall) -> String {
    if call.args.is_empty() {
        return call.name.clone();
    }
    // `rename(fare = :Fare)`: its items as a constructor writes them
    if call.name == "rename" {
        return format!("rename{}", record_args(call, "; "));
    }
    let args: Vec<String> = call
        .args
        .iter()
        .map(|a| match a {
            // `csv(";"; …)`: the delimiter the parser carried as
            // `delimiter=;` reads back as the quoted character.
            Arg::Named {
                name,
                value: Value::Str(s),
            } if name == "delimiter" => match s.as_str() {
                "\t" => "\"tab\"".to_string(),
                "\"" => "'\"'".to_string(),
                d => format!("\"{d}\""),
            },
            other => arg_text(other),
        })
        .collect();
    // The operands first, then the one option segment; a segment
    // whose first option would not open one (a dash before a
    // digit) opens with `;;` (draft 203).
    let (operands, options): (Vec<_>, Vec<_>) = args
        .into_iter()
        .zip(call.args.iter())
        .partition(|(_, a)| !matches!(a, Arg::Opt { .. }));
    // A step as an operand prints as the path group, `f((--author))`
    // — the canonical spelling (draft 164), a dash-led field being
    // the option segment on the reparse; the trailing separator,
    // `f(--author;)`, is an input spelling only.
    let fields: Vec<String> = operands.into_iter().map(|(t, _)| grouped(t)).collect();
    let mut text = fields.join("; ");
    if !options.is_empty() {
        let segment: Vec<String> = options.into_iter().map(|(t, _)| t).collect();
        let opens = segment[0] == "--"
            || segment[0].starts_with("--")
            || crate::syntax::lexer::is_option_word(segment[0].split('=').next().unwrap_or(""));
        let sep = match (fields.is_empty(), opens) {
            (true, true) => "",
            (false, true) => "; ",
            (_, false) => ";; ",
        };
        text = format!("{text}{sep}{}", segment.join(" "));
    }
    format!("{}({})", call.name, text)
}

/// The fold's selector as written: the capsa references without
/// their `$` (`.g`, `.`, `.-1`, `.2`), several joined by `; `.
pub(crate) fn fold_selector(regs: &[RegRef]) -> String {
    regs.iter()
        .map(|r| {
            let full = reg(r);
            full.strip_prefix('$').unwrap_or(&full).to_string()
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The selector of a fold over the rows as written, `:Sex; :Pclass`:
/// each column as a read names it, a name that is no word quoted.
pub(crate) fn row_fold_selector(keys: &[String]) -> String {
    keys.iter()
        .map(|k| match crate::syntax::ast::list_read_key(k) {
            // (a list column's key, `:@tags`: the sigil stands bare)
            Some(plain) => format!(":@{}", list_name_text(plain)),
            _ => format!(":{}", name_text(k)),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) fn reg(r: &RegRef) -> String {
    match r {
        RegRef::Top => "$.".to_string(),
        RegRef::Index(n) => format!("$.{n}"),
        RegRef::Back(n) => format!("$.-{n}"),
        // quoted where the name is no identifier: `$."1"` is the
        // regula named "1", `$.1` the first one
        RegRef::Named(n) => format!("$.{}", push_name(n)),
        RegRef::Session(n) => format!("$,{n}"),
        RegRef::SessionRecord => "%,".to_string(),
        RegRef::Whole => "@.".to_string(),
        RegRef::Record => "%.".to_string(),
        RegRef::FullRecord => "%.*".to_string(),
        RegRef::NodeWhole => "@@.".to_string(),
        RegRef::NodeRecord => "%%.".to_string(),
        RegRef::NodeFullRecord => "%%.*".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::unparse;

    /// Parse `q`, unparse it, and return the canonical text.
    fn rt(q: &str) -> String {
        let toks = crate::syntax::lexer::lex(q).expect("lex");
        let ast = crate::syntax::parser::parse(&toks).expect("parse");
        unparse(&ast)
    }

    /// Assert the unparse output reparses and is a fixpoint
    /// (`unparse(parse(text)) == unparse(parse(unparse(parse(text))))`),
    /// returning the canonical text for further assertions.
    fn assert_fixpoint(q: &str) -> String {
        let once = rt(q);
        assert_eq!(rt(&once), once, "unparse is !a fixpoint for {q:?}");
        once
    }

    // Finding: `:::` is the canonical adapter-metadata spelling; the
    // deprecated `::;` alias must parse to the same AST and reprint
    // as `:::`.
    #[test]
    fn connective_chains_print_as_written() {
        // Left-associative: no parentheses on a same-connective
        // chain, and none that would open `(:` — the rounded
        // sibling step to the lexer.
        assert_eq!(
            assert_fixpoint("/a | %(fi = 1) | [:fi || :ss || :pp || :mp]"),
            "/a | %(fi = 1) @| [:fi || :ss || :pp || :mp]"
        );
        assert_eq!(
            assert_fixpoint("/a | %(fi = 1) | [:pp && ( :fi || :ss)]"),
            "/a | %(fi = 1) @| [:pp && ( :fi || :ss)]"
        );
        assert_fixpoint("/a | %(fi = 1) | [!( :fi || :ss)]");
    }

    #[test]
    fn calculator_round_trips() {
        for q in [
            "= @(1..5)",
            "= 0..8..2",
            "= @(1..(2 + 1))",
            "= @((1 + 1)..4..(1 + 0))",
            "= @(1..12) | #(--width=3)",
            "= @(1..6) | #(--header=@(a; b; c)) | :b",
            "= @(1..6) | #(%(1; 2); %(3; 4)) ++ %(5; 6)",
            "/row | 0 + $_ | \"x\" | %(v = $_) ++ %(w = 1) @| @(0; $_) @| (10 + $_)",
            "/row @| %(v = $_) ++ %(w = 1) | 1",
            "= @(1; @(2)) | flatten(1)",
            "= %(@(a; b) = @(1; 2))",
            "= 1 | .k | .v | %(id = 7; $.k = $.v) | keys",
            "/a | .k | %($.k = $_) | values",
            "= 1..6 @| #(--width=2) | dim",
        ] {
            assert_fixpoint(q);
        }
    }

    #[test]
    fn structure_arithmetic_round_trips() {
        for q in [
            "= @(1; 2) * 2 | $_ * 3",
            "= #(%(1; 2)) x @(1; 1)",
            "/a | @(::x) | $_ + 1 * 2 | count",
            "= 5 | $_ mod 3",
        ] {
            assert_fixpoint(q);
        }
        // the operator after a pipe is the topic's expression, and
        // prints as the opener it is, the topic written or left out
        assert_eq!(rt("= 1 | * 2"), "= 1 | * 2");
        assert_eq!(rt("= 1 | $_ * 2"), "= 1 | * 2");
        assert_eq!(rt("= 1 | + 2 * 3"), "= 1 | + 2 * 3");
    }

    #[test]
    fn concatenation_round_trips() {
        for q in [
            "= @(1; 2) ++ 3",
            "/a | %(a = ::x) | ++! %(a = 2)",
            "= #(@(a; b); %(1; 2)) ++ %(3; b = 4)",
            "/a | @(::x) ++ ::y | count",
            "/a | @(::x) | ++ ::y | count",
            "= @(0) ++ (/rows/*::x)",
            "= @(1; 2) +@+ @(3; 4)",
            "= @(1) ++ (2 + 3)",
            "= @(1) ++ 2 * 3",
            "= (1 + 2) ++ 3",
        ] {
            assert_fixpoint(q);
        }
        // the concatenation sits at the additive level, left-associative
        assert_eq!(rt("= @(1) ++ (@(2) ++ 3)"), "= @(1) ++ (@(2) ++ 3)");
        assert_eq!(rt("= (@(1) ++ @(2)) ++ 3"), "= @(1) ++ @(2) ++ 3");
        assert_eq!(rt("= (@(1) ++ 2) * 3"), "= (@(1) ++ 2) * 3");
    }

    #[test]
    fn record_array_round_trips() {
        for q in [
            "= @%(@(a; b); %(1; 2); %(b = 3))",
            "/x | @%(@(name); %(::name))",
        ] {
            assert_fixpoint(q);
        }
    }

    #[test]
    fn label_selections_round_trip() {
        for q in [
            "/a->(ref && !doc)",
            "/a<-((ref || doc) && !x*)",
            "/a--(!(ref || doc))",
            "/a->(!*)",
            "(/a->(ref && doc)){2}",
            "/a->(ref|doc)",
        ] {
            assert_fixpoint(q);
        }
        // CNF puts the conjunction outermost; the disjunction of
        // two conjunctions distributes.
        assert_eq!(rt("/a->(!(ref || doc))"), "/a->(!ref && !doc)");
        assert_eq!(rt("/a->(ref .and. .not. doc)"), "/a->(ref && !doc)");
    }

    #[test]
    fn node_reads_round_trip() {
        for q in [
            "//x | .:v(::a) | <-link:.v",
            "//x | .:v(::a) | (<-link:.v @| sum)",
            "//x | .:v(::a){3} | :.v",
            "//x | .:v | :%.",
            "//x .M | .:v(/y @| count) | $$.M:.v",
            "/a | \\/*:%.",
            "/a | \\/*:%.:v",
            "/a | <-link:.v:%provenance:text",
            "/a | ((!3))::name",
            "/a | .v(1) | ((!$.v:%origin:id)):name",
            "/a | ((!@(2; 3)))/*::x",
            "/a | .v | $.v:%provenance",
            "/a | .v | $.v:@provenance",
        ] {
            // A path-headed expression command prints parenthesized,
            // as every such command does; the spelling inside is the
            // written one.
            let canon = assert_fixpoint(q);
            assert!(
                canon.contains(&q[q.rfind("| ").unwrap() + 2..]),
                "{q:?} -> {canon:?}"
            );
        }
        // The bare read prints bare; the attaching push keeps its
        // colon through the quantifier.
        assert_eq!(rt("/a | :.v"), "/a | :.v");
        assert_eq!(rt("/a | .:v(1){2;}"), "/a | .:v(1){2;}");
    }

    #[test]
    fn expression_heads_strings_and_chains_round_trip() {
        // `= 3` is not `| (3)`, which is the capture `$3`
        assert_eq!(rt("= 3"), "= 3");
        assert_eq!(rt("= 1 + 2 | $_ * 2"), "= 1 + 2 | * 2");
        // the rounded hole's opener is escaped inside a string; the
        // opener of before draft 166, `(,`, is text like any other
        assert_eq!(rt("= 'a(_b'"), r#"= "a\(_b""#);
        assert_fixpoint(r#"= "a\(_b""#);
        assert_eq!(rt("= 'a(,b'"), r#"= "a(,b""#);
    }

    /// The fold's selector prints as written, several references
    /// joined by `; `.
    #[test]
    fn fold_selector_round_trips() {
        for q in [
            "/a | .g(::x) @|{.g} count",
            "/a | .g(::x) | .h(::y) @|{.g; .h} count",
            "/a | .g(::x) | .h(::y) @|{.; .-2} sum",
        ] {
            assert_eq!(assert_fixpoint(q), q);
        }
        assert_eq!(
            rt("/a | .g(::x) | .h(::y) @|{.g;.h} count"),
            "/a | .g(::x) | .h(::y) @|{.g; .h} count"
        );
        // the rounded spellings canonicalize to the symbols
        assert_eq!(
            rt("/a | .g(::x) | .h(::y) *__(.g; .h) count"),
            "/a | .g(::x) | .h(::y) @|{.g; .h} count"
        );
    }

    /// A projector at the expression head is a literal (draft 166);
    /// it prints as written, not as its bare key.
    #[test]
    fn head_projector_keeps_its_ladder() {
        // a projector is an operand of a command that takes one; a bare
        // read at the head refuses (ruling 2026-11-06)
        for q in [
            "/x | map(::a)",
            "/x | map(:a)",
            "/x | map(:::a)",
            "/x | map(::a) | count",
            "/x | map(:A<int>)",
        ] {
            assert_eq!(assert_fixpoint(q), q);
        }
        // grouping prints only where the parse needs it
        assert_eq!(rt("= (1 + 2) * 3"), "= (1 + 2) * 3");
        assert_eq!(rt("= 1 + 2 * 3"), "= 1 + 2 * 3");
        assert_eq!(rt("= 1 - (2 - 3)"), "= 1 - (2 - 3)");
        assert_eq!(rt("= 1 - 2 - 3"), "= 1 - 2 - 3");
        assert_eq!(rt("= - (1 + 2)"), "= - (1 + 2)");
        let chain = format!("= {}", vec!["1"; 70].join(" + "));
        assert_eq!(rt(&chain), chain);
    }

    #[test]
    fn command_aliases_canonicalize() {
        // An alias is spelled canonical at parse (ruling 2026-11-03,
        // draft 204), so `::form` and the refusals name the command.
        assert_eq!(rt("= 10 | logdice(20; 30)"), "= 10 | log_dice(20; 30)");
        assert_eq!(rt("/x | ::n @| avg"), "/x | ::n @| mean");
        assert_eq!(
            rt("/x | ::n @| stddev(--sample)"),
            "/x | ::n @| std(--sample)"
        );
        assert_eq!(rt("= 'a' | td(--to='b')"), "= \"a\" | duration(--to=b)");
        assert_eq!(rt("= 'a' | charcount"), "= \"a\" | gc");
    }

    #[test]
    fn adapter_meta_alias_canonicalizes() {
        assert_eq!(rt("//*.txt:::size"), "//*.txt:::size");
        assert_eq!(rt("//*.txt:::size"), "//*.txt:::size");
        assert_eq!(rt("//*.txt:::size"), "//*.txt:::size");
        assert_eq!(
            rt("/commits/*[:::short = ^/tags/*:::short]"),
            "/commits/*[:::short = ^/tags/*:::short]"
        );
        // The def statement terminator still lexes as a single `;`.
        assert_eq!(rt("def &f: //x:::size; &f"), rt("def &f: //x:::size; &f"));
    }

    // Finding: a projection key named `and`/`or`/`not` must reprint
    // quoted, or the bare `::and` relexes as the default projection
    // followed by the connective keyword.
    #[test]
    fn projection_keyword_key_is_quoted() {
        assert_eq!(assert_fixpoint("/x::\"and\""), "/x::\"and\"");
        assert_eq!(assert_fixpoint("/x::\"or\""), "/x::\"or\"");
        assert_eq!(assert_fixpoint("/x:\"not\""), "/x:\"not\"");
        assert_eq!(assert_fixpoint("/x:::\"and\""), "/x:::\"and\"");
        // A near-miss name is not a keyword and stays bare.
        assert_eq!(assert_fixpoint("/x::android"), "/x::android");
    }

    // Finding: the double-quote fallback for a string holding a single
    // quote must escape `"`, `\`, and `$`.
    #[test]
    fn double_quote_fallback_escapes() {
        // Embedded double quotes.
        assert_eq!(
            assert_fixpoint("/x[::msg = \"it's \\\"fine\\\"\"]"),
            "/x[::msg = \"it's \\\"fine\\\"\"]"
        );
        // A `${…}` that must NOT become a live interpolation hole.
        assert_eq!(
            assert_fixpoint("/x[::msg = \"don't pay \\${fee}\"]"),
            "/x[::msg = \"don't pay \\${fee}\"]"
        );
        // A literal backslash beside the single quote.
        assert_eq!(
            assert_fixpoint("/x[::msg = \"it's a\\\\b\"]"),
            "/x[::msg = \"it's a\\\\b\"]"
        );
    }

    // Finding: a substitution pattern/replacement holding a literal
    // slash must reprint it escaped as `\/`.
    #[test]
    fn substitution_reescapes_slash() {
        assert_eq!(assert_fixpoint("/x | s/a\\/b/x/"), "/x | s/a\\/b/x/");
        assert_eq!(assert_fixpoint("/x | s/a/c\\/d/"), "/x | s/a/c\\/d/");
        // No slash in the parts — output is unchanged from before.
        assert_eq!(assert_fixpoint("/x | s/a/b/g"), "/x | s/a/b/g");
    }

    /// The unparser rows of the code review of 2026-11-10: what was
    /// written prints, and prints so that it reads back.
    #[test]
    fn a_count_brace_before_a_further_brace_prints_as_its_brace() {
        // `{1}` printed as nothing and `{1;}` as `+`: one step within
        // five kilometres came back as any number of steps, and the
        // other as `+{;5_km}`, which does not parse
        assert_eq!(assert_fixpoint("/a(->x){1}{;5_km}"), "/a(->x){1}{;5_km}");
        assert_eq!(assert_fixpoint("/a(->x){1;}{;5_km}"), "/a(->x){1;}{;5_km}");
        assert_eq!(assert_fixpoint("/a(->x){0;}{;5_km}"), "/a(->x){0;}{;5_km}");
        // alone, the short forms stand
        assert_eq!(assert_fixpoint("/a(->x){1;}"), "/a(->x)+");
        assert_eq!(assert_fixpoint("/a(->x){0;}"), "/a(->x)*");
    }

    #[test]
    fn a_name_that_needs_quotes_prints_quoted() {
        // `$."1"` is the regula named "1", `$.1` the first one
        assert_eq!(
            assert_fixpoint("= 10 | . | 20 | .\"1\" | $.\"1\""),
            "= 10 | . | 20 | .\"1\" | $.\"1\""
        );
        assert_eq!(assert_fixpoint("= 1 | .n | $.n"), "= 1 | .n | $.n");
        // a field read by a name that is no bare name
        let read = assert_fixpoint("= %(\"a b\" = 1) | :\"a b\"");
        assert!(read.ends_with("| :\"a b\""), "{read}");
        assert_eq!(
            assert_fixpoint("/t | :\"Draught, m\" | mean"),
            "/t | :\"Draught, m\" | mean"
        );
        // a row's quoted name in a table literal: the parser's
        // marker printed raw, a NUL byte in the text
        let text = assert_fixpoint("= #(@(a; b); %(\"my col\" = 1))");
        assert!(!text.contains('\u{0}'), "{text:?}");
        assert!(text.contains("\"my col\" = 1"), "{text}");
    }

    #[test]
    fn the_reshape_prints_every_option() {
        // all but the header, the index and the name were dropped:
        // the text was `#()`, an empty table
        let text = assert_fixpoint("//t | #(--autounits; --slugs; --locale=\"de\")");
        for option in ["--autounits", "--slugs", "--locale=\"de\""] {
            assert!(text.contains(option), "{option} in {text}");
        }
        let with = assert_fixpoint("= q(#(--header=@(a; b); -a))");
        let without = assert_fixpoint("= q(#(--header=@(a; b)))");
        assert_ne!(with, without);
        assert!(with.contains("-a"), "{with}");
    }

    #[test]
    fn a_literal_structure_prints_as_the_literal() {
        // the display form, `12, 12`, read back as two operands
        assert_eq!(
            assert_fixpoint("/row @| np:reshape(@(12; 12))"),
            "/row @| np:reshape(@(12; 12))"
        );
        let rec = assert_fixpoint("= %(tags = @(\"old\"; 1))");
        assert!(rec.contains("@(\"old\"; 1)"), "{rec}");
    }

    #[test]
    fn the_bare_stage_projector_is_the_whole_command_alone() {
        // after a pipe, bare
        assert_eq!(assert_fixpoint("/a | %(:a; :b)"), "/a | %(:a; :b)");
        assert_eq!(assert_fixpoint("/a | $_:%(:a; :b)"), "/a | %(:a; :b)");
        // inside an expression the base stays: bare it read back as
        // a row, or did not parse
        let arith = assert_fixpoint("/a | $_:%(:a) * 2");
        assert!(arith.contains("$_:%(:a)"), "{arith}");
        let pred = assert_fixpoint("/a | [$_:%(:a) != 1]");
        assert!(pred.contains("$_:%(:a)"), "{pred}");
        assert_eq!(assert_fixpoint("= $_:%(:a)"), "= $_:%(:a)");
    }

    /// A group the parser strips is put back wherever the text would
    /// bind otherwise (the review's row B7): each of these printed
    /// without its parentheses and answered something else.
    #[test]
    fn a_stripped_group_is_restored_under_a_tighter_context() {
        for q in [
            // under an arithmetic operator, on either side
            "= (1 ?? 2) * 3",
            "= (1 ?? 2) + 3",
            "= 3 * (1 ?? 2)",
            // under a unary minus
            "= - (null ?? 5)",
            "= - (1 + 2)",
            // under a postfix: an index, a field, a projection
            "= (@(1) ++ @(2))[2]",
            "= (1 + 2)[1]",
            "= (1 + 2):a",
            "= (- 1):a",
            "= (1 + 2)::x",
            // as an item of a list and of a record
            "= @((1 ?? 2); 3)",
            // beside a comparison, on either side
            "/row[(::m ?? \"-\") = \"-\"]::name",
            "/row[\"-\" = (::m ?? \"-\")]::name",
        ] {
            assert_eq!(assert_fixpoint(q), q, "{q}");
        }
        let rec = assert_fixpoint("/row | ++ %(cabin = (::Cabin ?? \"none\"))");
        assert!(rec.contains("cabin = (::Cabin ?? \"none\")"), "{rec}");
        // what holds together as tightly stays bare
        assert_eq!(assert_fixpoint("= 1 + 2 * 3"), "= 1 + 2 * 3");
        assert_eq!(assert_fixpoint("= (1 + 2) * 3"), "= (1 + 2) * 3");
        assert_eq!(assert_fixpoint("= 1 ?? 2 ?? 3"), "= 1 ?? 2 ?? 3");
        assert_eq!(assert_fixpoint("= - 1 + 2"), "= - 1 + 2");
        assert_eq!(assert_fixpoint("= :a[1]"), "= :a[1]");
    }

    #[test]
    fn a_nested_table_shape_prints_as_written() {
        assert_eq!(
            assert_fixpoint("/row | %(t = #(::Name; ::Age); n = ::Name)"),
            "/row | %(t = #(::Name; ::Age); n = ::Name)"
        );
        assert_eq!(
            assert_fixpoint("/row | %(t = #(a = ::Name; ::Age))"),
            "/row | %(t = #(a = ::Name; ::Age))"
        );
        // a written literal with its header stays the literal
        let lit = assert_fixpoint("= %(t = #(@(a; b); %(1; 2)))");
        assert!(lit.contains("#(@(a; b); %(1; 2))"), "{lit}");
    }
}
