//! Parser for the supported query subset.
//!
//! Grammar (sketch):
//!
//! ```text
//! parse   := query ('<=>' query)*         -- correlation chain
//! query   := branch ('||' branch)* command*
//! branch  := '^'? step* projection?
//! step    := axis matcher trait* pred* '$'?
//! command   := '|' (func | push | subcontext | recall) | '@|' func
//! pred    := '[' n ']' | '[' or_expr ']'
//! ```
//!
//! A recursive-descent parser; `parse_query` also nests inside a
//! subcontext body `.(…)`.

use crate::error::{QuarbError, Result};
use crate::syntax::ast::visit::{self, Visitor as _};
use crate::syntax::ast::{
    Anchor, Arg, ArithOp, Axis, Bound, Branch, Budget, CmpOp, Command, ConcatMode, End, FnCall,
    Group, Hole, IndexSpec, InterpSeg, LabelAlt, LabelClause, Matcher, Operand, PatSeg, PathElem,
    PredExpr, Predicate, ProjShape, Projection, PushBody, Quant, Query, Reach, RefProp, RegRef,
    RowItem, RowKey, ScopePath, Step, TableRow, TraitClause, hole_name,
};
use crate::syntax::expand::{Answer, Expander, Form, MacroBinding, RegUsage};
use crate::syntax::lexer::{self, Token};
use crate::value::ColumnType;
use crate::value::Value;
use crate::value::{AND_WORDS, NOT_WORDS, OR_WORDS, is_bool_word};
use globset::Glob;
use regex::Regex;
use std::collections::HashMap;

/// Parse a token stream into a [`Query`], expanding any inline
/// `def` statements.
/// Parse a scope path on its own (`/orders/*`, `//a[::x]`) into the
/// shape the arrow's argument carries, so a declaration naming a
/// scope compares with a query's by canonical text.
/// Parse `text` as one value expression — what stands right of `=`
/// in a record field or a model's `property` statement: operands,
/// arithmetic, `div`, a conditional, a quarq; the whole text, no
/// pipeline (ruling 2026-11-08, the property statement).
pub fn parse_value_expr(text: &str) -> Result<Operand> {
    let toks = crate::syntax::lexer::lex(text)?;
    if toks.is_empty() {
        return Err(QuarbError::parse(format!(
            "a value expression is empty: '{text}'"
        )));
    }
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(&toks, Defs::default(), &expander);
    let op = p.cond_expr()?;
    if p.pos < toks.len() {
        return Err(QuarbError::parse(format!(
            "a value expression ends with its last operand, not a pipe or a second \
             expression: '{text}'"
        )));
    }
    Ok(op)
}

pub fn parse_scope_path(text: &str) -> Result<ScopePath> {
    let toks = crate::syntax::lexer::lex(text)?;
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(&toks, Defs::default(), &expander);
    let sp = p.scope_path()?;
    if p.pos < toks.len() {
        return Err(QuarbError::parse(format!(
            "a scope path ends with its last step: '{text}'"
        )));
    }
    sp.ok_or_else(|| QuarbError::parse(format!("not a scope path: '{text}'")))
}

pub fn parse(tokens: &[Token]) -> Result<Query> {
    parse_with_defs(tokens, Defs::default())
}

thread_local! {
    /// Whether the runner supplies a topic to the expression head (the
    /// calculator's piped input): `Some(true)` admits a bare read
    /// there, `Some(false)` refuses it, `None` — a parse that is no
    /// run's (a defs check, the calculator's path read, an expansion)
    /// — leaves the judgment to the run's parse. Set by
    /// [`crate::Query::parse_with`] and [`crate::Query::parse`].
    static HEAD_TOPIC: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Run `f` with the head-topic flag set to `supplied`.
pub(crate) fn with_head_topic<T>(supplied: bool, f: impl FnOnce() -> T) -> T {
    let before = HEAD_TOPIC.with(|c| c.replace(Some(supplied)));
    let out = f();
    HEAD_TOPIC.with(|c| c.set(before));
    out
}

/// Parse a token stream into a [`Query`] with a pre-seeded fragment
/// table (`--defs`); inline `def` statements extend it.
pub fn parse_with_defs(tokens: &[Token], defs: Defs) -> Result<Query> {
    parse_with_data(tokens, defs, &crate::graph::reflect::Reflector::new(None))
}

/// Parse with a fragment table and the dataset being queried; the
/// dataset is what a data-aware macro (`&name!`) reads at expansion
/// time, mounted as `/data` in its expansion arbor.
pub fn parse_with_data(tokens: &[Token], defs: Defs, expander: &dyn Expander) -> Result<Query> {
    parse_with_data_spanned(tokens, None, defs, expander)
}

/// [`parse_with_data`] with the tokens' spans (character offsets
/// from the lexer, `lex_spanned`): a parse error then says where
/// in the query it stopped.
pub fn parse_with_data_spanned(
    tokens: &[Token],
    spans: Option<&[(usize, usize)]>,
    defs: Defs,
    expander: &dyn Expander,
) -> Result<Query> {
    let mut p = Parser::new(tokens, defs, expander);
    // a read of a quantifier's fact (`$iter`, `$steps2`) that the
    // text shows no quantifier around is refused here, once the
    // definitions are expanded (ruling 2026-11-21)
    // and a command of the aggregation pipe right after a list
    // written inside parentheses, a spelling retired with the
    // opening of a lone list there (ruling 2026-11-22)
    let out = p.parse().and_then(|q| {
        crate::syntax::quantifiers::check(&q).map_err(QuarbError::parse)?;
        crate::syntax::written_lists::check(&q).map_err(QuarbError::parse)?;
        crate::syntax::local_ordinal::check(&q).map_err(QuarbError::parse)?;
        crate::syntax::metadata_step::check(&q).map_err(QuarbError::parse)?;
        Ok(q)
    });
    match (out, spans) {
        (Err(e), Some(spans)) if e.kind() == crate::error::Kind::Parse && e.offset().is_none() => {
            let at = p.pos.min(spans.len().saturating_sub(1));
            match spans.get(at) {
                Some(&(start, _)) => Err(e.at(start)),
                None => Err(e),
            }
        }
        (out, _) => out,
    }
}

/// A text filling a command-position expansion, read as the
/// commands it spells (design paper: the text fallback): a leading
/// pipe is the first command's own.
pub(crate) fn parse_commands_text(text: &str) -> Result<Vec<Command>> {
    let text = text.trim();
    let text = if text.starts_with('|') || text.starts_with("@|") {
        text.to_string()
    } else {
        format!("| {text}")
    };
    let tokens = lexer::lex(&text)?;
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(&tokens, Defs::default(), &expander);
    let mut commands = Vec::new();
    p.pipeline_items(&mut commands, PipeMode::Nav)?;
    if p.pos != tokens.len() {
        return Err(QuarbError::parse(format!(
            "'{text}' holds more than commands"
        )));
    }
    Ok(commands)
}

/// A text filling a path-position expansion, read as the walk it
/// spells: elements continuing from the current node, with the
/// projection the text may end in.
pub(crate) fn parse_elems_text(text: &str) -> Result<(Vec<PathElem>, Option<Projection>)> {
    let tokens = lexer::lex(text.trim())?;
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(&tokens, Defs::default(), &expander);
    let b = p.branch_tail(Anchor::Current, Vec::new(), None)?;
    if p.pos != tokens.len() {
        return Err(QuarbError::parse(format!(
            "'{text}' holds more than a walk"
        )));
    }
    Ok((b.steps, b.projection))
}

/// A text filling an argument-position expansion, read as the
/// record items it spells (`::title; ::year`).
pub(crate) fn parse_record_items_text(text: &str) -> Result<Vec<Arg>> {
    let tokens = lexer::lex(&format!("%({})", text.trim()))?;
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(&tokens, Defs::default(), &expander);
    p.pos += 1;
    let call = p.record_args()?;
    if p.pos != tokens.len() {
        return Err(QuarbError::parse(format!(
            "'{text}' holds more than record items"
        )));
    }
    Ok(call.args)
}

/// Parse fully (so every diagnostic still fires), returning each
/// DIRECTLY-invoked macro's generated text before its re-expansion
/// — the `macroexpand-1` lens (`qua --expand-1`). One entry per
/// direct invocation, in source order; invocations nested inside
/// generated text expand in nested parsers and do not report here
/// (run again on the printed text to take the next step).
pub fn parse_first_steps(
    tokens: &[Token],
    defs: Defs,
    expander: &dyn Expander,
) -> Result<Vec<String>> {
    let mut p = Parser::new(tokens, defs, expander);
    let q = p.parse()?;
    let steps = p.first_steps.into_inner();
    // A query of fragments alone takes no macro step: a fragment is
    // spliced in one step, so its one expansion is the canonical
    // text (never an empty answer).
    if steps.is_empty() {
        return Ok(vec![crate::syntax::unparse::unparse(&q)]);
    }
    Ok(steps)
}

/// Parse a token stream containing only `def` statements into a
/// fragment table (the `--defs` file format).
pub fn parse_defs(tokens: &[Token]) -> Result<Defs> {
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(tokens, Defs::default(), &expander);
    while p.at_def() || p.at_macro() {
        if p.at_def() {
            p.parse_def()?;
        } else {
            p.parse_macro()?;
        }
    }
    if let Some(tok) = p.peek() {
        return Err(QuarbError::parse(format!(
            "a definitions file holds only 'def' and 'macro' statements; unexpected {}",
            tok.written()
        )));
    }
    Ok(p.defs)
}

/// Whether `tokens` are definitions and nothing else: the leading
/// `def`/`macro` statements parse (a malformed one is the error),
/// and `Ok(false)` says a query follows them — text the query path
/// reads whole, leading definitions included. Session layers use it
/// to tell a definitions cell from a query cell with a preamble.
pub fn defs_only(tokens: &[Token]) -> Result<bool> {
    let expander = crate::graph::reflect::Reflector::new(None);
    let mut p = Parser::new(tokens, Defs::default(), &expander);
    while p.at_def() || p.at_macro() {
        if p.at_def() {
            p.parse_def()?;
        } else {
            p.parse_macro()?;
        }
    }
    Ok(p.peek().is_none())
}

/// A table of named fragments (`def &name: body;`), expanded at
/// parse time. Names are unique; a definition may invoke only
/// *earlier* definitions, so recursion is impossible by
/// construction.
#[derive(Debug, Clone, Default)]
pub struct Defs {
    entries: Vec<(String, Def)>,
}

/// Whether an option of `command` takes several values (ruling
/// 2026-11-06): as a list (in parentheses, the literal, or held) or
/// the option repeated — the inventory marks the value `col…`.
fn many_valued(command: &str, name: &str) -> bool {
    crate::syntax::man::options_of(command)
        .is_some_and(|opts| opts.iter().any(|o| o.many && o.answers_to(name)))
}

impl Defs {
    fn get(&self, name: &str) -> Option<&Def> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, d)| d)
    }

    /// The table as it stood before `name` was defined. Macro
    /// expansion text is reparsed against this, so a macro may
    /// invoke only *earlier* fragments — recursion stays impossible
    /// even through generated text.
    fn before(&self, name: &str) -> Defs {
        let end = self
            .entries
            .iter()
            .position(|(n, _)| n == name)
            .unwrap_or(self.entries.len());
        Defs {
            entries: self.entries[..end].to_vec(),
        }
    }
}

/// One fragment: parameter names and a body. `rest` is a trailing
/// `@name` rest-parameter (macros only) collecting the remaining
/// invocation arguments.
#[derive(Debug, Clone)]
struct Def {
    params: Vec<String>,
    rest: Option<String>,
    /// Data-aware (`macro &name!`): the body reads the dataset,
    /// mounted as `/data`, and every invocation spells the `!`.
    data_aware: bool,
    /// The body names `$$0` (directly, or through a fragment it
    /// invokes). Its placement is judged where the expansion lands:
    /// a join condition admits it, anywhere else the invocation is
    /// the parse error.
    uses_driver: bool,
    /// The body holds a private binder (`.&t`): each splice names it
    /// afresh. A body without one is spliced as it always was, with
    /// no walk of its own.
    private: bool,
    /// The unit operands the body spells (`convert(U)`, `unit(U)`,
    /// `magnitude(U)`: the command and the operand), when the body
    /// parsed without a dataset to judge them by (a definitions
    /// file); the splice site judges them (spec: The conversion).
    unit_operands: Vec<(String, String)>,
    /// A predicate fragment whose bracket holds a short comparison
    /// (`def &p: [> "p"];`): the refusal a step raises for it. The
    /// body then holds the value's reading, the subject the topic,
    /// which a site after a pipe splices (ruling 2026-11-22: "@|
    /// &pred should work exactly like pred's actual expansion in
    /// that position"); a site whose subject is a node raises this.
    short_at_step: Option<String>,
    body: DefBody,
}

/// The value-side capsa read after `$.` (spec: The Capsa): `$.` the
/// latest regula, `$.N` the N-th, `$.-N` the N-th back from the
/// latest, `$..` the penultimate, `$.name` the latest under a name;
/// any other shape is refused with the forms.
fn reg_ref(rest: &str) -> Result<RegRef> {
    if rest.is_empty() {
        return Ok(RegRef::Top);
    }
    if rest == "." {
        return Ok(RegRef::Back(2));
    }
    if let Some(d) = rest.strip_prefix('-') {
        if let Ok(n) = d.parse::<usize>()
            && n >= 1
            && d.bytes().all(|c| c.is_ascii_digit())
        {
            return Ok(RegRef::Back(n));
        }
    } else if rest.bytes().all(|c| c.is_ascii_digit()) {
        if let Ok(n) = rest.parse::<usize>()
            && n >= 1
        {
            return Ok(RegRef::Index(n));
        }
    } else if let Some(private) = rest.strip_prefix(crate::syntax::ast::PRIVATE) {
        // `$.&t` — the read of a private binder (ruling 2026-11-25),
        // its sigil read into the name by the lexer
        if private.chars().next().is_some_and(|c| c.is_alphabetic())
            && private
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Ok(RegRef::Named(rest.to_string()));
        }
    } else if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && rest
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Ok(RegRef::Named(rest.to_string()));
    }
    // `$.y0..1803`: the name runs on through the dots, so a range
    // that starts at a regula takes the read in parentheses
    if let Some((name, to)) = rest.split_once("..")
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(QuarbError::parse(format!(
            "'$.{rest}' is no capsa read: a name runs on through its dots, so a range that \
             starts at a regula takes the read in parentheses, '($.{name})..{to}'"
        )));
    }
    Err(QuarbError::parse(format!(
        "'$.{rest}' is no capsa read: '$.' is the latest value regula, '$.N' the N-th, \
         '$.-N' the N-th back from the latest, '$..' the penultimate, '$.name' the latest \
         under a name"
    )))
}

/// A node projection written on the cursor, as the parse error says
/// it: the cursor is a record, its position the node.
const CURSOR_PROJECTION: &str = "'_' is the cursor: the position's property is '_:position::k' or '$$_::k'; the driver of a join is '$$0::k'";

/// The driver's placement rule, as the parse error says it.
const DRIVER_PLACEMENT: &str = "'$$0' names the driver of a correlation inside its \
                                join condition; elsewhere the invoking position is \
                                '$$__' and the position '$$_'";

/// A fragment body: a navigation query (which may carry its own
/// pipeline), a pipeline fragment (each command's pipe is implied by
/// its variant), a predicate fragment (`def &vis: [cond];` — a
/// guard, spliced onto the step before it or read as a boolean
/// operand), or a procedural macro — a query evaluated at expansion
/// time against the invocation's expansion arbor, whose text
/// results become the expansion.
#[derive(Debug, Clone)]
enum DefBody {
    Query(Query),
    Pipeline(Vec<Command>),
    Predicates(Vec<Predicate>),
    Macro(Query),
}

/// Which pipe introduces a command — determined by its variant.
fn command_pipe(command: &Command) -> &'static str {
    match command {
        Command::Agg(_)
        | Command::Select(_)
        | Command::AggPush { keep: false, .. }
        | Command::AggRecord { .. }
        | Command::AggExpr(_)
        | Command::AggRecall(_) => "@|",
        _ => "|",
    }
}

/// One macro expansion's contribution to a register name, for the
/// ruling-#22 sweep: what the generated text itself pushed and
/// recalled. Recorded only for names no argument invited.
struct CaptureRec {
    mac: String,
    reg: String,
    pushes: usize,
    recalls: usize,
}

/// A macro's answers sorted by kind: texts, reparsed as the
/// specification has always had it, or forms, grafted as structure
/// (design paper: a body may answer in structure).
enum Split {
    Texts(Vec<String>),
    Forms(Vec<Form>),
}

/// Whether a form is predicates and nothing else: a predicate
/// node, or a quarq holding only filters (`q([…])`, which parses as
/// the per-thread filter it is after a pipe).
fn predicate_form(f: &Form) -> bool {
    match f {
        Form::Predicate(_) | Form::PredExpr(_) => true,
        Form::Pipeline(cmds) => {
            !cmds.is_empty()
                && cmds
                    .iter()
                    .all(|c| matches!(c, Command::Filter(_) | Command::Select(_)))
        }
        Form::Command(Command::Filter(_) | Command::Select(_)) => true,
        _ => false,
    }
}

/// The predicates a predicate form holds, each as its own form.
fn as_predicates(f: Form) -> Vec<Form> {
    match f {
        Form::Pipeline(cmds) => cmds
            .into_iter()
            .map(|c| match c {
                Command::Filter(e) => Form::Predicate(Predicate::Expr(e)),
                Command::Select(p) => Form::Predicate(p),
                _ => unreachable!("checked by predicate_form"),
            })
            .collect(),
        Form::Command(Command::Filter(e)) => vec![Form::Predicate(Predicate::Expr(e))],
        Form::Command(Command::Select(p)) => vec![Form::Predicate(p)],
        other => vec![other],
    }
}

/// A predicate a macro answered among path elements refines the
/// element before it, exactly as a predicate fragment does.
fn attach_predicate(name: &str, pred: Predicate, steps: &mut [PathElem]) -> Result<()> {
    match steps.last_mut() {
        Some(PathElem::Step(s)) => {
            s.predicates.push(pred);
            Ok(())
        }
        Some(PathElem::Group(g)) => {
            if !matches!(pred, Predicate::Expr(_)) {
                return Err(QuarbError::parse(
                    "a group takes conditional predicates only (an \
                     ordinal predicate has no order across \
                     repetition tiers)",
                ));
            }
            g.predicates.push(pred);
            Ok(())
        }
        Some(
            PathElem::Mark(_) | PathElem::Push { .. } | PathElem::Hole(_) | PathElem::Param(_),
        ) => Err(QuarbError::parse(format!(
            "the predicate '&{name}' answered refines a step or a \
                 group; a mark or a push takes no predicates"
        ))),
        None => Err(QuarbError::parse(format!(
            "the predicate '&{name}' answered refines the step \
             before it; nothing precedes it here — walk first \
             ('/div&{name}')"
        ))),
    }
}

/// A parameter left standing in command position after
/// substitution: its argument was no quarq, so nothing stood in
/// for it.
fn leftover_param(q: &Query) -> Option<String> {
    leftover_in_commands(&q.pipeline)
        .or_else(|| q.correlations.iter().find_map(leftover_param))
        .or_else(|| q.branches.iter().find_map(lp_in_branch))
}

/// A branch: its anchor, its steps, and what it reads after its
/// projection.
fn lp_in_branch(b: &Branch) -> Option<String> {
    let anchor = match &b.anchor {
        Anchor::Id(op) => lp_in_operand(op),
        _ => None,
    };
    anchor
        .or_else(|| b.steps.iter().find_map(lp_in_elem))
        .or_else(|| leftover_in_commands(&b.fields))
}

fn leftover_in_commands(cmds: &[Command]) -> Option<String> {
    cmds.iter().find_map(lp_in_command)
}

/// The refusal a leftover parameter earns.
fn refuse_leftover(name: &str, p: Option<String>) -> Result<()> {
    match p {
        Some(p) => Err(QuarbError::parse(format!(
            "parameter '${p}' of '&{name}' stands where a path or a command \
             continues; it takes a path (a projection, steps) or a quarq: \
             '&{name}(…; q(| …))'"
        ))),
        None => Ok(()),
    }
}

fn lp_in_command(c: &Command) -> Option<String> {
    match c {
        Command::Param { name, .. } => Some(name.clone()),
        Command::Hole { hole, .. } => lp_in_operand(&hole.expr),
        Command::Func(call)
        | Command::Agg(call)
        | Command::RecordWith(call)
        | Command::RecordPush { call, .. }
        | Command::AggRecord { call, .. } => call.args.iter().find_map(lp_in_arg),
        Command::Expr(e)
        | Command::AggExpr(e)
        | Command::ExprPush { expr: e, .. }
        | Command::AggPush {
            body: e,
            window: None,
            ..
        } => lp_in_operand(e),
        Command::AggPush {
            body: e,
            window: Some(w),
            ..
        } => lp_in_operand(e).or_else(|| w.cond.as_ref().and_then(lp_in_pred)),
        Command::Subcontext { body, .. } => leftover_param(body),
        Command::MapPipe(inner)
        | Command::Repeat { command: inner, .. }
        | Command::Attach { command: inner, .. }
        | Command::Fold { command: inner, .. }
        | Command::RowFold { command: inner, .. } => lp_in_command(inner),
        Command::Nav(b) => lp_in_branch(b),
        Command::Select(p) => lp_in_predicate(p),
        Command::Filter(e) => lp_in_pred(e),
        // Nothing in these holds a command or a path. Every variant
        // is named, here and in the walks below: one added to the
        // tree does not compile until it is placed (the wildcards
        // these matches ended in let a thread filter's condition, a
        // step's condition, a switch and a table's cells pass
        // unsearched).
        Command::Push(_)
        | Command::AggRecall(_)
        | Command::Recall(_)
        | Command::Splice(_)
        | Command::SpliceAs { .. }
        | Command::SessionPush(_)
        | Command::Spread { .. }
        | Command::FieldsPush => None,
    }
}

fn lp_in_arg(a: &Arg) -> Option<String> {
    match a {
        Arg::Expr(e) | Arg::Opt { value: Some(e), .. } => lp_in_operand(e),
        Arg::Lit(Value::Quarq(q)) => leftover_in_commands(&q.body),
        Arg::Hole(h) => lp_in_operand(&h.expr),
        Arg::Pairs { keys, values } => lp_in_operand(keys).or_else(|| lp_in_operand(values)),
        Arg::Key(_)
        | Arg::Lit(_)
        | Arg::Range(..)
        | Arg::Named { .. }
        | Arg::Opt { value: None, .. } => None,
    }
}

/// A bracket: a range form's parameter left unresolved (a quarq body
/// the invocation did not reach), and what a condition or a computed
/// position holds.
fn lp_in_predicate(p: &Predicate) -> Option<String> {
    match p {
        Predicate::RangeForm(a, b) => [a, b].into_iter().find_map(|b| match b {
            Bound::Param(p) => Some(p.clone()),
            _ => None,
        }),
        Predicate::Expr(e) => lp_in_pred(e),
        Predicate::Computed(op) => lp_in_operand(op),
        Predicate::Positions(list) => list.iter().find_map(lp_in_predicate),
        Predicate::Index(_) | Predicate::Range(..) => None,
    }
}
fn lp_in_elem(e: &PathElem) -> Option<String> {
    match e {
        PathElem::Param(p) => Some(p.clone()),
        PathElem::Hole(h) => lp_in_operand(&h.expr),
        PathElem::Push {
            body: PushBody::Query(q),
            ..
        } => leftover_param(q),
        PathElem::Push {
            body: PushBody::Expr(e),
            ..
        } => lp_in_operand(e),
        PathElem::Group(g) => g
            .alts
            .iter()
            .flatten()
            .find_map(lp_in_elem)
            .or_else(|| g.predicates.iter().find_map(lp_in_predicate)),
        PathElem::Step(s) => s.predicates.iter().find_map(lp_in_predicate),
        PathElem::Mark(_) => None,
    }
}
fn lp_in_operand(o: &Operand) -> Option<String> {
    match o {
        Operand::Lit(Value::Quarq(q)) => leftover_in_commands(&q.body)
            .or_else(|| q.holes.iter().find_map(|h| lp_in_operand(&h.expr))),
        Operand::Hole(h) => lp_in_operand(&h.expr),
        Operand::Piped { expr, commands }
        | Operand::RelRead {
            rel: expr,
            reads: commands,
        } => lp_in_operand(expr).or_else(|| leftover_in_commands(commands)),
        Operand::Rel { steps, anchor, .. } => {
            let anchor = match anchor {
                Anchor::Id(op) => lp_in_operand(op),
                _ => None,
            };
            anchor.or_else(|| steps.iter().find_map(lp_in_elem))
        }
        Operand::Ctx { steps, .. } => steps.iter().find_map(lp_in_elem),
        Operand::Arith { left, right, .. }
        | Operand::Concat { left, right, .. }
        | Operand::Coalesce { left, right } => lp_in_operand(left).or_else(|| lp_in_operand(right)),
        Operand::Index { base, rows, cols } => lp_in_operand(base)
            .or_else(|| lp_in_index(rows))
            .or_else(|| cols.as_ref().and_then(lp_in_index)),
        Operand::Neg(i)
        | Operand::Not(i, _)
        | Operand::Doubled { inner: i, .. }
        | Operand::Desc(i)
        | Operand::Gathered(i)
        | Operand::Deref(i)
        | Operand::Spread(i)
        | Operand::Invoking(i)
        | Operand::Position(i)
        | Operand::Driver(i) => lp_in_operand(i),
        Operand::Through { base, .. }
        | Operand::Field { base, .. }
        | Operand::ValueMeta { base, .. } => lp_in_operand(base),
        Operand::Projected { base, shape } => lp_in_operand(base).or_else(|| match shape {
            ProjShape::Value(v) | ProjShape::Key { key: v, .. } => lp_in_operand(v),
            ProjShape::Columns { items, index, .. } => items
                .iter()
                .find_map(|(_, item)| lp_in_operand(item))
                .or_else(|| index.as_deref().and_then(lp_in_operand)),
        }),
        Operand::Typed { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. }
        | Operand::InType { inner, .. } => lp_in_operand(inner),
        Operand::List(items) => items.iter().find_map(lp_in_operand),
        Operand::Row(items) => items.iter().find_map(|(_, e)| lp_in_operand(e)),
        Operand::Cond { cond, then, other } => lp_in_pred(cond)
            .or_else(|| lp_in_operand(then))
            .or_else(|| lp_in_operand(other)),
        Operand::Group(e) => lp_in_pred(e),
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => lp_in_operand(scrutinee)
            .or_else(|| {
                arms.iter()
                    .find_map(|(t, _, r)| lp_in_operand(t).or_else(|| lp_in_operand(r)))
            })
            .or_else(|| lp_in_operand(other)),
        Operand::Interp(segs) => segs.iter().find_map(|seg| match seg {
            InterpSeg::Text(_) => None,
            InterpSeg::Expr(e) | InterpSeg::Strict(e, _) => lp_in_operand(e),
            InterpSeg::Default(e, d) => lp_in_operand(e).or_else(|| lp_in_operand(d)),
        }),
        Operand::Table { rows, .. } => rows.iter().find_map(|row| match row {
            TableRow::List(items) => items.iter().find_map(lp_in_operand),
            TableRow::Record(items) => items.iter().find_map(|(_, i)| lp_in_operand(i)),
        }),
        Operand::RecordArray { rows, .. } => {
            rows.iter().flatten().find_map(|(_, i)| lp_in_operand(i))
        }
        Operand::Apply { base, .. } => lp_in_operand(base),
        Operand::PeerReg { at: Some(at), .. } => lp_in_operand(at),
        Operand::Range { from, to, step } => [from, to, step]
            .into_iter()
            .flatten()
            .find_map(|bound| lp_in_operand(bound)),
        Operand::LabelIndex { base, labels } => {
            lp_in_operand(base).or_else(|| labels.iter().find_map(lp_in_operand))
        }
        // the leaves
        Operand::Lit(_)
        | Operand::PeerReg { at: None, .. }
        | Operand::Pattern(_)
        | Operand::Recall(_)
        | Operand::Topic
        | Operand::Cursor
        | Operand::MinusItem { .. }
        | Operand::WindowedRead { .. }
        | Operand::NamedCaptures
        | Operand::ThreadOrdinal
        | Operand::GroupOrdinal
        | Operand::ThreadCount
        | Operand::GroupCount
        | Operand::LocalOrdinal
        | Operand::WalkFact { .. }
        | Operand::StepsTaken
        | Operand::Param(_)
        | Operand::Capture(_)
        | Operand::Edge { .. }
        | Operand::Topics
        | Operand::Positions { .. }
        | Operand::Matrix { .. }
        | Operand::CtxTable
        | Operand::Seed
        | Operand::Now
        | Operand::Edges { .. } => None,
    }
}
fn lp_in_index(spec: &IndexSpec) -> Option<String> {
    match spec {
        IndexSpec::Expr(e) => lp_in_operand(e),
        IndexSpec::Cond(c) => lp_in_pred(c),
        IndexSpec::List(items) | IndexSpec::Coords(items) => items.iter().find_map(lp_in_index),
        IndexSpec::At(_) | IndexSpec::Range(..) | IndexSpec::Name(_) | IndexSpec::Unit(_) => None,
    }
}

fn lp_in_pred(e: &PredExpr) -> Option<String> {
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => lp_in_pred(a).or_else(|| lp_in_pred(b)),
        PredExpr::Not(a) => lp_in_pred(a),
        PredExpr::Compare(l, _, r) => lp_in_operand(l).or_else(|| lp_in_operand(r)),
        PredExpr::Chain(os, _) => os.iter().find_map(lp_in_operand),
        PredExpr::Truthy(o) => lp_in_operand(o),
    }
}

/// Every binder name and named recall of a command sequence passed
/// through `f` — the pushes, the marks, the session push, the
/// attaching push, `$.name` in every operand, nested bodies and
/// quarq literals included. The marking of a template's binders and
/// their renaming at the graft are the two uses.
fn rename_in_commands(commands: &mut [Command], f: &mut dyn FnMut(&str) -> String) {
    for c in commands.iter_mut() {
        rename_in_command(c, f);
    }
}

fn rename_in_query(q: &mut Query, f: &mut dyn FnMut(&str) -> String) {
    for corr in &mut q.correlations {
        rename_in_query(corr, f);
    }
    for b in &mut q.branches {
        rename_in_branch(b, f);
    }
    rename_in_commands(&mut q.pipeline, f);
}

/// An anchor's part in the renaming: the name a mark is read under
/// goes with its binder (`$$.m`, `((@m))`). It did not: a template's
/// own mark was renamed at the graft and its read left as written,
/// so `q(| .m | /title | $$.m::year)` in a macro was "no push '.m'
/// before this point; the regulae are .m·1" (found 2026-11-25,
/// building the private mark, which is read the same way).
fn rename_anchor(a: &mut Anchor, f: &mut dyn FnMut(&str) -> String) {
    match a {
        Anchor::Id(op) => rename_in_operand(op, f),
        Anchor::Mark(n) | Anchor::MarksNamed(n) => {
            if crate::syntax::ast::name_hole(n).is_none() {
                *n = f(n);
            }
        }
        _ => {}
    }
}

fn rename_in_branch(b: &mut Branch, f: &mut dyn FnMut(&str) -> String) {
    rename_anchor(&mut b.anchor, f);
    for e in &mut b.steps {
        rename_in_elem(e, f);
    }
    rename_in_commands(&mut b.fields, f);
}

fn rename_reg(r: &mut RegRef, f: &mut dyn FnMut(&str) -> String) {
    if let RegRef::Named(n) = r
        && crate::syntax::ast::name_hole(n).is_none()
    {
        *n = f(n);
    }
}

/// (a name an expansion computes is left to the fill: the material
/// came from the arguments or the data, and the caller means to see
/// it)
fn rename_name(n: &mut Option<String>, f: &mut dyn FnMut(&str) -> String) {
    if let Some(n) = n
        && crate::syntax::ast::name_hole(n).is_none()
    {
        *n = binder(n, f);
    }
}

thread_local! {
    /// Whether the name a renaming closure is being handed is a
    /// binder's: a push's, a mark's, an attaching push's. A recall's
    /// name is handed with this unset.
    static AT_BINDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` over a binder's name, told as one ([`AT_BINDER`]).
fn binder(name: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    AT_BINDER.with(|b| b.set(true));
    let named = f(name);
    AT_BINDER.with(|b| b.set(false));
    named
}

fn rename_in_command(c: &mut Command, f: &mut dyn FnMut(&str) -> String) {
    match c {
        Command::Push(name) => rename_name(name, f),
        Command::SessionPush(name) => {
            if crate::syntax::ast::name_hole(name).is_none() {
                *name = binder(name, f);
            }
        }
        Command::Subcontext { name, body } => {
            rename_name(name, f);
            rename_in_query(body, f);
        }
        Command::ExprPush { name, expr } => {
            rename_name(name, f);
            rename_in_operand(expr, f);
        }
        // the selector's regulae with the push: a template folds by
        // its own binder (`q(| .g($col) @|{.g} count)` was "no push
        // '.g' in the query", the binder renamed and the
        // selector not)
        Command::AggPush {
            name,
            body,
            regs,
            window,
            ..
        } => {
            rename_name(name, f);
            rename_in_operand(body, f);
            for r in regs {
                rename_reg(r, f);
            }
            if let Some(cond) = window.as_mut().and_then(|w| w.cond.as_mut()) {
                rename_in_pred(cond, f);
            }
        }
        Command::RecordPush { name, call, .. } => {
            rename_name(name, f);
            rename_in_args(&mut call.args, f);
        }
        Command::Attach { name, command } => {
            rename_name(name, f);
            rename_in_command(command, f);
        }
        Command::Func(call)
        | Command::Agg(call)
        | Command::RecordWith(call)
        | Command::AggRecord { call, .. } => rename_in_args(&mut call.args, f),
        Command::Expr(e) | Command::AggExpr(e) => rename_in_operand(e, f),
        Command::Recall(r)
        | Command::Splice(r)
        | Command::SpliceAs { reg: r, .. }
        | Command::AggRecall(r) => rename_reg(r, f),
        Command::Select(Predicate::Expr(e)) | Command::Filter(e) => rename_in_pred(e, f),
        // `@| [$.k]`
        Command::Select(Predicate::Computed(o)) => rename_in_operand(o, f),
        Command::Nav(b) => rename_in_branch(b, f),
        Command::MapPipe(inner)
        | Command::Repeat { command: inner, .. }
        | Command::RowFold { command: inner, .. } => rename_in_command(inner, f),
        Command::Fold { regs, command } => {
            for r in regs {
                rename_reg(r, f);
            }
            rename_in_command(command, f);
        }
        Command::Hole { hole, .. } => rename_in_operand(&mut hole.expr, f),
        Command::Select(_)
        | Command::Param { .. }
        | Command::Spread { .. }
        | Command::FieldsPush => {}
    }
}

fn rename_in_args(args: &mut [Arg], f: &mut dyn FnMut(&str) -> String) {
    for a in args.iter_mut() {
        match a {
            Arg::Expr(e) | Arg::Opt { value: Some(e), .. } => rename_in_operand(e, f),
            Arg::Pairs { keys, values } => {
                rename_in_operand(keys, f);
                rename_in_operand(values, f);
            }
            Arg::Hole(h) => rename_in_operand(&mut h.expr, f),
            Arg::Lit(Value::Quarq(q)) => {
                let mut op = Operand::Lit(Value::Quarq(q.clone()));
                rename_in_operand(&mut op, f);
                if let Operand::Lit(v) = op {
                    *a = Arg::Lit(v);
                }
            }
            _ => {}
        }
    }
}

fn rename_in_elem(e: &mut PathElem, f: &mut dyn FnMut(&str) -> String) {
    match e {
        PathElem::Mark(name) => rename_name(name, f),
        PathElem::Push { name, body } => {
            rename_name(name, f);
            match body {
                PushBody::Query(q) => rename_in_query(q, f),
                PushBody::Expr(e) => rename_in_operand(e, f),
            }
        }
        PathElem::Step(s) => {
            for p in &mut s.predicates {
                match p {
                    Predicate::Expr(e) => rename_in_pred(e, f),
                    // `/x[$.k]`: brackets that read a regula alone
                    Predicate::Computed(o) => rename_in_operand(o, f),
                    _ => {}
                }
            }
        }
        PathElem::Group(g) => {
            for alt in &mut g.alts {
                for e in alt {
                    rename_in_elem(e, f);
                }
            }
            for p in &mut g.predicates {
                if let Predicate::Expr(e) = p {
                    rename_in_pred(e, f);
                }
            }
        }
        PathElem::Hole(h) => rename_in_operand(&mut h.expr, f),
        PathElem::Param(_) => {}
    }
}

fn rename_in_index(spec: &mut IndexSpec, f: &mut dyn FnMut(&str) -> String) {
    match spec {
        IndexSpec::Expr(e) => rename_in_operand(e, f),
        IndexSpec::Cond(c) => rename_in_pred(c, f),
        IndexSpec::List(items) | IndexSpec::Coords(items) => {
            for i in items {
                rename_in_index(i, f);
            }
        }
        IndexSpec::At(_) | IndexSpec::Range(..) | IndexSpec::Name(_) | IndexSpec::Unit(_) => {}
    }
}

fn rename_in_pred(e: &mut PredExpr, f: &mut dyn FnMut(&str) -> String) {
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => {
            rename_in_pred(a, f);
            rename_in_pred(b, f);
        }
        PredExpr::Not(a) => rename_in_pred(a, f),
        PredExpr::Compare(l, _, r) => {
            rename_in_operand(l, f);
            rename_in_operand(r, f);
        }
        PredExpr::Chain(os, _) => {
            for o in os {
                rename_in_operand(o, f);
            }
        }
        PredExpr::Truthy(o) => rename_in_operand(o, f),
    }
}

fn rename_in_operand(o: &mut Operand, f: &mut dyn FnMut(&str) -> String) {
    match o {
        Operand::Recall(r) => rename_reg(r, f),
        Operand::PeerReg { at, reg } => {
            if let Some(at) = at {
                rename_in_operand(at, f);
            }
            rename_reg(reg, f);
        }
        Operand::Lit(Value::Quarq(q)) => {
            let mut body = (*q.body).clone();
            rename_in_commands(&mut body, f);
            let mut holes = (*q.holes).clone();
            for h in &mut holes {
                rename_in_operand(&mut h.expr, f);
            }
            *o = Operand::Lit(if holes.is_empty() {
                quarq_literal(body)
            } else {
                Value::quarq_template(body, holes)
            });
        }
        Operand::Hole(h) => rename_in_operand(&mut h.expr, f),
        Operand::Rel { steps, anchor, .. } => {
            rename_anchor(anchor, f);
            for e in steps {
                rename_in_elem(e, f);
            }
        }
        Operand::Ctx { steps, .. } => {
            for e in steps {
                rename_in_elem(e, f);
            }
        }
        Operand::Arith { left, right, .. }
        | Operand::Concat { left, right, .. }
        | Operand::Coalesce { left, right } => {
            rename_in_operand(left, f);
            rename_in_operand(right, f);
        }
        Operand::Row(items) => {
            for (_, i) in items {
                rename_in_operand(i, f);
            }
        }
        Operand::Neg(i)
        | Operand::Not(i, _)
        | Operand::Doubled { inner: i, .. }
        | Operand::Desc(i)
        | Operand::Gathered(i)
        | Operand::Deref(i)
        | Operand::Spread(i)
        | Operand::Invoking(i)
        | Operand::Position(i)
        | Operand::Driver(i)
        | Operand::Typed { inner: i, .. }
        | Operand::InUnit { inner: i, .. }
        | Operand::InOffset { inner: i, .. }
        | Operand::InType { inner: i, .. } => rename_in_operand(i, f),
        Operand::Through { base, .. }
        | Operand::Field { base, .. }
        | Operand::ValueMeta { base, .. } => rename_in_operand(base, f),
        // an applied quarq's regula (`$_&$.f`)
        Operand::Apply { base, reg, .. } => {
            rename_in_operand(base, f);
            rename_reg(reg, f);
        }
        // a template's own regula read in an index is renamed with
        // its push (`.k(2) | @(10; 20; 30)[$.k]` read the caller's
        // `.k`)
        Operand::Index { base, rows, cols } => {
            rename_in_operand(base, f);
            rename_in_index(rows, f);
            if let Some(c) = cols {
                rename_in_index(c, f);
            }
        }
        Operand::Projected { base, shape } => {
            rename_in_operand(base, f);
            match shape {
                ProjShape::Value(v) | ProjShape::Key { key: v, .. } => rename_in_operand(v, f),
                ProjShape::Columns { items, index, .. } => {
                    for (_, item) in items {
                        rename_in_operand(item, f);
                    }
                    if let Some(i) = index {
                        rename_in_operand(i, f);
                    }
                }
            }
        }
        Operand::LabelIndex { base, labels } => {
            rename_in_operand(base, f);
            for l in labels {
                rename_in_operand(l, f);
            }
        }
        Operand::List(items) => {
            for i in items {
                rename_in_operand(i, f);
            }
        }
        Operand::Range { from, to, step } => {
            for bound in [from, to, step].into_iter().flatten() {
                rename_in_operand(bound, f);
            }
        }
        Operand::Piped { expr, commands }
        | Operand::RelRead {
            rel: expr,
            reads: commands,
        } => {
            rename_in_operand(expr, f);
            rename_in_commands(commands, f);
        }
        Operand::Cond { cond, then, other } => {
            rename_in_pred(cond, f);
            rename_in_operand(then, f);
            rename_in_operand(other, f);
        }
        Operand::Group(e) => rename_in_pred(e, f),
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => {
            rename_in_operand(scrutinee, f);
            for (t, _, r) in arms {
                rename_in_operand(t, f);
                rename_in_operand(r, f);
            }
            rename_in_operand(other, f);
        }
        Operand::Interp(segs) => {
            for seg in segs {
                match seg {
                    InterpSeg::Text(_) => {}
                    InterpSeg::Expr(e) | InterpSeg::Strict(e, _) => rename_in_operand(e, f),
                    InterpSeg::Default(e, d) => {
                        rename_in_operand(e, f);
                        rename_in_operand(d, f);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The union of register names a macro's arguments invite (ruling
/// #22) — computed before the arguments are consumed by expansion.
fn invites_of(expander: &dyn Expander, args: &[Operand]) -> std::collections::BTreeSet<String> {
    let mut s = std::collections::BTreeSet::new();
    for a in args {
        s.extend(expander.operand_invites(a));
    }
    s
}

/// Where a reading that may not stand began (see
/// [`Parser::checkpoint`]).
struct Checkpoint {
    pos: usize,
    /// The expansions of the template being parsed; `None` outside
    /// a `q(…)`.
    holes: Option<usize>,
    hole_sites: usize,
    unit_operands: usize,
    captures: usize,
    first_steps: usize,
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    /// Fragments defined so far (pre-seeded plus inline).
    defs: Defs,
    /// The parameter names in scope while parsing a def body
    /// (empty outside one); `$name` operands must be among them.
    def_params: Vec<String>,
    /// What expands a macro and reads a fragment's register usage:
    /// the layer that can evaluate, over the dataset when there is one.
    expander: &'a dyn Expander,
    /// How many path-pattern groups enclose the current position.
    /// Inside one, a bare `.` in matcher position is the pattern dot
    /// wildcard; outside, it stays a literal name. Predicates reset
    /// the scope (their operand paths are not pattern content).
    pattern_depth: usize,
    /// The name of the step being read, where it is an interpolated
    /// text (`/"${.k}"`): the condition `finish_step` gives the step
    /// in its place.
    computed_step_name: Option<Operand>,
    /// How many predicates enclose the current position. Inside one,
    /// reverse resolution (`<--`) is refused: it walks the whole arbor
    /// per candidate node, so the spec restricts a predicate's nested
    /// paths to descending navigation and outgoing edges (`<-` — an
    /// adapter-indexed backlink — is allowed).
    predicate_depth: usize,
    /// Whether `&::n`, the dereferenced projection, may stand where
    /// the parser is: reading an ordinal in a value's brackets, and
    /// in no bracket written inside that reading.
    deref_stands: bool,
    /// The token at which a value in HEAD POSITION starts: what is
    /// written there stands directly after a pipe, or is the value
    /// of a field of a structure that does (a record or a list, to
    /// any depth), and a call that begins it reads the pipe's value
    /// as a call after the pipe does (the user's
    /// rulings of 2026-12-08 and 12-09: "head position (immediately
    /// following the pipe) is stdin, otherwise it is op0 ...
    /// Structured commands fall under this rule, with the
    /// interpretation that the entire structured command is either
    /// in head position or not"). A position, so that a second read
    /// of the same tokens after a rewind finds the same answer, and
    /// nothing written further inside the value is taken for it.
    head_at: Option<usize>,
    /// The token at which the expression of a STAGE starts, where the
    /// stage is a call that an operator follows (`| round(1) + 1`):
    /// the call there is held to the stage's own count
    /// (`nested_at_a_stage`), so that it is read as it is alone,
    /// where a call at the head of a field is the nested form
    /// whenever it is one over (`one_over`).
    stage_at: Option<usize>,
    /// What the pipe item being read follows, as a bracket would be
    /// written on it without the pipe (`#`, `sort_by(:Year; --desc)`,
    /// `::tags`): the refusal of a retired piped bracket names the
    /// spelling from it. `None` where nothing of the kind stands
    /// before the pipe: the topic's own, `$_[…]`.
    before_pipe: Option<String>,
    /// The projection a query's one branch ends in (`::tags`), while
    /// its pipeline is read: what the first pipe item follows.
    head_base: Option<String>,
    /// The brackets open around the cursor, innermost last: the
    /// position of the first token inside, and whether the bracket's
    /// subject is a value (after a pipe, on a value) or a step's
    /// node. The short comparison reads it (see `short_left`).
    short_side: Vec<(usize, bool)>,
    /// The refusal `short_left` last raised for a short comparison
    /// at a step: a predicate fragment's definition reads it, and
    /// takes the bracket by the value's reading.
    short_refused: Option<String>,
    /// The operands being read are a command's that takes a range
    /// ([`range_operand`](crate::syntax::registry::range_operand)):
    /// a bound of the range may be computed, `substr(..(n))`.
    range_operands: bool,
    /// The `..` token after which such an operand's range may end
    /// open, `substr((n)..)`: a range value needs its end anywhere
    /// else outside brackets.
    open_end_at: Option<usize>,
    /// How many correlations enclose the cursor: `$$0` names the
    /// driver only inside a join condition.
    correlation_depth: usize,
    /// Inside a fragment body: `$$0` is admitted here and judged at
    /// the splice site instead (see [`Def::uses_driver`]).
    in_def_body: bool,
    /// Set while a fragment body parses when `$$0` appears outside
    /// any join of the body's own, directly or through a fragment
    /// the body invokes.
    body_uses_driver: bool,
    /// The unit operands a fragment body spelled that no dataset
    /// could judge yet (see [`Def::unit_operands`]).
    body_unit_operands: Vec<(String, String)>,
    /// How deeply the recursive-descent constructs (parenthesized
    /// expressions, path groups, `!` chains) are nested right now.
    /// Bounded by [`MAX_NEST`]: unbounded, a long run of `(` is a
    /// stack overflow (an abort, not an error) — and macro expansion
    /// re-enters the parser, so adversarial *data* can reach this.
    nest_depth: usize,
    /// How many else-branches deep the conditional being read
    /// stands: each arm of `(a ? x : b ? y : …)` is a level of the
    /// parser, of the tree and of everything that walks it. Bounded
    /// by [`MAX_ARMS`].
    arm_depth: usize,
    /// How many try-a-query fallback sites enclose the current
    /// position (subcontext bodies, pattern pushes). Inside one, the
    /// expression head is off: those sites probe `parse_query` and
    /// fall back to a value expression, and the head would make the
    /// probe spuriously succeed with a root anchor where the value
    /// reading (anchored at the current node) is the meaning.
    subquery_depth: usize,
    /// The union element just read was an expression head: set where
    /// the head's arm ends and taken by `parse_query` in its next
    /// statement, into the query's own mark (`Query::head`).
    head_opened: bool,
    /// How many command parentheses (operand lists) enclose the current
    /// position. A command's parentheses hold its operands and options, and a
    /// bare word there is the short spelling of a quoted string
    /// (`stem(ru)`, `sort(atergo)`); everywhere else — a body —
    /// a bare word names a command applied to the body's seed.
    arg_depth: usize,
    /// Set while an option's value reads: a spaced dash-led word
    /// after it (`--to=1 -9`) is the next option of the segment, not
    /// a one-sided minus.
    in_option_value: bool,
    /// Where the option's value now being parsed begins (a token
    /// index), for the nesting test of [`Parser::path_continues`].
    option_value_from: usize,
    /// Set while a value of the table constructor's options reads
    /// (`#(-c=:bar:A<int>)`): a trait may stand there on a column
    /// named by its path of levels, where elsewhere a trait on a
    /// field of a field is refused as standing on a value.
    path_projectors: bool,
    /// Inside a keyed aggregate's parentheses (`sort_by(…)`): the
    /// rounded `-:col` there is the descending core-field key.
    keyed_args: bool,
    /// Ruling #22 (invited capture): the uninvited register pushes
    /// of each macro expansion this parser directly initiated, held
    /// for the end-of-parse sweep. `RefCell` because expansion runs
    /// behind `&self`.
    captures: std::cell::RefCell<Vec<CaptureRec>>,
    /// The generated text of each macro expansion this parser
    /// directly initiated, in source order — `macroexpand-1`'s raw
    /// material (`qua --expand-1`). Nested invocations expand in
    /// nested parsers and do not report here.
    first_steps: std::cell::RefCell<Vec<String>>,
    /// The expansions of the quarq template being parsed (design
    /// paper: the quasiquote), in reading order; `None` outside a
    /// `q(…)`, where a `${…}` in syntax position is refused.
    template_holes: Option<Vec<Hole>>,
    /// Where each of them stands, by its token: a reading the parser
    /// backs out of and takes again is one expansion, with one index.
    hole_sites: Vec<usize>,
    /// Inside a `macro` body: a quarq template's binders are marked
    /// template-born as they are parsed (design paper: Hygiene).
    in_macro_body: bool,
    /// The expansions this parser grafted structurally, numbering
    /// the fresh names of each.
    expansions: std::cell::Cell<usize>,
    /// How deep the parse stands in quarq literals: a private binder
    /// takes its fresh name where the OUTERMOST literal closes, so a
    /// nested quarq reads the outer's (ruling 2026-11-25).
    quarq_depth: usize,
    /// Whether the tokens hold a private binder at all (`.&t`, a
    /// read, a mark): the walks that name one or refuse one run only
    /// then. An ordinary query pays nothing for them, and a long
    /// flat expression is not walked to its depth a second time (`=
    /// 1 + 1 + …` overflowed the stack in the refusal's probe).
    private_seen: bool,
    /// The property pushes the selector just read holds
    /// (`@|{.::name}`, ruling 2026-11-26): each is made on every
    /// thread before the command the selector stands on, so the
    /// reader of that command places them first
    /// ([`Parser::selector_pushes_first`]).
    selector_pushes: Vec<(String, String)>,
}

/// Nesting depth past which parsing refuses (see
/// [`Parser::nest_depth`]). Far beyond any real query, and small
/// enough that the deepest frame chain (each `(` costs several
/// stack frames through the group/operand dual reading) fits the
/// smallest stacks in play — test threads (2 MB) and wasm — with
/// room to spare: at 64 the chain ran within a tenth of the 2 MB.
const MAX_NEST: usize = 56;

/// The longest flat chain of one expression: the operands of
/// `a + b + c + …` (or `++`, `*`, …) and the arms of a conditional
/// written one after another. A chain is a tree as deep as it is
/// long, walked by recursion at every stage (the checks, the
/// unparser, the evaluator, the drop): past a few thousand levels a
/// query aborted the process on a stack overflow. Far beyond a
/// written query; a generated one of that size wants a list and a
/// reducer, or a value match over a table.
const MAX_CHAIN: usize = 5000;
const MAX_ARMS: usize = 3000;

fn chain_too_long() -> QuarbError {
    QuarbError::parse(format!(
        "an expression chains more than {MAX_CHAIN} operands: gather them in a list and reduce it ('@(…) | sum')"
    ))
}

/// The refusal of a value read through more than [`MAX_CHAIN`]
/// brackets and fields in a row (`v[1][1]…`, `v:a:b…`): each nests
/// one node, and the tree is walked by recursion as a chain of
/// operators is. 200,000 brackets in a definitions file aborted the
/// process on a stack overflow.
fn reads_too_long() -> QuarbError {
    QuarbError::parse(format!(
        "a value is read through more than {MAX_CHAIN} brackets and fields in a row"
    ))
}

/// A record written as an option's value (`--units=%(pounds = _lb)`),
/// as the literal it folds to: the record literal itself, or the row
/// form the option reader hands over (`%(a = x)` with every field a
/// literal); `None` for anything else.
pub(crate) fn record_operand(op: Operand) -> Option<Operand> {
    // a field's value: a literal, or the unit's suffix form `_lb`,
    // which the lexer reads as the parameter `$lb` — no parameter
    // stands in a dictionary, so the word is the unit
    fn field_value(v: &Operand) -> Option<Value> {
        match v {
            Operand::Lit(v) => Some(v.clone()),
            Operand::Param(n) => Some(Value::Str(format!("_{n}"))),
            _ => None,
        }
    }
    match op {
        op @ Operand::Lit(Value::Record(_)) => Some(op),
        // the record constructor as the option reader of a command
        // body hands it over: `%(pounds = _lb)` piped on the topic
        Operand::Piped { ref commands, .. }
            if let [Command::Func(call)] = commands.as_slice()
                && matches!(call.name.as_str(), "rec" | "record") =>
        {
            let mut fields: Vec<(String, Value)> = Vec::new();
            let mut args = call.args.iter();
            while let Some(arg) = args.next() {
                match arg {
                    Arg::Lit(Value::Str(name)) => {
                        let value = match args.next()? {
                            Arg::Expr(e) => field_value(e).or_else(|| fold_closed(e))?,
                            Arg::Lit(v) => v.clone(),
                            _ => return None,
                        };
                        fields.push((name.clone(), value));
                    }
                    _ => return None,
                }
            }
            Some(Operand::Lit(Value::Record(fields.into())))
        }
        Operand::Row(items) => {
            let mut fields: Vec<(String, Value)> = Vec::new();
            for (name, value) in items {
                let (Some(name), Some(v)) = (name, field_value(&value)) else {
                    return None;
                };
                fields.push((name.text, v));
            }
            Some(Operand::Lit(Value::Record(fields.into())))
        }
        _ => None,
    }
}

/// An option's name split from its column scope: `--null:Price` is
/// (`--null`, Some(`Price`)); a name with no colon has none (the
/// header-units round, ruling 2026-11-09).
pub(crate) fn split_option_scope(name: &str) -> (&str, Option<&str>) {
    match name.split_once(':') {
        Some((base, scope)) if base.starts_with('-') && !scope.is_empty() => (base, Some(scope)),
        _ => (name, None),
    }
}

/// Run one level of the parser's recursion with room for it: when
/// the remaining stack is below the red zone, the level runs on a
/// fresh heap segment. A debug build spends tens of kilobytes of
/// stack per nesting level, so [`MAX_NEST`] levels do not fit the
/// 2 MiB of a test thread or a tokio worker; the bound refuses the
/// deeper query, the growth keeps the levels under it from
/// overflowing. Where the stack cannot be measured (wasm) the
/// level runs in place.
#[inline(always)]
fn grow_stack<T>(f: impl FnOnce() -> T) -> T {
    stacker::maybe_grow(256 * 1024, 2 * 1024 * 1024, f)
}

/// Where a path-position splice stands (spec: Bodies and Splice
/// Positions) — inside a branch's walk, or as (part of) a group
/// alternative. The distinction matters only for projections: a
/// projected body may end a branch, but a group alternative walks on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SplicePos {
    MidPath,
    GroupAlt,
}

/// Whether a fragment body (or a macro expansion) is plain
/// navigation the branch machinery can splice into a walk: no
/// pipeline, no correlation, every branch starting at the current
/// node — and, for a union, no projections (a multi-branch splice
/// becomes a path-pattern group, and groups carry no projections).
fn splices_as_path(q: &Query) -> bool {
    q.correlations.is_empty()
        && q.pipeline.is_empty()
        && q.branches.iter().all(|b| b.anchor == Anchor::Current)
        // (a chain of a branch's own, `/a:%(::x)` in a union, is a
        // projection to this test: a group carries neither)
        && (q.branches.len() == 1 || q.branches.iter().all(|b| !b.yields_values()))
}

/// Wrap spliced elements in a path-pattern group carrying the
/// trailing refinement. A body that is already exactly one bare
/// group (the `def &clean: (…);` idiom) adopts the refinement
/// directly, so the canonical form stays flat: `/cookies/C&clean+`
/// prints as `/cookies/C(…)+`, not `((…))+`.
fn group_wrap(
    elems: Vec<PathElem>,
    quant: Quant,
    predicates: Vec<Predicate>,
    reach: Reach,
) -> Vec<PathElem> {
    if elems.len() == 1
        && let Some(PathElem::Group(g)) = elems.first()
        && g.quant
            == (Quant {
                min: 1,
                max: Some(1),
                budget: None,
                function: None,
            })
        && g.predicates.is_empty()
        && g.reach == Reach::All
    {
        let Some(PathElem::Group(mut g)) = elems.into_iter().next() else {
            unreachable!("shape checked above");
        };
        g.quant = quant;
        g.predicates = predicates;
        g.reach = reach;
        return vec![PathElem::Group(g)];
    }
    vec![PathElem::Group(Group {
        alts: vec![elems],
        quant,
        more: Vec::new(),
        predicates,
        traits: Vec::new(),
        reach,
        selectors: Vec::new(),
    })]
}

/// Whether any step in these elements walks reverse resolution
/// (`<--`) — refused inside predicates, where a def body parsed at
/// depth zero could otherwise smuggle it in. Push bodies parse in
/// their own scopes and stay out of the walk.
fn walks_reverse_resolve(elems: &[PathElem]) -> bool {
    elems.iter().any(|e| match e {
        PathElem::Step(s) => matches!(
            s.axis,
            Axis::ReverseResolve { scope: None, .. } | Axis::ValueMatch { scope: None, .. }
        ),
        PathElem::Group(g) => g.alts.iter().any(|a| walks_reverse_resolve(a)),
        PathElem::Mark(_) | PathElem::Push { .. } | PathElem::Hole(_) | PathElem::Param(_) => false,
    })
}

/// The static execution mode between pipeline commands (spec:
/// Execution Modes). Navigation mode: the thread is a node with no
/// live topic — steps may fan out. Value mode: a projection or
/// command has produced a live topic — a step would drop it, so
/// path-shaped commands refuse until a push (`| .`) pushes the topic
/// and returns the thread to navigation mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PipeMode {
    Nav,
    Value,
}

/// A command's mode-out given its mode-in. Pushes of every spelling
/// return to navigation mode (the push pushes the topic; spec:
/// "Pushes transition from value mode back to navigation mode").
/// Filters and selection by ordinal preserve the mode; everything
/// that produces or transforms a topic enters value mode; a
/// navigation command ends in the mode its optional projection
/// implies.
/// Whether a push body's last position is navigation — its pipeline's
/// mode out is navigation, or, with no pipeline, its last branch
/// carries no projection (ruling 2026-11-06: a push body ends in a
/// value; the static test, never data-dependent).
pub(crate) fn body_ends_in_navigation(body: &Query) -> bool {
    let start = match body.branches.last() {
        // (a projection, or in a union a chain of the branch's own:
        // `.x(/b::y || /a:%(::t))` ends in a value)
        Some(b) if b.yields_values() => PipeMode::Value,
        Some(_) => PipeMode::Nav,
        // no branch: an expression head, a value
        None => PipeMode::Value,
    };
    // a body ending in a spliced quarq or a hole is judged when the
    // expansion re-parses it, not here
    if matches!(
        body.pipeline.last(),
        Some(Command::Splice(_) | Command::SpliceAs { .. })
    ) {
        return false;
    }
    let mode = body
        .pipeline
        .iter()
        .fold(start, |cur, c| command_mode_out(c, cur));
    matches!(mode, PipeMode::Nav)
}

/// The thread command a push body ends on, where the threads it
/// keeps stand on nodes and hold no value: the body's last command
/// is an aggregate that reorders or selects its threads, one with a
/// key (`sort_by`, `unique_by`, `min_by`, `max_by`, `top`, `bottom`)
/// or one keyed by the topic (`sort`, `unique`, `reverse`, `first`,
/// `last`), folded or not, and nothing before it gave the threads a
/// value (the user's ruling of 2026-12-08, IM14; spec: Subcontext
/// Bodies, "a thread command at the body's end keeps nodes as a path
/// does"). Such a body filed the number of the nodes left,
/// 1 for `.last(/deploys/row @| max_by(::ts))`, where a body that
/// ends in a plain step is refused by [`body_ends_in_navigation`]:
/// the mode calls every aggregate a value. The typing asked here is
/// the run's own ([`crate::pipeline::pipeline_projected`]), by which
/// the run files that number, so the refusal stands exactly where
/// the number would be filed. `collapse` and the selections in
/// brackets are navigation to the mode and are refused as such.
/// Static, as that test is. The answer is the command as written,
/// for the refusal.
pub(crate) fn body_ends_on_a_selection(body: &Query) -> Option<String> {
    let last = body.pipeline.last()?;
    let inner = match last {
        Command::Fold { command, .. } => command.as_ref(),
        other => other,
    };
    let Command::Agg(call) = inner else {
        return None;
    };
    if call.name == "collapse" || crate::pipeline::command_projects(inner) {
        return None;
    }
    (!crate::pipeline::pipeline_projected(body)).then(|| crate::syntax::unparse::command(last))
}

pub(crate) fn command_mode_out(command: &Command, cur: PipeMode) -> PipeMode {
    match command {
        // the session push leaves the cursor untouched, as a push does
        Command::SessionPush(_) => cur,
        // a parameter in command position is filled before anything
        // runs; until then it stands for whatever its quarq brings
        Command::Param { .. } => cur,
        // an expansion in command position is filled before anything
        // runs; it stands for whatever its value brings
        Command::Hole { .. } => cur,
        // `session(…)` sets and passes the threads on: the query it
        // heads continues as after `=`, navigation included
        // (spec: Session settings)
        Command::Func(call) if call.name == "session" && !call.args.is_empty() => cur,
        // `graft(NOTATION)` parses the text and leaves the thread on
        // the parsed document's root, in navigation mode, as a push
        // does (spec: Grafting)
        Command::Func(call) if call.name == "graft" => PipeMode::Nav,
        // `@| collapse` gathers node threads into node threads: the
        // context stays node-typed, and a step may follow (spec:
        // Attached Regulae, "a step after collapse reads it")
        Command::Agg(call) if call.name == "collapse" => cur,
        Command::Nav(b) => {
            if b.projection.is_some() {
                PipeMode::Value
            } else {
                PipeMode::Nav
            }
        }
        Command::Push(_)
        | Command::ExprPush { .. }
        | Command::RecordPush { .. }
        | Command::FieldsPush
        | Command::Subcontext { .. } => PipeMode::Nav,
        Command::Filter(_) | Command::Select(_) | Command::AggPush { .. } => cur,
        // a spliced quarq may navigate: the permissive mode follows
        Command::Splice(_) | Command::SpliceAs { .. } => PipeMode::Nav,
        Command::Func(_)
        | Command::Expr(_)
        | Command::Agg(_)
        | Command::AggRecord { .. }
        | Command::AggExpr(_)
        | Command::AggRecall(_)
        | Command::Recall(_)
        | Command::RecordWith(_)
        | Command::Spread { .. }
        | Command::MapPipe(_)
        | Command::RowFold { .. } => PipeMode::Value,
        Command::Repeat { command, .. }
        | Command::Attach { command, .. }
        | Command::Fold { command, .. } => command_mode_out(command, cur),
    }
}

/// The accessor of a node read (spec: Attached Regulae): `.name`
/// the regula attached under the name, `%.` the record of them.
/// The location read's accessors (`.`, `.N`, `@.`, `%%.`, the
/// full views) are retired and refuse by name.
fn attached_ref(body: &str) -> Result<RegRef> {
    match body {
        "%." => Ok(RegRef::Record),
        "." | ".." => Err(QuarbError::parse(format!(
            "':{body}' is retired: a node carries attached regulae, read by name (X:.name) or all at once (X:%.)"
        ))),
        b if b.starts_with(['@', '%']) || b.starts_with(".-") => Err(QuarbError::parse(format!(
            "':{b}' is retired: a node carries attached regulae, read by name (X:.name) or all at once (X:%.)"
        ))),
        b if b[1..].chars().all(|c| c.is_ascii_digit()) => Err(QuarbError::parse(format!(
            "':{b}' is retired: attached regulae are named, read as X:.name (or all at once, X:%.)"
        ))),
        b => Ok(RegRef::Named(b[1..].to_string())),
    }
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    /// Enter one level of recursive nesting; a parse error past the
    /// bound, instead of a stack overflow. Callers pair it with a
    /// decrement after the recursive call returns.
    fn descend(&mut self) -> Result<()> {
        self.nest_depth += 1;
        if self.nest_depth > MAX_NEST {
            return Err(QuarbError::parse(format!(
                "query nested more than {MAX_NEST} levels deep"
            )));
        }
        Ok(())
    }

    /// A parser at the top of a query: fresh scopes, depth zero.
    fn new(toks: &'a [Token], defs: Defs, expander: &'a dyn Expander) -> Parser<'a> {
        Parser {
            toks,
            pos: 0,
            defs,
            def_params: Vec::new(),
            expander,
            pattern_depth: 0,
            computed_step_name: None,
            predicate_depth: 0,
            deref_stands: false,
            head_at: None,
            stage_at: None,
            before_pipe: None,
            head_base: None,
            short_side: Vec::new(),
            short_refused: None,
            range_operands: false,
            open_end_at: None,
            correlation_depth: 0,
            in_def_body: false,
            body_uses_driver: false,
            body_unit_operands: Vec::new(),
            nest_depth: 0,
            arm_depth: 0,
            subquery_depth: 0,
            head_opened: false,
            arg_depth: 0,
            in_option_value: false,
            option_value_from: 0,
            path_projectors: false,
            keyed_args: false,
            captures: std::cell::RefCell::new(Vec::new()),
            first_steps: std::cell::RefCell::new(Vec::new()),
            template_holes: None,
            hole_sites: Vec::new(),
            in_macro_body: false,
            expansions: std::cell::Cell::new(0),
            quarq_depth: 0,
            private_seen: toks.iter().any(private_token),
            selector_pushes: Vec::new(),
        }
    }

    /// A parser for text this one generated or re-reads (a macro
    /// expansion, a substitution body, a def body): one level
    /// deeper (refused past [`MAX_NEST`]), the dataset shared, the
    /// scopes reset — a caller that inherits a scope sets the field
    /// after. `defs` is the table the child sees (`self.defs.before`
    /// for an expansion, a clone for a re-read).
    fn child<'t>(&self, toks: &'t [Token], defs: Defs) -> Result<Parser<'t>>
    where
        'a: 't,
    {
        Ok(Parser {
            nest_depth: self.sub_depth()?,
            arm_depth: 0,
            in_def_body: self.in_def_body,
            ..Parser::new(toks, defs, self.expander)
        })
    }
}

impl Parser<'_> {
    /// The depth a nested parser starts at — one level below this
    /// one, so a hole inside a hole inside a hole (`${"${…}"}`),
    /// a macro expanding inside its own expansion, or generated
    /// text nesting further all count against the same bound
    /// instead of starting afresh and overflowing the stack.
    fn sub_depth(&self) -> Result<usize> {
        let depth = self.nest_depth + 1;
        if depth > MAX_NEST {
            return Err(QuarbError::parse(format!(
                "query nested more than {MAX_NEST} levels deep"
            )));
        }
        Ok(depth)
    }

    fn bump(&mut self) -> Option<&Token> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse(&mut self) -> Result<Query> {
        if self.toks.is_empty() {
            return Err(QuarbError::parse("empty query"));
        }
        // Inline definitions precede the query.
        while self.at_def() || self.at_macro() {
            if self.at_def() {
                self.parse_def()?;
            } else {
                self.parse_macro()?;
            }
        }
        let query = self.parse_chain()?;
        // `| copy` / `@| copy` stands last (spec: The clipboard): it
        // takes the output exactly as it would have printed, one
        // thing whatever the pipe, so nothing may follow it; a part
        // is copied by pushing and recalling it.
        if let Some(i) = query.pipeline.iter().position(
            |c| matches!(c, Command::Func(call) | Command::Agg(call) if call.name == "copy"),
        ) && i + 1 < query.pipeline.len()
        {
            return Err(QuarbError::parse(
                "copy stands last: it copies the output exactly as it would have printed; to copy a part, push it and recall it ('| .r(…) | … | $.r | copy')",
            ));
        }
        if let Some(tok) = self.peek() {
            // `@.[..2]`: the capsa's list takes no bracket of its own
            // (the review of 2026-11-26, B15)
            if matches!(tok, Token::LBracket) && self.pos >= 2 {
                let before: String = self.toks[self.pos - 2..self.pos]
                    .iter()
                    .map(|t| t.written().trim_matches('\'').to_string())
                    .collect();
                if before.ends_with("@.") {
                    return Err(QuarbError::parse(
                        "'@.[' is no slice: the capsa's list is sliced in parentheses, \
                         '(@.)[..2]' (a regula and a property slice as written, '$.r[..2]', \
                         '::tags[..2]')",
                    ));
                }
            }
            // `:name` spaced after a path: a core field glues to
            // its step.
            if matches!(tok, Token::Field)
                && let Some(Token::Name { text, .. }) = self.toks.get(self.pos + 1)
            {
                return Err(QuarbError::parse(format!(
                    "':{text}' stands apart from its path: a core field glues to the step \
                     ('/x:{text}'; ':fields' lists them), a property is '::{text}'"
                )));
            }
            // `= 12 h`, `| 12 km`: a literal head continues only with
            // an operator; the spellings a reader wants are the
            // quantity and the text.
            if self.pos > 0
                && let Some(Token::Name {
                    text: prev,
                    quoted: false,
                    ..
                }) = self.toks.get(self.pos - 1)
                && let Token::Name {
                    text: word,
                    quoted: false,
                    ..
                } = tok
                && is_word(word)
                && matches!(
                    literal_value(prev, false, &|e| self.expander.unit_scale(e)),
                    Value::Int(_) | Value::Float(_)
                )
            {
                return Err(QuarbError::parse(format!(
                    "'{prev} {word}' is no expression: a literal head continues only with an \
                     operator — write {prev}_{word} for the quantity, \"{prev} {word}\" for the text"
                )));
            }
            // `= 6+ 2`: the sign glued to the number before it is the
            // number's word (`6+`), and what follows is left over: the
            // refusal of `6 +2`, the same operator glued on its other
            // side
            if self.pos > 0
                && let Some(Token::Name {
                    text: prev,
                    quoted: false,
                    ..
                }) = self.toks.get(self.pos - 1)
                && let Some(op) = prev.chars().last().filter(|c| matches!(c, '+' | '-' | '*'))
                && matches!(
                    literal_value(&prev[..prev.len() - 1], false, &|e| self
                        .expander
                        .unit_scale(e)),
                    Value::Int(_) | Value::Float(_)
                )
            {
                return Err(QuarbError::parse(format!(
                    "'{op}' is an operator and takes a space on both sides: write ' {op} '"
                )));
            }
            if let Some(e) = self.foreign_arithmetic() {
                return Err(e);
            }
            return Err(QuarbError::parse(format!(
                "unexpected trailing input at {}",
                tok.written()
            )));
        }
        validate_correlation_refs(&query)?;
        if self.private_seen {
            refuse_private_outside(&query)?;
        }
        refuse_unmade_names(&query)?;
        self.sweep_captures(&query)?;
        Ok(query)
    }

    /// A chain of expressions joined by `<=>`. The FIRST expression
    /// drives (SQL's FROM); each subsequent one is a joined
    /// expression whose correlated predicates — the ON clause —
    /// reference the driver as `$$…` and earlier joined expressions
    /// as `$*k`. Shared by top-level queries and `def` bodies (a
    /// fragment may name a whole join).
    fn parse_chain(&mut self) -> Result<Query> {
        let mut query = self.parse_query()?;
        // The join binds where it is written: after the driver's
        // commands parsed so far (a spliced chain-carrying fragment
        // brought its own position along).
        if matches!(self.peek(), Some(Token::Correlate)) && query.correlations.is_empty() {
            query.join_at = query.pipeline.len();
        }
        while matches!(self.peek(), Some(Token::Correlate)) {
            self.pos += 1;
            // `<=>*` — every witness (ruling 2026-11-11): the
            // thread forks once per joined node that satisfies the
            // ON, the SQL JOIN. The star is its own token and needs
            // no space on either side; no joined expression opens
            // with one.
            let star = |t: Option<&Token>| matches!(t, Some(Token::Name { text, quoted: false, .. }) if text == "*");
            let every = star(self.peek());
            if every {
                self.pos += 1;
            }
            // `<=>?` — the outer marker flags the expression it
            // precedes: that context may bind null (LEFT JOIN).
            let outer = if matches!(self.peek(), Some(Token::Question { .. })) {
                self.pos += 1;
                true
            } else {
                false
            };
            // the marks in their one order
            if outer && !every && star(self.peek()) {
                return Err(QuarbError::parse(
                    "the star stands before the outer mark: write '<=>*?' (every witness, \
                     the driver kept where there is none)",
                ));
            }
            self.correlation_depth += 1;
            let entry = self.parse_query();
            self.correlation_depth -= 1;
            let mut entry = entry?;
            if !entry.correlations.is_empty() {
                return Err(QuarbError::parse(
                    "a joined expression cannot itself carry a \
                     correlation — chains are flat; splice a \
                     chain-carrying fragment at driver position",
                ));
            }
            entry.outer = outer;
            entry.every = every;
            query.correlations.push(entry);
        }
        // The pipeline written after the last joined expression is
        // the driver's continuation (`A <=> B[on] | rec(...)` recs
        // the driving thread); a pipeline on an earlier entry stays
        // that entry's own pre-join shaping.
        if let Some(last) = query.correlations.last_mut() {
            query.pipeline.append(&mut last.pipeline);
        }
        Ok(query)
    }

    /// Parse a query — a union of branches followed by a pipeline —
    /// stopping at a `)`, a `;`, or the end of input (so it nests
    /// inside a subcontext or a def body).
    fn parse_query(&mut self) -> Result<Query> {
        // Union of branches (binds tighter than the pipeline). An
        // element may be a fragment invocation, whose branches (and,
        // if it stands alone, pipeline) splice in.
        let mut branches = Vec::new();
        let mut pipeline = Vec::new();
        let mut correlations = Vec::new();
        let mut join_at = 0usize;
        // what each branch reads after its projection (`::head:year`,
        // `::tags[1]`), in step with `branches`
        let mut chains: Vec<Vec<Command>> = Vec::new();
        self.union_element(
            &mut branches,
            &mut pipeline,
            &mut correlations,
            &mut join_at,
            &mut chains,
        )?;
        // The element was an expression head: the query's own mark,
        // taken here, before the pipeline's items are read (a body
        // among them is a query of its own and takes none).
        let opens_with_head = std::mem::take(&mut self.head_opened);
        chains.resize(branches.len(), Vec::new());
        // `||` or its word (`.or.`, the family's spellings): the
        // rounding follows the glyph, not the position.
        while matches!(self.peek(), Some(Token::PipePipe)) || self.peek_word(OR_WORDS) {
            if !pipeline.is_empty() || !correlations.is_empty() {
                return Err(QuarbError::parse(
                    "a fragment carrying a pipeline or a correlation must \
                     stand alone, not in a union",
                ));
            }
            self.pos += 1;
            self.union_element(
                &mut branches,
                &mut pipeline,
                &mut correlations,
                &mut join_at,
                &mut chains,
            )?;
            chains.resize(branches.len(), Vec::new());
        }
        // `::head:year`, `/notes/iliad.md::head:year` — a field of
        // what a branch projects, after the projection (ruling
        // 2026-11-14): read as over the pipe (`| :year` on the
        // projected value), so a record's field ends a path and,
        // the root assumed, heads an expression. The rule is per
        // branch: in a union each branch's closing projection takes
        // its own chain. The branches share one pipeline, so where
        // every branch reads the same fields (a branch alone, the
        // usual case) they are the pipeline's first commands, and
        // where the branches differ each keeps its own, read on
        // its threads before the union is made.
        // (`::tags[1]`, a bracket after the projection, is read the
        // same way, ruling 2026-11-21: `| $_[1]` on the projected
        // value.)
        // A TRAIT glued to the closing projection, `/row::age<int>`,
        // `/row::took<_h>` (ruling 2026-11-29): the projection read
        // under the trait, which is the read `| ::age<int>` makes.
        // A branch alone is parsed to exactly that, the projection
        // moved off the path into the read, so the canonical text is
        // one that reads back (`/row | ::age<int>`) and a planner
        // meets the form it knows. (Held as a read of the topic it
        // printed `/row::age | $_<int>`, which is no query: a trait
        // on a held value is refused or only converts.) In a union
        // the branches share one pipeline, so each keeps the read as
        // its own and prints it on its projection.
        if chains.iter().any(|c| trait_read(c.first()).is_some()) {
            match (branches.as_mut_slice(), chains.as_mut_slice()) {
                ([b], [chain]) if b.projection.is_some() => {
                    if let Some(piped) = trait_read(chain.first())
                        .and_then(|read| piped_trait_read(read, b.projection.clone()))
                    {
                        b.projection = None;
                        chain[0] = Command::Expr(piped);
                    }
                }
                _ => {
                    for (b, own) in branches.iter_mut().zip(std::mem::take(&mut chains)) {
                        b.fields = own;
                    }
                }
            }
        }
        if let Some(fields) = chains.iter().find(|c| !c.is_empty()).cloned() {
            let text = |c: &[Command]| -> Vec<String> {
                c.iter().map(crate::syntax::unparse::command).collect()
            };
            let same = text(&fields);
            if chains.iter().all(|c| text(c) == same) {
                pipeline.splice(0..0, fields);
            } else {
                for (b, own) in branches.iter_mut().zip(chains) {
                    b.fields = own;
                }
            }
        }

        // Pipeline over the whole union. The entering mode is
        // static: a projected branch enters in value mode, plain
        // navigation in navigation mode; commands spliced from a
        // fragment have already advanced it. A branch that keeps a
        // chain of its own holds a value too, a projection before
        // it or not (`/a:%(::x) || /b`).
        let mut mode = if branches.iter().any(Branch::yields_values) {
            PipeMode::Value
        } else {
            PipeMode::Nav
        };
        for s in &pipeline {
            mode = command_mode_out(s, mode);
        }
        let head = match (pipeline.is_empty(), branches.as_slice()) {
            (true, [b]) => b
                .projection
                .as_ref()
                .map(crate::syntax::unparse::projection),
            _ => None,
        };
        let outer = std::mem::replace(&mut self.head_base, head);
        let read = self.pipeline_items(&mut pipeline, mode);
        self.head_base = outer;
        read?;
        Ok(Query {
            correlations,
            outer: false,
            every: false,
            branches,
            pipeline,
            join_at,
            head: opens_with_head,
        })
    }

    /// One element of a branch union: a plain branch, or a
    /// query-fragment invocation spliced in.
    fn union_element(
        &mut self,
        branches: &mut Vec<Branch>,
        pipeline: &mut Vec<Command>,
        correlations: &mut Vec<Query>,
        join_at: &mut usize,
        chains: &mut Vec<Vec<Command>>,
    ) -> Result<()> {
        // The expression head: a query may open with `= expr`
        // instead of navigation — `= 2 + 2`, `= 1900-01-01 |
        // &gregorian`. Sugar for `^ | (expr)`: one row from the
        // root anchor, the expression's value as its topic (the
        // calculator entry — no document navigation required). The
        // sigil is collision-free: no query form starts with `=`
        // (equality is infix, inside predicates), so parentheses
        // keep every navigational meaning they had. Off inside
        // try-a-query fallback sites (subquery_depth): a subcontext
        // body's value reading, anchored at the current node, is
        // the meaning there.
        // `session(--pretty=always)` / `session` at the head (spec:
        // Session settings, draft 166): the session command on the
        // root, a pipe may follow as after `=`
        if branches.is_empty()
            && self.subquery_depth == 0
            && matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "session")
            && matches!(
                self.toks.get(self.pos + 1),
                None | Some(Token::LParen | Token::Pipe)
            )
        {
            self.pos += 1;
            let mut args: Vec<Arg> = Vec::new();
            if matches!(self.peek(), Some(Token::LParen)) {
                self.pos += 1;
                loop {
                    if matches!(self.peek(), Some(Token::RParen)) {
                        self.pos += 1;
                        break;
                    }
                    let Some(name) = self.option_item() else {
                        return Err(QuarbError::parse(
                            "'session(…)' takes its settings as options: 'session(--pretty=always)', 'session(--pretty=structures)', 'session(--pretty=off)', 'session(--precision=n)'",
                        ));
                    };
                    match (self.peek(), self.toks.get(self.pos + 1)) {
                        (Some(Token::DashDash), Some(Token::Name { glued: true, .. })) => {
                            self.pos += 2
                        }
                        _ => self.pos += 1,
                    }
                    let value = if matches!(self.peek(), Some(Token::OptEq)) {
                        self.pos += 1;
                        match self.peek() {
                            Some(Token::Name { text, .. }) => {
                                let text = text.clone();
                                let v = match literal_value(&text, false, &|e| {
                                    self.expander.unit_scale(e)
                                }) {
                                    v @ Value::Int(_) => v,
                                    _ => Value::Str(text),
                                };
                                self.pos += 1;
                                Some(Operand::Lit(v))
                            }
                            _ => {
                                return Err(QuarbError::parse(format!(
                                    "'session({name}=…)' takes a word or a number"
                                )));
                            }
                        }
                    } else {
                        None
                    };
                    args.push(Arg::Opt { name, value });
                    match self.peek() {
                        Some(Token::Comma | Token::Semi) => self.pos += 1,
                        Some(Token::RParen) => {}
                        _ => {
                            return Err(QuarbError::parse(
                                "'session(…)' separates its settings with ';'",
                            ));
                        }
                    }
                }
            }
            branches.push(Branch {
                steps: Vec::new(),
                projection: None,
                anchor: Anchor::Root,
                fields: Vec::new(),
            });
            pipeline.push(Command::Func(FnCall {
                headless: false,
                name: "session".into(),
                args,
            }));
            return Ok(());
        }
        if branches.is_empty()
            && self.subquery_depth == 0
            && (matches!(self.peek(), Some(Token::Eq)) || self.value_only_head())
        {
            // the sigil may be dropped before a token that can only
            // open a value (draft 166); the unparser prints it always
            if matches!(self.peek(), Some(Token::Eq)) {
                self.pos += 1;
                // the expression may be left out (draft 171): the
                // command after `=` is the first of the pipeline, the
                // root thread opened with no topic — `= .f(0) | …` is
                // `^ | .f(0) | …`. A pipe in its place stays a fragment.
                if matches!(self.peek(), Some(Token::Pipe)) {
                    return Err(QuarbError::parse(
                        "the head's expression may be left out, not replaced by a \
                         pipe: write '= .f(0) | …' (a leading pipe is a fragment)",
                    ));
                }
                if self.command_head_ahead() {
                    let command = self.pipe_item(PipeMode::Nav)?;
                    let command = self.quantified_push(command)?;
                    // A word that opens with a dot is read here, and
                    // one of them is an expression, the negation by
                    // its word (`= .not. true`): the head then has
                    // its expression and is marked as every head is
                    // (`Query::head`). A head whose expression is
                    // left out, `= .f(0) | …`, opens the root's
                    // thread as before.
                    if matches!(command, Command::Expr(_)) {
                        self.head_opened = true;
                    }
                    branches.push(Branch {
                        steps: Vec::new(),
                        projection: None,
                        anchor: Anchor::Root,
                        fields: Vec::new(),
                    });
                    pipeline.extend(self.selector_pushes_first()?);
                    pipeline.push(command);
                    return Ok(());
                }
            }
            // the full expression: a comparison and a bare conditional
            // stand at the head (`= 1 = 1 ? "yes" : "no"`, draft 166);
            // a `||` after the operand is the union the head refuses
            // `= !true` — a negation opens a condition at the head
            // as it does after a pipe (ruling 2026-11-15)
            let mut expr = if self.negation_ahead() {
                self.negated_head()?
            } else {
                let left = self.additive()?;
                if matches!(self.peek(), Some(Token::PipePipe)) || self.peek_word(OR_WORDS) {
                    return Err(QuarbError::parse(
                        "an expression head stands alone; it cannot join a \
                         union — pipe from it instead: '= expr | …'",
                    ));
                }
                self.expr_head_from(left)?
            };
            // `= 5-3`, the whole expression one word
            self.refuse_glued_arith(&expr)?;
            // NO BARE READ IN A HEAD (the user's ruling of
            // 2026-11-28, relayed by lang: "= can only start a query
            // (no navigation), therefore there is nothing to project
            // from, the position is null"; "no projectors unless you
            // construct a record or a table then project it
            // downstream a pipe"). The head opens one thread with no
            // position (ruling 2026-11-06), and only the lone read
            // was refused then: under an operator the read became a
            // projector and the arithmetic null (`= ::n + 1`), a
            // constructor held it (`= %(::Name; ::Fare)`), and a
            // command's input or a comparison read the root's own
            // property. All are refused where the head itself would
            // read them. A quarq keeps a projector (`q(::lang)`); a
            // path with a step or an anchor is a subquery and reads
            // what it reaches; a command's key and an option's
            // expression are the command's.
            //
            // WHO JUDGES. A run's parse does, and a definition's
            // body, which the user wrote (`def &t: = upper(::title);`
            // is refused where it is defined, a model's too). Where
            // the run supplies a topic (the calculator's piped
            // input) `$_` denotes it and is let through alone: a
            // projection is refused there as elsewhere, a text on
            // the input being no node and no record. Any other
            // parse that is no run's judges nothing: a printed
            // query is read back there, and the tree does not tell
            // `= expr` from `^ | expr` (`^ | ::title` prints
            // `= ::title`).
            let supplied = HEAD_TOPIC.with(|c| c.get());
            let no_topic = supplied == Some(false);
            if (supplied.is_some() || self.in_def_body)
                && let Some(read) = bare_read_in_head(&expr, no_topic)
            {
                return Err(QuarbError::parse(format!(
                    "'{read}': the expression head stands on no node and holds no topic \
                     yet: nothing to project from — write the path ('= /html::lang'), read \
                     after a pipe ('= %(a = 1; b = 2) | :a'), or keep a projector in a quarq \
                     ('q(::lang)')"
                )));
            }
            // (in a parse that is no run's, the reads become
            // projectors as before)
            head_projections(&mut expr);
            let refuse_bare = HEAD_TOPIC.with(|c| c.get()) == Some(false);
            if bare_read_at_head(&expr) && refuse_bare {
                return Err(QuarbError::parse(
                    "the expression head stands on no node and holds no topic yet: nothing \
                     to project from — write the path ('= /html::lang'), or give the projector \
                     to a command that takes one ('map(::lang)')",
                ));
            }
            branches.push(Branch {
                steps: Vec::new(),
                projection: None,
                anchor: Anchor::Root,
                fields: Vec::new(),
            });
            pipeline.push(Command::Expr(expr));
            if matches!(self.peek(), Some(Token::PipePipe)) || self.peek_word(OR_WORDS) {
                return Err(QuarbError::parse(
                    "an expression head stands alone; it cannot join a \
                     union — pipe from it instead: '= expr | …'",
                ));
            }
            // The head is written into the tree (`Query::head`): its
            // thread stands on no node until the query navigates
            // (the user's ruling of 2026-12-08, IM13).
            self.head_opened = true;
            return Ok(());
        }
        if matches!(self.peek(), Some(Token::Amp)) {
            let alone = branches.is_empty();
            // A predicate fragment refines a preceding element;
            // route it through the branch machinery, which reports
            // that nothing precedes it here.
            if matches!(self.peek_invocation_body(), Some(DefBody::Predicates(_))) {
                branches.push(self.branch()?);
                return Ok(());
            }
            let (name, q, quant) = self.invoke_query_fragment()?;
            if quant.is_some() && !splices_as_path(&q) {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' carries a pipeline, a correlation, \
                     or an anchor; a quantifier cannot ride it — quantify \
                     plain navigation"
                )));
            }
            // A plain-navigation body that is refined or continued
            // goes through the branch machinery, where mid-path
            // splicing lives (`&card/h3::`, `&clean+`, `&m[p]`). A
            // bare one splices whole — the historical head
            // behavior, `&either` ≡ `/a || /b` — as do bodies
            // carrying a pipeline, a correlation, an anchor, or a
            // projected union.
            if splices_as_path(&q)
                && (q.branches.len() == 1 || quant.is_some() || self.splice_refinement_ahead())
            {
                let (elems, projection) =
                    self.finish_splice(&name, q.branches, quant, SplicePos::MidPath)?;
                branches.push(self.branch_tail(Anchor::Current, elems, projection)?);
                return Ok(());
            }
            if (!q.pipeline.is_empty() || !q.correlations.is_empty()) && !alone {
                return Err(QuarbError::parse(
                    "a fragment carrying a pipeline or a correlation must \
                     stand alone, not in a union",
                ));
            }
            // A fragment whose body opens with an expression head is
            // that head where it stands alone, and the query it makes
            // opens with one (`def &t: = 1; &t | ::title`): the mark
            // goes with the body, as its branch and its commands do.
            if q.head {
                self.head_opened = true;
            }
            branches.extend(q.branches);
            if !q.correlations.is_empty() {
                *join_at = pipeline.len() + q.join_at;
            }
            pipeline.extend(q.pipeline);
            correlations.extend(q.correlations);
            if matches!(self.peek(), Some(Token::LBracket)) {
                return Err(QuarbError::parse(
                    "a fragment carrying a pipeline, a correlation, or an \
                     anchor does not take trailing predicates; refine it \
                     with the thread filter: '&name @| [cond]'",
                ));
            }
            if matches!(
                self.peek(),
                Some(Token::ColonColon | Token::ColonColonColon)
            ) {
                return Err(QuarbError::parse(
                    "a fragment carrying a pipeline, a correlation, or an \
                     anchor does not take a trailing projection; project \
                     it through the pipe: '&name | ::key'",
                ));
            }
            if matches!(self.peek(), Some(Token::Lt { .. })) {
                return Err(QuarbError::parse(
                    "a fragment does not take a trailing trait selector; \
                     put the trait inside a definition: \
                     'def &errs: /entry<error> ;'",
                ));
            }
        } else {
            let b = self.branch()?;
            // the fields and brackets read after the branch's
            // projection (`/x::head:year`, `/x::tags[1]`): gathered
            // here, read by the query (see `parse_query`)
            let mut fields = match b.projection {
                Some(_) => self.value_reads(false)?,
                None => Vec::new(),
            };
            site_of_trait_read(&mut fields, b.projection.as_ref());
            // `//x:%(:name; :kind)`, `//x:@(…)`, `//x:#(…)`,
            // `//x:$.cols`, `/row::("title")` — a projector glued to
            // the path closes the branch's chain: it is the command
            // it spells after the pipe, read on each of the branch's
            // threads, which keep their position (the user's ruling
            // of 2026-12-08, AS177; spec: Projection by the Glued
            // Colon). A branch alone has it as the pipeline's first
            // command, `/row:%(::title)` is `/row | %(::title)`, and
            // in a union whose branches differ each keeps its own
            // (see `parse_query`), so a shape stands on any element
            // of a union.
            //
            // Until then the path was made the operand of an
            // expression on the ROOT's thread, a thread a node, each
            // standing at the root: `/row:%(::title) | ::year` read
            // the root's `year`, and a union was refused.
            // A record glued to the path is the record after the pipe
            // (AS177), read as the record glued to a value is (AS204,
            // `record_after`): with a projection among its items the
            // projector applied, as `| %(:a; :b)` is, and any other
            // the constructor on the topic as a whole
            // (`/x::rows:%(n = count)` counts the list, as `| %(n =
            // count)` does). One look-ahead decides for the three
            // spellings (`projector_items_ahead`).
            if matches!(self.peek(), Some(Token::ProjectColon))
                && matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                && matches!(self.toks.get(self.pos + 2), Some(Token::LParen))
            {
                self.pos += 1;
                fields.push(Command::Expr(self.record_after(Operand::Topic)?));
            } else if matches!(self.peek(), Some(Token::ProjectColon)) || self.held_key_ahead() {
                let shape = if self.held_key_ahead() {
                    self.held_key_shape()?
                } else {
                    self.pos += 1;
                    // A record glued to the path is the record after
                    // the pipe item for item, so a typed item of it is
                    // the typed read it is there (`| %(::Age<float>)`):
                    // the record's build reads it, casts it and keeps
                    // what the field was read from. Folded to the
                    // typed projector, as a shape read on a value is
                    // (`t:%(:A<int>)` casts a column), it was read
                    // after the build, and under `--prov` the field
                    // had no origin (`/row:%(::Age<float>)` beside
                    // `/row | %(::Age<float>)`, dev 4ca789bd).
                    // And the record stands in HEAD POSITION, as it
                    // does after the pipe: `/row::n:%(r = round(1))`
                    // rounds what the path projects. A list, a table
                    // shape and a computed key glued to a path are
                    // the projection operator on the topic, in the
                    // tree and in canonical text (`| $_:@(…)`), and
                    // what stands in them is read as it is there.
                    // (a record is read above: what is left is a
                    // list, a table shape, a parenthesis or a regula)
                    self.project_shape()?
                };
                fields.push(Command::Expr(glued_projector(shape)));
            }
            chains.resize(branches.len(), Vec::new());
            chains.push(fields);
            branches.push(b);
        }
        Ok(())
    }

    /// The defined body of the invocation ahead (`&name…`), for
    /// splice-site routing; `None` when the name is unknown (the
    /// invocation path itself reports that).
    fn peek_invocation_body(&self) -> Option<&DefBody> {
        match self.toks.get(self.pos + 1) {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => self.defs.get(text).map(|d| &d.body),
            _ => None,
        }
    }

    /// Whether the tokens after a head-position invocation refine or
    /// continue it — a quantifier, predicates, a projection, another
    /// step or invocation — which routes the splice through the
    /// branch machinery instead of the historical whole splice.
    fn splice_refinement_ahead(&self) -> bool {
        match self.peek() {
            Some(
                Token::Quant { .. }
                | Token::LBracket
                | Token::Amp
                | Token::Slash
                | Token::SlashSpace { .. }
                | Token::SlashSlash
                | Token::Backslash
                | Token::BackslashBackslash
                | Token::ArrowOut
                | Token::ArrowIn { .. }
                | Token::DashDash
                | Token::Tilde
                | Token::TildeTilde
                | Token::LParen
                | Token::ColonColon
                | Token::ColonColonColon
                | Token::Lt { .. }
                | Token::Gt { .. }
                | Token::NextSibling
                | Token::PrevSibling,
            ) => true,
            Some(Token::Name {
                text,
                quoted: false,
                glued: true,
            }) => text == "+" || text == "*",
            _ => false,
        }
    }

    /// Parse pipeline commands onto `pipeline` until something that is
    /// not a pipe. Shared by queries and pipeline-fragment bodies.
    /// `mode` is the static execution mode entering the first command
    /// (spec: Execution Modes) — it decides whether a path-shaped
    /// command is navigation or an error, and each command's mode-out
    /// feeds the next.
    fn pipeline_items(&mut self, pipeline: &mut Vec<Command>, mut mode: PipeMode) -> Result<()> {
        loop {
            match self.peek() {
                Some(Token::Pipe) => {
                    self.pos += 1;
                    // `|{:k} command` — the fold over the rows
                    if let Some(command) = self.row_fold()? {
                        mode = command_mode_out(&command, mode);
                        pipeline.push(command);
                        continue;
                    }
                    if matches!(self.peek(), Some(Token::Amp)) {
                        let before = pipeline.len();
                        self.invoke_pipeline_fragment("|", pipeline)?;
                        for s in &pipeline[before..] {
                            mode = command_mode_out(s, mode);
                        }
                        continue;
                    }
                    // `| ${…}` — an expansion in command position
                    // (design paper: the quasiquote)
                    if let Some(Token::Expansion(text)) = self.peek() {
                        let text = text.clone();
                        self.pos += 1;
                        pipeline.push(Command::Hole {
                            hole: self.expansion_hole(&text)?,
                            agg: false,
                        });
                        continue;
                    }
                    // `| $then` alone — a parameter in command position
                    // (design paper: Arguments); in an expression
                    // (`| $col + 1`) it is the operand it always was
                    if let Some(name) = self.lone_param_ahead() {
                        self.pos += 2;
                        pipeline.push(Command::Param { name, agg: false });
                        continue;
                    }
                    self.before_pipe = match pipeline.last() {
                        Some(last) => bracket_base(last),
                        None => self.head_base.clone(),
                    };
                    let command = self.pipe_item(mode);
                    self.before_pipe = None;
                    // (`.n@{.::k}(body)`: the selector's property
                    // pushes stand before the push that goes by them)
                    for push in self.selector_pushes_first()? {
                        mode = command_mode_out(&push, mode);
                        pipeline.push(push);
                    }
                    let command = self.quantified_push(command?)?;
                    mode = command_mode_out(&command, mode);
                    // `| /x::head:year` — a navigation that projects,
                    // then the fields of what it projects, as at the
                    // head of a query
                    let projects = matches!(&command, Command::Nav(b) if b.projection.is_some());
                    // `| transpose[1]`, `| #[..3]`: a command's
                    // brackets read inside its answer (ruling
                    // 2026-11-21, "commands take the glued bracket")
                    let command = self.command_brackets(command)?;
                    mode = command_mode_out(&command, mode);
                    pipeline.push(command);
                    if projects {
                        let mut reads = self.value_reads(false)?;
                        // `| /x::age<int>`: the projection read under
                        // the trait, as at the head of a query
                        if let Some(Command::Nav(b)) = pipeline.last_mut()
                            && let Some(piped) = trait_read(reads.first())
                                .and_then(|read| piped_trait_read(read, b.projection.clone()))
                        {
                            b.projection = None;
                            reads[0] = Command::Expr(piped);
                        }
                        for command in reads {
                            mode = command_mode_out(&command, mode);
                            pipeline.push(command);
                        }
                    }
                }
                // `$| command` — the map pipe.
                Some(Token::Dollar) if matches!(self.toks.get(self.pos + 1), Some(Token::Pipe)) => {
                    self.pos += 2;
                    let command = Command::MapPipe(Box::new(self.map_pipe_command()?));
                    mode = command_mode_out(&command, mode);
                    pipeline.push(command);
                }
                // `$then` where a pipe would stand, inside a definition
                // body: a parameter in command position, which a quarq
                // argument fills with its commands, pipe and all
                // (design paper: Arguments)
                Some(Token::Dollar)
                    if matches!(
                        self.toks.get(self.pos + 1),
                        Some(Token::Name { text, quoted: false, .. }) if self.def_params.iter().any(|p| p == text)
                    ) =>
                {
                    let Some(Token::Name { text, .. }) = self.toks.get(self.pos + 1) else {
                        unreachable!("matched");
                    };
                    let command = Command::Param {
                        name: text.clone(),
                        agg: false,
                    };
                    self.pos += 2;
                    pipeline.push(command);
                }
                Some(Token::At) => {
                    self.pos += 1;
                    self.expect(Token::Pipe, "'|' after '@' for aggregation")?;
                    // `@|{.g}` — the fold by a regula: the selector
                    // read first, the command after it wrapped below
                    let fold = self.fold_selector()?;
                    // (the selector's property pushes are made on
                    // every thread before the pipe)
                    for push in self.selector_pushes_first()? {
                        mode = command_mode_out(&push, mode);
                        pipeline.push(push);
                    }
                    let before = pipeline.len();
                    if fold.is_some()
                        && (matches!(self.peek(), Some(Token::Amp | Token::Expansion(_)))
                            || self.lone_param_ahead().is_some())
                    {
                        return Err(QuarbError::parse(
                            "the fold's selector takes a command written out (@|{.g} count); \
                             a fragment, an expansion or a parameter stands after a bare '@|'",
                        ));
                    }
                    if matches!(self.peek(), Some(Token::Amp)) {
                        let before = pipeline.len();
                        self.invoke_pipeline_fragment("@|", pipeline)?;
                        for s in &pipeline[before..] {
                            mode = command_mode_out(s, mode);
                        }
                        continue;
                    }
                    // `@| ${…}` — an expansion in aggregate position
                    if let Some(Token::Expansion(text)) = self.peek() {
                        let text = text.clone();
                        self.pos += 1;
                        pipeline.push(Command::Hole {
                            hole: self.expansion_hole(&text)?,
                            agg: true,
                        });
                        continue;
                    }
                    // `@| $agg` — a parameter in command position after
                    // the aggregate pipe: the quarq's command, read as
                    // the aggregate it names (design paper: Arguments)
                    if let Some(name) = self.lone_param_ahead() {
                        self.pos += 2;
                        pipeline.push(Command::Param { name, agg: true });
                        continue;
                    }
                    // Steps are per-thread; `@|` aggregates the
                    // whole context.
                    if self.nav_command_ahead() {
                        return Err(QuarbError::parse(
                            "navigation is per-thread; write '| /path' \
                             ('@|' aggregates the whole context — steps don't take it)",
                        ));
                    }
                    // `@| [n]` / `@| [a..b]` — selection by ordinal
                    // from the whole context.
                    if matches!(self.peek(), Some(Token::LBracket)) {
                        match self.value_predicate()? {
                            pred @ (Predicate::Index(_)
                            | Predicate::Range(..)
                            | Predicate::RangeForm(_, _)
                            | Predicate::Positions(_)
                            | Predicate::Computed(_)) => {
                                // Select preserves the mode.
                                pipeline.push(Command::Select(pred));
                                wrap_fold(pipeline, before, fold);
                                continue;
                            }
                            // `@| [cond]` — the thread filter (ruling
                            // 2026-11-21: "make @| [...] the canonical
                            // form (making a complete set with the
                            // other @| ones), and accept | [...] as
                            // well"): each thread judged on its own
                            // topic, node and capsa, the threads that
                            // hold passed on. Until 0.73 a condition
                            // after `@|` was refused in favour of the
                            // plain pipe's.
                            Predicate::Expr(mut e) => {
                                // a fold has no group for a condition
                                // to answer for: filtering each
                                // partition is filtering them all
                                if fold.is_some() {
                                    return Err(QuarbError::parse(
                                        "a condition is judged on each thread, whatever the \
                                         fold's partitions: write it without the selector, \
                                         '@| [cond]' ('@|{.g} [n]' is the n-th thread of each \
                                         partition)",
                                    ));
                                }
                                // `@| [a][b]` — both, as after `|`
                                while matches!(self.peek(), Some(Token::LBracket)) {
                                    match self.value_predicate()? {
                                        Predicate::Expr(next) => {
                                            e = PredExpr::And(Box::new(e), Box::new(next))
                                        }
                                        _ => {
                                            return Err(QuarbError::parse(
                                                "an ordinal predicate after a conditional predicate selects \
                                                 among the threads it kept: write it after its own \
                                                 pipe, '@| [cond] @| [n]'",
                                            ));
                                        }
                                    }
                                }
                                // (the condition in select position:
                                // the tree keeps which pipe it was
                                // written after, and the plain pipe's
                                // is told of the canonical form)
                                pipeline.push(Command::Select(Predicate::Expr(e)));
                                continue;
                            }
                        }
                    }
                    // A literal or a constructor after `@|` opens an
                    // expression over the context as a whole (spec:
                    // Literals and constructors): `@| @(0; $_)` builds
                    // one list as `@| %(…)` builds one record, `@| 0`
                    // is one value; `#(--width=n)` stays the reshape.
                    if self.expr_head_ahead() {
                        // (a list there stands in head position, as
                        // the record after `@|` does; the full
                        // expression, as after the plain pipe: `@|
                        // ($_ | percentile(50)) ?? 0`, the canonical
                        // text of `@| percentile(50) ?? 0`, was
                        // refused at its `??`)
                        let command = Command::AggExpr(self.in_head(true, Self::expr_head)?);
                        mode = command_mode_out(&command, mode);
                        pipeline.push(command);
                        wrap_fold(pipeline, before, fold);
                        continue;
                    }
                    let command = match self.agg_sigil_command()? {
                        Some(command) => command,
                        None => {
                            if let Some(refusal) = self.projector_after_agg_pipe() {
                                return Err(refusal);
                            }
                            self.agg_call_command()?
                        }
                    };
                    // `@| #[..3]`, `@| count[1]`: the brackets of a
                    // command that answers one value read inside it;
                    // one that answers threads keeps its refusal
                    // (ruling 2026-11-21: thread selection set aside)
                    let answers = self.reduction_before_bracket(&command)?;
                    mode = command_mode_out(&command, mode);
                    pipeline.push(command);
                    wrap_fold(pipeline, before, fold);
                    if answers {
                        for command in self.value_reads(true)? {
                            mode = command_mode_out(&command, mode);
                            pipeline.push(command);
                        }
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// A command after a plain pipe with the brackets written on it
    /// (ruling 2026-11-21: "commands take the glued bracket", glued
    /// meaning "not through a pipe"): `| transpose[1]`, `|
    /// sort_by(:Year; -d)[..2]`, `| #[..3]`, `| words[1]`. One
    /// command: the command applied to the thread as the pipe applies
    /// it, and its answer read inside as a held value is, chains and
    /// the fields of what they read included (`#[..3][1]`,
    /// `transpose[1]:column`). A command that spreads one value into
    /// several is read among what it spread, `words[1]` the first
    /// word, as the same spelling reads in an expression (`%(w =
    /// words[1])`). The command itself where no bracket stands ahead,
    /// or after what is no command.
    fn command_brackets(&mut self, command: Command) -> Result<Command> {
        if !matches!(self.peek(), Some(Token::LBracket)) {
            return Ok(command);
        }
        let mut read = match command {
            command @ Command::Func(_) => Operand::Piped {
                expr: Box::new(Operand::Seed),
                commands: vec![command],
            },
            // `| #(:Name; :Age)[..2]`, `| %(:a; :b)[1]` — a projector
            // standing as the command is a value expression already
            Command::Expr(value) if self.takes_brackets(&value) => value,
            other => return Ok(other),
        };
        let mut reads = 0usize;
        loop {
            reads += 1;
            if reads > MAX_CHAIN {
                return Err(reads_too_long());
            }
            match self.peek() {
                Some(Token::LBracket) => read = self.bracket_on(read)?,
                Some(Token::Field)
                    if matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. })) =>
                {
                    self.pos += 1;
                    let Some(Token::Name { text, quoted, .. }) = self.bump() else {
                        unreachable!("peeked a name");
                    };
                    let (name, base) = (text.clone(), Box::new(read));
                    read = match !quoted && name.starts_with(['%', '@']) {
                        true => Operand::ValueMeta { base, key: name },
                        false => Operand::Field {
                            base,
                            name,
                            bare: false,
                        },
                    };
                }
                _ => break,
            }
        }
        // `| split(",")[1] ++ "!"` — an operator after the command
        // and its brackets takes what they read (AS200: any operator
        // may follow a command at the head of a stage, as in a
        // field, where `x = split(",")[1] ++ "!"` answered already).
        if self.head_expr_continues() {
            let left = self.multiplicative_from(read)?;
            let left = self.additive_from(left)?;
            return Ok(Command::Expr(self.expr_head_from(left)?));
        }
        Ok(Command::Expr(read))
    }

    /// Whether the command just read after `@|` takes the bracket
    /// ahead: one whose answer is one value (a reduction, a sigil's
    /// table, record or list of the context), inside which the
    /// bracket reads. A command that hands the context back as
    /// threads is refused with the spellings that exist: selecting
    /// threads stays `@| [n]` (set aside by the ruling of 2026-11-21),
    /// reading inside each answer is `| $_[n]`. `false` where no
    /// bracket stands ahead, or after what is no command.
    fn reduction_before_bracket(&mut self, command: &Command) -> Result<bool> {
        if !matches!(self.peek(), Some(Token::LBracket)) {
            return Ok(false);
        }
        let call = match command {
            Command::Agg(call) => call,
            Command::AggRecord { .. } | Command::AggRecall(_) => return Ok(true),
            _ => return Ok(false),
        };
        if reduces_to_one_value(&call.name) {
            return Ok(true);
        }
        // the bracket as written, for the pointer
        let save = self.checkpoint();
        let read = self.bracket_on(Operand::Topic)?;
        self.rewind(&save);
        let bracket = bracket_text(&read);
        let written = crate::syntax::unparse::fn_call_text(call);
        let name = &call.name;
        // (a thread command over one thread holding a table answers
        // the table, so the second spelling is offered for it too)
        let threads = crate::syntax::man::row(name).is_some_and(|e| e.kind == "thread");
        let answers = match threads {
            true => "answers threads",
            false => "may answer several threads",
        };
        let select = format!("select the threads with '@| {written} @| {bracket}'");
        let inside = format!("read inside each answer with '@| {written} | $_{bracket}'");
        // The spelling most likely meant stands first: among the
        // threads, but for a command whose input is a table, which
        // answers one table in one thread, where a selection of
        // threads keeps it whole (`@| melt(…) @| [..3]` prints the
        // whole table, `| $_[..3]` its three rows: lang's finding
        // of 2026-11-28).
        let one_table = crate::syntax::man::row(name)
            .is_some_and(|e| e.synopsis.starts_with(&format!("{}{{table}}", e.name)));
        let (first, second) = match one_table {
            true => (inside, select),
            false => (select, inside),
        };
        Err(QuarbError::parse(format!(
            "after '@|' '{name}' {answers}, and a bracket reads inside one value: {first}, or \
             {second}"
        )))
    }

    /// The refusal of a bracket piped onto a value (ruling
    /// 2026-11-21: "Piping into a predicate filters threads"; the
    /// piped value forms `| [n]`, `| [a..b]`, `| [n; m]`, `|
    /// [[label]]` retire, "refused, naming the glued form, never
    /// re-read"). `bracket` is the bracket as written; the spelling
    /// without the pipe puts it on what stands before the pipe.
    fn piped_bracket_retired(&self, bracket: &str, threads: bool) -> QuarbError {
        self.piped_bracket_retired_as(bracket, bracket, threads)
    }

    /// [`Self::piped_bracket_retired`] where the bracket is written
    /// another way on the value (`inside`) than it was after the pipe.
    fn piped_bracket_retired_as(&self, bracket: &str, inside: &str, threads: bool) -> QuarbError {
        let base = self.before_pipe.as_deref().unwrap_or("$_");
        let select = match threads {
            true => format!("; the threads are selected with '@| {bracket}'"),
            false => String::new(),
        };
        QuarbError::parse(format!(
            "'| {bracket}' is retired: after a pipe a bracket is a condition on the thread. \
             Inside the value it is written without the pipe, '{base}{inside}'{select}"
        ))
    }

    /// An aggregate push's body, either spelling (ruling 2026-11-04):
    /// an `@|` body, the context its stream — a command call heading
    /// it is read as the pipe command it names with the stream on
    /// stdin where the command has room for every operand written
    /// (`.all@(join(", "))` joins the context), and as the call
    /// operand it is elsewhere, its first argument the input, where
    /// the operands overflow the command's parameters (`sum(:n)` is
    /// `(:n | sum)`, the stdin slot's reading); anything else is the
    /// expression over the seed, with its inline pipe tail.
    fn agg_push_body(&mut self) -> Result<Operand> {
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            && text != "q"
            && (crate::syntax::registry::spec(text).is_some()
                || crate::syntax::registry::split_env(text).is_some())
        {
            let mut call = self.func_call()?;
            self.check_unit_call(&call)?;
            let written = call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { .. }))
                .count();
            let overflow =
                crate::syntax::man::operand_bound(&call.name).is_some_and(|bound| written > bound);
            let head = if overflow {
                let at = call
                    .args
                    .iter()
                    .position(|a| !matches!(a, Arg::Opt { .. }))
                    .expect("an operand written");
                match call.args.remove(at) {
                    Arg::Expr(e) => e,
                    Arg::Lit(v) | Arg::Key(v) => Operand::Lit(v),
                    other => {
                        call.args.insert(at, other);
                        Operand::Seed
                    }
                }
            } else {
                Operand::Seed
            };
            let mut commands = vec![func_command(call)?];
            commands.extend(self.inline_pipe_tail()?);
            if commands.len() > 1 || matches!(self.peek(), Some(Token::RParen) | None) {
                return Ok(Operand::Piped {
                    expr: Box::new(head),
                    commands,
                });
            }
            // An operator after the call: the call, read as this
            // body reads it (over the context, its operands its
            // own), is the expression's first operand, as it is in a
            // plain push's body (`.s(sum(--of=::n) - 1)`). (The body
            // ended at the call, and `.s@(sum(--of=::n) - 1)` was
            // "expected ')' to close the aggregate push's body".)
            let left = Operand::Piped {
                expr: Box::new(head),
                commands,
            };
            let left = self.multiplicative_from(left)?;
            let left = self.additive_from(left)?;
            let expr = self.expr_head_from(left)?;
            let commands = self.inline_pipe_tail()?;
            return Ok(if commands.is_empty() {
                expr
            } else {
                Operand::Piped {
                    expr: Box::new(expr),
                    commands,
                }
            });
        }
        let expr = self.cond_expr()?;
        let commands = self.inline_pipe_tail()?;
        Ok(if commands.is_empty() {
            expr
        } else {
            Operand::Piped {
                expr: Box::new(expr),
                commands,
            }
        })
    }

    /// The rest of a push after its name: the record push
    /// (`.name%(…)`), the subcontext or computed body
    /// (`.name(body)`), else the bare push (a mark in navigation
    /// mode). Shared by the plain and the attaching spelling.
    fn push_rest(&mut self, name: Option<String>) -> Result<Command> {
        // `.name@(body)` / `.name@{.x}(body)` — the aggregate push
        // (ruling 2026-11-04): the body over the whole context, or
        // over each partition of the regulae in the braces, pushed on
        // every thread; the threads pass on.
        if matches!(self.peek(), Some(Token::PushAt)) {
            self.pos += 1;
            // `.name@[span](body)` — the windowed push (ruling
            // 2026-11-25): the body over each thread's neighbours
            // within the span, filed on that thread
            // (the whole scope: `@{selector}[span][condition]`, the
            // selector and the condition each optional, narrowing in
            // the order written: the partition, the offsets counted
            // inside it, the neighbours the condition keeps)
            let regs = self.fold_selector()?.unwrap_or_default();
            let window = match self.peek() {
                Some(Token::PushSpan(text)) => {
                    let span = crate::syntax::ast::Span::parse(text).map_err(QuarbError::parse)?;
                    self.pos += 1;
                    let cond = if matches!(self.peek(), Some(Token::LBracket)) {
                        match self.predicate()? {
                            Predicate::Expr(e) => Some(e),
                            other => {
                                return Err(QuarbError::parse(format!(
                                    "'{}' after a windowed push's span is its condition, which \
                                     keeps of the neighbours those it holds for: \
                                     '.n@[-10..-1][::lemma = $.who](count)'; the offsets are the \
                                     span's",
                                    crate::syntax::unparse::predicate(&other)
                                )));
                            }
                        }
                    } else {
                        None
                    };
                    Some(crate::syntax::ast::Window { span, cond })
                }
                _ => None,
            };
            if !matches!(self.peek(), Some(Token::LParen)) {
                return Err(QuarbError::parse(
                    "the aggregate push takes a body: '| .name@(body)' pushes the body's value \
                     over the whole context into every thread's capsa, '| .name@{.x}(body)' per \
                     partition of the regula .x, '| .name@[-1..1](body)' over each thread's \
                     neighbours within the span into that thread's",
                ));
            }
            self.pos += 1;
            let body = self.agg_push_body()?;
            self.expect(Token::RParen, "')' to close the aggregate push's body")?;
            return Ok(Command::AggPush {
                name,
                body,
                regs,
                keep: true,
                window,
            });
        }
        // `.%(...)` / `.name%(...)` — the record push
        //: the constructor's fields, built and
        // pushed in one step; `.%%(...)` the enriched view.
        if matches!(self.peek(), Some(Token::Percent)) {
            self.pos += 1;
            let enriched = if matches!(self.peek(), Some(Token::Percent)) {
                self.pos += 1;
                true
            } else {
                false
            };
            if !matches!(self.peek(), Some(Token::LParen)) {
                // The bare `.%` is the fields push: the topic
                // record's fields, each pushed under its name.
                if !enriched && name.is_none() {
                    return Ok(Command::FieldsPush);
                }
                return Err(QuarbError::parse(
                    "a record push takes its fields: `.%(…)` or `.name%(…)`; \
                     the bare `.%` (no name, no parens) spreads the topic record",
                ));
            }
            let call = self.record_args()?;
            validate_record(&call)?;
            return Ok(Command::RecordPush {
                name,
                call,
                enriched,
            });
        }
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            // `.x(${…})` — a lone expansion as the body is the value
            // it brings, a literal expansion, not a walk (design
            // paper: the quasiquote)
            if matches!(self.peek(), Some(Token::Expansion(_)))
                && matches!(self.toks.get(self.pos + 1), Some(Token::RParen))
            {
                let expr = self.cond_expr()?;
                self.expect(Token::RParen, "')' to close the push")?;
                return Ok(Command::ExprPush { name, expr });
            }
            // A subcontext body is a navigating sub-query; a
            // value expression (`.total(::price * ::qty)`) is
            // the fallback when the query reading does not
            // reach the closing parenthesis.
            let save = self.checkpoint();
            self.subquery_depth += 1;
            let tried = self.parse_query();
            self.subquery_depth -= 1;
            if let Ok(body) = tried
                && matches!(self.peek(), Some(Token::RParen))
            {
                self.pos += 1;
                // A push body ends in a value (ruling 2026-11-06): a
                // body that ends in navigation is refused here, static,
                // never by what the data holds.
                if self.def_params.is_empty() && body_ends_in_navigation(&body) {
                    let shown = name.as_deref().unwrap_or("m");
                    return Err(QuarbError::parse(format!(
                        "a push body ends in a value, and this one ends in navigation: \
                         project it ('.{shown}(/manager::name)'), reduce it over the pipe \
                         ('.{shown}(/members/* @| count)'), or mark the node itself \
                         ('/manager | .{shown}')"
                    )));
                }
                // ... and one that ends on the nodes a selecting
                // command keeps is refused the same way (the user's
                // ruling of 2026-12-08, IM14): it filed their number.
                if self.def_params.is_empty()
                    && let Some(command) = body_ends_on_a_selection(&body)
                {
                    return Err(QuarbError::parse(format!(
                        "a push body ends in a value, and this one ends on the nodes that \
                         '{command}' keeps: read a value on them after it ('{command} | \
                         ::name'), or keep the nodes themselves ('{command} | $$_')"
                    )));
                }
                return Ok(Command::Subcontext {
                    name,
                    body: Box::new(body),
                });
            }
            self.rewind(&save);
            // A body that opens with a push of its own is neither a
            // path nor a value (the review of 2026-11-26, B17: it was
            // "expected ')' to close a subcontext").
            if let Some(Token::Name {
                text: inner,
                quoted: false,
                ..
            }) = self.peek()
                && inner.len() > 1
                && inner.starts_with('.')
                && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            {
                let shown = name.as_deref().unwrap_or("m");
                return Err(QuarbError::parse(format!(
                    "a push's body opens with a path or a value, and this one opens with a \
                     push of its own, '{inner}(…)': a value the body needs is pushed before \
                     it, '| {inner}(…) | .{shown}(…)'"
                )));
            }
            // The push's own parentheses delimit the body, so
            // a conditional needs no second pair:
            // `.born(::quarter ? … : …)`.
            let expr = self.cond_expr()?;
            // …and neither does a pipe: `.a($_ | first)` is
            // `.a(($_ | first))`.
            let commands = self.inline_pipe_tail()?;
            let expr = if commands.is_empty() {
                expr
            } else {
                Operand::Piped {
                    expr: Box::new(expr),
                    commands,
                }
            };
            self.expect(Token::RParen, "')' to close a subcontext")?;
            Ok(Command::ExprPush { name, expr })
        } else {
            // In navigation mode a bare push marks; marks
            // may not take numeric names (positions number
            // themselves).
            // A mark named `_N` is reserved: `((_N))` is the
            // join's N-th node in the rounded spelling.
            if name.as_deref().is_some_and(|n| {
                n.len() > 1 && n.starts_with('_') && n[1..].chars().all(|c| c.is_ascii_digit())
            }) {
                return Err(QuarbError::parse(
                    "a mark named '_N' is reserved: the join's N-th node is '$$N', rounded '((N))'",
                ));
            }
            Ok(Command::Push(name))
        }
    }

    /// Parse one pipeline command after a `|`: a navigation command, a
    /// recall, a push, a subcontext, or a command. `mode` is the
    /// static execution mode entering this command: path-shaped
    /// commands are navigation in navigation mode and an error in
    /// value mode (a live topic would be dropped — push it first).
    fn pipe_item(&mut self, mode: PipeMode) -> Result<Command> {
        // A command that opens with a reference arrow — `::p-->`,
        // `::p=>(…)`, the bare `-->`, `<--(…)` — is a step like
        // `->x`: the command ends on the reached nodes (or on the
        // projection written after them). Only a trailing operator
        // makes it the structural-test expression instead.
        if matches!(mode, PipeMode::Nav)
            && (self.is_resolution_ahead()
                || matches!(self.peek(), Some(Token::Resolve | Token::ReverseResolve)))
        {
            let save = self.checkpoint();
            let b = self.branch()?;
            if !self.path_expr_continues() {
                return Ok(Command::Nav(b));
            }
            self.rewind(&save);
            return Ok(Command::Expr(self.additive()?));
        }
        // A binary arithmetic operator standing where a command
        // stands takes the topic as its left operand: `| * 2` is
        // `| ($_ * 2)`, and the rest of the expression follows at
        // the operator's own level (`| * 2 + 1` is `$_ * 2 + 1`).
        // The division's slash opens a stage as its word does,
        // `| / 2` (the user's ruling of 2026-12-09, IM24: "I would
        // allow | / 2 but make | div 2 canonical"): a slash before
        // white space, where the step is glued to its name,
        // `| /name`. Until 0.79 it read that step. It opens a stage
        // that has a value to divide: where the thread is a node
        // with nothing projected (`/books | / 1`) a division could
        // only answer null, the writer meant the step, and the
        // step's refusal below names its glued form.
        let opener = match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => arith_word(text),
            Some(Token::SlashSpace { .. }) if matches!(mode, PipeMode::Value) => Some(ArithOp::Div),
            _ => None,
        };
        if let Some(op) = opener
            && !matches!(
                self.toks.get(self.pos + 1),
                None | Some(Token::Pipe | Token::RParen)
            )
            && !(matches!(self.toks.get(self.pos + 1), Some(Token::At | Token::Dollar))
                && matches!(self.toks.get(self.pos + 2), Some(Token::Pipe)))
        {
            self.pos += 1;
            let left = match op {
                ArithOp::Add | ArithOp::Sub => {
                    let right = self.multiplicative()?;
                    self.refuse_glued_arith(&right)?;
                    Operand::Arith {
                        op,
                        left: Box::new(Operand::Topic),
                        right: Box::new(right),
                    }
                }
                _ => {
                    let right = self.unary()?;
                    if op != ArithOp::MatMul {
                        self.refuse_glued_arith(&right)?;
                    }
                    self.multiplicative_from(Operand::Arith {
                        op,
                        left: Box::new(Operand::Topic),
                        right: Box::new(right),
                    })?
                }
            };
            return Ok(Command::Expr(self.additive_from(left)?));
        }
        // `| ++ x`, `| ++! x`, `| +@+ x` — a concatenation operator
        // after a pipe takes the topic as its left side like every
        // binary operator (spec: Concatenation, "After a pipe").
        if let Some(mode) = self.concat_word_ahead() {
            let left = self.concat_rest(mode, Operand::Topic)?;
            return Ok(Command::Expr(self.additive_from(left)?));
        }
        // `| ?? 0`, `| > 3 ? a : b` — the null default and the
        // comparisons after a pipe take the topic as their left
        // operand likewise (draft 166).
        if matches!(self.peek(), Some(Token::Coalesce)) {
            let cond = self.coalesce_tail(PredExpr::Truthy(Operand::Topic))?;
            return Ok(Command::Expr(self.cond_expr_from(cond)?));
        }
        if self.cmp_ahead() {
            let first = self.pred_primary_from(Operand::Topic)?;
            let first = self.pred_and_from(first)?;
            let cond = self.pred_or_from(first)?;
            let cond = self.coalesce_tail(cond)?;
            return Ok(Command::Expr(self.cond_expr_from(cond)?));
        }
        // `| !::ok`, `| !$_ && ::n > 2` — a negation standing where
        // a command stands opens a condition, whose truth value is
        // the topic (ruling 2026-11-15). No operator of two sides is
        // written `!`, so it takes nothing from the topic, where a
        // minus there is the topic's own subtraction.
        if self.negation_ahead() {
            return Ok(Command::Expr(self.negated_head()?));
        }
        // A command that starts like a path is a navigation command —
        // the pipeline spelling of a path continuation.
        if self.nav_command_ahead() {
            match mode {
                PipeMode::Value => {
                    // A parenthesized start keeps its expression
                    // reading (the documented escape); a bare axis
                    // start is a step, and a step would drop the
                    // live topic.
                    if !matches!(self.peek(), Some(Token::LParen)) {
                        return Err(QuarbError::parse(
                            "cannot navigate in value mode — the topic is live \
                             and a step would drop it; push it first with '| .' \
                             (or '| .name') and navigation resumes. \
                             (Parenthesize the path for a value expression.)",
                        ));
                    }
                }
                PipeMode::Nav => {
                    // `(` is ambiguous: a quantified-walk group
                    // (`| (->e)+`) or a parenthesized expression
                    // (`| (/kids/*::name)`). Try the branch
                    // reading; fall back to the expression.
                    if matches!(self.peek(), Some(Token::LParen)) && !self.mark_anchor_ahead() {
                        let save = self.checkpoint();
                        if let Ok(b) = self.branch()
                            && !self.path_expr_continues()
                        {
                            return Ok(Command::Nav(b));
                        }
                        self.rewind(&save);
                    } else {
                        // A dangling expression operator after the
                        // branch (`| /price:: * 2`) means the command
                        // was arithmetic all along — keep the
                        // operand reading. A bare path is a step.
                        let save = self.checkpoint();
                        let b = self.branch()?;
                        if !self.path_expr_continues() {
                            return Ok(Command::Nav(b));
                        }
                        self.rewind(&save);
                        return Ok(Command::Expr(self.additive()?));
                    }
                }
            }
        }
        match self.peek() {
            // `| $.name`, `| $_`, `| $THREAD`, and any arithmetic over
            // them are value expressions; a plain recall is just the
            // single-operand case.
            Some(Token::Dollar) => Ok(Command::Expr(self.expr_head()?)),
            // `q(${…})` — a literal expansion heads the body as an
            // expression (design paper: `| q(${$_})` makes the
            // string literal)
            Some(Token::Expansion(_)) => Ok(Command::Expr(self.expr_head()?)),
            // `| _::prop` / `| _/kid::x` — the invoking position as the
            // command's expression.
            Some(Token::Driver | Token::Position | Token::Invoking) => {
                Ok(Command::Expr(self.expr_head()?))
            }
            // `| :name` — the topic record's field; `| %+` — the
            // named-captures record; `| :.name` / `| :%.` — the
            // current node's attached regulae.
            Some(Token::Field | Token::PercentPlus | Token::Capsa(_)) => {
                Ok(Command::Expr(self.expr_head()?))
            }
            // `| @_`, `| @@_::prop`, `| #*`, `| ##*`, `| #_` — the
            // context family as the command's expression; `| _` the
            // cursor record.
            Some(
                Token::Topics
                | Token::Positions
                | Token::Matrix { .. }
                | Token::NodeMatrix { .. }
                | Token::CtxTable
                | Token::Cursor,
            ) => Ok(Command::Expr(self.expr_head()?)),
            // `| @(a; b)` — a list literal as the command's
            // expression; `| @%(…)` the record array.
            Some(Token::At)
                if matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    || (matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                        && matches!(self.toks.get(self.pos + 2), Some(Token::LParen))) =>
            {
                // (the list stands in head position)
                Ok(Command::Expr(self.in_head(true, Self::additive)?))
            }
            // `| @@.` — the node references in the order of the pushes.
            Some(Token::AtAt) => {
                self.pos += 1;
                self.expect_dot("@@")?;
                Ok(Command::Recall(RegRef::NodeWhole))
            }
            // `| @total` — the totals under a walk's braces, and any
            // expression over the list (ruling 2026-11-21)
            Some(Token::At)
                if matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Name { text, quoted: false, .. })
                        if !matches!(crate::syntax::ast::WalkFact::list_of_name(text), Ok(None))
                ) =>
            {
                Ok(Command::Expr(self.expr_head()?))
            }
            Some(Token::At) => {
                // `| @-::prop` (and arithmetic over it) is a value
                // expression; `| @.` stays the whole-register recall.
                if matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Name { text, quoted: false, .. }) if text == "-"
                ) {
                    return Ok(Command::Expr(self.additive()?));
                }
                self.pos += 1;
                // `| @*` — retired (draft 157): the pointer, not
                // the row reading followed by a stray star.
                if matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "*")
                {
                    return Err(QuarbError::parse(
                        "'@*' is retired: the context is '@_' (the topics), '@@_' \
                         (the positions; '@@_::prop' maps over them), '#.' / '#.*' (the \
                         table of the named / of every value regula) or '##.' / '##.*' \
                         (of the node regulae)",
                    ));
                }
                // `| @` bare — the row reading (spec: Command
                // Libraries, "A library value"): a library value as
                // its rows, a record of lists as a list of records.
                if !matches!(self.peek(), Some(Token::Name { text, .. }) if text == ".") {
                    return Ok(Command::Func(FnCall {
                        headless: false,
                        name: "@".into(),
                        args: Vec::new(),
                    }));
                }
                self.expect_dot("@")?;
                Ok(Command::Recall(RegRef::Whole))
            }
            // `| %(:a; :b)` — a `%(` whose items are projections is
            // the projector applied to the topic, the pipe form of
            // `v:%(:a; :b)` (ruling 2026-11-01): on a record the
            // fields named, on a list of records each item.
            Some(Token::Percent) if self.projector_items_ahead() => {
                // (the record stands in head position)
                let v = self.in_head(true, Self::unary)?;
                let projected = Operand::Projected {
                    base: Box::new(Operand::Topic),
                    shape: ProjShape::Value(Box::new(v)),
                };
                // The projector heads an expression that continues
                // past its closing parenthesis, as a constructor
                // with named items does: `| %(::name) ++ %(n = 2)`.
                // (It ended the command there, and the rest was
                // refused as trailing input; lang's finding of
                // 2026-11-18.)
                if self.expr_continues() {
                    let left = self.multiplicative_from(projected)?;
                    return Ok(Command::Expr(self.additive_from(left)?));
                }
                Ok(Command::Expr(projected))
            }
            // `| #` bare — the table reading (spec: The Table Kind):
            // a list of records as a frame, a list of lists as an
            // array; `| #(…)` the literal as the value.
            Some(Token::Hash) => {
                if matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    || self.table_count_ahead()
                {
                    return self.table_command();
                }
                self.pos += 1;
                Ok(Command::Func(FnCall {
                    headless: false,
                    name: "#".into(),
                    args: Vec::new(),
                }))
            }
            // The record sigil. `| %(...)` — the record
            // constructor, canonical spelling of `rec(...)`;
            // `| %.` — the named value view, as a record; `| %..`
            // — the full value view, anonymous regulae included
            // under their ordinals; `| %%(...)` — the named view
            // enriched with the given fields (args after registers,
            // args win on a shared name); `| %%.` — the named node
            // view; `| %%..` — the full node view.
            Some(Token::Percent) => {
                let head = self.checkpoint();
                self.pos += 1;
                if matches!(self.peek(), Some(Token::Percent)) {
                    self.pos += 1;
                    if matches!(self.peek(), Some(Token::LParen)) {
                        let call = self.record_args()?;
                        if call.args.is_empty() {
                            return Err(QuarbError::parse(
                                "an empty %%() adds nothing — the capsa record is %.",
                            ));
                        }
                        validate_record(&call)?;
                        return Ok(Command::RecordWith(call));
                    }
                    let r = match self.view_dots("%%")? {
                        1 => RegRef::NodeRecord,
                        _ => RegRef::NodeFullRecord,
                    };
                    // `| %%. ++ %(…)` — the view heads an expression
                    if self.expr_continues() {
                        self.rewind(&head);
                        return Ok(Command::Expr(self.additive()?));
                    }
                    return Ok(Command::Recall(r));
                }
                if matches!(self.peek(), Some(Token::LParen)) {
                    // (the record stands in head position)
                    let call = self.record_args_in(true)?;
                    // `| %(v = $_) ++ %(w = 1)` — the constructor is
                    // the head of an expression that continues past
                    // its closing parenthesis (spec: Literals and
                    // constructors).
                    if self.expr_continues() {
                        self.rewind(&head);
                        return Ok(Command::Expr(self.in_head(true, Self::additive)?));
                    }
                    validate_record(&call)?;
                    return Ok(Command::Func(call));
                }
                // `| %` bare — the column reading: a library value
                // as its columns, a list of records as a record of
                // lists.
                // `%,` — the session memory as a record (draft 166)
                if matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == ",")
                {
                    self.pos += 1;
                    return Ok(Command::Recall(RegRef::SessionRecord));
                }
                if !self.at_view_dots() {
                    return Ok(Command::Func(FnCall {
                        headless: false,
                        name: "%".into(),
                        args: Vec::new(),
                    }));
                }
                let r = match self.view_dots("%")? {
                    1 => RegRef::Record,
                    _ => RegRef::FullRecord,
                };
                // `| %. ++ $_` — the named view heads an expression:
                // the keys of a fold, then its answer (finding
                // 2026-11-05)
                if self.expr_continues() {
                    self.rewind(&head);
                    return Ok(Command::Expr(self.additive()?));
                }
                Ok(Command::Recall(r))
            }
            // `| ...` — the spread. Dots are name characters, so
            // the ellipsis arrives as one name; it outranks the
            // dot-leading push reading.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "..." => {
                self.pos += 1;
                let outer = if matches!(self.peek(), Some(Token::Question { .. })) {
                    self.pos += 1;
                    true
                } else {
                    false
                };
                Ok(Command::Spread { outer })
            }
            // `| ,name` — the session push (spec: Capsa Operations,
            // "Session memory", draft 166)
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text.starts_with(',') => {
                let name = text[1..].to_string();
                self.pos += 1;
                if name.is_empty()
                    || !name
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic() || c == '_')
                {
                    return Err(QuarbError::parse(
                        "the session push names its value: '| ,df' pushes the topic into the session memory as 'df'",
                    ));
                }
                if matches!(self.peek(), Some(Token::LParen)) {
                    return Err(QuarbError::parse(format!(
                        "the session push takes no body: '| ,{name}' pushes the topic; compute it first ('| expr | ,{name}')"
                    )));
                }
                Ok(Command::SessionPush(name))
            }
            // `quoted: false`: a quoted string that happens to start
            // with a dot (`| '.gitignore'`) is a constant topic, not
            // a push.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text.starts_with('.') => {
                let text = text.clone();
                self.pos += 1;
                let mut name = if text == "." {
                    None
                } else {
                    Some(text[1..].to_string())
                };
                // `.${…}(…)` — a name expansion: the push named by the
                // value (design paper: the quasiquote)
                if name.is_none()
                    && let Some(Token::Expansion(t)) = self.peek()
                {
                    let t = t.clone();
                    self.pos += 1;
                    name = Some(self.name_hole(&t)?);
                }
                // `.:%` — the attaching fields push (spec: Attached
                // Regulae): each field of the topic record pushed
                // under its name and attached to the node.
                if name.is_none()
                    && matches!(self.peek(), Some(Token::Colon { spaced: false }))
                    && matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                {
                    self.pos += 2;
                    if matches!(self.peek(), Some(Token::LParen | Token::Percent)) {
                        return Err(QuarbError::parse(
                            "the attaching fields push is bare: '.:%' attaches every field of the topic record; a record is attached as '.:name(%(…))'",
                        ));
                    }
                    return Ok(Command::Attach {
                        name: None,
                        command: Box::new(Command::FieldsPush),
                    });
                }
                // `.:name(body)` / `.:name` — the attaching push
                // (spec: Attached Regulae): the dot, a glued colon,
                // the name. Parsed as the push it wraps, then
                // wrapped.
                if name.is_none() && matches!(self.peek(), Some(Token::Field)) {
                    self.pos += 1;
                    let Some(Token::Name {
                        text: n,
                        quoted: false,
                        ..
                    }) = self.peek()
                    else {
                        return Err(QuarbError::parse(
                            "an attaching push takes a name: '.:name(body)' attaches the body's value to the node, '.:name' the topic",
                        ));
                    };
                    let n = n.clone();
                    self.pos += 1;
                    // (a private name carries its mark in front:
                    // `.:&name`, ruling 2026-11-25)
                    if !n
                        .strip_prefix(crate::syntax::ast::PRIVATE)
                        .unwrap_or(&n)
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic())
                    {
                        return Err(QuarbError::parse(format!(
                            "an attaching push's name starts with a letter ('.:name'), not '{n}'"
                        )));
                    }
                    if matches!(self.peek(), Some(Token::Percent)) {
                        return Err(QuarbError::parse(
                            "an attaching push takes a body or the topic: '.:name(body)', '.:name'; a record is attached as '.:name(%(…))'",
                        ));
                    }
                    let inner = self.push_rest(Some(n.clone()))?;
                    return Ok(Command::Attach {
                        name: Some(n),
                        command: Box::new(inner),
                    });
                }
                // `.::name` — the property push: `.name(::name)`
                if name.is_none()
                    && matches!(
                        self.peek(),
                        Some(Token::ColonColon | Token::ColonColonColon)
                    )
                {
                    let key = self.property_push_key()?;
                    let read = self.property_push_trait()?;
                    return Ok(Command::Subcontext {
                        body: Box::new(self.property_push_body(&key, &read)?),
                        name: Some(key),
                    });
                }
                // A push name is an identifier — it starts with a
                // letter — or a quoted string glued to the dot
                // (`."3"(…)`, the data-driven names a pivot writes).
                if name.is_none()
                    && let Some(Token::Name {
                        text: q,
                        quoted: true,
                        glued: true,
                    }) = self.peek()
                {
                    name = Some(q.clone());
                    self.pos += 1;
                }
                // `= ..5`, `| ..5`: a range open at its start where
                // a value stands is no push, whose name the `.5`
                // would be (lang's find of 2026-12-09: it was refused
                // with the push's words)
                if text
                    .strip_prefix("..")
                    .is_some_and(|end| end.parse::<i64>().is_ok())
                {
                    return Err(QuarbError::parse(crate::syntax::ast::OPEN_RANGE_AS_VALUE));
                }
                if let Some(n) = &name
                    && text.len() > 1
                    && !n
                        .strip_prefix(crate::syntax::ast::PRIVATE)
                        .unwrap_or(n)
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic())
                {
                    return Err(QuarbError::parse(format!(
                        "a push name starts with a letter ('| .name'); quote any other \
                         ('| .\"{n}\"'), and recall by ordinal with $.N or ((.N))"
                    )));
                }
                self.push_rest(name)
            }
            // `| s/pat/repl/mods` — regex substitution on the topic.
            Some(Token::Subst {
                pattern,
                replacement,
                mods,
            }) => {
                // Validate the pattern at parse time, under the
                // `i m s x` modifiers it will run with.
                let flags = super::lexer::subst_flags(mods);
                Regex::new(&format!("{flags}{pattern}"))
                    .map_err(|e| QuarbError::parse(format!("bad substitution pattern: {e}")))?;
                let call = FnCall {
                    headless: false,
                    name: "s".to_string(),
                    args: vec![
                        Arg::Lit(Value::Str(pattern.clone())),
                        Arg::Lit(Value::Str(replacement.clone())),
                        Arg::Lit(Value::Str(mods.clone())),
                    ],
                };
                self.pos += 1;
                Ok(Command::Func(call))
            }
            // `| [cond]` — a per-thread filter: after a pipe a bracket
            // is a condition on the thread (ruling 2026-11-21).
            // Selection by ordinal is a whole-context operation and
            // lives on `@|`; an ordinal, a range or a label piped
            // onto the topic read inside a table, a list or a record
            // until 0.73 and is refused here, with the spelling
            // without the pipe.
            Some(Token::LBracket)
                if matches!(self.toks.get(self.pos + 1), Some(Token::LBracket)) =>
            {
                // (retired with the other piped value forms, ruling
                // 2026-11-21: the lookup is written on the value)
                let labels = self.label_brackets()?;
                let read = Operand::LabelIndex {
                    base: Box::new(Operand::Topic),
                    labels,
                };
                return Err(self.piped_bracket_retired(&bracket_text(&read), false));
            }
            Some(Token::LBracket) => {
                let positional = || {
                    QuarbError::parse(
                        "an ordinal predicate after a conditional predicate selects among the threads \
                         it kept: write it after its own pipe, '@| [cond] @| [n]'",
                    )
                };
                let mut e = match self.value_predicate()? {
                    Predicate::Expr(e) => e,
                    Predicate::RangeForm(_, _) => {
                        return Err(QuarbError::parse(
                            "a fragment parameter stands for a slice bound of a step \
                             ('/row[..$n]'), not of a value's index",
                        ));
                    }
                    // `| [n]`, `| [a..b]`, `| [2; 4; 5]` — an ordinal
                    // piped onto the topic read inside a table, a list
                    // or a record until 0.73 and was refused on any
                    // other topic at the run; retired (ruling
                    // 2026-11-21), so no topic is left that takes it:
                    // refused here, with the spelling without the pipe
                    p @ (Predicate::Index(_) | Predicate::Range(..) | Predicate::Positions(_)) => {
                        let bracket = crate::syntax::unparse::predicate(&p);
                        // on a value several ordinals are written as
                        // their list, `v[@(2; 4)]`: two coordinates
                        // there are a table's cell, `t[2; 4]`
                        let inside = match &p {
                            Predicate::Positions(_) => format!(
                                "[@({})]",
                                bracket.trim_start_matches('[').trim_end_matches(']')
                            ),
                            _ => bracket.clone(),
                        };
                        return Err(self.piped_bracket_retired_as(&bracket, &inside, true));
                    }
                    // `| [@(2; 4)]` — a list written out is an ordinal
                    // list whatever the run holds: retired with them
                    Predicate::Computed(op @ (Operand::List(_) | Operand::Lit(Value::List(_)))) => {
                        let bracket = format!("[{}]", crate::syntax::unparse::operand_text(&op));
                        return Err(self.piped_bracket_retired(&bracket, true));
                    }
                    // `| [$.pos]` — an expression that looks at no
                    // node, read per thread: a boolean is the condition
                    // it always was; an ordinal is refused at the run
                    // as the written one is here
                    Predicate::Computed(op) => {
                        return Ok(Command::Func(FnCall {
                            headless: false,
                            name: "[]".into(),
                            args: vec![Arg::Expr(op)],
                        }));
                    }
                };
                // Glued predicates chain as on a path step:
                // `| [a][b]` ≡ `| [a] | [b]` — every thread passes
                // both, in order.
                while matches!(self.peek(), Some(Token::LBracket)) {
                    match self.value_predicate()? {
                        Predicate::Expr(next) => e = PredExpr::And(Box::new(e), Box::new(next)),
                        Predicate::Index(_)
                        | Predicate::Range(..)
                        | Predicate::RangeForm(_, _)
                        | Predicate::Positions(_)
                        | Predicate::Computed(_) => return Err(positional()),
                    }
                }
                Ok(Command::Filter(e))
            }
            // A value-expression command starts with a projection, a
            // parenthesized group, or an interpolated string:
            // `| ::price * ::qty`, `| "${::name} (${::age})"`.
            // (A bare path start is a navigation command, handled
            // above; parenthesized paths remain expressions.)
            // (the full expression: a comparison and a bare conditional
            // follow the head, `| (::a = ::b) ? 1 : 0`, draft 166)
            Some(Token::ColonColon | Token::ColonColonColon | Token::LParen | Token::Interp(_)) => {
                Ok(Command::Expr(self.expr_head()?))
            }
            // `| :($.k)`, `| :$.k` — the topic's field by a held key,
            // as `| :name` reads it by a written one
            Some(Token::Colon { spaced: false }) if self.leading_key_ahead() => {
                Ok(Command::Expr(self.expr_head()?))
            }
            // A literal where a command name would stand opens an
            // expression (spec: Literals and constructors): `| 0`
            // yields 0 per thread, `| 10 + $_` is `| + 10`, `| "x"`
            // the text, `| 2013-01-01 + 1_d` the instant (a literal
            // of any kind, draft 166); a bare word stays a command call.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if !matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                && self.literal_word(text) =>
            {
                Ok(Command::Expr(self.expr_head()?))
            }
            // `| 1..5` — a range of integers stands there as it does
            // in a parenthesis and at an expression's head (it was a
            // lookup of a command named `1..5`); `| 1..(n)` its form
            // with a computed end.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if range_word(text) => Ok(Command::Expr(self.expr_head()?)),
            Some(Token::Name { quoted: true, .. }) => Ok(Command::Expr(self.expr_head()?)),
            // (`| date(2013-01-01)`, draft 166's reading of a lone operand
            // as the input after a pipe, is retired: after a pipe the
            // pipe fills the slot and a surplus operand is an arity
            // error, spec: The stdin slot, ruling 2026-11-02; the
            // command path below refuses it with the synopsis.)
            // `| q(cmd)` — the quarq literal stands where a literal
            // stands (spec: Quarqs); `q` is no command.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "q" && matches!(self.toks.get(self.pos + 1), Some(Token::LParen)) => {
                Ok(Command::Expr(self.additive()?))
            }
            _ => {
                let head = self.checkpoint();
                let call = self.func_call()?;
                // `now()` refuses to stand after a pipe: it takes no topic.
                if call.name == "now" {
                    return Err(QuarbError::parse(
                        "now() is a call operand (the invocation instant); it takes no \
                         topic — use it in expression position: [::date > now() - 12h]",
                    ));
                }
                self.check_unit_call(&call)?;
                // `| min(--by=:Sex) ++ max(--by=:Sex)` — a call with no
                // operand that an expression operator follows heads
                // the expression, the call over the topic as its left
                // side (ruling 2026-11-05). ANY operator of the
                // expression's grammar may follow it, as in a field
                // (0.79; the user's ruling of 2026-12-09, AS200: "make
                // it consistent, stage and fields alike"): `| round >
                // 3` is `| round | > 3`, and so with the null default,
                // a logical operator and the conditional, each refused
                // as trailing input until then.
                let continues = self.head_expr_continues();
                if call.args.iter().all(|a| matches!(a, Arg::Opt { .. })) && continues {
                    self.rewind(&head);
                    return Ok(Command::Expr(self.in_head(true, Self::expr_head)?));
                }
                // `| round(1) + 1` — a call WITH operands that an
                // operator follows heads the expression too, the call
                // over the pipe's value and the operator on its
                // result, `| round(1) | + 1` (the user's word of
                // 2026-12-09: "that is the most intuitive form, and
                // its logic is simple"). Until 0.79 the operator was
                // refused as trailing input.
                // `| upper(::Name)`, `| round($.f; 1)` — the count
                // rule: one operand over the most the command takes
                // is the nested form, the first operand the input
                // (AS180). Until 0.79 it was refused, with that
                // spelling in parentheses for its remedy.
                // Both are read by the expression's own grammar with
                // the call in head position.
                if continues || nested_at_a_stage(&call) {
                    self.rewind(&head);
                    let outer = self.stage_at.replace(self.pos);
                    let expr = self.in_head(true, Self::expr_head);
                    self.stage_at = outer;
                    return Ok(Command::Expr(expr?));
                }
                func_command(call)
            }
        }
    }

    /// Whether the division's slash opens the command here, the
    /// topic its left side: a slash before white space with a right
    /// side after it (`| / 2`; the user's ruling of 2026-12-09,
    /// IM24). What [`Parser::pipe_item`] reads as the word `div`.
    fn division_opener_ahead(&self) -> bool {
        matches!(self.peek(), Some(Token::SlashSpace { .. }))
            && !matches!(
                self.toks.get(self.pos + 1),
                None | Some(Token::Pipe | Token::RParen)
            )
    }

    /// Whether the next tokens start a navigation command: an axis
    /// token, the root anchor, a `(name)` mark anchor followed by a
    /// path continuation, or an axis-led group (a quantified walk).
    /// A `(` that opens anything else stays an expression.
    fn nav_command_ahead(&self) -> bool {
        let axis = |t: &Token| {
            matches!(
                t,
                Token::Slash
                    | Token::SlashSpace { .. }
                    | Token::SlashSlash
                    | Token::Backslash
                    | Token::BackslashBackslash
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
            )
        };
        match self.peek() {
            Some(t) if axis(t) => true,
            Some(Token::Caret | Token::RootOut) => true,
            Some(Token::MarkOpen) => self.mark_anchor_ahead(),
            Some(Token::IdAnchorOpen) => true,
            // `(${…})` — a group whose one alternative is an
            // expansion: the union a list of branches fills (design
            // paper: the group expansion)
            Some(Token::LParen)
                if matches!(self.toks.get(self.pos + 1), Some(Token::Expansion(_)))
                    && matches!(self.toks.get(self.pos + 2), Some(Token::RParen)) =>
            {
                true
            }
            // `(::p-->)+`, `(-->)+`: a quantified group opening with a
            // reference step is navigation as `(->e)+` is
            Some(Token::LParen) => {
                self.toks.get(self.pos + 1).is_some_and(axis) || self.resolution_at(self.pos + 1)
            }
            _ => false,
        }
    }

    /// Whether a resolution step opens at `pos`: `::property-->`,
    /// `::property=>(…)`, or the bare `-->` / `<--(…)`.
    fn resolution_at(&self, pos: usize) -> bool {
        matches!(
            self.toks.get(pos),
            Some(Token::Resolve | Token::ReverseResolve)
        ) || (matches!(self.toks.get(pos), Some(Token::ColonColon))
            && matches!(self.toks.get(pos + 1), Some(Token::Name { .. }))
            && matches!(
                self.toks.get(pos + 2),
                Some(Token::Resolve | Token::ReverseResolve | Token::ValueMatch)
            ))
    }

    /// Whether what follows a path read as a command makes the
    /// command an expression: an operator (see `expr_continues`), or
    /// a key held after two or three colons, which reads the path's
    /// nodes as its base (`| /row::$.k`, `| /row::("name")`). The
    /// query's head reads the same; after a pipe the colons were
    /// refused as trailing input.
    fn path_expr_continues(&self) -> bool {
        self.expr_continues() || self.held_key_ahead()
    }

    /// Whether the next token continues a value expression after a
    /// complete operand — an arithmetic operator or a conditional
    /// `?`. Decides branch-vs-expression for a path-shaped command.
    fn expr_continues(&self) -> bool {
        match self.peek() {
            // `| //x:%(…)` — the projection operator on the path
            Some(Token::ProjectColon) => true,
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                matches!(
                    text.as_str(),
                    "+" | "-" | "*" | "div" | "idiv" | "mod" | "++" | "+@+"
                )
            }
            // (the division's other spelling)
            Some(Token::SlashSpace { before: true }) => true,
            Some(Token::Question { .. }) => true,
            // `| <-link:.v` — a path with a register accessor glued
            // to it is the node read, an expression.
            Some(Token::Capsa(_)) => true,
            _ => false,
        }
    }

    /// Consume a `Name` that is exactly `.` (for `@.`).
    /// The dot that completes a register accessor (`@.`, `%.`,
    /// `%%.`); `sigil` names the one being read, for the message.
    fn expect_dot(&mut self, sigil: &str) -> Result<()> {
        match self.peek() {
            Some(Token::Name { text, .. }) if text == "." => {
                self.pos += 1;
                Ok(())
            }
            _ => Err(QuarbError::parse(format!("expected '.' after '{sigil}'"))),
        }
    }

    /// The dots of a register view after its sigil: one (`%.`, the
    /// named view) or two (`%..`, the full view), as the count.
    fn view_dots(&mut self, sigil: &str) -> Result<usize> {
        match self.peek() {
            Some(Token::Name { text, .. }) if text == "." => {
                self.pos += 1;
                Ok(1)
            }
            // `%.*` — the full view (draft 163; `%..` is retired,
            // the doubled dot being the penultimate).
            Some(Token::Name { text, .. }) if text == ".*" => {
                self.pos += 1;
                Ok(2)
            }
            Some(Token::Name { text, .. }) if text == ".." => Err(QuarbError::parse(format!(
                "'{sigil}..' is retired: the full view is '{sigil}.*' (the doubled dot is the penultimate regula, '$..')"
            ))),
            _ => Err(QuarbError::parse(format!("expected '.' after '{sigil}'"))),
        }
    }

    /// Whether the next token is a view's dot, star or dots.
    fn at_view_dots(&self) -> bool {
        self.view_dots_at(self.pos)
    }

    /// Whether the token at `pos` is a view's dots.
    fn view_dots_at(&self, pos: usize) -> bool {
        matches!(self.toks.get(pos), Some(Token::Name { text, .. }) if text == "." || text == ".*" || text == "..")
    }

    /// Parse one `||` branch: navigation and an optional projection.
    /// Whether the cursor sits on a `def` statement (`def &…`).
    fn at_def(&self) -> bool {
        matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "def")
            && matches!(self.toks.get(self.pos + 1), Some(Token::Amp))
    }

    /// Parse one `def &name(params): body;` statement into the
    /// fragment table. The body may invoke only fragments already
    /// defined, so recursion is impossible by construction.
    fn parse_def(&mut self) -> Result<()> {
        self.pos += 1; // 'def'
        self.expect(Token::Amp, "'&' after 'def'")?;
        let name = match self.bump() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => text.clone(),
            _ => {
                return Err(QuarbError::parse("expected a fragment name after 'def &'"));
            }
        };
        if self.defs.get(&name).is_some() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' is already defined"
            )));
        }
        let mut params = Vec::new();
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            loop {
                self.expect(Token::Dollar, "'$' before a parameter name")?;
                let param = match self.bump() {
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }) => text.clone(),
                    _ => {
                        return Err(QuarbError::parse("expected a parameter name after '$'"));
                    }
                };
                refuse_capitals(&param)?;
                if param == "_"
                    || param == "ord"
                    || param == "ordinal"
                    || param.starts_with('.')
                    || param.starts_with('*')
                    || !param.chars().next().is_some_and(|c| c.is_alphabetic())
                    || !matches!(crate::syntax::ast::WalkFact::of_name(&param), Ok(None))
                {
                    return Err(QuarbError::parse(format!(
                        "parameter name '${param}' collides with a capsa-scope operand"
                    )));
                }
                params.push(param);
                if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            self.expect(Token::RParen, "')' to close the parameter list")?;
        }
        self.expect_separator("':' between the fragment name and its body")?;
        let body_from = self.pos;

        self.def_params = params.clone();
        // The body is spliced text: `$$0` in it is judged where the
        // expansion lands, so the body itself admits it and records
        // that it does (ruling of 2026-10-20).
        let outer_body = std::mem::replace(&mut self.in_def_body, true);
        let outer_uses = std::mem::replace(&mut self.body_uses_driver, false);
        let outer_units = std::mem::take(&mut self.body_unit_operands);
        // A body starting with a pipe is a pipeline fragment; one
        // starting with `[` is a predicate fragment (a reusable
        // guard); anything else is a navigation query (which may
        // carry a pipeline, and may be a correlation chain).
        let mut short_at_step = None;
        let body = if matches!(self.peek(), Some(Token::LBracket)) {
            let mut preds = Vec::new();
            while matches!(self.peek(), Some(Token::LBracket)) {
                // A bracket is read as a step's. One that holds a
                // short comparison has no reading there, and has one
                // after a pipe: the value's reading is kept, with the
                // step's refusal for the sites that are steps.
                let at = self.checkpoint();
                self.short_refused = None;
                match self.predicate() {
                    Ok(p) => preds.push(p),
                    Err(e) => {
                        let Some(why) = self.short_refused.take() else {
                            return Err(e);
                        };
                        self.rewind(&at);
                        preds.push(self.value_predicate()?);
                        short_at_step.get_or_insert(why);
                    }
                }
            }
            DefBody::Predicates(preds)
        } else if matches!(self.peek(), Some(Token::Pipe))
            || (matches!(self.peek(), Some(Token::At))
                // `@(…)` / `@%(…)` open a value, not the aggregation
                // pipe: a value-headed line is a query body, so a
                // session recalls it (finding 2026-11-05: `&4 | ,df`
                // after a constructor cell)
                && !matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                && !(matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                    && matches!(self.toks.get(self.pos + 2), Some(Token::LParen))))
        {
            let mut commands = Vec::new();
            // A fragment body's splice-time mode is unknowable at
            // definition time; parse permissively (navigation mode)
            // — the splice site's own commands still typecheck.
            self.pipeline_items(&mut commands, PipeMode::Nav)?;
            if commands.is_empty() {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' has an empty body"
                )));
            }
            DefBody::Pipeline(commands)
        } else {
            // A command-shaped body without its pipe is the classic
            // slip — point at the spelling instead of the grammar.
            if matches!(self.peek(),
                Some(Token::Name { text, quoted: false, .. }) if text.starts_with('.'))
                && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' body looks like a pipeline command; \
                     a pipeline fragment starts with its pipe: \
                     'def &{name}: | .push(...) ;'"
                )));
            }
            // Placement of correlated references is checked at the
            // splice site, where the join's shape is known — not
            // here.
            // A body that opens a parenthesis is a value written
            // where a path, a predicate or a pipeline stands (the
            // review of 2026-11-26, B8: it was pointed at the
            // pipeline fragment).
            // So is a body behind `=`, the expression head: what it
            // refuses there (a bare read, since 2026-11-28) is cured
            // by the read and its pipe, not by a fragment's pipe.
            let value_headed = matches!(self.peek(), Some(Token::LParen | Token::Eq));
            // A body that opens with a command's call is a value too
            // (`def &t: upper(::title);`). The query's own refusal
            // offered the expression head, '= expr', and behind that
            // sign the body is a whole query read from the root: the
            // root's title on every book, in silence (lang's finding
            // of 2026-11-28). The read and its pipe is what answers.
            //
            // THE QUERY'S REFUSAL IS WHAT IS ASKED, NOT THE SHAPE. A
            // name and a parenthesis also open what a query may
            // begin with: a quarq literal, `def &t: q(| %(…));`, and
            // the session statement, `session(--pretty=always)`,
            // which `quai` makes a definition of as of every cell.
            // Judged by the shape, both were refused: the first
            // found by the full pass, the second in pin 48, where a
            // cell that sets the session was told "not
            // referenceable". So the body is read as it always was,
            // and only where the query refuses the name for wanting
            // a navigation operator is this said in its place.
            let called = match (self.peek(), self.toks.get(self.pos + 1)) {
                (
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }),
                    Some(Token::LParen),
                ) if !text.starts_with('.') => Some(text.clone()),
                _ => None,
            };
            DefBody::Query(self.parse_chain().map_err(|e| {
                if let Some(called) = &called
                    && e.to_string()
                        .contains(&format!("expected a navigation operator before '{called}'"))
                {
                    return QuarbError::parse(format!(
                        "in fragment '&{name}' body: '{called}(…)' is a command's call, a \
                         value written where a path, a predicate or a pipeline stands; a value \
                         is defined from a read and its pipe: 'def &{name}: ::title | upper;'"
                    ));
                }
                QuarbError::parse(if value_headed {
                    format!(
                        "in fragment '&{name}' body: {e} (a definition's body is a path, a \
                         predicate or a pipeline; a value is defined from a read and its \
                         pipe: 'def &{name}: ::pages | $_ div 1000;')"
                    )
                } else {
                    format!(
                        "in fragment '&{name}' body: {e} (a pipeline \
                         fragment's body starts with its pipe: \
                         'def &{name}: | ...')"
                    )
                })
            })?)
        };
        self.def_params.clear();
        let uses_driver = self.body_uses_driver;
        let unit_operands = std::mem::replace(&mut self.body_unit_operands, outer_units);
        self.in_def_body = outer_body;
        self.body_uses_driver = outer_uses;
        // `def &kp: ::pages div 1000;`: the body read its path and an
        // operator follows: a value goes on by its pipe
        let operator = match self.peek() {
            Some(Token::Name {
                text: word,
                quoted: false,
                ..
            }) if matches!(word.as_str(), "div" | "idiv" | "mod" | "+" | "-" | "*") => {
                Some(word.as_str())
            }
            Some(Token::SlashSpace { before: true }) => Some("/"),
            _ => None,
        };
        if let Some(word) = operator {
            return Err(QuarbError::parse(format!(
                "expected ';' to end the definition: '{word}' goes on from the path as an \
                 expression would, and a definition's body is a path, a predicate or a \
                 pipeline; a value is defined from a read and its pipe: \
                 'def &{name}: ::pages | $_ div 1000;'"
            )));
        }
        self.expect(Token::Semi, "';' to end the definition")?;
        self.defs.entries.push((
            name,
            Def {
                params,
                rest: None,
                data_aware: false,
                uses_driver,
                private: self.toks[body_from..self.pos].iter().any(private_token),
                unit_operands,
                short_at_step,
                body,
            },
        ));
        Ok(())
    }

    fn at_macro(&self) -> bool {
        matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "macro")
            && matches!(self.toks.get(self.pos + 1), Some(Token::Amp))
    }

    /// Parse one `macro &name(params): body;` statement. The body is
    /// a query evaluated at expansion time against the invocation's
    /// expansion arbor (one child per parameter: the argument form's
    /// reflected subtree); its text results, joined, become the
    /// expansion. Parameters are `$name` forms; a trailing `@name`
    /// rest-parameter collects the remaining arguments.
    fn parse_macro(&mut self) -> Result<()> {
        self.pos += 1; // 'macro'
        self.expect(Token::Amp, "'&' after 'macro'")?;
        let name = match self.bump() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => text.clone(),
            _ => {
                return Err(QuarbError::parse("expected a macro name after 'macro &'"));
            }
        };
        // `macro &name!` declares a data-aware macro: its body reads
        // the dataset (mounted as `/data`), and every invocation
        // spells the `!`.
        let data_aware = matches!(self.peek(), Some(Token::Bang));
        if data_aware {
            self.pos += 1;
        }
        if self.defs.get(&name).is_some() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' is already defined"
            )));
        }
        let mut params = Vec::new();
        let mut rest = None;
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            // `macro &gen(): …`: a macro with no parameter takes no
            // parentheses (it was "expected '$name' or a trailing
            // '@rest' parameter")
            if matches!(self.peek(), Some(Token::RParen)) {
                return Err(QuarbError::parse(format!(
                    "a macro with no parameter is written without the parentheses, 'macro \
                     &{name}: …;', and invoked so, '&{name}'"
                )));
            }
            loop {
                let is_rest = match self.peek() {
                    Some(Token::Dollar) => false,
                    Some(Token::At) => true,
                    _ => {
                        return Err(QuarbError::parse(
                            "expected '$name' or a trailing '@rest' parameter",
                        ));
                    }
                };
                self.pos += 1;
                let param = match self.bump() {
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }) => text.clone(),
                    _ => {
                        return Err(QuarbError::parse(
                            "expected a parameter name after its sigil",
                        ));
                    }
                };
                refuse_capitals(&param)?;
                if param == "_"
                    || param == "ord"
                    || param == "ordinal"
                    || param.starts_with('.')
                    || param.starts_with('*')
                    || !param.chars().next().is_some_and(|c| c.is_alphabetic())
                    || !matches!(crate::syntax::ast::WalkFact::of_name(&param), Ok(None))
                {
                    return Err(QuarbError::parse(format!(
                        "parameter name '{param}' collides with a capsa-scope operand"
                    )));
                }
                if data_aware && param == "data" {
                    return Err(QuarbError::parse(
                        "a data-aware macro mounts the dataset as '/data'; \
                         pick another parameter name",
                    ));
                }
                if is_rest {
                    rest = Some(param);
                    break;
                }
                params.push(param);
                if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            self.expect(Token::RParen, "')' to close the parameter list")?;
        }
        self.expect_separator("':' between the macro name and its body")?;
        if matches!(self.peek(), Some(Token::Pipe | Token::At)) {
            return Err(QuarbError::parse(format!(
                "a macro body is a query over its expansion arbor; anchor a \
                 non-navigating body at the root: 'macro &{name}: ^ | ...;'"
            )));
        }
        self.def_params = params.clone();
        self.in_macro_body = true;
        let body = self.parse_query();
        self.in_macro_body = false;
        let body = body?;
        // (a template's private binders carry the template's mark
        // in front; one with the bare mark stands in the macro's own
        // query, where it means nothing)
        if self.private_seen {
            refuse_private_outside(&body)?;
        }
        self.def_params.clear();
        self.expect(Token::Semi, "';' to end the definition")?;
        self.defs.entries.push((
            name,
            Def {
                params,
                rest,
                data_aware,
                uses_driver: false,
                // (a template's are named at the graft, with its
                // other binders)
                private: false,
                unit_operands: Vec::new(),
                short_at_step: None,
                body: DefBody::Macro(body),
            },
        ));
        Ok(())
    }

    /// Ruling #22 (invited capture), the recording half: after a
    /// macro expansion parses, note every register name its
    /// generated text pushes that no argument invited, with the
    /// expansion's own usage counts. The sweep at end of parse
    /// compares them against whole-unit usage.
    fn record_captures(
        &self,
        name: &str,
        invited: &std::collections::BTreeSet<String>,
        usage: RegUsage,
    ) {
        if usage.pushes.is_empty() {
            return;
        }
        let mut caps = self.captures.borrow_mut();
        for (reg, n) in &usage.pushes {
            if invited.contains(reg) {
                continue;
            }
            caps.push(CaptureRec {
                mac: name.to_string(),
                reg: reg.clone(),
                pushes: *n,
                recalls: usage.recalls.get(reg).copied().unwrap_or(0),
            });
        }
    }

    /// Ruling #22, the sweep: an uninvited macro-pushed register
    /// name must not be used anywhere else in this parse unit —
    /// whole-unit push/recall counts may not exceed what the
    /// recorded expansions themselves contributed. Deliberate
    /// anaphora stays legal by riding an argument (the `aif`
    /// shape); the accidental-capture pitfall (LISP's broken
    /// `swap`, the reason gensym exists) refuses with the invite
    /// spelled out.
    fn sweep_captures(&self, q: &Query) -> Result<()> {
        let caps = self.captures.borrow();
        if caps.is_empty() {
            return Ok(());
        }
        let global = self.expander.usage_of_query(q);
        let mut own: std::collections::BTreeMap<&str, (usize, usize, &str)> =
            std::collections::BTreeMap::new();
        for c in caps.iter() {
            let e = own.entry(c.reg.as_str()).or_insert((0, 0, c.mac.as_str()));
            e.0 += c.pushes;
            e.1 += c.recalls;
        }
        for (reg, (_p, r, mac)) in own {
            // The hazard is a recall OUTSIDE the expansion binding
            // to the macro's push. Surrounding pushes of the same
            // name stay legal (ordinary shadowing, nothing reads
            // through the macro's push) — recall counts alone
            // decide, so a pivot-style push sweep feeding `%.`
            // never trips the lint.
            let gr = global.recalls.get(reg).copied().unwrap_or(0);
            if gr > r {
                return Err(QuarbError::parse(format!(
                    "macro '&{mac}' pushes the regula '.{reg}', and the \
                     surrounding query recalls '$.{reg}' — capture must \
                     be invited through an argument: pass '$.{reg}' (or \
                     the bare name) to '&{mac}', or rename the emitted \
                     push"
                )));
            }
        }
        Ok(())
    }

    /// Renamed unless invited (design paper: Hygiene): every
    /// template-born binder of a grafted answer gets a fresh name
    /// for this expansion, consistently across the answer, unless
    /// its name was spelled in one of the invocation's arguments —
    /// then it keeps its name; a binder an argument brought keeps
    /// its name, since the caller wrote it.
    fn rename_binders(
        &self,
        invited: &std::collections::BTreeSet<String>,
        apply: &mut dyn FnMut(&mut dyn FnMut(&str) -> String),
    ) {
        let n = self.expansions.get() + 1;
        self.expansions.set(n);
        // The names the template itself binds. A recall of a name it
        // binds nowhere is no binder of the template's: it reads the
        // regula the invoking query holds, and is left as written.
        // (Every template name was renamed, a recall of the caller's
        // regula with them, into a name nothing pushes: "no push
        // '.n·1' in the query". The review of 2026-11-26, A15.)
        let mut born: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        apply(&mut |name: &str| {
            if AT_BINDER.with(|b| b.get())
                && let Some(bare) = crate::syntax::ast::template_bare(name)
            {
                born.insert(bare.to_string());
            }
            name.to_string()
        });
        apply(
            &mut |name: &str| match crate::syntax::ast::template_bare(name) {
                // a private binder: fresh whatever the invocation
                // spells (ruling 2026-11-25)
                Some(bare) if bare.starts_with(crate::syntax::ast::PRIVATE) => {
                    crate::syntax::ast::fresh_name(bare, n)
                }
                Some(bare) if invited.contains(bare) => bare.to_string(),
                Some(bare) if !born.contains(bare) => bare.to_string(),
                Some(bare) => crate::syntax::ast::fresh_name(bare, n),
                None => name.to_string(),
            },
        );
    }

    /// A piece's private binders take their fresh names (ruling
    /// 2026-11-25): every name that carries the bare private mark,
    /// consistently across the piece, under one new number. A `def`'s
    /// body at each splice, a quarq literal where it is written. The
    /// number is taken only where a private name is met, so the
    /// numbers of a query without one stand as they were.
    fn freshen_private(&self, apply: &mut dyn FnMut(&mut dyn FnMut(&str) -> String)) {
        let mut number: Option<usize> = None;
        apply(&mut |name: &str| {
            if !name.starts_with(crate::syntax::ast::PRIVATE) {
                return name.to_string();
            }
            let n = *number.get_or_insert_with(|| {
                let n = self.expansions.get() + 1;
                self.expansions.set(n);
                n
            });
            crate::syntax::ast::fresh_name(name, n)
        });
    }

    /// The texts of an all-text answer joined, the expansion as the
    /// specification has had it: single spaces, nothing refused but
    /// emptiness.
    fn join_text(&self, name: &str, values: Vec<String>) -> Result<String> {
        let text = values.join(" ");
        if text.trim().is_empty() {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to nothing"
            )));
        }
        self.first_steps.borrow_mut().push(text.clone());
        Ok(text)
    }

    /// [`Self::join_text`] at a path or operand position, refusing
    /// the silent-concatenation trap first — several branch-shaped
    /// output values would space-join into one accidental deep path
    /// (`/a /b` reads as `/a/b`, which runs and finds nothing).
    fn join_path_text(&self, name: &str, values: Vec<String>) -> Result<String> {
        let nav_start = |v: &str| {
            let t = v.trim_start();
            ["/", "\\", "->", "<-", "--", "(", "^", ">", "<"]
                .iter()
                .any(|op| t.starts_with(op))
        };
        if values.len() >= 2 && values.iter().all(|v| nav_start(v)) {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to {} branch-shaped values; \
                 space-joined they would read as one path — join them \
                 into a union (@| join(' || ')) or emit a single group",
                values.len()
            )));
        }
        self.join_text(name, values)
    }

    /// A macro's expansion: bind the arguments (a parameter outside
    /// an interpolation is the argument form itself, inside one its
    /// text), build the expansion arbor, run the body over it, and
    /// answer what its final context holds — forms (reflected nodes,
    /// quarqs) or texts (design paper: a body may answer in
    /// structure).
    fn expand_macro_answers(
        &self,
        name: &str,
        def: &Def,
        args: Vec<Operand>,
    ) -> Result<Vec<Answer>> {
        let n = def.params.len();
        let arity_ok = match def.rest {
            Some(_) => args.len() >= n,
            None => args.len() == n,
        };
        if !arity_ok {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' takes {}{} argument(s), got {}",
                n,
                if def.rest.is_some() { "+" } else { "" },
                args.len()
            )));
        }
        // Outside interpolation holes a parameter is the argument
        // form itself (call-by-name, as in template fragments) —
        // `| $col` projects the data by the argument column. Inside
        // a hole it splices as its canonical text (literals: their
        // value) — `${$col}` writes the form into generated query
        // text.
        let mut forms = HashMap::new();
        let mut texts = HashMap::new();
        for (p, a) in def.params.iter().zip(&args) {
            forms.insert(p.clone(), a.clone());
            let text = match a {
                Operand::Lit(v) => Operand::Lit(v.clone()),
                form => Operand::Lit(Value::Str(crate::syntax::unparse::operand_text(form))),
            };
            texts.insert(p.clone(), text);
        }
        let DefBody::Macro(body) = &def.body else {
            unreachable!("checked by caller");
        };
        let mut body = body.clone();
        subst_query(
            &mut body,
            &Subst {
                outer: &forms,
                hole: &texts,
            },
        );
        resolve_range_forms_query(&mut body, name, &forms)?;
        // a parameter in command position takes a quarq argument,
        // whose commands stand in its place; anything else has no
        // command to splice
        refuse_leftover(name, leftover_param(&body))?;
        revalidate_records_query(&body)?;

        let mut bindings: Vec<(String, MacroBinding)> = def
            .params
            .iter()
            .zip(&args)
            .map(|(p, a)| (p.clone(), MacroBinding::One(a.clone())))
            .collect();
        if let Some(rest) = &def.rest {
            bindings.push((rest.clone(), MacroBinding::Rest(args[n..].to_vec())));
        }
        self.expander.expand(name, &body, &bindings, def.data_aware)
    }

    /// An expansion's answers sorted: all texts, or all forms. A
    /// context that mixes structure and text is refused, naming the
    /// macro, since a half-structural answer has no defined join.
    fn split_answers(&self, name: &str, answers: Vec<Answer>) -> Result<Split> {
        let forms = answers
            .iter()
            .filter(|a| matches!(a, Answer::Form(_)))
            .count();
        if forms == 0 {
            return Ok(Split::Texts(
                answers
                    .into_iter()
                    .map(|a| match a {
                        Answer::Text(t) => t,
                        Answer::Form(_) => unreachable!("counted"),
                    })
                    .collect(),
            ));
        }
        if forms != answers.len() {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' answered {} form(s) and {} text(s); an \
                 expansion is structure or text, not both",
                forms,
                answers.len() - forms
            )));
        }
        Ok(Split::Forms(
            answers
                .into_iter()
                .map(|a| match a {
                    Answer::Form(f) => f,
                    Answer::Text(_) => unreachable!("counted"),
                })
                .collect(),
        ))
    }

    /// The forms a macro answered, grafted where a query stands — a
    /// branch head or a walk: path elements continue one branch in
    /// answer order, a predicate refines the element before it, a
    /// projection ends the branch, a branch or a query stands whole,
    /// a quarq whose first command navigates is that navigation and
    /// the commands after it (design paper: Grafting). Several
    /// branch-shaped answers refuse, as their texts would; the
    /// sanctioned union is a group expansion.
    fn graft_query(&self, name: &str, forms: Vec<Form>) -> Result<Query> {
        let mut out = Query {
            correlations: Vec::new(),
            branches: Vec::new(),
            pipeline: Vec::new(),
            join_at: 0,
            outer: false,
            every: false,
            head: false,
        };
        let mut steps: Vec<PathElem> = Vec::new();
        let mut projection: Option<Projection> = None;
        let mut whole = 0usize;
        let flush =
            |steps: &mut Vec<PathElem>, projection: &mut Option<Projection>, out: &mut Query| {
                if !steps.is_empty() || projection.is_some() {
                    out.branches.push(Branch {
                        steps: std::mem::take(steps),
                        projection: projection.take(),
                        anchor: Anchor::Current,
                        fields: Vec::new(),
                    });
                }
            };
        let text = |fs: &[Form]| fs.iter().map(Form::text).collect::<Vec<_>>().join(" ");
        let texts = text(&forms);
        let pipeline_refusal = || {
            QuarbError::expansion(format!(
                "macro '&{name}' expanded to a pipeline fragment ('{texts}'); \
                 at path position it must expand to navigation steps"
            ))
        };
        for f in forms {
            match f {
                Form::Elem(e) => {
                    if projection.is_some() {
                        return Err(QuarbError::expansion(format!(
                            "macro '&{name}' answered a step after a projection \
                             ('{texts}'); a projection ends the branch"
                        )));
                    }
                    steps.push(e);
                }
                Form::Predicate(p) => {
                    attach_predicate(name, p, &mut steps)?;
                }
                Form::PredExpr(e) => {
                    attach_predicate(name, Predicate::Expr(e), &mut steps)?;
                }
                Form::Projection(p) => {
                    if projection.is_some() {
                        return Err(QuarbError::expansion(format!(
                            "macro '&{name}' answered two projections ('{texts}'); \
                             a branch ends in one"
                        )));
                    }
                    projection = Some(p);
                }
                Form::Branch(b) => {
                    flush(&mut steps, &mut projection, &mut out);
                    whole += 1;
                    out.branches.push(b);
                }
                Form::Query(q) => {
                    flush(&mut steps, &mut projection, &mut out);
                    whole += 1;
                    if !q.correlations.is_empty() {
                        out.join_at = out.pipeline.len() + q.join_at;
                    }
                    // (a query that opens with an expression head,
                    // grafted first, is the head of what it makes)
                    if q.head && out.branches.is_empty() && out.pipeline.is_empty() {
                        out.head = true;
                    }
                    out.correlations.extend(q.correlations);
                    out.branches.extend(q.branches);
                    out.pipeline.extend(q.pipeline);
                }
                Form::Pipeline(cmds) => {
                    let mut cmds = cmds.into_iter();
                    match cmds.next() {
                        Some(Command::Nav(b)) => {
                            flush(&mut steps, &mut projection, &mut out);
                            whole += 1;
                            out.branches.push(b);
                            out.pipeline.extend(cmds);
                        }
                        Some(Command::Expr(Operand::Rel {
                            steps: rs,
                            projection: rp,
                            anchor,
                        })) => {
                            flush(&mut steps, &mut projection, &mut out);
                            whole += 1;
                            out.branches.push(Branch {
                                steps: rs,
                                projection: rp,
                                anchor,
                                fields: Vec::new(),
                            });
                            out.pipeline.extend(cmds);
                        }
                        _ => return Err(pipeline_refusal()),
                    }
                }
                Form::Command(Command::Nav(b)) => {
                    flush(&mut steps, &mut projection, &mut out);
                    whole += 1;
                    out.branches.push(b);
                }
                Form::Command(_) => return Err(pipeline_refusal()),
                Form::Operand(Operand::Rel {
                    steps: rs,
                    projection: rp,
                    anchor,
                })
                | Form::Arg(Arg::Expr(Operand::Rel {
                    steps: rs,
                    projection: rp,
                    anchor,
                })) => {
                    flush(&mut steps, &mut projection, &mut out);
                    whole += 1;
                    out.branches.push(Branch {
                        steps: rs,
                        projection: rp,
                        anchor,
                        fields: Vec::new(),
                    });
                }
                other => {
                    return Err(QuarbError::expansion(format!(
                        "macro '&{name}' answered {} at a path position \
                         ('{}'); navigation stands here — invoke it in \
                         operand position, or answer a path",
                        other.kind(),
                        other.text()
                    )));
                }
            }
        }
        flush(&mut steps, &mut projection, &mut out);
        if whole >= 2 {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to {whole} branch-shaped values; \
                 they do not join silently — answer one group, \
                 '@| q((${{$_}}))', or a single branch"
            )));
        }
        if out.branches.is_empty() {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to nothing"
            )));
        }
        self.first_steps
            .borrow_mut()
            .push(crate::syntax::unparse::unparse(&out));
        Ok(out)
    }

    /// The forms a macro answered, grafted after a pipe: commands
    /// in answer order, whose first pipe must match the invoking
    /// pipe; a condition is the thread filter after either pipe, an
    /// ordinal predicate the selection after `@|`; a projection or an operand
    /// is the command it is written as after a pipe (design paper:
    /// Grafting).
    fn graft_commands(&self, name: &str, forms: Vec<Form>, pipe: &str) -> Result<Vec<Command>> {
        let texts = forms.iter().map(Form::text).collect::<Vec<_>>().join(" ");
        let mut out: Vec<Command> = Vec::new();
        // a quarq holding brackets alone (`q([cond])`) is its
        // predicates, as at a step: the pipe it is invoked after
        // reads them, not the pipe a template has none of
        let forms = forms.into_iter().flat_map(|f| {
            if predicate_form(&f) {
                as_predicates(f)
            } else {
                vec![f]
            }
        });
        for f in forms {
            match f {
                Form::Command(c) => out.push(c),
                Form::Pipeline(cmds) => out.extend(cmds),
                Form::Query(q) if q.correlations.is_empty() => {
                    match q.branches.len() {
                        0 => {}
                        1 => out.push(Command::Nav(q.branches.into_iter().next().expect("one"))),
                        _ => {
                            return Err(QuarbError::expansion(format!(
                                "macro '&{name}' answered a union after a pipe \
                                 ('{texts}'); a step walks one path per thread"
                            )));
                        }
                    }
                    out.extend(q.pipeline);
                }
                Form::Branch(b) => out.push(Command::Nav(b)),
                Form::Projection(p) => out.push(Command::Nav(Branch {
                    steps: Vec::new(),
                    projection: Some(p),
                    anchor: Anchor::Current,
                    fields: Vec::new(),
                })),
                // a relative path after a pipe is the step it is written as
                Form::Operand(Operand::Rel {
                    steps,
                    projection,
                    anchor,
                })
                | Form::Arg(Arg::Expr(Operand::Rel {
                    steps,
                    projection,
                    anchor,
                })) => out.push(Command::Nav(Branch {
                    steps,
                    projection,
                    anchor,
                    fields: Vec::new(),
                })),
                Form::Operand(op) | Form::Arg(Arg::Expr(op)) => out.push(Command::Expr(op)),
                Form::Arg(Arg::Lit(v)) => out.push(Command::Expr(Operand::Lit(v))),
                // a condition is the thread filter after either pipe,
                // as the bracket written there is (ruling 2026-11-22);
                // a bracket a parameter filled with an ordinal is that
                // ordinal
                Form::Predicate(p) => {
                    let mut p = p;
                    settle_bound_bracket(&mut p, false);
                    out.push(match p {
                        Predicate::Expr(e) if pipe == "|" => Command::Filter(e),
                        p => Command::Select(p),
                    });
                }
                Form::PredExpr(e) => {
                    out.push(if pipe == "|" {
                        Command::Filter(e)
                    } else {
                        Command::Select(Predicate::Expr(e))
                    });
                }
                other => {
                    return Err(QuarbError::expansion(format!(
                        "macro '&{name}' answered {} after a pipe ('{}'); a \
                         walk continues at path position — or open the \
                         template with the pipe: 'q(| …)'",
                        other.kind(),
                        other.text()
                    )));
                }
            }
        }
        let Some(first) = out.first() else {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to nothing"
            )));
        };
        let first = command_pipe(first);
        if first != pipe {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' expanded to a '{first}' pipeline \
                 ('{texts}') but was invoked with '{pipe}'"
            )));
        }
        self.first_steps.borrow_mut().push(
            out.iter()
                .map(crate::syntax::unparse::command)
                .collect::<Vec<_>>()
                .join(" "),
        );
        Ok(out)
    }

    /// The one form a macro answered, grafted where an operand
    /// stands: an operand as it is, a predicate as a condition, a
    /// path as a relative path, a quarq as its body piped from the
    /// seed (design paper: Grafting).
    fn graft_operand(&self, name: &str, forms: Vec<Form>) -> Result<Operand> {
        if forms.len() != 1 {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' answered {} values in operand position; \
                 an operand is one value",
                forms.len()
            )));
        }
        let form = forms.into_iter().next().expect("one");
        let branch_query = |b: Branch| Query {
            correlations: Vec::new(),
            branches: vec![b],
            pipeline: Vec::new(),
            join_at: 0,
            outer: false,
            every: false,
            head: false,
        };
        let op = match form {
            Form::Operand(op) | Form::Arg(Arg::Expr(op)) => op,
            Form::Arg(Arg::Lit(v)) => Operand::Lit(v),
            Form::Predicate(Predicate::Expr(e)) | Form::PredExpr(e) => Operand::Group(Box::new(e)),
            Form::Predicate(_) => {
                return Err(QuarbError::expansion(format!(
                    "macro '&{name}' answered an ordinal predicate in \
                     operand position; a condition operand needs an expression"
                )));
            }
            Form::Branch(b) => self.operand_from_query(name, branch_query(b))?,
            Form::Query(q) => self.operand_from_query(name, q)?,
            Form::Elem(e) => self.operand_from_query(
                name,
                branch_query(Branch {
                    steps: vec![e],
                    projection: None,
                    anchor: Anchor::Current,
                    fields: Vec::new(),
                }),
            )?,
            Form::Projection(p) => Operand::Rel {
                steps: Vec::new(),
                projection: Some(p),
                anchor: Anchor::Current,
            },
            Form::Pipeline(mut cmds) => match cmds.as_slice() {
                [Command::Expr(_)] => match cmds.pop() {
                    Some(Command::Expr(op)) => op,
                    _ => unreachable!("matched"),
                },
                [Command::Nav(_)] => match cmds.pop() {
                    Some(Command::Nav(b)) => self.operand_from_query(name, branch_query(b))?,
                    _ => unreachable!("matched"),
                },
                _ => Operand::Piped {
                    expr: Box::new(Operand::Seed),
                    commands: cmds,
                },
            },
            Form::Command(Command::Expr(op)) => op,
            Form::Command(Command::Nav(b)) => self.operand_from_query(name, branch_query(b))?,
            Form::Command(c) => Operand::Piped {
                expr: Box::new(Operand::Seed),
                commands: vec![c],
            },
            other => {
                return Err(QuarbError::expansion(format!(
                    "macro '&{name}' answered {} in operand position ('{}')",
                    other.kind(),
                    other.text()
                )));
            }
        };
        self.first_steps
            .borrow_mut()
            .push(crate::syntax::unparse::operand_text(&op));
        Ok(op)
    }

    /// Parse `&name`, `&name(arg, …)`, or the data-aware `&name!(…)`
    /// and return the name, the argument forms, whether the `!` was
    /// spelled, and a glued quantifier. `+`/`*` are name characters,
    /// so `&clean+` lexes as one name token — when the full name is
    /// not in the ledger but the stripped one is, the tail is the
    /// splice's quantifier (path positions consume it; the others
    /// refuse it).
    fn invocation(&mut self) -> Result<(String, Vec<Operand>, bool, Option<Quant>)> {
        self.expect(Token::Amp, "'&'")?;
        let mut name = match self.bump() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => text.clone(),
            _ => {
                return Err(QuarbError::parse("expected a fragment name after '&'"));
            }
        };
        let mut quant = None;
        if self.defs.get(&name).is_none()
            && let Some(stripped) = name.strip_suffix(['+', '*'])
            && self.defs.get(stripped).is_some()
        {
            quant = Some(if name.ends_with('+') {
                Quant {
                    min: 1,
                    max: None,
                    budget: None,
                    function: None,
                }
            } else {
                Quant {
                    min: 0,
                    max: None,
                    budget: None,
                    function: None,
                }
            });
            name = stripped.to_string();
        }
        let bang = matches!(self.peek(), Some(Token::Bang));
        if bang {
            self.pos += 1;
        }
        let mut args = Vec::new();
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            if !matches!(self.peek(), Some(Token::RParen)) {
                loop {
                    // Same relaxation as command operands: a
                    // conditional argument stands bare.
                    args.push(self.cond_expr()?);
                    if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            }
            self.expect(Token::RParen, "')' to close fragment arguments")?;
        }
        Ok((name, args, bang, quant))
    }

    /// Enforce the `!` signage both ways: a data-aware macro must be
    /// invoked as `&name!`, and nothing else may carry the bang.
    fn check_bang(&mut self, name: &str, def: &Def, bang: bool) -> Result<()> {
        // The splice site judges the body's `$$0`: a join condition
        // admits it; elsewhere the invocation is the parse error.
        // Inside another body, the verdict is deferred once more.
        if def.uses_driver && self.correlation_depth == 0 {
            if self.in_def_body {
                self.body_uses_driver = true;
            } else {
                return Err(QuarbError::parse(format!(
                    "in expansion of '&{name}': {DRIVER_PLACEMENT}"
                )));
            }
        }
        // The body's unit operands, likewise: judged here when a
        // dataset is at hand, deferred once more inside another body.
        if !def.unit_operands.is_empty() {
            match self.expander.unit_names() {
                Some(names) => {
                    for (command, operand) in &def.unit_operands {
                        if let Some(why) = unit_operand_refusal(command, operand, &names) {
                            return Err(QuarbError::parse(format!(
                                "in expansion of '&{name}': {why}"
                            )));
                        }
                    }
                }
                None if self.in_def_body => {
                    self.body_unit_operands
                        .extend(def.unit_operands.iter().cloned());
                }
                None => {}
            }
        }
        if def.data_aware && !bang {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' is data-aware (its expansion reads the \
                 dataset); invoke it as '&{name}!(...)'"
            )));
        }
        if !def.data_aware && bang {
            return Err(QuarbError::parse(format!(
                "'!' marks data-aware macros; '&{name}' is pure — invoke \
                 it without the '!'"
            )));
        }
        Ok(())
    }

    /// The operand of `convert(U)`, `unit(U)` and `magnitude(U)` must
    /// name a unit the query knows (spec: The conversion): the
    /// built-in table, a model's declarations, an adapter's minted
    /// units. With a dataset at hand the operand is judged here; a
    /// fragment body parsed without one (a definitions file) records
    /// it for the splice site.
    fn check_unit_call(&mut self, call: &FnCall) -> Result<()> {
        if !matches!(call.name.as_str(), "convert" | "unit" | "magnitude") {
            return Ok(());
        }
        let Some(Arg::Lit(Value::Str(operand))) = call.args.first() else {
            return Ok(());
        };
        if operand.is_empty() {
            return Ok(());
        }
        match self.expander.unit_names() {
            Some(names) => match unit_operand_refusal(&call.name, operand, &names) {
                Some(why) => Err(QuarbError::parse(why)),
                None => Ok(()),
            },
            None if self.in_def_body => {
                self.body_unit_operands
                    .push((call.name.clone(), operand.clone()));
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Bind invocation arguments to a fragment's parameters.
    fn bind(
        &self,
        name: &str,
        params: &[String],
        args: Vec<Operand>,
    ) -> Result<HashMap<String, Operand>> {
        if args.len() != params.len() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' takes {} argument(s), got {}",
                params.len(),
                args.len()
            )));
        }
        Ok(params.iter().cloned().zip(args).collect())
    }

    /// Expand a query-fragment invocation into its (substituted)
    /// query, returning the fragment's name and glued quantifier
    /// for splice-site handling.
    fn invoke_query_fragment(&mut self) -> Result<(String, Query, Option<Quant>)> {
        let (name, args, bang, quant) = self.invocation()?;
        let Some(def) = self.defs.get(&name).cloned() else {
            return Err(QuarbError::parse(format!("unknown fragment '&{name}'")));
        };
        self.check_bang(&name, &def, bang)?;
        let q = match def.body {
            DefBody::Query(mut q) => {
                let map = self.bind(&name, &def.params, args)?;
                subst_query(
                    &mut q,
                    &Subst {
                        outer: &map,
                        hole: &map,
                    },
                );
                resolve_range_forms_query(&mut q, &name, &map)?;
                refuse_leftover(&name, leftover_param(&q))?;
                revalidate_records_query(&q)?;
                // the body's private binders: fresh at this splice
                if def.private {
                    self.freshen_private(&mut |f| rename_in_query(&mut q, f));
                }
                q
            }
            DefBody::Pipeline(_) => {
                return Err(QuarbError::parse(format!(
                    "'&{name}' is a pipeline fragment; invoke it after a pipe"
                )));
            }
            DefBody::Predicates(_) => {
                return Err(QuarbError::parse(format!(
                    "'&{name}' is a predicate fragment; it refines the \
                     step before it ('/div&{name}') or reads as a \
                     condition ('[&{name}]')"
                )));
            }
            // A macro expands to text, reparsed here as a query with
            // the splice site's scopes (a joined position admits its
            // `$$0`).
            DefBody::Macro(_) => {
                let invited = invites_of(self.expander, &args);
                let answers = self.expand_macro_answers(&name, &def, args)?;
                let q = match self.split_answers(&name, answers)? {
                    Split::Texts(texts) => {
                        let text = self.join_path_text(&name, texts)?;
                        self.parse_expansion_query(&name, &text)?
                    }
                    Split::Forms(forms) => {
                        let mut q = self.graft_query(&name, forms)?;
                        self.rename_binders(&invited, &mut |f| rename_in_query(&mut q, f));
                        q
                    }
                };
                self.record_captures(&name, &invited, self.expander.usage_of_query(&q));
                q
            }
        };
        Ok((name, q, quant))
    }

    /// Expand a pipeline-fragment invocation onto `pipeline`. The
    /// invoking pipe must match the fragment's first pipe.
    fn invoke_pipeline_fragment(
        &mut self,
        pipe: &'static str,
        pipeline: &mut Vec<Command>,
    ) -> Result<()> {
        // `| &$.p` — the quarq a register holds, spliced at the
        // recall (spec: Quarqs); the plain pipe only, as the body
        // runs per thread
        if matches!(self.toks.get(self.pos + 1), Some(Token::Dollar)) {
            if pipe != "|" {
                return Err(QuarbError::parse(
                    "a held quarq runs per thread: splice it with '| &$.p'",
                ));
            }
            self.pos += 1;
            let r = self.splice_register()?;
            pipeline.push(match self.splice_suffix()? {
                Some(shot) => Command::SpliceAs { reg: r, shot },
                None => Command::Splice(r),
            });
            return Ok(());
        }
        let (name, args, bang, quant) = self.invocation()?;
        let Some(def) = self.defs.get(&name).cloned() else {
            return Err(QuarbError::parse(format!("unknown fragment '&{name}'")));
        };
        if quant.is_some() {
            return Err(QuarbError::parse(format!(
                "a quantifier has no place after the pipe; quantify '&{name}' \
                 at path position"
            )));
        }
        self.check_bang(&name, &def, bang)?;
        match def.body {
            DefBody::Pipeline(commands) => {
                let first = command_pipe(commands.first().expect("non-empty checked at def time"));
                if first != pipe {
                    return Err(QuarbError::parse(format!(
                        "fragment '&{name}' begins with '{first}' but was invoked with '{pipe}'"
                    )));
                }
                let map = self.bind(&name, &def.params, args)?;
                let subst = Subst {
                    outer: &map,
                    hole: &map,
                };
                let mut commands = commands;
                subst_commands(&mut commands, &subst);
                resolve_range_forms_commands(&mut commands, &name, &map)?;
                refuse_leftover(&name, leftover_in_commands(&commands))?;
                revalidate_records_commands(&commands)?;
                // the body's private binders: fresh at this splice
                if def.private {
                    self.freshen_private(&mut |f| rename_in_commands(&mut commands, f));
                }
                pipeline.extend(commands);
                Ok(())
            }
            DefBody::Query(_) => Err(QuarbError::parse(format!(
                "'&{name}' is a query fragment; invoke it at path position"
            ))),
            // A predicate fragment after a pipe is its brackets written
            // there (ruling 2026-11-22: "@| &pred should work exactly
            // like pred's actual expansion in that position"): after
            // `@|` the thread filter or the selection of threads,
            // after `|` the filter's accepted spelling.
            DefBody::Predicates(preds) => {
                let map = self.bind(&name, &def.params, args)?;
                let mut commands = piped_brackets(&name, preds, &map, pipe)?;
                resolve_range_forms_commands(&mut commands, &name, &map)?;
                refuse_leftover(&name, leftover_in_commands(&commands))?;
                revalidate_records_commands(&commands)?;
                pipeline.extend(commands);
                Ok(())
            }
            // A macro answers forms, grafted as commands, or text,
            // reparsed; either way a command sequence whose first
            // pipe matches the invocation.
            DefBody::Macro(_) => {
                let invited = invites_of(self.expander, &args);
                let answers = self.expand_macro_answers(&name, &def, args)?;
                let commands = match self.split_answers(&name, answers)? {
                    Split::Forms(forms) => {
                        let mut commands = self.graft_commands(&name, forms, pipe)?;
                        self.rename_binders(&invited, &mut |f| {
                            rename_in_commands(&mut commands, f)
                        });
                        commands
                    }
                    Split::Texts(texts) => {
                        let text = self.join_text(&name, texts)?;
                        self.reparse_commands(&name, &text, pipe)?
                    }
                };
                self.record_captures(&name, &invited, self.expander.usage_of_commands(&commands));
                pipeline.extend(commands);
                Ok(())
            }
        }
    }

    /// A macro's text answer after a pipe, reparsed: a command
    /// sequence whose first pipe matches the invocation.
    fn reparse_commands(&self, name: &str, text: &str, pipe: &str) -> Result<Vec<Command>> {
        let wrap = |e: QuarbError| {
            QuarbError::expansion(format!("in expansion of '&{name}' ('{text}')")).wrapping(e)
        };
        let tokens = lexer::lex(text).map_err(wrap)?;
        let first = match tokens.first() {
            Some(Token::Pipe) => "|",
            Some(Token::At) => "@|",
            _ => {
                return Err(QuarbError::parse(format!(
                    "macro '&{name}' expanded to a query fragment \
                     ('{text}'); invoke it at path position — or \
                     have the body emit a leading '| ' to splice \
                     as pipeline commands"
                )));
            }
        };
        if first != pipe {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' expanded to a '{first}' pipeline \
                 ('{text}') but was invoked with '{pipe}'"
            )));
        }
        let mut p = self.child(&tokens, self.defs.before(name))?;
        let mut commands = Vec::new();
        p.pipeline_items(&mut commands, PipeMode::Nav)
            .map_err(wrap)?;
        if p.pos != tokens.len() {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' expanded to text with trailing \
                 content ('{text}')"
            )));
        }
        Ok(commands)
    }

    fn branch(&mut self) -> Result<Branch> {
        // Optional explicit anchor (the default is the current
        // node, which at the top level is the root). A lone `^` is
        // a complete branch: the root itself as the context
        // (`^ | count`, non-navigating macro bodies). The mark
        // anchors — `(name)`, `(N)`, `(.)`, `(@)`, `(@name)` —
        // read as anchors only in the exact shapes peek_anchor
        // accepts; groups keep `(` for everything else.
        // `*//name` — the universal search: a branch head only,
        // root-anchored, its first step over the whole arbor.
        if matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "*")
            && matches!(self.toks.get(self.pos + 1), Some(Token::SlashSlash))
        {
            self.pos += 1;
            let mut elem = self.path_elem()?;
            universalize(&mut elem)?;
            return self.branch_tail(Anchor::Root, vec![elem], None);
        }
        // `^\name` — the metadata step: a branch head only, from the
        // root to what stands beyond it.
        if matches!(self.peek(), Some(Token::RootOut)) {
            let elem = self.metadata_head()?;
            return self.branch_tail(Anchor::Root, vec![elem], None);
        }
        let anchor = if matches!(self.peek(), Some(Token::Caret)) {
            self.pos += 1;
            Anchor::Root
        } else {
            self.mark_anchor()?.unwrap_or(Anchor::Current)
        };
        self.branch_tail(anchor, Vec::new(), None)
    }

    /// The metadata step at a path's head, the parser standing on its
    /// token: `^\name`, `^\*<span>`, `^\footnote[1]`. `^\\name` is
    /// refused and kept (the user's ruling of 2026-11-27): it will be
    /// every node beyond the root at any depth, and was the root's
    /// ancestors, which are none.
    fn metadata_head(&mut self) -> Result<PathElem> {
        if matches!(
            self.toks.get(self.pos + 1),
            Some(Token::Backslash | Token::BackslashBackslash)
        ) {
            return Err(QuarbError::parse(
                "'^\\\\' is kept for every node beyond the root at any depth, and is not \
                 built: two steps reach that depth, '^\\*//name'",
            ));
        }
        self.path_elem()
    }

    /// A branch's step loop and projection, continuing from
    /// already-spliced elements (empty for a plain branch). A
    /// projection carried in by a splice ends the walk immediately.
    fn branch_tail(
        &mut self,
        anchor: Anchor,
        mut steps: Vec<PathElem>,
        mut projection: Option<Projection>,
    ) -> Result<Branch> {
        while projection.is_none()
            && let Some(tok) = self.peek()
        {
            if matches!(
                tok,
                Token::Pipe
                    | Token::PipePipe
                    | Token::At
                    | Token::RParen
                    | Token::Correlate
                    | Token::Semi
                    // `X:.r` — a register accessor glued to the
                    // path closes the walk: the node read.
                    | Token::Capsa(_)
                    // `/x:%(…)` — the projection operator closes it
                    | Token::ProjectColon
            ) {
                break;
            }
            // A fragment invocation splices into the walk.
            if matches!(tok, Token::Amp) {
                projection = self.splice_path_fragment(&mut steps, SplicePos::MidPath)?;
                continue;
            }
            // The union word (`.or.` and the family's spellings)
            // ends the branch as `||` does — a step named so is
            // written with its axis or quoted.
            if self.peek_word(OR_WORDS) {
                break;
            }
            // `$|` at pipeline level is the map pipe — a command, not a
            // path step; end the branch so `pipeline_items` sees it.
            // `finish_step` deliberately leaves this `$` unconsumed.
            if matches!(tok, Token::Dollar)
                && self.pattern_depth == 0
                && matches!(self.toks.get(self.pos + 1), Some(Token::Pipe))
            {
                break;
            }
            // `^/row$col`, `/row[…] $then` inside a definition body —
            // a parameter standing after the walk: the argument's
            // form continues it (a projection, steps), or a quarq
            // ends the branch and follows it with its commands
            // (design paper: Arguments, the quasiquote).
            if matches!(tok, Token::Dollar)
                && self.pattern_depth == 0
                && self.template_holes.is_some()
                && let Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) = self.toks.get(self.pos + 1)
                && self.def_params.iter().any(|p| p == text)
            {
                steps.push(PathElem::Param(text.clone()));
                self.pos += 2;
                continue;
            }
            if is_projection_start(tok) {
                // `::name-->` is a resolution step (navigation
                // continues); any other `::` ends the branch.
                if self.is_resolution_ahead() {
                    steps.push(self.path_elem()?);
                    continue;
                }
                break;
            }
            // `:name` — the core rung ends the branch too (draft
            // 157: the ladder counts from the core).
            if matches!(tok, Token::Field) {
                break;
            }
            steps.push(self.path_elem()?);
        }

        if projection.is_none() {
            projection = self.projection()?;
        }

        if steps.is_empty() && projection.is_none() && anchor == Anchor::Current {
            return Err(QuarbError::parse(
                "a query branch needs at least one step or a projection",
            ));
        }
        Ok(Branch {
            steps,
            projection,
            anchor,
            fields: Vec::new(),
        })
    }

    /// Expand a fragment invocation at a path position and splice it
    /// into the walk: elements extend `steps` (a predicate fragment
    /// instead refines the element just walked), and a projection
    /// carried by the body ends the branch. Trailing refinement — a
    /// quantifier, predicates, a reach selector — group-wraps the
    /// spliced elements.
    fn splice_path_fragment(
        &mut self,
        steps: &mut Vec<PathElem>,
        at: SplicePos,
    ) -> Result<Option<Projection>> {
        let (name, args, bang, quant) = self.invocation()?;
        let Some(def) = self.defs.get(&name).cloned() else {
            return Err(QuarbError::parse(format!("unknown fragment '&{name}'")));
        };
        self.check_bang(&name, &def, bang)?;
        let q = match def.body {
            DefBody::Predicates(preds) => {
                if quant.is_some() {
                    return Err(QuarbError::parse(format!(
                        "the predicate fragment '&{name}' refines what \
                         precedes it; a quantifier cannot ride it"
                    )));
                }
                if let Some(why) = &def.short_at_step {
                    return Err(QuarbError::parse(format!("'&{name}': {why}")));
                }
                let map = self.bind(&name, &def.params, args)?;
                self.attach_predicate_fragment(&name, preds, &map, steps)?;
                // Bracket predicates written after the guard belong
                // to the same element — `&vis[p]` is one predicate
                // run, like `[vis][p]` spelled by hand.
                while matches!(self.peek(), Some(Token::LBracket)) {
                    let p = self.predicate()?;
                    self.attach_predicate_fragment(&name, vec![p], &HashMap::new(), steps)?;
                }
                return Ok(None);
            }
            DefBody::Pipeline(_) => {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' carries a pipeline; a pipe leaves \
                     navigation — invoke it at branch head or as a \
                     pipeline command, not inside a walk"
                )));
            }
            DefBody::Query(mut q) => {
                let map = self.bind(&name, &def.params, args)?;
                subst_query(
                    &mut q,
                    &Subst {
                        outer: &map,
                        hole: &map,
                    },
                );
                resolve_range_forms_query(&mut q, &name, &map)?;
                refuse_leftover(&name, leftover_param(&q))?;
                revalidate_records_query(&q)?;
                // the body's private binders: fresh at this splice
                if def.private {
                    self.freshen_private(&mut |f| rename_in_query(&mut q, f));
                }
                q
            }
            DefBody::Macro(_) => {
                let invited = invites_of(self.expander, &args);
                let answers = self.expand_macro_answers(&name, &def, args)?;
                let q = match self.split_answers(&name, answers)? {
                    Split::Texts(texts) => {
                        let text = self.join_path_text(&name, texts)?;
                        self.parse_expansion_query(&name, &text)?
                    }
                    // predicates answered mid-walk refine the element
                    // just walked, as a predicate fragment does (design
                    // paper: Grafting)
                    Split::Forms(forms) if forms.iter().all(predicate_form) => {
                        let forms: Vec<Form> = forms.into_iter().flat_map(as_predicates).collect();
                        if quant.is_some() {
                            return Err(QuarbError::parse(format!(
                                "the predicate '&{name}' answered refines what \
                                 precedes it; a quantifier cannot ride it"
                            )));
                        }
                        let mut preds: Vec<Predicate> = forms
                            .into_iter()
                            .map(|f| match f {
                                Form::Predicate(p) => p,
                                Form::PredExpr(e) => Predicate::Expr(e),
                                _ => unreachable!("filtered"),
                            })
                            .collect();
                        self.rename_binders(&invited, &mut |f| {
                            for p in preds.iter_mut() {
                                if let Predicate::Expr(e) = p {
                                    rename_in_pred(e, f);
                                }
                            }
                        });
                        self.first_steps.borrow_mut().push(
                            preds
                                .iter()
                                .map(crate::syntax::unparse::predicate)
                                .collect::<String>(),
                        );
                        self.attach_predicate_fragment(&name, preds, &HashMap::new(), steps)?;
                        while matches!(self.peek(), Some(Token::LBracket)) {
                            let p = self.predicate()?;
                            self.attach_predicate_fragment(&name, vec![p], &HashMap::new(), steps)?;
                        }
                        return Ok(None);
                    }
                    Split::Forms(forms) => {
                        let mut q = self.graft_query(&name, forms)?;
                        self.rename_binders(&invited, &mut |f| rename_in_query(&mut q, f));
                        q
                    }
                };
                self.record_captures(&name, &invited, self.expander.usage_of_query(&q));
                q
            }
        };
        // The category rule at path positions: the body must be pure
        // navigation, continuing the walk from where it stands.
        if !q.correlations.is_empty() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' carries a correlation; a chain \
                 splices at driver position only"
            )));
        }
        if !q.pipeline.is_empty() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' carries a pipeline; a pipe leaves \
                 navigation — invoke it at branch head or as a pipeline \
                 command, not inside a walk"
            )));
        }
        if q.branches.iter().any(|b| b.anchor != Anchor::Current) {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' re-anchors; mid-path splicing \
                 continues the walk — invoke it at branch head"
            )));
        }
        let (elems, projection) = self.finish_splice(&name, q.branches, quant, at)?;
        steps.extend(elems);
        Ok(projection)
    }

    /// Turn a spliced body's branches into walk elements and apply
    /// any trailing refinement. A union body splices as a
    /// path-pattern group, one alternative per branch — under a
    /// quantifier, alternation takes the group's simple-path
    /// semantics.
    fn finish_splice(
        &mut self,
        name: &str,
        branches: Vec<Branch>,
        glued_quant: Option<Quant>,
        at: SplicePos,
    ) -> Result<(Vec<PathElem>, Option<Projection>)> {
        let (mut elems, projection) = if branches.len() == 1 {
            let b = branches.into_iter().next().expect("non-empty");
            (b.steps, b.projection)
        } else {
            if branches.iter().any(|b| b.projection.is_some()) {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' is a projected union; it splices \
                     whole at branch head, not inside a walk"
                )));
            }
            let alts: Vec<Vec<PathElem>> = branches.into_iter().map(|b| b.steps).collect();
            (
                vec![PathElem::Group(Group {
                    alts,
                    quant: Quant {
                        min: 1,
                        max: Some(1),
                        budget: None,
                        function: None,
                    },
                    more: Vec::new(),
                    predicates: Vec::new(),
                    traits: Vec::new(),
                    reach: Reach::All,
                    selectors: Vec::new(),
                })],
                None,
            )
        };

        // Trailing refinement: `&clean+` ≡ `(…)+`, `&m[p]` ≡ `(…)[p]`
        // (conditional predicates only, like any group). A glued
        // quantifier rode in on the name token; a brace one is its
        // own token, parsed here.
        let quant = match glued_quant {
            Some(q) => Some(q),
            None => self.group_quant()?,
        };
        if quant.is_some() || matches!(self.peek(), Some(Token::LBracket)) {
            if projection.is_some() {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' ends in a projection; refinement \
                     cannot follow it — refine through the pipe instead"
                )));
            }
            let predicates = self.group_predicates()?;
            let reach = self.reach();
            elems = group_wrap(
                elems,
                quant.unwrap_or(Quant {
                    min: 1,
                    max: Some(1),
                    budget: None,
                    function: None,
                }),
                predicates,
                reach,
            );
        }

        if projection.is_some() {
            let continues = matches!(
                self.peek(),
                Some(
                    Token::Slash
                        | Token::SlashSlash
                        | Token::Backslash
                        | Token::BackslashBackslash
                        | Token::ArrowOut
                        | Token::ArrowIn { .. }
                        | Token::DashDash
                        | Token::Tilde
                        | Token::TildeTilde
                        | Token::LParen
                        | Token::Amp
                        | Token::ColonColon
                        | Token::ColonColonColon
                )
            );
            if at == SplicePos::GroupAlt {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' ends in a projection; a group \
                     alternative walks on — invoke it where the branch ends"
                )));
            }
            if continues {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' ends in a projection; navigation \
                     cannot continue past it — invoke it where the branch \
                     ends"
                )));
            }
        }
        // `<trait>` after an invocation was never legal and stays so
        // — a splice has no single step to carry traits. (`&frag<sib`,
        // the previous-sibling axis, continues the walk as usual: the
        // trait shape is `<name>` with nothing walkable after.)
        if matches!(self.peek(), Some(Token::Lt { .. }))
            && matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. }))
            && matches!(self.toks.get(self.pos + 2), Some(Token::Gt { .. }))
            && !matches!(
                self.toks.get(self.pos + 3),
                Some(Token::Name { .. } | Token::Regex(_))
            )
        {
            return Err(QuarbError::parse(
                "a fragment does not take a trailing trait selector; \
                 put the trait inside a definition: \
                 'def &errs: /entry<error> ;'",
            ));
        }
        Ok((elems, projection))
    }

    /// Splice a predicate fragment: its predicates refine the
    /// element just walked (a step, or a group's match set).
    fn attach_predicate_fragment(
        &self,
        name: &str,
        mut preds: Vec<Predicate>,
        map: &HashMap<String, Operand>,
        steps: &mut [PathElem],
    ) -> Result<()> {
        let subst = Subst {
            outer: map,
            hole: map,
        };
        for pred in &mut preds {
            if let Predicate::Expr(e) = pred {
                subst_pred_expr(e, &subst);
            }
            // a slice bound the fragment's parameter stands for
            // resolves against the invocation's argument, and a
            // bracket that parameter filled reads as written
            resolve_range_form(pred, name, map)?;
            settle_bound_bracket(pred, true);
        }
        match steps.last_mut() {
            Some(PathElem::Step(s)) => {
                s.predicates.extend(preds);
                Ok(())
            }
            Some(PathElem::Group(g)) => {
                if preds.iter().any(|p| !matches!(p, Predicate::Expr(_))) {
                    return Err(QuarbError::parse(
                        "a group takes conditional predicates only (an \
                         ordinal predicate has no order across \
                         repetition tiers)",
                    ));
                }
                g.predicates.extend(preds);
                Ok(())
            }
            Some(
                PathElem::Mark(_) | PathElem::Push { .. } | PathElem::Hole(_) | PathElem::Param(_),
            ) => Err(QuarbError::parse(format!(
                "the predicate fragment '&{name}' refines a step or a \
                     group; a mark or a push takes no predicates"
            ))),
            None => Err(QuarbError::parse(format!(
                "the predicate fragment '&{name}' refines the step \
                 before it; nothing precedes it here — walk first \
                 ('/div&{name}')"
            ))),
        }
    }

    /// Re-parse a macro's expansion text at a path position: a full
    /// program (definitions allowed), against the ledger as it stood
    /// before the macro, with the splice site's predicate and
    /// pattern scopes inherited — generated text obeys the same
    /// contextual restrictions hand-written text would.
    fn parse_expansion_query(&self, name: &str, text: &str) -> Result<Query> {
        let wrap = |e: QuarbError| {
            QuarbError::expansion(format!("in expansion of '&{name}' ('{text}')")).wrapping(e)
        };
        let tokens = lexer::lex(text).map_err(wrap)?;
        if matches!(tokens.first(), Some(Token::Pipe | Token::At)) {
            return Err(QuarbError::expansion(format!(
                "macro '&{name}' expanded to a pipeline fragment \
                 ('{text}'); at path position it must expand to \
                 navigation steps"
            )));
        }
        let mut p = self.child(&tokens, self.defs.before(name))?;
        p.pattern_depth = self.pattern_depth;
        p.predicate_depth = self.predicate_depth;
        p.correlation_depth = self.correlation_depth;
        p.parse().map_err(wrap)
    }

    /// Peek-only form of [`Self::mark_anchor`], for match guards.
    fn mark_anchor_ahead(&self) -> bool {
        self.peek_anchor().is_some() || matches!(self.peek(), Some(Token::IdAnchorOpen))
    }

    /// The pointer for the retired single-paren anchor: `(name)`,
    /// `(N)` followed by a path, or `(@)` / `(@name)` — the value
    /// side's parentheses on a node. `Err` when the shape is seen.
    fn refuse_single_paren_anchor(&self) -> Result<()> {
        if matches!(self.toks.get(self.pos), Some(Token::LParen))
            && let Some((anchor, _)) = self.anchor_shape()
        {
            // `(@total)`, `(@total2)`: the totals under every brace, a
            // list operand (ruling 2026-11-21), in parentheses as any
            // value may stand. It has the shape of the retired plural
            // anchor and was refused as one, with a pointer at the
            // marks named `total`.
            if let Anchor::MarksNamed(n) = &anchor
                && !matches!(crate::syntax::ast::WalkFact::list_of_name(n), Ok(None))
            {
                return Ok(());
            }
            let spelled = match anchor {
                Anchor::MarksAll => "((@))".to_string(),
                Anchor::MarksNamed(n) => format!("((@{n}))"),
                Anchor::Id(op) => format!("((!{}))", crate::syntax::unparse::operand_text(&op)),
                Anchor::Mark(n) => format!("$$.{n}"),
                Anchor::MarkIndex(n) => format!("$$.{n}"),
                _ => "$$.".to_string(),
            };
            return Err(QuarbError::parse(format!(
                "a mark anchor is a node: write '{spelled}' (single parentheses are the value side)"
            )));
        }
        Ok(())
    }

    /// The mark-anchor lookahead: `(name)` / `(N)` / `(.)` one
    /// mark, `(@)` / `(@name)` the plural. The name and number
    /// interiors require a path continuation after the closing
    /// paren — without one they stay a parenthesized expression
    /// (`(1) * 2` is arithmetic). The dot and at interiors cannot
    /// be expressions, so they stand on their own (`| (@)` alone
    /// re-seeds a thread from its marks). Returns the anchor and
    /// its token span without consuming.
    fn peek_anchor(&self) -> Option<(Anchor, usize)> {
        if !matches!(self.toks.get(self.pos), Some(Token::MarkOpen)) {
            return None;
        }
        self.anchor_shape()
    }

    /// The anchor interior after an opener at `pos` — shared by the
    /// live `((…))` lookahead and the retired `(…)` pointer.
    fn anchor_shape(&self) -> Option<(Anchor, usize)> {
        let continues = |i: usize| {
            matches!(
                self.toks.get(i),
                Some(
                    Token::Slash
                        | Token::SlashSlash
                        | Token::Backslash
                        | Token::BackslashBackslash
                        | Token::ArrowOut
                        | Token::ArrowIn { .. }
                        | Token::DashDash
                        | Token::Tilde
                        | Token::TildeTilde
                        | Token::ColonColon
                        | Token::ColonColonColon
                )
            )
        };
        // The live opener (`$$.name`, `((name))`) can be nothing but
        // an anchor, so it stands with or without a continuation —
        // bare, it is the marked node itself (`| $$.e` re-seats the
        // thread on it). The continuation is asked for only where
        // the interior could be an expression: the retired single
        // parenthesis.
        let live = matches!(self.toks.get(self.pos), Some(Token::MarkOpen));
        let continues = |i: usize| live || continues(i);
        // A mark name is word-shaped: it may not start with a
        // digit (positions number themselves), a dot, or any
        // operator character that would collide with an
        // expression reading (`(@*)` is the parenthesized threads
        // operand, never an anchor).
        // (a private mark's name carries its private mark in front:
        // `$$.&m`, `((=m))`, ruling 2026-11-25)
        let word = |text: &str| {
            let text = text
                .strip_prefix(crate::syntax::ast::PRIVATE)
                .unwrap_or(text);
            text.chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_')
                && !text.contains('/')
        };
        match self.toks.get(self.pos + 1) {
            // `(@)` all marks; `(@name)` all marks under a name.
            Some(Token::At) => match self.toks.get(self.pos + 2) {
                Some(Token::RParen) => Some((Anchor::MarksAll, 3)),
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if word(text) && matches!(self.toks.get(self.pos + 3), Some(Token::RParen)) => {
                    Some((Anchor::MarksNamed(text.clone()), 4))
                }
                _ => None,
            },
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if matches!(self.toks.get(self.pos + 2), Some(Token::RParen)) => {
                if text == "." {
                    // `(.)` — the latest mark (the array's top).
                    Some((Anchor::MarkTop, 3))
                } else if text == ".." {
                    // `$$..` / `((..))` — the penultimate mark.
                    Some((Anchor::MarkBack(2), 3))
                } else if let Some(n) = text
                    .strip_prefix(".-")
                    .or_else(|| text.strip_prefix('-'))
                    .and_then(|d| d.parse::<usize>().ok())
                    .filter(|&n| n >= 1)
                {
                    // `$$.-N` / `((.-N))` — the mark N back from the
                    // latest.
                    Some((Anchor::MarkBack(n), 3))
                } else if text.chars().all(|c| c.is_ascii_digit()) {
                    if continues(self.pos + 3) {
                        text.parse()
                            .ok()
                            .filter(|&n| n >= 1)
                            .map(|n| (Anchor::MarkIndex(n), 3))
                    } else {
                        None
                    }
                } else if word(text) && continues(self.pos + 3) {
                    Some((Anchor::Mark(text.clone()), 3))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Consume the rounded anchor [`Self::peek_anchor`] saw, if
    /// any; leaves the position untouched otherwise. A node-id
    /// anchor that opens and does not close is refused here: its
    /// error was swallowed once, and a typo (`((!1)`) panicked the
    /// operand arm or was reported as a branch with no step.
    fn mark_anchor(&mut self) -> Result<Option<Anchor>> {
        if matches!(self.peek(), Some(Token::IdAnchorOpen)) {
            return self.id_anchor().map(Some);
        }
        let Some((anchor, len)) = self.peek_anchor() else {
            return Ok(None);
        };
        self.pos += len;
        Ok(Some(anchor))
    }

    /// `((!expr))` — the node-id anchor: the opener, an expression
    /// yielding the id, the two closing parens.
    fn id_anchor(&mut self) -> Result<Anchor> {
        self.pos += 1;
        let op = self.additive()?;
        for _ in 0..2 {
            if !matches!(self.peek(), Some(Token::RParen)) {
                // (a reader who wrote a group that opens with a
                // negated group, `((!a) && b)`, meant no anchor and
                // may never have met one: say what to write)
                return Err(QuarbError::parse(
                    "expected '))' to close the node-id anchor '((!…))'; a group that opens \
                     with a negated group takes a space after its first parenthesis, '( (!x) \
                     && … )'",
                ));
            }
            self.pos += 1;
        }
        Ok(Anchor::Id(Box::new(op)))
    }

    /// The argument list of a `%(...)` / `%%(...)` record form —
    /// the record convention, normalized to the `rec` call the
    /// sigil is canonical for.
    /// The items of a list literal after its `(`, through the `)`;
    /// with them, whether every item was a bare name (a header's
    /// shape). With `names`, a bare word standing alone is a string
    /// (the header of a table literal: `@(name; age)`); elsewhere a
    /// bare word in a body names a command and is refused as such.
    fn list_items(&mut self, names: bool, head: bool) -> Result<(Vec<Operand>, bool)> {
        let mut items = Vec::new();
        let mut bare = true;
        loop {
            if matches!(self.peek(), Some(Token::RParen)) {
                self.pos += 1;
                break;
            }
            // A constructor takes no option yet (spec: Literals and
            // constructors): a dash-led last field is refused by
            // name; a step as an item is `@((--x))` or `@(--x;)`.
            if let Some(opt) = self.option_item() {
                return Err(QuarbError::parse(format!(
                    "'@(…)' takes no option ('{opt}' given); its items are values — a step as \
                     an item is written '@((--x))' or '@(--x;)'"
                )));
            }
            let word = match (self.peek(), self.toks.get(self.pos + 1)) {
                // `@(..5)`: a range open at its start is no word and
                // no value (it was the text "..5", in silence)
                (
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }),
                    Some(Token::Comma | Token::Semi | Token::RParen),
                ) if text
                    .strip_prefix("..")
                    .is_some_and(|end| end.parse::<i64>().is_ok()) =>
                {
                    return Err(QuarbError::parse(crate::syntax::ast::OPEN_RANGE_AS_VALUE));
                }
                (
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }),
                    Some(Token::Comma | Token::Semi | Token::RParen),
                    // `null` is the value, never a name: in a matrix row
                    // `@(1; null)` it is the missing cell, not the text
                ) if text.parse::<f64>().is_err() && text != "null" => Some(text.clone()),
                _ => None,
            };
            let item = match word {
                Some(w) if names => {
                    self.pos += 1;
                    Operand::Lit(Value::Str(w))
                }
                // an item that holds a pipe is the body it is, as a
                // call's operand is (`@(::path | upper; ::title)`)
                _ if self.pipe_in_field_ahead() => {
                    bare = false;
                    self.in_head(head, Self::piped_field)?
                }
                _ => {
                    bare = false;
                    self.in_head(head, Self::additive)?
                }
            };
            items.push(item);
            match self.peek() {
                Some(Token::Comma | Token::Semi) => self.pos += 1,
                Some(Token::RParen) => {}
                _ => {
                    if let Some(e) = self.foreign_arithmetic() {
                        return Err(e);
                    }
                    // a comparison as an item stands in parentheses
                    // of its own (a record's field takes one bare);
                    // the text said that the items want a `;`
                    if !matches!(self.peek(), Some(Token::Eq)) && self.cmp_ahead() {
                        return Err(QuarbError::parse(
                            "a comparison as a list's item stands in its own parentheses: \
                             @((a < b); c)",
                        ));
                    }
                    return Err(QuarbError::parse(
                        "a list literal separates its items with ';': @(a; b)",
                    ));
                }
            }
        }
        let bare = bare && !items.is_empty();
        Ok((items, bare))
    }

    /// `#(…)` after its sigil (spec: The Table, Table Construction,
    /// draft 166): a frame is an optional header, a `@(…)` list of
    /// names standing first (bare or quoted; a number names its
    /// column by its text), then rows, each a `%(…)` record; a
    /// MATRIX is rows that are all lists, `#(@(1; 2); @(3; 4))`, a
    /// headerless table. A list after a record row, or a record
    /// after a list row, is refused: the rows are of one sigil. A
    /// single list alone is a one-row matrix unless its items are
    /// all names, which points at `--header`. Positional records
    /// without a header are the array face, the ordinals naming
    /// the columns; named rows without a header infer it.
    fn table_literal(&mut self) -> Result<Operand> {
        self.expect(Token::LParen, "'(' after '#'")?;
        // `#(::A; n = ::B)` nested in a record or list shape (spec:
        // Projection by the Glued Colon, the structure at any depth):
        // the projector table, one row of the projections under their
        // names, read by the structure's walk where it stands
        // (a named item may hold any expression, first as later:
        // `#(genre = $.g; ::title)`, the key's column of a table built
        // from a fold's partition, ruling 2026-11-22; until 0.73 a
        // name stood first only before a projection)
        if matches!(self.peek(), Some(Token::Field | Token::ColonColon))
            || (matches!(self.peek(), Some(Token::Name { .. }))
                && matches!(self.toks.get(self.pos + 1), Some(Token::Eq)))
        {
            let ProjShape::Columns {
                items,
                index,
                autoindex,
                casts,
            } = self.shape_columns()?
            else {
                unreachable!("the columns shape")
            };
            if index.is_some() {
                return Err(QuarbError::parse(
                    "the index option stands on the table shape the colon applies (t:#(:A; -i=:A)), not in a nested one",
                ));
            }
            if autoindex {
                return Err(QuarbError::parse(
                    "the autoindex option stands on the table shape the colon applies (t:#(:A; -a)), not in a nested one",
                ));
            }
            if !casts.is_empty() {
                return Err(QuarbError::parse(
                    "the cast option stands on the table shape the colon applies (t:#(:A; -c=:A<int>)), not in a nested one",
                ));
            }
            let mut header = Vec::with_capacity(items.len());
            for (name, op) in &items {
                match name
                    .clone()
                    .or_else(|| crate::syntax::ast::auto_field_name(op).map(str::to_string))
                {
                    Some(n) => header.push(n),
                    None => {
                        return Err(QuarbError::parse(
                            "a nested table shape names its columns: #(::A; n = ::B)",
                        ));
                    }
                }
            }
            let items = items
                .into_iter()
                .map(|(name, op)| (name.map(RowKey::bare), op))
                .collect();
            return Ok(Operand::Table {
                header: Some(header),
                declared: Vec::new(),
                rows: vec![TableRow::Record(items)],
                levels: false,
                lists: Vec::new(),
            });
        }
        let mut header: Option<Vec<String>> = None;
        let mut rows: Vec<TableRow> = Vec::new();
        // the first list, held until the next item says whether it
        // is the header (records follow) or a matrix row
        let mut held: Option<Vec<Operand>> = None;
        // the first list read as a header of names, a name carrying a
        // trait (`n<int>`, ruling 2026-11-06); `None` where an item is
        // no name, and the list is read again as a row
        let mut held_typed: Option<Vec<Option<crate::value::ColumnType>>> = None;
        // ... and which of them it wrote with the list sigil, `:@marks`
        let mut held_lists: Vec<bool> = Vec::new();
        let mut lists: Vec<bool> = Vec::new();
        // whether the held list wrote a path of levels (`bar:A`), and
        // whether the header taken from it does
        let mut held_levels = false;
        let mut levels = false;
        // where the first list's items stand in the tokens, kept while
        // it is held as names: a second list makes it a matrix row,
        // and a row's items are values, read again as a list's are
        let mut held_span: Option<usize> = None;
        let mut declared: Vec<Option<crate::value::ColumnType>> = Vec::new();
        let mut first = true;
        let header_of = |items: Vec<Operand>| -> Result<Vec<String>> {
            let mut names = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Operand::Lit(Value::Str(s)) => names.push(s),
                    Operand::Lit(v @ (Value::Int(_) | Value::Float(_))) => {
                        names.push(v.to_string())
                    }
                    _ => {
                        return Err(QuarbError::parse(
                            "a table's header is a list of names, bare or quoted (#(@(name; age); …)); a value computed there names nothing",
                        ));
                    }
                }
            }
            Ok(names)
        };
        loop {
            if matches!(self.peek(), Some(Token::RParen)) {
                self.pos += 1;
                break;
            }
            match (self.peek(), self.toks.get(self.pos + 1)) {
                (Some(Token::At), Some(Token::LParen)) => {
                    if !first && held.is_none() && !matches!(rows.last(), Some(TableRow::List(_))) {
                        return Err(QuarbError::parse(
                            "a list after a record row: a table's rows are all records (a frame, its header the list standing first) or all lists (a matrix, #(@(1; 2); @(3; 4)))",
                        ));
                    }
                    self.pos += 2;
                    let list_start = self.pos;
                    let items = match (first, self.header_names()?) {
                        (true, Some((names, typed, paths, sigiled))) => {
                            held_typed = Some(typed);
                            held_levels = paths;
                            held_lists = sigiled;
                            held_span = Some(list_start);
                            names
                                .into_iter()
                                .map(|n| Operand::Lit(Value::Str(n)))
                                .collect()
                        }
                        _ => self.list_items(true, false)?.0,
                    };
                    if first {
                        held = Some(items);
                    } else {
                        if held_typed
                            .as_ref()
                            .is_some_and(|t| t.iter().any(Option::is_some))
                        {
                            return Err(QuarbError::parse(
                                "a header whose names carry a trait names the columns of record rows: #(@(n<int>; s); %(1; \"a\"))",
                            ));
                        }
                        // a second list: the held one was a matrix row.
                        // Read as names it would keep every item a text
                        // (`null` the word "null", a quoted "1" beside a
                        // bare 1), so its items are read again as values.
                        if let Some(h) = held.take() {
                            let h = match held_span.take() {
                                Some(start) => {
                                    let here = self.pos;
                                    self.pos = start;
                                    let again = self.list_items(true, false)?.0;
                                    self.pos = here;
                                    again
                                }
                                None => h,
                            };
                            rows.push(TableRow::List(h));
                        }
                        rows.push(TableRow::List(items));
                    }
                }
                (Some(Token::Percent), Some(Token::LParen)) => {
                    if matches!(rows.last(), Some(TableRow::List(_))) {
                        return Err(QuarbError::parse(
                            "a record after a matrix row: a table's rows are all lists (a matrix) or all records (a frame, its header the list standing first)",
                        ));
                    }
                    if let Some(h) = held.take() {
                        header = Some(header_of(h)?);
                        levels = held_levels;
                        lists = std::mem::take(&mut held_lists);
                        if let Some(t) = held_typed.take() {
                            declared = t;
                        }
                    }
                    self.pos += 2;
                    rows.push(TableRow::Record(self.record_row()?));
                }
                _ if self.option_item().is_some() => {
                    let opt = self.option_item().expect("checked");
                    return Err(QuarbError::parse(format!(
                        "'#(…)' takes its option alone, and '{opt}' stands beside an item: the \
                         rows of a reshape come through the pipe ('| #(--width=n)'); a \
                         literal's rows are written in it, without an option"
                    )));
                }
                _ => {
                    return Err(QuarbError::parse(
                        "a table holds record rows %(…) after an optional header list of names, #(@(name; age); %(\"Braund\"; 22)), or list rows for a matrix, #(@(1; 2); @(3; 4))",
                    ));
                }
            }
            first = false;
            match self.peek() {
                Some(Token::Comma | Token::Semi) => self.pos += 1,
                Some(Token::RParen) => {}
                _ => {
                    return Err(QuarbError::parse(
                        "a table separates its rows with ';': #(@(1; 2); @(3; 4))",
                    ));
                }
            }
        }
        // a single list alone: a one-row matrix, unless its items are
        // all names, which is a header of no rows (draft 166)
        if let Some(h) = held.take() {
            if !h.is_empty() && h.iter().all(|i| matches!(i, Operand::Lit(Value::Str(_)))) {
                let names: Vec<String> = h
                    .iter()
                    .map(|i| match i {
                        Operand::Lit(Value::Str(s)) => s.clone(),
                        _ => String::new(),
                    })
                    .collect();
                return Err(QuarbError::parse(format!(
                    "'#(@({0}))' alone is retired: a header of no rows; write the rows after it, or build the table from data with '#(--header=@({1}))'",
                    names.join("; "),
                    names
                        .iter()
                        .map(|n| format!(":{n}"))
                        .collect::<Vec<_>>()
                        .join("; ")
                )));
            }
            rows.push(TableRow::List(h));
        }
        if declared.iter().all(Option::is_none) {
            declared.clear();
        }
        if !lists.iter().any(|l| *l) || header.is_none() {
            lists.clear();
        }
        Ok(Operand::Table {
            levels: levels && header.is_some(),
            header,
            declared,
            rows,
            lists,
        })
    }

    /// The items of a header list as names, a name carrying a trait
    /// (`@(n<int>; s)`): `Some` where every item is a name, the
    /// position restored and `None` where one is not (the list is a
    /// row then, or a value). A name written as a path, its segments
    /// glued by colons (`bar:A`, `sales:"2019"`), names a column
    /// under its levels (ruling 2026-11-10), and the third answer
    /// says one was written; a quoted name alone is one name
    /// whatever it holds (`"Time (HH:MM)"`).
    #[allow(clippy::type_complexity)]
    #[allow(clippy::type_complexity)]
    fn header_names(
        &mut self,
    ) -> Result<
        Option<(
            Vec<String>,
            Vec<Option<crate::value::ColumnType>>,
            bool,
            Vec<bool>,
        )>,
    > {
        let start = self.checkpoint();
        let mut names = Vec::new();
        let mut typed = Vec::new();
        let mut sigiled = Vec::new();
        let mut paths = false;
        // a name, or a segment of a path, that holds a colon of its
        // own (it was quoted): the first met
        let mut holds_colon: Option<String> = None;
        // A name that reads as a number, with no sigil and no trait,
        // decides nothing by itself (`plain`): it may be a value of
        // a row. An item that only a header writes, a name behind
        // the list sigil or under a trait, decides for the whole
        // list (`header`).
        let mut plain = false;
        let mut header = false;
        loop {
            if matches!(self.peek(), Some(Token::RParen)) {
                self.pos += 1;
                break;
            }
            // A list column, written as its NAME behind the list
            // sigil, the trait on the name declaring its items:
            // `@marks`, `@marks<int>`, `@"my tags"<text>` (spec: The
            // Table, "List columns"; the user's ruling AS234 of
            // 2026-12-10, (a): the header of a literal is a list of
            // names). Its projector, `:@marks<int>`, is refused
            // there with the pointer, as every projector is: it is
            // what `--header=` takes and what `header` prints.
            let list = match (self.peek(), self.toks.get(self.pos + 1)) {
                (
                    Some(Token::At),
                    Some(Token::Name {
                        text,
                        quoted,
                        glued: true,
                    }),
                ) if *quoted || crate::syntax::ast::bare_after_list_sigil(text) => {
                    // (no list column is named after a value's own
                    // layers: spec, "List columns", sentence 13)
                    if matches!(text.as_str(), "provenance" | "origin") {
                        return Err(QuarbError::parse(layer_named_list_column(&format!(
                            "@{text}"
                        ))));
                    }
                    let name = text.clone();
                    self.pos += 1;
                    Some(name)
                }
                (
                    Some(Token::Field),
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }),
                ) if text.starts_with('@')
                    && matches!(
                        self.toks.get(self.pos + 2),
                        Some(
                            Token::Lt { spaced: false, .. }
                                | Token::Comma
                                | Token::Semi
                                | Token::RParen
                        )
                    ) =>
                {
                    // (after a plain number and no header's item yet
                    // the list is the caller's, as it was when the
                    // number ended the reading)
                    if plain && !header {
                        self.rewind(&start);
                        return Ok(None);
                    }
                    match crate::syntax::ast::list_read_key(text) {
                        Some(name) => {
                            let n = crate::syntax::unparse::list_name_text(name);
                            return Err(QuarbError::parse(format!(
                                "':@{n}' is a list column's projector, and the header of a table \
                                 literal is a list of names: the column is written there as its \
                                 name behind the sigil, '@{n}', its items declared on the name, \
                                 '@{n}<int>'"
                            )));
                        }
                        // `:@provenance<int>` would declare a list
                        // column under a layer's name; without
                        // brackets it is the layer's read, a value
                        // of a matrix's first row as it was
                        None if matches!(
                            self.toks.get(self.pos + 2),
                            Some(Token::Lt { spaced: false, .. })
                        ) =>
                        {
                            return Err(QuarbError::parse(layer_named_list_column(text)));
                        }
                        None => None,
                    }
                }
                _ => None,
            };
            let mut text = match (self.peek(), &list) {
                (Some(Token::Name { .. }), Some(name)) => name.clone(),
                (Some(Token::Name { text, .. }), None) => text.clone(),
                _ => {
                    self.rewind(&start);
                    return Ok(None);
                }
            };
            // A number alone may be a value of a row, or a name the
            // header takes from its values: it decides nothing, and a
            // list of such and of plain words is the caller's as
            // before. Under a trait, `2019<int>`, `"2"<int>`, or
            // behind the list sigil, `@2`, it is a column's name like
            // any other (no value is written so), and a plain number
            // beside such a name is a name too. (The reading stopped
            // at the first number, and what took the list next read
            // `2<int>` as a value: "a list literal separates its
            // items with ';'".)
            let number = text.parse::<f64>().is_ok();
            if list.is_some() {
                header = true;
            } else if number
                && !matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Lt { spaced: false, .. })
                )
            {
                plain = true;
            }
            self.pos += 1;
            if holds_colon.is_none() && text.contains(':') {
                holds_colon = Some(text.clone());
            }
            // the further levels of a path, each glued by its colon
            while let (Some(Token::Field), Some(Token::Name { text: level, .. })) =
                (self.peek(), self.toks.get(self.pos + 1))
            {
                if holds_colon.is_none() && level.contains(':') {
                    holds_colon = Some(level.clone());
                }
                text.push(':');
                text.push_str(level);
                self.pos += 2;
                paths = true;
            }
            let declared = if matches!(self.peek(), Some(Token::Lt { spaced: false, .. })) {
                // an offset's word that names none (`at<+19>`), a unit
                // the query does not know (`v<_zz/h>`): the refusal by
                // name, where the list was read again as a row and
                // refused for its first word
                let offset_shaped = matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Name { text, quoted: false, .. })
                        if crate::value::offset_word(text).is_some() || text.starts_with('_')
                );
                match self.typing_brackets() {
                    // (a list column's brackets say its items' type)
                    Ok(Some(t)) if list.is_some() => {
                        crate::value::Typing::of_list(Some(t)).declared()
                    }
                    Ok(Some(t)) => {
                        header = true;
                        t.declared()
                    }
                    Ok(None) => None,
                    // (a number before `<` that closes no trait is a
                    // comparison, `2<-3`, and no name with an offset)
                    Err(e) if offset_shaped && !number && (header || !plain) => return Err(e),
                    Err(_) => {
                        self.rewind(&start);
                        return Ok(None);
                    }
                }
            } else {
                None
            };
            names.push(text);
            typed.push(declared);
            sigiled.push(list.is_some());
            match self.peek() {
                Some(Token::Comma | Token::Semi) => self.pos += 1,
                Some(Token::RParen) => {}
                _ => {
                    self.rewind(&start);
                    return Ok(None);
                }
            }
        }
        if names.is_empty() || (plain && !header) {
            self.rewind(&start);
            return Ok(None);
        }
        // A table's header has levels or it has none: the levels are
        // read off every colon of every name, so a name that holds a
        // colon of its own beside a path would be parted at it.
        if paths && let Some(name) = holds_colon {
            return Err(QuarbError::parse(format!(
                "a header that writes levels (bar:A) parts its names at their colons, and the \
                 quoted name \"{name}\" holds one of its own: a table's header has levels or \
                 names with colons, not both; respell that name without its colon (the \
                 constructor's slug option does it for a table's names: | #(--slugs)), or \
                 write no path"
            )));
        }
        Ok(Some((names, typed, paths, sigiled)))
    }

    /// Whether `#` is followed by a parenthesized integer, which the
    /// lexer hands over as the rounded register `(n)`: `$` and the
    /// digits. The spelling `#(n)` is retired (draft 164).
    fn table_count_ahead(&self) -> bool {
        matches!(self.toks.get(self.pos + 1), Some(Token::Dollar))
            && matches!(self.toks.get(self.pos + 2), Some(Token::Name { text, quoted: false, .. }) if text.parse::<i64>().is_ok())
    }

    /// The pointer for the retired `#(n)`: a number is no row; the
    /// width is the option.
    fn retired_table_count(&self) -> Option<QuarbError> {
        if self.table_count_ahead()
            && let Some(Token::Name { text, .. }) = self.toks.get(self.pos + 2)
        {
            return Some(QuarbError::parse(format!(
                "'#({text})' is retired: a number is no row; write '#(--width={text})' \
                 ('-w={text}') to lay the list in rows of {text}"
            )));
        }
        None
    }

    /// Whether `#(` opens on an option (`--width=n`, `-w=n`,
    /// `--header=list`, `-h=list`): the reshape, not the literal.
    fn table_option_ahead(&self) -> bool {
        matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            && match self.toks.get(self.pos + 2) {
                Some(Token::DashDash) => true,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) => lexer::is_option_word(text),
                _ => false,
            }
    }

    /// The option a constructor's item slot holds, if any (spec:
    /// Call Operands, draft 164 — one rule for every parenthesis): a
    /// dash-led field opens the option segment, in `@(…)` / `%(…)` /
    /// `#(…)` as in a command's parenthesis, unless the trailing
    /// separator keeps its operand reading (`@(--author;)`, the
    /// step's targets; `@((--author))` likewise, a group being no
    /// dash-led field). The spelling, for the refusal.
    /// Whether the parenthesis ahead opens SEVERAL option values —
    /// `(a; b)`, a `;` or `,` at its own depth before its close —
    /// rather than one parenthesized value (ruling 2026-11-06: a
    /// many-valued option takes a list, in parentheses, as the
    /// literal or held, or the option repeated).
    fn option_tuple_ahead(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while let Some(t) = self.toks.get(i) {
            match t {
                Token::LParen | Token::LBracket => depth += 1,
                Token::RParen | Token::RBracket => {
                    if depth <= 1 {
                        return false;
                    }
                    depth -= 1;
                }
                Token::Semi | Token::Comma if depth == 1 => return true,
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// `(a; b; …)`, an option's several values, read as the list.
    fn option_tuple(&mut self) -> Result<Operand> {
        self.expect(Token::LParen, "'(' to open the option's values")?;
        let mut items = vec![self.additive()?];
        while matches!(self.peek(), Some(Token::Semi | Token::Comma)) {
            self.pos += 1;
            items.push(self.additive()?);
        }
        self.expect(Token::RParen, "')' to close the option's values")?;
        Ok(Operand::List(items))
    }

    fn option_item(&self) -> Option<String> {
        if !self.option_ahead() || self.trailing_separator_ahead() {
            return None;
        }
        Some(match (self.peek(), self.toks.get(self.pos + 1)) {
            (
                Some(Token::DashDash),
                Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }),
            ) => format!("--{text}"),
            (Some(Token::DashDash), _) => "--".to_string(),
            (Some(Token::Name { text, .. }), _) => text.clone(),
            _ => "-".to_string(),
        })
    }

    /// Whether the field at the cursor is followed by the trailing
    /// separator: a `;` (or `,`) at this depth whose next token is
    /// the closing `)`. That empty last field closes the operands,
    /// so no option segment opens and a dash-led operand keeps its
    /// reading (`f(--author;)`, `@(--author;)`); a `;` followed by
    /// an operand after a dash-led field stays refused.
    fn trailing_separator_ahead(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while let Some(t) = self.toks.get(i) {
            match t {
                Token::LParen | Token::LBracket | Token::MarkOpen | Token::IdAnchorOpen => {
                    depth += 1
                }
                Token::RParen | Token::RBracket => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Token::Semi | Token::Comma if depth == 0 => {
                    return matches!(self.toks.get(i + 1), Some(Token::RParen));
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// `#(--width=n)` / `#(-w=n)` / `#(--header=list)` / `#(-h=list)`
    /// (spec: Literals and constructors): the reshape's option,
    /// standing alone in the parenthesis, as the `#` command's
    /// argument — the column count, or the header's names (their
    /// count the width). An item beside the option is refused, as
    /// is an option the constructor does not take.
    fn table_options(&mut self) -> Result<FnCall> {
        self.pos += 2; // `#` `(`
        let mut opts: Vec<(String, Option<Operand>)> = Vec::new();
        loop {
            // the options stand apart by `;` (`#(-w=2; -i=:1)`)
            if !opts.is_empty() && matches!(self.peek(), Some(Token::Semi | Token::Comma)) {
                self.pos += 1;
            }
            let name = match (self.peek(), self.toks.get(self.pos + 1)) {
                (Some(Token::RParen), _) => {
                    self.pos += 1;
                    break;
                }
                (
                    Some(Token::DashDash),
                    Some(Token::Name {
                        text,
                        quoted: false,
                        glued: true,
                    }),
                ) => {
                    let t = format!("--{text}");
                    self.pos += 2;
                    t
                }
                (
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }),
                    _,
                ) if text.starts_with('-') => {
                    let t = text.clone();
                    self.pos += 1;
                    t
                }
                _ => {
                    let opt = opts
                        .last()
                        .map_or("the option".to_string(), |(n, _)| format!("'{n}'"));
                    return Err(QuarbError::parse(format!(
                        "'#(…)' takes its option alone, and an item stands beside {opt}: the \
                         rows of a reshape come through the pipe ('| #(--width=n)'); a \
                         literal's rows are written in it, without an option"
                    )));
                }
            };
            // (a column named by its path of levels may carry a trait
            // in these options: `-c=:bar:A<int>`)
            let outer_paths = std::mem::replace(&mut self.path_projectors, true);
            let value = self.table_option_value(&name);
            self.path_projectors = outer_paths;
            let value = value?;
            // one value, written twice: refused (ruling 2026-11-06)
            let long = match name.as_str() {
                "-w" => "--width",
                "-h" => "--header",
                "-n" => "--name",
                "-a" => "--autoindex",
                other => other,
            };
            if matches!(long, "--width" | "--header" | "--name" | "--autoindex")
                && opts.iter().any(|(n, _)| {
                    matches!(n.as_str(), "-w" | "--width") && long == "--width"
                        || matches!(n.as_str(), "-h" | "--header") && long == "--header"
                        || matches!(n.as_str(), "-n" | "--name") && long == "--name"
                        || matches!(n.as_str(), "-a" | "--autoindex") && long == "--autoindex"
                })
            {
                return Err(QuarbError::parse(format!(
                    "'{name}' takes one value, and is written twice in '#(…)'"
                )));
            }
            opts.push((name, value));
        }
        enum Header {
            Names(Vec<Value>),
            Computed(Operand),
        }
        let mut width: Option<i64> = None;
        let mut header: Option<Header> = None;
        let mut index: Option<Operand> = None;
        let mut header_name: Option<String> = None;
        let mut autoindex = false;
        let mut casts: Vec<Operand> = Vec::new();
        // `--null=@("—"; "n/a")` and `--locale="de"`: the reading options of a
        // document table (the document-tables round, 2026-11-08)
        let mut nulls: Option<Operand> = None;
        let mut locale: Option<Operand> = None;
        let mut autounits: Option<Operand> = None;
        let mut slugs: Option<Operand> = None;
        let mut sci = false;
        // the column-scoped options (`--null:Price=…`, `--locale:x=…`,
        // `--unit:Weight=_lb`) ride with their scope in the name; the
        // dictionary of words `--units=%(pounds = _lb)` (the
        // header-units round, ruling 2026-11-09)
        let mut scoped: Vec<(String, Operand)> = Vec::new();
        let mut units: Option<Operand> = None;
        for (name, value) in opts {
            let (base, scope) = split_option_scope(&name);
            if scope.is_some() && !matches!(base, "--null" | "--locale" | "--unit") {
                return Err(QuarbError::parse(format!(
                    "'{base}' takes no column scope: '{name}' given (--null, --locale and --unit scope to a column, '--null:Price=@(\"n/a\")')"
                )));
            }
            let base = base.to_string();
            match base.as_str() {
                // `--units=%(pounds = _lb; tons = _t)`: the words of the
                // titles mapped to units before the dictionary
                "--units" => {
                    units = Some(match value.and_then(record_operand) {
                        Some(op) => op,
                        None => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=…)' takes a record of word → unit: '#(--units=%(pounds = _lb; tons = _t))'"
                            )));
                        }
                    });
                }
                // `--unit:col=_lb` declares the column in the unit;
                // `--unit:col=%(pounds = _lb)` maps the words of that
                // column's title alone
                "--unit" => {
                    if scope.is_none() {
                        return Err(QuarbError::parse(
                            "'--unit' takes a column: '--unit:Weight=_lb' declares the column in lb, '--unit:Weight=%(pounds = _lb)' maps its title's words; '--units=%(…)' maps every title's",
                        ));
                    }
                    let op = match value {
                        Some(Operand::Lit(Value::Str(u))) if !u.is_empty() => {
                            Operand::Lit(Value::Str(u))
                        }
                        Some(Operand::Lit(Value::Projection { key, .. })) => {
                            Operand::Lit(Value::Str(key.to_string()))
                        }
                        Some(op) if let Some(rec) = record_operand(op.clone()) => rec,
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=…)' takes a unit in the suffix form (_lb) or a record of word → unit (%(pounds = _lb))"
                            )));
                        }
                    };
                    scoped.push((name.clone(), op));
                }
                // `-c|--cast=:col<type>` (ruling 2026-11-06): the column
                // declared and cast after the build, as `map(<type>;
                // --to=:col)` does; several as a list or repeated
                "--cast" | "-c" => {
                    let Some(mut op) = value else {
                        return Err(QuarbError::parse(
                            "'#(-c=:col<type>)' names the column cast and its type",
                        ));
                    };
                    path_projections(&mut op);
                    head_projections(&mut op);
                    if let Operand::List(items) = &mut op {
                        for item in items.iter_mut() {
                            head_projections(item);
                        }
                        // several written values read as the one list
                        if items.iter().all(|i| matches!(i, Operand::Lit(_))) {
                            let values: Vec<Value> = items
                                .iter()
                                .map(|i| match i {
                                    Operand::Lit(v) => v.clone(),
                                    _ => Value::Null,
                                })
                                .collect();
                            op = Operand::Lit(Value::list(values));
                        }
                    }
                    let typed = |v: &Value| {
                        matches!(
                            v,
                            Value::Projection {
                                typing: Some(_),
                                ..
                            }
                        )
                    };
                    let good = match &op {
                        Operand::Lit(v @ Value::Projection { .. }) => typed(v),
                        Operand::Lit(Value::List(items)) => {
                            !items.is_empty() && items.iter().all(typed)
                        }
                        Operand::List(items) => {
                            !items.is_empty()
                                && items
                                    .iter()
                                    .all(|i| matches!(i, Operand::Lit(v) if typed(v)))
                        }
                        // held: any expression answering a list, read at the build
                        Operand::Lit(_) => false,
                        _ => true,
                    };
                    if !good {
                        return Err(QuarbError::parse(
                            "'#(-c=…)' casts a column to a type, a typed projector or a list of them: -c=:year<int>, -c=(:year<int>; :price<float>)",
                        ));
                    }
                    casts.push(op);
                }
                // `-a|--autoindex` (ruling 2026-11-06): the rows' ordinals
                // prepended as the index, as `| autoindex` does
                "--autoindex" | "-a" => {
                    if value.is_some() {
                        return Err(QuarbError::parse(
                            "'#(-a)' takes no value: it prepends the rows' ordinals as the index; --start or --step is the command's, '| autoindex(--start=0)'",
                        ));
                    }
                    autoindex = true;
                }
                // `--name=word` — the header's name (draft 166), beside
                // `--header` or alone on an existing table
                "--name" | "-n" => {
                    header_name = Some(match value {
                        Some(Operand::Lit(Value::Str(s))) if !s.is_empty() => s,
                        Some(Operand::Lit(v @ (Value::Int(_) | Value::Float(_)))) => v.to_string(),
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=word)' names the header, a word bare or quoted"
                            )));
                        }
                    });
                }
                // `--index=:col` / `-i=:col<int>`: the index named, a
                // typed projector declaring it (spec: The Table)
                "--index" | "-i" => {
                    let Some(mut op) = value else {
                        return Err(QuarbError::parse(format!(
                            "'#({name}=:col)' names the index column"
                        )));
                    };
                    path_projections(&mut op);
                    head_projections(&mut op);
                    // repeated: the levels gathered in the order written
                    if let Some(Operand::Lit(have)) = &index
                        && let Operand::Lit(more) = &op
                    {
                        let mut levels: Vec<Value> = match have {
                            Value::List(l) => l.to_vec(),
                            one => vec![one.clone()],
                        };
                        match more {
                            Value::List(l) => levels.extend(l.iter().cloned()),
                            one => levels.push(one.clone()),
                        }
                        index = Some(Operand::Lit(Value::list(levels)));
                        continue;
                    }
                    match &op {
                        // `-i=null`: no index — a document table's row
                        // headers stay a column (the document-tables
                        // round, 2026-11-08)
                        Operand::Lit(Value::Null) => index = Some(op),
                        Operand::Lit(Value::Projection { .. }) | Operand::Lit(Value::List(_)) => {
                            index = Some(op)
                        }
                        Operand::Lit(Value::Str(s)) => {
                            index = Some(Operand::Lit(Value::projection(1, s.clone())))
                        }
                        Operand::Lit(v @ (Value::Int(_) | Value::Float(_))) => {
                            index = Some(Operand::Lit(Value::projection(1, v.to_string())))
                        }
                        _ => index = Some(op),
                    }
                }
                // `--null=@("—"; "n/a")`: the cell texts read as null, a
                // list of strings (or one string); `@()` names none
                "--null" => {
                    let items: Vec<Operand> = match value {
                        Some(Operand::List(items)) => items,
                        Some(Operand::Lit(Value::List(l))) => {
                            l.iter().cloned().map(Operand::Lit).collect()
                        }
                        Some(one @ Operand::Lit(Value::Str(_))) => vec![one],
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=…)' takes the cell texts read as null, a list of \
                                 strings: '#({name}=@(\"—\"; \"n/a\"))'"
                            )));
                        }
                    };
                    let mut words = Vec::with_capacity(items.len());
                    for item in items {
                        match item {
                            Operand::Lit(Value::Str(w)) => words.push(Value::Str(w)),
                            Operand::Lit(v @ (Value::Int(_) | Value::Float(_))) => {
                                words.push(Value::Str(v.to_string()))
                            }
                            _ => {
                                return Err(QuarbError::parse(format!(
                                    "'#({name}=…)' takes strings: the cell texts read as null, \
                                     as written in the cells ('#({name}=@(\"—\"; \"n/a\"))')"
                                )));
                            }
                        }
                    }
                    if scope.is_some() {
                        scoped.push((name.clone(), Operand::Lit(Value::list(words))));
                    } else {
                        nulls = Some(Operand::Lit(Value::list(words)));
                    }
                }
                // `--autounits` / `--autounit=:col…`: the unit a column's
                // title names (`Draught, m`) read as the column's unit;
                // `--slugs` / `--slugs="-"`: the titles slugged
                // (ruling 2026-11-09)
                "--autounits" => {
                    if value.is_some() {
                        return Err(QuarbError::parse(format!(
                            "'#({name})' takes no value (it reads every column whose title \
                             names a unit); the named form is '--autounit=:col'"
                        )));
                    }
                    autounits = Some(Operand::Lit(Value::Null));
                }
                "--autounit" => {
                    let Some(mut op) = value else {
                        return Err(QuarbError::parse(format!(
                            "'#({name}=:col)' names the columns whose titles are read for a \
                             unit; every such column is '--autounits'"
                        )));
                    };
                    head_projections(&mut op);
                    let more: Vec<Value> = match op {
                        Operand::Lit(Value::List(l)) => l.to_vec(),
                        Operand::Lit(v @ Value::Projection { .. }) => vec![v],
                        Operand::Lit(Value::Str(s)) => vec![Value::projection(1, s)],
                        Operand::List(items) => items
                            .into_iter()
                            .map(|i| match i {
                                Operand::Lit(v @ Value::Projection { .. }) => Ok(v),
                                Operand::Lit(Value::Str(s)) => Ok(Value::projection(1, s)),
                                _ => Err(QuarbError::parse(
                                    "'#(--autounit=…)' names columns: '--autounit=:a' or \
                                     '--autounit=@(:a; :b)'",
                                )),
                            })
                            .collect::<Result<Vec<_>>>()?,
                        _ => {
                            return Err(QuarbError::parse(
                                "'#(--autounit=…)' names columns: '--autounit=:a' or \
                                 '--autounit=@(:a; :b)'",
                            ));
                        }
                    };
                    let mut have: Vec<Value> = match autounits.take() {
                        Some(Operand::Lit(Value::List(l))) => l.to_vec(),
                        _ => Vec::new(),
                    };
                    have.extend(more);
                    autounits = Some(Operand::Lit(Value::list(have)));
                }
                "--slugs" => {
                    slugs = Some(match value {
                        None => Operand::Lit(Value::Str("_".into())),
                        Some(Operand::Lit(Value::Str(sep))) if !sep.is_empty() => {
                            Operand::Lit(Value::Str(sep))
                        }
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name})' slugs the column titles; a separator is a quoted \
                                 string ('#({name}=\"-\")'), '_' when none"
                            )));
                        }
                    });
                }
                // `--sci`: the scientific reading of the cells (ruling
                // 2026-11-10), a flag
                "--sci" => {
                    if value.is_some() {
                        return Err(QuarbError::parse(format!(
                            "'#({name})' takes no value: it reads the cells scientifically \
                             (a superscript digit after a number an exponent, K the kelvin)"
                        )));
                    }
                    sci = true;
                }
                // `--locale="de"`: the convention the numbers are written in
                "--locale" => {
                    let op = match value {
                        Some(Operand::Lit(Value::Str(s))) if !s.is_empty() => {
                            Operand::Lit(Value::Str(s))
                        }
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=\"de\")' names the locale the numbers are written \
                                 in, a tag quoted"
                            )));
                        }
                    };
                    if scope.is_some() {
                        scoped.push((name.clone(), op));
                    } else {
                        locale = Some(op);
                    }
                }
                "--width" | "-w" => {
                    width = Some(match value {
                        Some(Operand::Lit(Value::Int(n))) => n,
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=n)' takes the column count, a number"
                            )));
                        }
                    });
                }
                "--header" | "-h" => {
                    // The record form of the header, `%(zip = "text")`,
                    // is retired (draft 166): the header is a list of
                    // typed projectors.
                    if let Some(Operand::Row(fields)) = &value {
                        let spelled: Vec<String> = fields
                            .iter()
                            .map(|(k, op)| {
                                let word = match op {
                                    Operand::Lit(Value::Str(w)) => w.clone(),
                                    _ => "type".to_string(),
                                };
                                let name = k.as_ref().map_or("name", |k| k.text.as_str());
                                format!(":{name}<{word}>")
                            })
                            .collect();
                        return Err(QuarbError::parse(format!(
                            "'#({name}=%(…))' is retired: the header is a list of typed projectors, \
                             '#({name}=@({}))'",
                            spelled.join("; ")
                        )));
                    }
                    let items = match value {
                        Some(Operand::List(items)) => items,
                        Some(Operand::Lit(Value::List(l))) => {
                            l.iter().cloned().map(Operand::Lit).collect()
                        }
                        // A header computed elsewhere (`(t | header)`,
                        // a thread): read when the table is built.
                        Some(
                            op @ (Operand::Group(_)
                            | Operand::Recall(_)
                            | Operand::Field { .. }
                            | Operand::Rel { .. }
                            | Operand::Param(_)
                            | Operand::Piped { .. }
                            | Operand::Index { .. }
                            | Operand::PeerReg { .. }
                            | Operand::Topic),
                        ) => {
                            header = Some(Header::Computed(op));
                            continue;
                        }
                        _ => {
                            return Err(QuarbError::parse(format!(
                                "'#({name}=…)' takes the column names as a list, \
                                 '#({name}=@(a; b; c))', or the typed header as a list of \
                                 projectors, '#({name}=@(:a<int>; :b<text>))'"
                            )));
                        }
                    };
                    // the items: names, bare or quoted, or projectors,
                    // typed or not (`:zip<text>`; a bare `:zip` names
                    // its column undeclared, as the name does)
                    let mut names = Vec::with_capacity(items.len());
                    for item in items {
                        if let Some(key) = layer_key_as_column(&item) {
                            return Err(QuarbError::parse(layer_named_list_column(key)));
                        }
                        match header_item(item) {
                            Some(name) => names.push(name),
                            None => {
                                return Err(QuarbError::parse(
                                    "a header is a list of names, bare or quoted, or of projectors \
                                     ('#(--header=@(name; age))', '#(--header=@(:zip<text>; :amount<float>))'), \
                                     a projector holding the level below it where the header has levels \
                                     ('#(--header=@(:bar:@(:A<int>; :B<int>); :baz))'); \
                                     a value computed there names nothing",
                                ));
                            }
                        }
                    }
                    header = Some(Header::Names(names));
                }
                other => {
                    return Err(QuarbError::parse(format!(
                        "'#(…)' takes '--width=n' ('-w=n'), '--header=list' ('-h=list'), \
                         '--index=:col' ('-i=:col'), '--name=word' ('-n=word'), '--autoindex' ('-a'), '--cast=:col<type>' ('-c=…'), '--null=list', '--locale=\"tag\"', '--sci', '--autounits' ('--autounit=:col'), '--slugs', '--units=%(word = _u)', or a column-scoped '--null:col', '--locale:col', '--unit:col'; '{other}' given"
                    )));
                }
            }
        }
        let arg = match (width, header) {
            (Some(_), Some(_)) => {
                return Err(QuarbError::parse(
                    "'#(…)' takes one of '--width=n', which lays the list in rows of n, and \
                     '--header=list', which names the columns (their count the width); both given",
                ));
            }
            (Some(n), None) => Some(Arg::Lit(Value::Int(n))),
            (None, Some(Header::Names(h))) => Some(Arg::Lit(Value::list(h))),
            (None, Some(Header::Computed(op))) => Some(Arg::Expr(op)),
            (None, None)
                if index.is_some()
                    || header_name.is_some()
                    || autoindex
                    || !casts.is_empty()
                    || nulls.is_some()
                    || locale.is_some()
                    || autounits.is_some()
                    || slugs.is_some()
                    || sci
                    || units.is_some()
                    || !scoped.is_empty() =>
            {
                None
            }
            (None, None) => {
                return Err(QuarbError::parse(
                    "'#(…)' names no option: '#(--width=n)' ('-w=n') lays the list in rows \
                     of n, '#(--header=list)' ('-h=list') names its columns, '#(--index=:col)' \
                     ('-i=:col') names the index, '#(--name=word)' names the header",
                ));
            }
        };
        let mut args: Vec<Arg> = arg.into_iter().collect();
        if let Some(op) = index {
            args.push(Arg::Opt {
                name: "--index".into(),
                value: Some(op),
            });
        }
        if let Some(n) = header_name {
            args.push(Arg::Opt {
                name: "--name".into(),
                value: Some(Operand::Lit(Value::Str(n))),
            });
        }
        if autoindex {
            args.push(Arg::Opt {
                name: "--autoindex".into(),
                value: None,
            });
        }
        for op in casts {
            args.push(Arg::Opt {
                name: "--cast".into(),
                value: Some(op),
            });
        }
        if let Some(op) = nulls {
            args.push(Arg::Opt {
                name: "--null".into(),
                value: Some(op),
            });
        }
        if let Some(op) = locale {
            args.push(Arg::Opt {
                name: "--locale".into(),
                value: Some(op),
            });
        }
        if let Some(op) = autounits {
            // the flag rides as `--autounits` with no value, the named
            // form as `--autounit=@(…)`
            match op {
                Operand::Lit(Value::Null) => args.push(Arg::Opt {
                    name: "--autounits".into(),
                    value: None,
                }),
                op => args.push(Arg::Opt {
                    name: "--autounit".into(),
                    value: Some(op),
                }),
            }
        }
        if let Some(op) = slugs {
            args.push(Arg::Opt {
                name: "--slugs".into(),
                value: Some(op),
            });
        }
        if sci {
            args.push(Arg::Opt {
                name: "--sci".into(),
                value: None,
            });
        }
        if let Some(op) = units {
            args.push(Arg::Opt {
                name: "--units".into(),
                value: Some(op),
            });
        }
        for (name, op) in scoped {
            args.push(Arg::Opt {
                name,
                value: Some(op),
            });
        }
        Ok(FnCall {
            headless: false,
            name: "#".into(),
            args,
        })
    }

    /// Whether a literal or a constructor stands where a command
    /// name would (spec: Literals and constructors): a number, a
    /// quoted string, `null`, `true`, `false`, a quantity literal,
    /// `@(…)`, `@%(…)`, or `#(…)` as a literal — not the bare sigils
    /// (the readings), not `#(--width=n)` (the reshape), and not
    /// `%(…)`, which keeps its own arm. A parenthesized group is
    /// admitted after `@|` as the expression's own delimiter.
    fn expr_head_ahead(&self) -> bool {
        match self.peek() {
            Some(Token::LParen) => true,
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                (!matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    && self.literal_word(text))
                    || (text == "q" && matches!(self.toks.get(self.pos + 1), Some(Token::LParen)))
            }
            Some(Token::Name { quoted: true, .. } | Token::Interp(_)) => true,
            Some(Token::At) => {
                matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    || (matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                        && matches!(self.toks.get(self.pos + 2), Some(Token::LParen)))
            }
            Some(Token::Hash) => {
                matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    && !self.table_option_ahead()
            }
            _ => false,
        }
    }

    /// Whether the token at the head can only open a value, so the
    /// `=` sigil may be dropped (spec: The Expression Head, draft
    /// 166): a literal (a number, a string, a date, a quantity,
    /// nan/inf, true/false/null), a constructor `@(` `%(` `#(`, a
    /// quarq `q(`, a session read `$,`. A parenthesis, a minus, a
    /// name and a fragment call keep the sigil.
    /// `.v(body){N}` — a quantifier after a push repeats it; after
    /// any other command it is refused.
    fn quantified_push(&mut self, command: Command) -> Result<Command> {
        let Some(&Token::Quant { min, max, .. }) = self.peek() else {
            return Ok(command);
        };
        if !matches!(
            command,
            Command::Push(_)
                | Command::ExprPush { .. }
                | Command::Subcontext { .. }
                | Command::RecordPush { .. }
                | Command::FieldsPush
                | Command::Attach { .. }
        ) {
            return Err(QuarbError::parse(
                "a quantifier repeats a push: write it after '.name(body)' (or '.', '.%', '.name%(…)', '.:name(body)')",
            ));
        }
        if max.is_some_and(|n| n < min) {
            return Err(QuarbError::parse(format!(
                "a quantifier's bounds are ordered: {{{min};{}}}",
                max.unwrap()
            )));
        }
        self.pos += 1;
        Ok(Command::Repeat {
            command: Box::new(command),
            min,
            max,
        })
    }

    /// After an explicit `=`: whether a command, not an expression,
    /// follows — a register push (`.f(0)`, `.`, `.%`) or the bare name
    /// of a library command (draft 171: the head's expression may be
    /// left out; the command is then the pipeline's first, on the root
    /// thread with no topic). A name followed by a parenthesis stays
    /// the call form (`= upper("ab")`: the first argument the input).
    fn command_head_ahead(&self) -> bool {
        let next_paren = matches!(self.toks.get(self.pos + 1), Some(Token::LParen));
        // `ALIAS:name` — an environment or library command at the
        // head is the call operand it is anywhere else, whatever word
        // the alias is (`sh:tr(abc; a-z; A-Z)`, headless: the first
        // operand its stdin), never a `^ |` command.
        let env_call = matches!(
            (self.toks.get(self.pos + 1), self.toks.get(self.pos + 2)),
            (
                Some(Token::Field | Token::Colon { spaced: false }),
                Some(Token::Name {
                    quoted: false,
                    glued: true,
                    ..
                })
            )
        );
        match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                !self.literal_word(text)
                    && !env_call
                    && (text.starts_with('.')
                        || (!next_paren
                            && !text.starts_with('-')
                            && crate::syntax::registry::spec(text).is_some()))
            }
            _ => false,
        }
    }

    fn value_only_head(&self) -> bool {
        self.value_only_head_at(self.pos)
    }

    /// [`value_only_head`](Self::value_only_head) at a position: the
    /// token there can only open a value, so the `=` sigil may be
    /// dropped before it.
    fn value_only_head_at(&self, pos: usize) -> bool {
        let next_paren = matches!(self.toks.get(pos + 1), Some(Token::LParen));
        match self.toks.get(pos) {
            Some(Token::Name { quoted: true, .. }) | Some(Token::Interp(_)) => true,
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                (text == "q" && next_paren)
                    || (!next_paren && !text.starts_with('-') && self.literal_word(text))
            }
            // `@(`, `%(`, `#(`, and the record-array sugar `@%(`
            Some(Token::At) => {
                next_paren
                    || (matches!(self.toks.get(pos + 1), Some(Token::Percent))
                        && matches!(self.toks.get(pos + 2), Some(Token::LParen)))
            }
            Some(Token::Percent | Token::Hash) => next_paren,
            Some(Token::Dollar) => {
                matches!(self.toks.get(pos + 1), Some(Token::Name { text, .. }) if text.starts_with(','))
            }
            // `($,aq | count)` — a parenthesised pipe headed by a
            // value that can only open one (finding 2026-11-05: the
            // session recall is a value wherever `$.x` is, the query
            // head included)
            Some(Token::LParen) => self.value_only_head_at(pos + 1),
            _ => false,
        }
    }

    /// Whether a bare word reads as a literal rather than text: a
    /// number, `null`, `true`, `false`, a quantity or a span.
    fn literal_word(&self, text: &str) -> bool {
        !matches!(
            literal_value(text, false, &|e| self.expander.unit_scale(e)),
            Value::Str(_)
        )
    }

    /// `| #(…)` after a pipe (spec: Literals and constructors): the
    /// option form `#(--width=n)` / `#(--header=list)` is the reshape
    /// of the list topic, a command; a literal with rows is its
    /// value, the head of an expression. `#(n)` and a header alone,
    /// `#(@(a; b; c))`, are retired with the pointer to the option.
    fn table_command(&mut self) -> Result<Command> {
        if let Some(err) = self.retired_table_count() {
            return Err(err);
        }
        if !self.table_option_ahead() {
            // `| #(:a; :b)` — a `#(` whose items are projections is
            // the projector applied to the topic, the pipe form of
            // `t:#(:a; :b)` (spec: The Projection Operator, ruling
            // 2026-11-01): the columns named, in that order. The
            // literal's rows are `%(…)` / `@(…)`, so nothing is
            // ambiguous.
            if self.projector_items_ahead() {
                self.pos += 2;
                // (The shape is the projection operator on the topic,
                // `$_:#(:a; :b)`, which is also its canonical text:
                // its items are read as they are there, a call's
                // first item its input, `n = upper(:Name)`. It does
                // not stand in head position as a record does.)
                let shape = self.shape_columns()?;
                return Ok(Command::Expr(Operand::Projected {
                    base: Box::new(Operand::Topic),
                    shape,
                }));
            }
            let expr = self.additive()?;
            if let Operand::Table {
                header: Some(h),
                rows,
                ..
            } = &expr
                && rows.is_empty()
            {
                let names = h.join("; ");
                return Err(QuarbError::parse(format!(
                    "'#(@({names}))' alone is retired: a header written as an item has its \
                     rows beside it; write '#(--header=@({names}))' ('-h=…') to name the \
                     columns of the list topic"
                )));
            }
            return Ok(Command::Expr(expr));
        }
        let call = self.table_options()?;
        // `| #(-w=3) x v` — the reshaped topic as the left operand
        // of the expression that follows.
        if matches!(self.peek(), Some(Token::SlashSpace { before: true }))
            || matches!(
                self.peek(),
                Some(Token::Name { text, quoted: false, .. }) if arith_word(text).is_some()
            )
        {
            let left = Operand::Piped {
                expr: Box::new(Operand::Topic),
                commands: vec![Command::Func(call)],
            };
            let left = self.multiplicative_from(left)?;
            return Ok(Command::Expr(self.additive_from(left)?));
        }
        Ok(Command::Func(call))
    }

    /// Whether the constructor at the head (`#(` or `%(`) holds a
    /// projection item — `:name`, `::prop`, the rest `:*` — anywhere
    /// among its items (ruling 2026-11-05: one such item makes the
    /// structure the projector on the topic whatever stands first,
    /// `| #(BETR801 = :station_antwerp; :*)`), so it is the
    /// projector rather than a literal (a literal's items are rows or
    /// values, none of them a bare projection).
    fn projector_items_ahead(&self) -> bool {
        if !matches!(self.toks.get(self.pos + 1), Some(Token::LParen)) {
            return false;
        }
        let mut depth = 0usize;
        let mut at_item = true;
        let mut k = self.pos + 2;
        while let Some(t) = self.toks.get(k) {
            match t {
                Token::LParen | Token::LBracket => {
                    depth += 1;
                    at_item = false;
                }
                Token::RParen | Token::RBracket => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                    at_item = false;
                }
                Token::Semi | Token::Comma if depth == 0 => at_item = true,
                Token::Field | Token::ColonColon if depth == 0 && at_item => return true,
                _ => at_item = false,
            }
            k += 1;
        }
        false
    }

    /// A table row's items after its `%(`, through the `)`: each
    /// positional or `name = value`, `;` between them.
    fn record_row(&mut self) -> Result<Vec<RowItem>> {
        let mut items: Vec<RowItem> = Vec::new();
        loop {
            if matches!(self.peek(), Some(Token::RParen)) {
                self.pos += 1;
                break;
            }
            let name = match (self.peek(), self.toks.get(self.pos + 1)) {
                (Some(Token::Name { text, quoted, .. }), Some(Token::Eq)) => {
                    // a quoted key stays text where a bare one reads
                    // as the literal it spells
                    let key = RowKey {
                        text: text.clone(),
                        quoted: *quoted,
                    };
                    self.pos += 2;
                    Some(key)
                }
                _ => None,
            };
            // `price<float> = 5` — the declared field: the value
            // typed by the key's trait
            let typed = if name.is_none() {
                self.typed_key()?
            } else {
                None
            };
            let mut item = self.additive()?;
            if let Some(key) = &name {
                item = match value_in_unit(&key.written(), Arg::Expr(item))? {
                    Arg::Expr(e) => e,
                    _ => unreachable!("an expression stays one"),
                };
            }
            let name = match typed {
                Some((key, typing)) => {
                    item = Operand::Typed {
                        inner: Box::new(item),
                        typing,
                    };
                    Some(RowKey::bare(key))
                }
                None => name,
            };
            // `#($.h...)` — the spread: the projectors a held list
            // holds, each its own column (spec: Projectors, draft 166)
            if name.is_none()
                && let Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }) = self.peek()
                && text == "..."
            {
                self.pos += 1;
                item = Operand::Spread(Box::new(item));
            }
            items.push((name, item));
            match self.peek() {
                Some(Token::Comma | Token::Semi) => self.pos += 1,
                Some(Token::RParen) => {}
                _ => {
                    if let Some(e) = self.foreign_arithmetic() {
                        return Err(e);
                    }
                    return Err(QuarbError::parse(
                        "a table row separates its items with ';': %(\"Braund\"; 22)",
                    ));
                }
            }
        }
        // A positional item that is an accessor is named by it, as the
        // record constructor names it: `%($.Sex)` is `%(Sex = $.Sex)`
        // in a row as in a command — one constructor, one naming rule
        // (finding 2026-11-05). Literals stay positional.
        for (name, item) in items.iter_mut() {
            if name.is_none() {
                *name = crate::syntax::ast::auto_field_name(item).map(RowKey::bare);
            }
        }
        Ok(items)
    }

    /// `#(:A; :B)` / `#(:A; :B; -i=:A)` after the glued colon (spec:
    /// Projectors; The Table, "The index"): the columns of the table
    /// shape as a record row reads them, and the index option naming
    /// one of them, a projector typed or not.
    fn shape_columns(&mut self) -> Result<ProjShape> {
        self.shape_columns_in(false)
    }

    /// [`Self::shape_columns`], `head` saying that the shape stands
    /// in head position: each item's value then does (see `head_at`).
    fn shape_columns_in(&mut self, head: bool) -> Result<ProjShape> {
        let mut items: Vec<(Option<String>, Operand)> = Vec::new();
        let mut index: Option<Box<Operand>> = None;
        let mut autoindex = false;
        let mut casts: Vec<Operand> = Vec::new();
        loop {
            if matches!(self.peek(), Some(Token::RParen)) {
                self.pos += 1;
                break;
            }
            if let Some(opt) = self.option_item() {
                // `-c|--cast=:col<type>` (ruling 2026-11-06): the column
                // cast after the build, as the pipe form takes it
                if matches!(opt.as_str(), "--cast" | "-c") {
                    self.pos += if opt.starts_with("--") { 2 } else { 1 };
                    if !matches!(self.peek(), Some(Token::OptEq)) {
                        return Err(QuarbError::parse(
                            "'-c=:col<type>' names the column cast and its type",
                        ));
                    }
                    self.pos += 1;
                    let mut op = if matches!(self.peek(), Some(Token::LParen)) {
                        self.projector_list()?
                    } else {
                        self.unary()?
                    };
                    head_projections(&mut op);
                    if let Operand::List(items) = &mut op {
                        for item in items.iter_mut() {
                            head_projections(item);
                        }
                    }
                    let typed = |v: &Value| {
                        matches!(
                            v,
                            Value::Projection {
                                typing: Some(_),
                                ..
                            }
                        )
                    };
                    let good = match &op {
                        Operand::Lit(v @ Value::Projection { .. }) => typed(v),
                        Operand::Lit(Value::List(items)) => {
                            !items.is_empty() && items.iter().all(typed)
                        }
                        Operand::List(items) => {
                            !items.is_empty()
                                && items
                                    .iter()
                                    .all(|i| matches!(i, Operand::Lit(v) if typed(v)))
                        }
                        Operand::Lit(_) => false,
                        _ => true,
                    };
                    if !good {
                        return Err(QuarbError::parse(
                            "'-c=…' casts a column to a type, a typed projector or a list of them: -c=:year<int>, -c=(:year<int>; :price<float>)",
                        ));
                    }
                    casts.push(op);
                    match self.peek() {
                        Some(Token::Comma | Token::Semi) => self.pos += 1,
                        Some(Token::RParen) => {}
                        _ => {
                            return Err(QuarbError::parse(
                                "the table shape separates its items with ';': t:#(:A; :B)",
                            ));
                        }
                    }
                    continue;
                }
                // `-a|--autoindex` (ruling 2026-11-06): a flag, the
                // rows' ordinals prepended as the index
                if matches!(opt.as_str(), "--autoindex" | "-a") {
                    self.pos += if opt.starts_with("--") { 2 } else { 1 };
                    if matches!(self.peek(), Some(Token::OptEq)) {
                        return Err(QuarbError::parse(
                            "'-a' takes no value: it prepends the rows' ordinals as the index; --start or --step is the command's, '| autoindex(--start=0)'",
                        ));
                    }
                    autoindex = true;
                    match self.peek() {
                        Some(Token::Comma | Token::Semi) => self.pos += 1,
                        Some(Token::RParen) => {}
                        _ => {
                            return Err(QuarbError::parse(
                                "the table shape separates its items with ';': t:#(:A; :B)",
                            ));
                        }
                    }
                    continue;
                }
                if !matches!(opt.as_str(), "--index" | "-i") {
                    return Err(QuarbError::parse(format!(
                        "the table shape takes the options '--index=:col' ('-i=:col'), '--autoindex' ('-a') and '--cast=:col<type>' ('-c=…'); '{opt}' given"
                    )));
                }
                self.pos += if opt.starts_with("--") { 2 } else { 1 };
                if !matches!(self.peek(), Some(Token::OptEq)) {
                    return Err(QuarbError::parse(
                        "'--index' names the index column: '#(:A; :B; -i=:A)'",
                    ));
                }
                self.pos += 1;
                let mut op = if matches!(self.peek(), Some(Token::LParen)) {
                    self.projector_list()?
                } else {
                    self.unary()?
                };
                head_projections(&mut op);
                // repeated: the levels gathered in the order written
                index = Some(Box::new(match (index.take(), op) {
                    (Some(have), Operand::Lit(more)) if matches!(*have, Operand::Lit(_)) => {
                        let Operand::Lit(have) = *have else {
                            unreachable!()
                        };
                        let mut levels: Vec<Value> = match have {
                            Value::List(l) => l.to_vec(),
                            one => vec![one],
                        };
                        match more {
                            Value::List(l) => levels.extend(l.iter().cloned()),
                            one => levels.push(one),
                        }
                        Operand::Lit(Value::list(levels))
                    }
                    (Some(_), _) => {
                        return Err(QuarbError::parse(
                            "'-i' written twice mixes a computed index with a written one: write the levels as one list, -i=(:a; :b)",
                        ));
                    }
                    (None, op) => op,
                }));
            } else if let Some((name, list, width)) = self.minus_item_ahead() {
                // `-:Cabin` — the column the star leaves out (ruling
                // AS144)
                self.pos += width;
                items.push((None, Operand::MinusItem { name, list }));
            } else {
                let name = match (self.peek(), self.toks.get(self.pos + 1)) {
                    (Some(Token::Name { text, .. }), Some(Token::Eq)) => {
                        let key = text.clone();
                        self.pos += 2;
                        Some(key)
                    }
                    _ => None,
                };
                let mut item = match &name {
                    // a named item's value is written as a record
                    // field's is (spec: Projection by the Glued Colon,
                    // draft 285): it runs to its semicolon or to the
                    // closing parenthesis, `over35 = :Age > 35`,
                    // `c = :b ?? "none"`, `x = :a > 1 ? "y" : "n"`.
                    // What ends at the arithmetic level is read there
                    // as before, so nothing that parsed reads anew.
                    Some(_) => {
                        let save = self.checkpoint();
                        match self.in_head(head, Self::additive) {
                            Ok(item)
                                if matches!(
                                    self.peek(),
                                    Some(Token::Comma | Token::Semi | Token::RParen)
                                ) =>
                            {
                                item
                            }
                            _ => {
                                self.rewind(&save);
                                match self.field_value(head)? {
                                    Arg::Expr(e) => e,
                                    Arg::Lit(v) => Operand::Lit(v),
                                    _ => {
                                        return Err(QuarbError::parse(
                                            "a named item of the table shape takes a value on the right of '=': t:#(:Age; over35 = :Age > 35)",
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    None => self.in_head(head, Self::additive)?,
                };
                if name.is_none()
                    && let Some(Token::Name {
                        text,
                        quoted: false,
                        glued: true,
                    }) = self.peek()
                    && text == "..."
                {
                    self.pos += 1;
                    item = Operand::Spread(Box::new(item));
                }
                items.push((name, item));
            }
            match self.peek() {
                Some(Token::Comma | Token::Semi) => self.pos += 1,
                Some(Token::RParen) => {}
                _ => {
                    return Err(QuarbError::parse(
                        "the table shape separates its items with ';': t:#(:A; :B)",
                    ));
                }
            }
        }
        // a minus item narrows the star and is refused where none
        // stands (spec: Projection by the Glued Colon)
        if let Some(k) = items.iter().find_map(|(_, o)| match o {
            Operand::MinusItem { .. } => Some(crate::syntax::unparse::operand_text(o)),
            _ => None,
        }) && !items.iter().any(|(n, o)| n.is_none() && is_rest_item(o))
        {
            return Err(QuarbError::parse(format!(
                "'{k}' leaves a column out of ':*', and this table shape has no ':*': t:#(:*; {k})"
            )));
        }
        Ok(ProjShape::Columns {
            items,
            index,
            autoindex,
            casts,
        })
    }

    /// `@%(…)` after its `@%`: the table literal's shape read as a
    /// record array — the header required, every row a record.
    fn record_array(&mut self) -> Result<Operand> {
        let Operand::Table {
            header,
            rows,
            levels,
            ..
        } = self.table_literal()?
        else {
            unreachable!("the table literal parses to a table operand")
        };
        if levels {
            return Err(QuarbError::parse(
                "a record array's header names the fields of its records, and a path of levels \
                 (bar:A) names a column of a table: write the table, #(@(bar:A; …); …), or \
                 quote the name, \"bar:A\"",
            ));
        }
        let Some(header) = header else {
            return Err(QuarbError::parse(
                "the record array opens with its header list: @%(@(name; age); %(\"Tolstoy\"; 82))",
            ));
        };
        let rows = rows
            .into_iter()
            .map(|row| match row {
                TableRow::Record(items) => items,
                TableRow::List(items) => items.into_iter().map(|e| (None, e)).collect(),
            })
            .collect();
        Ok(Operand::RecordArray { header, rows })
    }

    /// One index inside a value's brackets (spec: Indexing a Value,
    /// draft 166): an ordinal, a range (`a..b`, `..n`, `n..`), a
    /// quoted column name, an expression of literals and registers
    /// (`[@(2; 4)]`, `[$.pos]`), or else a CONDITION, as the brackets
    /// on a path step read it: `t[:A > 0]`, `v[$_ > 2]`, `t[nulls = 0]`.
    fn index_spec(&mut self) -> Result<IndexSpec> {
        let start = self.pos;
        let start_mark = self.checkpoint();
        let ends =
            |p: &Self| matches!(p.peek(), Some(Token::RBracket | Token::Semi | Token::Comma));
        // `v[<_h>]` — a unit in its trait brackets, alone: the items
        // of that dimension (ruling 2026-11-21). A type or an offset
        // there is no condition on an item.
        if matches!(self.peek(), Some(Token::Lt { spaced: false, .. }))
            && let Some(typing) = self.typing_brackets()?
        {
            let Some(unit) = typing.unit() else {
                return Err(QuarbError::parse(format!(
                    "'[{}]': a trait in a value's brackets is a unit's, and keeps the items of \
                     its dimension ('[<_h>]')",
                    typing.spelling()
                )));
            };
            if !ends(self) {
                return Err(QuarbError::parse(format!(
                    "'[<_{unit}>' stands alone in a value's brackets: the items of that \
                     dimension; a condition on them is written out ('[$_ > 2_{unit}]')"
                )));
            }
            return Ok(IndexSpec::Unit(unit.to_string()));
        }
        // `[@(2; 4)]`, `[$.pos]` — an index read from an expression
        // of literals and registers, when it stands alone; and
        // arithmetic over them and over the thread's own counts
        // (`@_[$THREAD - 1]`, the previous thread's topic). An
        // arithmetic expression in a value's brackets is an ordinal
        // (ruling 2026-11-21: "simply generalize to allowing index
        // arithmetic in @_[$ORD - 1]", `$ORD` being the thread's
        // ordinal then, `$THREAD` now); a comparison or a boolean is
        // a condition, as it was. Until 0.73 `[$.k + 1]` was read as
        // a condition, true of every item, and a lone `$ord` too.
        // (`q(v[${$_}])`: an expansion there is filled like any
        // operand, and read as the ordinal or the condition it brings)
        let sigil = matches!(
            self.peek(),
            Some(Token::At | Token::Dollar | Token::Expansion(_))
        ) || (matches!(self.peek(), Some(Token::Amp))
            && matches!(
                self.toks.get(self.pos + 1),
                Some(Token::Field | Token::ColonColon | Token::ColonColonColon)
            ));
        // (`&::n` is read where an ordinal stands: in this reading
        // of the brackets, and in no bracket written inside it; the
        // single colon with it since the ampersand takes it, `v[&:n]`)
        let deref_stood = std::mem::replace(&mut self.deref_stands, true);
        let open = self.open_start_range();
        self.deref_stands = deref_stood;
        // `v[..($.n)]` — a range open at its start with a computed end
        if let Some(range) = open? {
            if !ends(self) {
                return Err(QuarbError::parse(
                    "brackets on a value close after one index or condition: ']'",
                ));
            }
            if !position_expr(&range) {
                return Err(range_reads_a_candidate(&range, None));
            }
            return Ok(IndexSpec::Expr(Box::new(range)));
        }
        let deref_stood = std::mem::replace(&mut self.deref_stands, true);
        let ordinal = self.additive();
        self.deref_stands = deref_stood;
        if let Ok(op) = ordinal
            && ends(self)
        {
            // a range with a computed bound, `v[1..($.n)]`,
            // `v[($.n)..]`: read by its bounds when the value is
            // indexed (a range written in numbers alone, `v[2..4]`,
            // `v[1..9..2]`, is read below)
            let lit = |b: &Option<Box<Operand>>| matches!(b.as_deref(), Some(Operand::Lit(_)));
            let computed_range = matches!(&op, Operand::Range { from, to, step }
                if !(lit(from) && lit(to) && (step.is_none() || lit(step))));
            if computed_range && !position_expr(&op) {
                return Err(range_reads_a_candidate(&op, None));
            }
            // (a negation is arithmetic too: `v[-$.k]` is the k-th
            // from the end, as `v[0 - $.k]` is and as `[-$THREAD]`
            // is at a step. It fell to the condition below, judged
            // once for its truth, and answered the value whole.)
            if (sigil || matches!(op, Operand::Arith { .. } | Operand::Neg(_)) || computed_range)
                && position_expr(&op)
            {
                return Ok(IndexSpec::Expr(Box::new(op)));
            }
        }
        self.rewind(&start_mark);
        let (text, quoted) = match self.peek() {
            Some(Token::Name { text, quoted, .. }) => (text.clone(), *quoted),
            _ => return self.index_condition(start),
        };
        self.pos += 1;
        if quoted && ends(self) {
            return Ok(IndexSpec::Name(text));
        }
        if quoted {
            return self.index_condition(start);
        }
        let closes = matches!(
            self.peek(),
            Some(Token::RBracket | Token::Semi | Token::Comma)
        );
        if closes {
            if let Ok(n) = text.parse::<i64>() {
                return Ok(IndexSpec::At(n));
            }
            // a number that is no integer is an ordinal still (ruling
            // 2026-11-24: a number picks where the ordinal equals
            // it): read where the value is indexed, a whole one the
            // item its integer names, one with a fraction no item.
            // (It was read as a condition, true once for the whole
            // value: `v[2.0]` answered `v`.)
            if text.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
                && let Ok(f) = text.parse::<f64>()
            {
                return Ok(IndexSpec::Expr(Box::new(Operand::Lit(Value::Float(f)))));
            }
            if let Some((a, b, stride)) = written_range(&text)? {
                return Ok(IndexSpec::Range(a, b, stride));
            }
            if text.contains("..") {
                return Err(QuarbError::parse(format!(
                    "'{text}' is not a range of ordinals"
                )));
            }
        }
        self.index_condition(start)
    }

    /// The condition in a value's brackets, read as a step's is
    /// (draft 166): `[:A > 0]`, `[$_ > 2]`, `[nulls = 0]`.
    fn index_condition(&mut self, start: usize) -> Result<IndexSpec> {
        self.pos = start;
        // (`&::n` stands where an ordinal stands and not in a
        // condition: the user took the condition case back the day he
        // gave it, 2026-11-24, "Yes, withdraw the condition case". A
        // bare `::n` in a condition on a value's items reads the
        // thread's node already, `v[$_ = ::n]`, so the form was a
        // second spelling of the same answer.)
        let expr = self.pred_or().map_err(|e| {
            // (the refusal of `&::n` in a condition says all there is
            // to say of these brackets)
            if e.to_string().contains("is read once for a value's brackets") {
                return e;
            }
            QuarbError::parse(format!(
                "brackets on a value hold an index — an ordinal ([2]), a range ([2..4], [..3]), a column name ([\"age\"]) — or a condition on its rows or items ([:A > 0], [$_ > 2]): {e}"
            ))
        })?;
        // the null default at the condition's own level, as a
        // step's bracket and a pipe read it
        let expr = self.coalesce_tail(expr)?;
        if !matches!(
            self.peek(),
            Some(Token::RBracket | Token::Semi | Token::Comma)
        ) {
            return Err(QuarbError::parse(
                "brackets on a value close after one index or condition: ']'",
            ));
        }
        Ok(IndexSpec::Cond(Box::new(expr)))
    }

    /// `-:Cabin` where an item of a projector starts (spec:
    /// Projection by the Glued Colon; the user's ruling AS144 of
    /// 2026-12-07): the name, where the reverse arrow's colon
    /// spelling stands before a name that ends the item. The
    /// cursor stays where it was.
    fn minus_item_ahead(&self) -> Option<(String, bool, usize)> {
        let Some(Token::ArrowIn { rounded: true }) = self.peek() else {
            return None;
        };
        let ends = |k: usize| {
            matches!(
                self.toks.get(self.pos + k),
                Some(Token::Comma | Token::Semi | Token::RParen)
            )
        };
        match (self.toks.get(self.pos + 1), self.toks.get(self.pos + 2)) {
            (Some(Token::Name { text, .. }), _) if ends(2) => Some((text.clone(), false, 2)),
            // `-:@tags`, `-:@"my tags"` — a list column, the list
            // sigil before its name as in its projector (spec: The
            // Table, "List columns")
            (
                Some(Token::At),
                Some(Token::Name {
                    text, glued: true, ..
                }),
            ) if ends(3) => Some((text.clone(), true, 3)),
            _ => None,
        }
    }

    fn record_args(&mut self) -> Result<FnCall> {
        self.record_args_in(false)
    }

    /// [`Self::record_args`], `head` saying that the record stands in
    /// head position: each field's value then does (see `head_at`).
    fn record_args_in(&mut self, head: bool) -> Result<FnCall> {
        self.expect(Token::LParen, "'(' after '%'")?;
        let mut args = Vec::new();
        if !matches!(self.peek(), Some(Token::RParen)) {
            loop {
                // `-:b` — the field the star leaves out (ruling AS144)
                if let Some((name, list, width)) = self.minus_item_ahead() {
                    self.pos += width;
                    args.push(Arg::Expr(Operand::MinusItem { name, list }));
                } else {
                    self.record_item(&mut args, true, head)?;
                }
                if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                    self.pos += 1;
                    // the trailing separator: the empty last field
                    if matches!(self.peek(), Some(Token::RParen)) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(Token::RParen, "')' to close the record")?;
        // a minus item narrows the star and is refused where none
        // stands (spec: Projection by the Glued Colon)
        if let Some((item, k)) = args.iter().find_map(|a| match a {
            Arg::Expr(o @ Operand::MinusItem { name, .. }) => {
                Some((crate::syntax::unparse::operand_text(o), name))
            }
            _ => None,
        }) && !args
            .iter()
            .any(|a| matches!(a, Arg::Expr(o) if is_rest_item(o)))
        {
            return Err(QuarbError::parse(format!(
                "'{item}' leaves a field out of ':*', and this record has no ':*' (r:%(:*; {item})); the reverse arrow as an item is written '<-{k}'"
            )));
        }
        Ok(FnCall {
            headless: false,
            name: "rec".to_string(),
            args,
        })
    }

    fn func_call(&mut self) -> Result<FnCall> {
        // `@| @` and `@| %` bare — the row and column readings of
        // the stream (spec: Command Libraries, "A library value").
        // `@| #(--width=n)` / `@| #(--header=list)` — the reshape of
        // the stream (a literal with rows heads an expression, taken
        // before this).
        if matches!(self.peek(), Some(Token::Hash))
            && (matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                || self.table_count_ahead())
        {
            return match self.table_command()? {
                Command::Func(call) => Ok(call),
                _ => Err(QuarbError::parse(
                    "after '@|' the table sigil takes an option: '@| #(--width=n)' lays the stream in rows of n, '@| #(--header=list)' names its columns",
                )),
            };
        }
        if let Some(sigil @ (Token::At | Token::Percent | Token::Hash)) = self.peek()
            && !matches!(
                self.toks.get(self.pos + 1),
                Some(Token::LParen | Token::Percent)
            )
            && !matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, .. }) if text == ".")
        {
            let name = match sigil {
                Token::At => "@",
                Token::Percent => "%",
                _ => "#",
            };
            self.pos += 1;
            return Ok(FnCall {
                headless: false,
                name: name.to_string(),
                args: Vec::new(),
            });
        }
        let name = match self.bump() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => text.clone(),
            // `| (/x[::n == (/a/)] | f)`: the parenthesis was read
            // as a regex literal's
            Some(Token::Regex(pat)) if swallowed_path(pat).is_some() => {
                return Err(QuarbError::parse(swallowed_path(pat).expect("asked above")));
            }
            _ => {
                return Err(QuarbError::parse("expected a command name after '|'"));
            }
        };
        // `ALIAS:name` — an environment command: the mount alias as
        // a prefix glued by a colon (the colon lexes as the field
        // token before a glued word).
        let name = match (self.peek(), self.toks.get(self.pos + 1)) {
            (
                Some(Token::Field | Token::Colon { spaced: false }),
                Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }),
            ) if is_word(&name) => {
                let full = format!("{name}:{text}");
                self.pos += 2;
                full
            }
            _ => name,
        };
        self.call_with_name(name)
    }

    /// The rest of a call once its name is read: the optional
    /// parentheses (operands, then the option segment) and the
    /// shape checks.
    fn call_with_name(&mut self, name: String) -> Result<FnCall> {
        let environment = crate::syntax::registry::split_env(&name).is_some();
        if !environment && let Some(pointer) = retired_command(&name) {
            return Err(QuarbError::parse(pointer));
        }
        // An alias is spelled canonical from here on (ruling
        // 2026-11-03, draft 204): its operands are read, checked and
        // refused under its command's name, and the evaluator meets
        // one name a command. The aliases are the inventory's
        // (ruling 2026-11-15).
        let name = crate::syntax::registry::canonical(&name).to_string();
        let mut args = Vec::new();
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            // The record-convention calls (`rec`, `record`)
            // take `key = value` items and `;` between them as the
            // sigil forms do.
            let convention = is_record_convention(&name);
            // The parentheses hold the command's operands and options: a bare
            // word among them is a string, not a command (the
            // record-convention calls take fields, which are
            // bodies like the sigil form's).
            let saved_depth = self.arg_depth;
            if !convention {
                self.arg_depth += 1;
            }
            let saved_keyed = self.keyed_args;
            self.keyed_args = crate::syntax::registry::known_keyed(&name);
            let saved_range = self.range_operands;
            self.range_operands = crate::syntax::registry::range_operand(&name);
            // `round(&::places)`: the dereferenced projection stands
            // among a call's operands, a value read once on the thread
            // (the user's ruling of 2026-12-08, AS171: "round(&::precision)
            // would dereference the projector to make it an operand").
            // A constructor's items are fields and take none.
            let stands = self.deref_stands || !convention;
            let deref_stood = std::mem::replace(&mut self.deref_stands, stands);
            let parsed = self.func_args(&name, convention, &mut args);
            self.deref_stands = deref_stood;
            self.range_operands = saved_range;
            self.keyed_args = saved_keyed;
            self.arg_depth = saved_depth;
            parsed?;
            self.expect(Token::RParen, "')' to close the command's operands")?;
        }
        self.finish_call(name, args)
    }

    /// The argument list of a call, up to (not including) its
    /// closing parenthesis.
    /// A bare compound unit as a command operand: an unquoted word
    /// joined to further words by `/` and `^` up to the `;`, `,` or
    /// `)`, taken as the unit's text (`km/h`, `m/s^2`, `V/A`,
    /// `kg*m/s^2` — the `*` rides inside the word). A single word,
    /// or anything else, is left to the ordinary operand reader.
    fn unit_operand(&mut self) -> Option<String> {
        let start = self.checkpoint();
        let mut text = match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if !text.starts_with('-') => text.clone(),
            _ => return None,
        };
        if !matches!(
            self.toks.get(self.pos + 1),
            Some(Token::Slash | Token::SlashSpace { .. } | Token::Caret)
        ) {
            return None;
        }
        self.pos += 1;
        loop {
            match self.peek() {
                // (a unit's slash may have white space after it:
                // `convert(km / h)` is no division of two words)
                Some(Token::Slash | Token::SlashSpace { .. }) => text.push('/'),
                Some(Token::Caret) => text.push('^'),
                Some(Token::Comma | Token::Semi | Token::RParen) => return Some(text),
                _ => {
                    self.rewind(&start);
                    return None;
                }
            }
            self.pos += 1;
            match self.peek() {
                Some(Token::Name {
                    text: word,
                    quoted: false,
                    ..
                }) => text.push_str(word),
                _ => {
                    self.rewind(&start);
                    return None;
                }
            }
            self.pos += 1;
        }
    }

    fn func_args(&mut self, name: &str, convention: bool, args: &mut Vec<Arg>) -> Result<()> {
        // `captures((/(?<year>\d{4})/))`, `captures(::pattern)`: the
        // pattern is a regex literal, or a text read from the data
        // (spec: commands, `captures`; the user's ruling AS165). The
        // literal is held apart from a text: a string literal is
        // never read as a regular expression, and is refused here
        // naming the literal, as is a literal that names no group,
        // whose answer would hold nothing.
        if name == "captures" {
            match self.peek() {
                Some(Token::Regex(pat)) => {
                    let pat = pat.clone();
                    let regex = Regex::new(&pat).map_err(|e| match swallowed_path(&pat) {
                        Some(why) => QuarbError::parse(why),
                        None => {
                            QuarbError::parse(format!("bad regex '/{pat}/': {}", regex_reason(&e)))
                        }
                    })?;
                    if regex.capture_names().flatten().next().is_none() {
                        return Err(QuarbError::parse(format!(
                            "'captures({})' answers the pattern's named groups as a record, \
                             and this pattern names none: name a group, '(?<name>…)'",
                            crate::syntax::unparse::regex_literal(&pat, false)
                        )));
                    }
                    self.pos += 1;
                    args.push(Arg::Named {
                        name: "regex".to_string(),
                        value: Value::Str(pat),
                    });
                }
                Some(Token::RParen) => {}
                _ => {
                    let arg = self.field_arg()?;
                    if let Arg::Lit(v) | Arg::Expr(Operand::Lit(v)) = &arg {
                        return Err(QuarbError::parse(format!(
                            "'captures({})': a literal is never read as a regular expression \
                             but the regex literal, written with its own parentheses, \
                             'captures((/(?<name>…)/))'; a pattern read from the data is \
                             'captures(::pattern)'",
                            v.to_quarb()
                        )));
                    }
                    args.push(arg);
                }
            }
            return Ok(());
        }
        // `rename(fare = :Fare; cls = :Pclass)`: its items are written
        // as a constructor's are, a name bound to a column's read
        // (spec: commands, `rename`; the user's ruling AS167). They
        // are held by the record's convention, the name then the read.
        if name == "rename" {
            if !matches!(self.peek(), Some(Token::RParen)) {
                loop {
                    self.record_item(args, true, false)?;
                    if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                        self.pos += 1;
                        if matches!(self.peek(), Some(Token::RParen)) {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            return Ok(());
        }
        {
            if !matches!(self.peek(), Some(Token::RParen)) {
                loop {
                    // The option segment: the last `;`-field, opened
                    // by a dash-led word, `--` or the void `-=`; it
                    // runs to the closing parenthesis. The trailing
                    // separator closes the operands with an empty
                    // field instead, and a dash-led operand keeps its
                    // reading: `f(--author;)` (draft 164).
                    // `edges(--road; --weight=km)`: the undirected step
                    // is the collecting operand (spec: The graph as a
                    // table), read before the option segment; `--weight`
                    // alone is an option of `edges`.
                    if (name == "edges" || name.starts_with("graph:"))
                        && args.is_empty()
                        && let Some(Token::DashDash) = self.peek()
                        && let Some(matcher) = match self.toks.get(self.pos + 1) {
                            Some(Token::Name {
                                text,
                                quoted: false,
                                glued: true,
                            }) if text == "*" => Some(Matcher::Any),
                            Some(Token::Name {
                                text,
                                quoted: false,
                                glued: true,
                                // an option the command's row declares
                                // is the option (`--harmonic`, `--edges`,
                                // `--coefficient` were read as steps: a
                                // list written here had drifted from the
                                // inventory)
                            }) if !crate::syntax::man::declares_long(
                                name,
                                &format!("--{text}"),
                            ) =>
                            {
                                Some(Matcher::Name(text.clone()))
                            }
                            _ => None,
                        }
                    {
                        self.pos += 2;
                        // the step takes a walk's traits and predicates
                        // (spec: The graph library, draft.191)
                        let traits = self.group_traits()?;
                        let predicates = self.group_predicates()?;
                        args.push(Arg::Expr(Operand::Rel {
                            steps: vec![PathElem::Step(Step {
                                axis: Axis::BothLink,
                                matcher,
                                labels: Vec::new(),
                                traits,
                                predicates,
                                rounded: false,
                            })],
                            projection: None,
                            anchor: Anchor::Current,
                        }));
                        if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                            self.pos += 1;
                            if matches!(self.peek(), Some(Token::RParen)) {
                                break;
                            }
                            continue;
                        }
                        break;
                    }
                    // `;;` opens the option segment (spec: Options,
                    // draft 203): `zstd(file;; -9)` — the operands end
                    // at it and every token after it is an option, a
                    // numeric one included; with nothing after it the
                    // operands simply end. (The loop consumed one `;`
                    // as the separator; a second stands here.)
                    if matches!(self.peek(), Some(Token::Semi)) {
                        self.pos += 1;
                        if matches!(self.peek(), Some(Token::Semi)) {
                            self.pos += 1;
                        }
                        if matches!(self.peek(), Some(Token::RParen)) {
                            break;
                        }
                        self.option_segment(name, args)?;
                        break;
                    }
                    if self.option_ahead() && !self.trailing_separator_ahead() {
                        self.option_segment(name, args)?;
                        break;
                    }
                    if convention {
                        self.record_item(args, true, false)?;
                    } else if name == "csv"
                        && args.is_empty()
                        && let Some(Token::Name {
                            text, quoted: true, ..
                        }) = self.peek()
                    {
                        // `csv(";"; year; title)`: a quoted first
                        // argument is the delimiter; bare words are
                        // columns. Carried as `delimiter=X`.
                        let delimiter = match text.as_str() {
                            "comma" => ",".to_string(),
                            "semicolon" => ";".to_string(),
                            "tab" => "\t".to_string(),
                            "pipe" => "|".to_string(),
                            t if t.chars().count() == 1 && t.is_ascii() => t.to_string(),
                            _ => {
                                return Err(QuarbError::parse(format!(
                                    "csv takes one delimiter first: csv(\";\"), csv(\"tab\") \
                                     — not {text:?}"
                                )));
                            }
                        };
                        args.push(Arg::Named {
                            name: "delimiter".into(),
                            value: Value::Str(delimiter.to_string()),
                        });
                        self.pos += 1;
                    } else if name == "tree"
                        && matches!(self.peek(), Some(Token::Percent))
                        && matches!(
                            self.toks.get(self.pos + 1),
                            Some(Token::Comma | Token::Semi | Token::RParen)
                        )
                    {
                        // `tree(%)` is retired (draft 164, the one
                        // option rule): the properties record is the
                        // switch.
                        return Err(QuarbError::parse(
                            "'%' is retired as tree's operand: write --record or -r for the properties record",
                        ));
                    } else if name == "pivot"
                        && args.is_empty()
                        && matches!(self.peek(), Some(Token::LParen))
                    {
                        // `pivot((:A; :B); C; D)` — a projector list as
                        // the row key (spec: Tables and Reshapes, draft
                        // 166): the result indexed by it
                        match self.projector_list()? {
                            Operand::Lit(v) => args.push(Arg::Lit(v)),
                            other => args.push(Arg::Expr(other)),
                        }
                    } else if name == "map" && args.is_empty() {
                        // `map(round(3))`, `map(?? 0)`, `map(+ 3)`,
                        // `map(3 + $_)`: the argument is a COMMAND, read
                        // as if a pipe preceded it, the parentheses a
                        // subcontext with the cell as topic; the pipe
                        // may be written (`map(| round(3))`), same
                        // meaning (spec: The Table, "Mapping over the
                        // cells").
                        if matches!(self.peek(), Some(Token::Pipe)) {
                            self.pos += 1;
                        }
                        let saved_depth = self.arg_depth;
                        self.arg_depth = 0;
                        // `map(<int>; --to=:A)`: a trait as the body
                        // redeclares (spec: The Table, draft 166)
                        if matches!(self.peek(), Some(Token::Lt { spaced: false, .. }))
                            && let Some(typing) = self.typing_brackets()?
                        {
                            self.arg_depth = saved_depth;
                            args.push(Arg::Expr(Operand::Typed {
                                inner: Box::new(Operand::Topic),
                                typing,
                            }));
                        } else {
                            let parsed = (|| {
                                let mut commands = Vec::new();
                                // `map(&$.f)`: the held quarq spliced
                                if matches!(self.peek(), Some(Token::Amp)) {
                                    self.invoke_inline_fragment("|", &mut commands)?;
                                } else {
                                    commands.push(self.inline_command()?);
                                }
                                commands.extend(self.inline_pipe_tail()?);
                                Ok::<_, QuarbError>(commands)
                            })();
                            self.arg_depth = saved_depth;
                            let commands = parsed?;
                            args.push(Arg::Expr(Operand::Piped {
                                expr: Box::new(Operand::Seed),
                                commands,
                            }));
                        }
                    } else if matches!(
                        name,
                        "convert" | "unit" | "magnitude" | "exchange" | "dimension"
                    ) && let Some(unit) = self.unit_operand()
                    {
                        // `convert(km/h)`, `unit(m/s^2)`: a bare compound
                        // unit is one operand, the literal's unit grammar
                        // (spec: Quantity Commands).
                        args.push(Arg::Lit(Value::Str(unit)));
                    } else {
                        // A regex literal is a pattern and no value
                        // (the user's rulings AS228 and AS235 of
                        // 2026-12-10): as an operand it stands in
                        // `captures` alone, read above. Anywhere else
                        // the refusal names what the command takes.
                        // (`split((/x/i))` took the literal's source
                        // for the separator's text.)
                        if let Some(Token::Regex(pat)) = self.peek() {
                            let operands = args
                                .iter()
                                .filter(|a| !matches!(a, Arg::Opt { .. }))
                                .count();
                            return Err(QuarbError::parse(regex_as_operand(name, operands, pat)));
                        }
                        args.push(self.field_arg()?);
                    }
                    // `;` is the operand separator; `,` is sugar
                    // (spaced, so the decimal comma stays a number).
                    // Trailing, it is the empty last field.
                    if matches!(self.peek(), Some(Token::Comma | Token::Semi)) {
                        self.pos += 1;
                        if matches!(self.peek(), Some(Token::RParen)) {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether an option opens here: a dash-led word (`-i`, `-n`),
    /// `--` glued to a word (`--locale`), or the void option `-=`.
    /// A dash before a digit, `$` or a sigil stays minus.
    fn option_ahead(&self) -> bool {
        match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                lexer::is_option_word(text)
                    || (text == "-" && matches!(self.toks.get(self.pos + 1), Some(Token::OptEq)))
            }
            Some(Token::DashDash) => matches!(
                self.toks.get(self.pos + 1),
                Some(Token::Name {
                    quoted: false,
                    glued: true,
                    ..
                }) | Some(Token::OptEq)
            ),
            _ => false,
        }
    }

    /// The closing parenthesis of a group. A correlation met there is
    /// told where it stands (the review of 2026-11-26, B5: it was
    /// "expected ')' to close a group", and an article built a
    /// section on the refusal).
    fn close_group(&mut self) -> Result<()> {
        if matches!(self.peek(), Some(Token::Correlate)) {
            return Err(QuarbError::parse(
                "a correlation stands at the top of a query, not inside parentheses: write \
                 the join as the stream, 'A <=> B[::x = $$0::x] @| count', or read the table \
                 it saved",
            ));
        }
        self.expect(Token::RParen, "')' to close a group")?;
        Ok(())
    }

    /// The option segment of a simple command: whitespace-separated
    /// options in shell spelling, `=` binding a value (read as an
    /// operand reads: a bare word is a string). Once entered, every
    /// dash token is an option (`-9`); a `;` after it is refused,
    /// since the options stand last.
    fn option_segment(&mut self, command: &str, args: &mut Vec<Arg>) -> Result<()> {
        let saved_depth = self.arg_depth;
        self.arg_depth += 1;
        let parsed = self.option_items(command, args);
        self.arg_depth = saved_depth;
        parsed
    }

    fn option_items(&mut self, command: &str, args: &mut Vec<Arg>) -> Result<()> {
        loop {
            let name = match self.peek() {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.starts_with('-') => {
                    let t = text.clone();
                    self.pos += 1;
                    // Short switches bundle as the shell bundles them
                    // (draft 164): `-tp` is `-t -p`, in either order;
                    // the last letter keeps the `=value` that follows,
                    // the others take none. Digits never bundle (`-9`
                    // stays the numeric flag), long options never
                    // bundle, and an environment callee's options are
                    // its own to read.
                    let letters: Vec<char> = t[1..].chars().collect();
                    if letters.len() >= 2
                        && letters.iter().all(|c| c.is_alphabetic())
                        && crate::syntax::registry::split_env(command).is_none()
                        && let Some(opts) = crate::syntax::man::options_of(command)
                    {
                        // Under the signature notation the row lists
                        // the letters; one valued switch per bundle,
                        // at its tail (draft 203).
                        for (i, c) in letters.iter().enumerate() {
                            let short = format!("-{c}");
                            let Some(spec) = opts.iter().find(|o| o.answers_to(&short)) else {
                                let shorts: Vec<&str> =
                                    opts.iter().filter_map(|o| o.short.as_deref()).collect();
                                return Err(QuarbError::parse(format!(
                                    "'{short}' in '{t}' is no switch of '{command}' (its short switches: {})",
                                    if shorts.is_empty() {
                                        "none".to_string()
                                    } else {
                                        shorts.join(" ")
                                    }
                                )));
                            };
                            if spec.value.is_some() && i + 1 != letters.len() {
                                return Err(QuarbError::parse(format!(
                                    "'{short}' in '{t}' takes a value and stands last in a bundle: '{short}={}' after the switches",
                                    spec.value.as_deref().unwrap_or("value")
                                )));
                            }
                        }
                        for c in &letters[..letters.len() - 1] {
                            args.push(Arg::Opt {
                                name: format!("-{c}"),
                                value: None,
                            });
                        }
                        format!("-{}", letters[letters.len() - 1])
                    } else if letters.len() >= 2
                        && letters.iter().all(|c| c.is_alphabetic())
                        && crate::syntax::registry::split_env(command).is_none()
                    {
                        // No row lists the letters: nothing bundles
                        // but a reducer's `-o`.
                        let takes_of = crate::syntax::registry::takes_of(command);
                        for c in &letters {
                            let short = format!("-{c}");
                            if !(takes_of && short == "-o") {
                                return Err(QuarbError::parse(format!(
                                    "'{short}' in '{t}' is no switch of '{command}' (its short switches: {})",
                                    if takes_of { "-o" } else { "none" }
                                )));
                            }
                        }
                        for c in &letters[..letters.len() - 1] {
                            args.push(Arg::Opt {
                                name: format!("-{c}"),
                                value: None,
                            });
                        }
                        format!("-{}", letters[letters.len() - 1])
                    } else {
                        t
                    }
                }
                Some(Token::DashDash) => {
                    self.pos += 1;
                    match self.peek() {
                        Some(Token::Name {
                            text,
                            quoted: false,
                            glued: true,
                        }) => {
                            let t = format!("--{text}");
                            self.pos += 1;
                            t
                        }
                        _ => "--".to_string(),
                    }
                }
                Some(Token::RParen) => return Ok(()),
                Some(Token::Comma | Token::Semi) => {
                    // an option after the separator: the two are
                    // options both, and stand last as they are (the
                    // review of 2026-11-26, B9)
                    self.pos += 1;
                    let option_next = self.option_ahead();
                    self.pos -= 1;
                    if option_next {
                        return Err(QuarbError::parse(format!(
                            "the options of '{command}' are separated by a space, as in the \
                             shell, and take no ';' between them: \
                             '{command}(-opt --opt=value)'"
                        )));
                    }
                    return Err(QuarbError::parse(format!(
                        "the options of '{command}' stand last: write the operands before the \
                         option segment, '{command}(operand; …; -opt --opt=value)'"
                    )));
                }
                _ => {
                    return Err(QuarbError::parse(format!(
                        "in the option segment of '{command}' every token is an option spelled \
                         as in the shell ('-i', '--name=value'); an operand stands before the segment"
                    )));
                }
            };
            let value = if matches!(self.peek(), Some(Token::OptEq)) {
                self.pos += 1;
                // The void option `-=` is retired (draft 203): `;;`
                // opens the segment.
                if name == "-" {
                    return Err(QuarbError::parse(format!(
                        "the void option '-=' is retired: write ';;' before the option \
                         segment of '{command}' ('{command}(a;; -9)')"
                    )));
                }
                // One value, as an operand reads (spec: Options): a
                // bare word a string, a sigil an expression, a
                // compound one whole (`--of=:price * :qty`,
                // `--to="2000-01-01T" ++ $-::dep`), a parenthesised
                // one a group; the next option's dash ends it. `map`
                // alone reads `--to=` as the cells to map.
                // `--by=(:Sex; :Pclass)` — the key columns as a tuple
                // of projectors (ruling 2026-11-05), as `-i=(:a; :b)`
                // names an index
                if matches!(self.peek(), Some(Token::LParen)) && self.option_tuple_ahead() {
                    Some(self.option_tuple()?)
                } else if names_a_part(command)
                    && name == "--to"
                    && matches!(self.peek(), Some(Token::LBracket))
                {
                    // `--to=[rows]`, `--to=[rows]:col` — the value
                    // index of the structure names the cells mapped
                    self.pos += 1;
                    let mut coords = vec![self.index_spec()?];
                    while matches!(self.peek(), Some(Token::Semi | Token::Comma)) {
                        self.pos += 1;
                        coords.push(self.index_spec()?);
                    }
                    self.expect(Token::RBracket, "']' to close the index of --to")?;
                    let (rows, cols) = match coords.len() {
                        1 => (coords.pop().unwrap(), None),
                        2 => {
                            let c = coords.pop().unwrap();
                            (coords.pop().unwrap(), Some(c))
                        }
                        _ => (IndexSpec::Coords(coords), None),
                    };
                    let mut o = Operand::Index {
                        base: Box::new(Operand::Topic),
                        rows,
                        cols,
                    };
                    if let (Some(Token::Field), Some(Token::Name { text, .. })) =
                        (self.peek(), self.toks.get(self.pos + 1))
                    {
                        let name = text.clone();
                        self.pos += 2;
                        o = Operand::Field {
                            base: Box::new(o),
                            name,
                            bare: false,
                        };
                    }
                    Some(o)
                } else if names_a_part(command)
                    && name == "--to"
                    && matches!(self.peek(), Some(Token::LParen))
                {
                    // `--to=(:a; :b)` — a parenthesised projection
                    // list names several columns
                    self.pos += 1;
                    let mut items = Vec::new();
                    loop {
                        items.push(self.unary()?);
                        match self.peek() {
                            Some(Token::Semi | Token::Comma) => self.pos += 1,
                            _ => break,
                        }
                    }
                    self.expect(Token::RParen, "')' to close the column list of --to")?;
                    Some(Operand::List(items))
                } else {
                    let outer = (self.in_option_value, self.option_value_from);
                    self.in_option_value = true;
                    self.option_value_from = self.pos;
                    let v = self.cond_expr();
                    (self.in_option_value, self.option_value_from) = outer;
                    Some(v?)
                }
            } else {
                None
            };
            if name == "-" {
                return Err(QuarbError::parse(format!(
                    "a lone '-' in the option segment of '{command}' is no option; a numeric \
                     option follows ';;' ('{command}(a;; -9)')"
                )));
            }
            // an option that takes one value, written twice, is refused
            // (ruling 2026-11-06); a many-valued one gathers its repeats
            // (the short and the long spelling are one option: the
            // review's row, `pretty(-p=1 --precision=4)` took the first
            // and `--precision` twice refused)
            let same_option = |other: &str| {
                other == name
                    || crate::syntax::man::options_of(command).is_some_and(|opts| {
                        opts.iter()
                            .any(|o| o.answers_to(other) && o.answers_to(&name))
                    })
            };
            if !many_valued(command, &name)
                && let Some(first) = args.iter().find_map(|a| match a {
                    Arg::Opt { name: n, .. } if same_option(n) => Some(n.clone()),
                    _ => None,
                })
            {
                let spelled = if first == name {
                    format!("'{name}' takes one value, and is written twice")
                } else {
                    format!(
                        "'{first}' and '{name}' are one option, which takes one value, and it \
                         is written twice"
                    )
                };
                return Err(QuarbError::parse(format!(
                    "{spelled} in '{command}'; an option that takes several takes them as a list: in parentheses (--x=(a; b)), as @(a; b) or any expression answering one, or the option repeated"
                )));
            }
            args.push(Arg::Opt { name, value });
        }
    }

    /// A parsed call's shape checks.
    fn finish_call(&mut self, name: String, mut args: Vec<Arg>) -> Result<FnCall> {
        let mut by_row = false;
        // Under the signature notation (draft 203) the row is the
        // one source: an option outside it is refused by name, a
        // valued option needs its value and a switch takes none, a
        // required valued option must be written, and every short
        // spelling is canonicalised to its long name so the readers
        // see one spelling.
        if crate::syntax::registry::split_env(&name).is_none()
            && let Some(opts) = crate::syntax::man::options_of(&name)
        {
            let signature = crate::syntax::man::synopsis(&name).unwrap_or_default();
            let mut present: Vec<&str> = Vec::new();
            for arg in &mut args {
                let Arg::Opt { name: opt, value } = arg else {
                    continue;
                };
                // a column scope (`--null:Price`) rides on the name;
                // `clean` reads it on its reading options, no other
                // command takes one
                let (base, scope) = split_option_scope(opt);
                let (base, scope) = (base.to_string(), scope.map(str::to_string));
                if scope.is_some()
                    && !(name == "clean"
                        && matches!(base.as_str(), "--null" | "--locale" | "--unit"))
                {
                    return Err(QuarbError::parse(format!(
                        "'{name}' takes no column scope on '{base}' ('{opt}' given); the signature: {signature}"
                    )));
                }
                let Some(spec) = opts.iter().find(|o| o.answers_to(&base)) else {
                    return Err(QuarbError::parse(format!(
                        "'{name}' has no option '{opt}'; the signature: {signature}"
                    )));
                };
                match (&spec.value, value.is_some()) {
                    // `--slugs[=sep]`: bare is the switch
                    (Some(_), false) if spec.bare => {}
                    (Some(placeholder), false) => {
                        return Err(QuarbError::parse(format!(
                            "option '{opt}' of '{name}' takes a value ('{opt}={placeholder}'); the signature: {signature}"
                        )));
                    }
                    (None, true) => {
                        return Err(QuarbError::parse(format!(
                            "option '{opt}' of '{name}' is a switch and takes no value; the signature: {signature}"
                        )));
                    }
                    _ => {}
                }
                if let Some(long) = &spec.long {
                    *opt = match &scope {
                        Some(sc) => format!("{long}:{sc}"),
                        None => long.clone(),
                    };
                    present.push(long.as_str());
                } else if let Some(short) = &spec.short {
                    present.push(short.as_str());
                }
            }
            if let Some(missing) = opts.iter().find(|o| {
                o.required
                    && !present
                        .iter()
                        .any(|p| o.long.as_deref() == Some(p) || o.short.as_deref() == Some(p))
            }) {
                return Err(QuarbError::parse(format!(
                    "'{name}' needs {}; the signature: {signature}",
                    missing.spelled()
                )));
            }
            by_row = true;
        }
        // Without a row a built-in declares no option (a library
        // command's are the library's to judge, an environment
        // command's the callee's).
        // Every reducing aggregate takes `--of=expr` (`-o=expr`),
        // the expression read on each item before the reduction
        // (draft 164); it needs its expression.
        let takes_of = crate::syntax::registry::takes_of(&name);
        for arg in args.iter().filter(|_| !by_row) {
            if let Arg::Opt { name: opt, value } = arg
                && takes_of
                && matches!(opt.as_str(), "--of" | "-o")
            {
                if value.is_none() {
                    return Err(QuarbError::parse(format!(
                        "'{name}({opt}=expr)' takes the expression to reduce: '{name}(--of=:n)'"
                    )));
                }
                continue;
            }
            if let Arg::Opt { name: opt, .. } = arg
                && crate::syntax::registry::split_env(&name).is_none()
            {
                return Err(QuarbError::parse(if takes_of {
                    format!(
                        "'{name}' takes '--of=expr' ('-o=expr'), the expression to reduce; '{opt}' given"
                    )
                } else {
                    format!(
                        "'{name}' takes no options; its parentheses hold operands ('{opt}' given)"
                    )
                }));
            }
        }
        // A range argument is `substr`'s span, a rank range on the
        // commands that select by rank, or the range `rnd` draws an
        // integer of.
        if !crate::syntax::registry::range_operand(&name)
            && args.iter().any(|a| matches!(a, Arg::Range(_, _)))
        {
            return Err(QuarbError::parse(format!(
                "'{name}' takes no range operand ('substr(a..b)' does)"
            )));
        }
        let mut call = FnCall {
            name,
            args,
            headless: false,
        };
        validate_stat_args(&call)?;
        // an option that holds a whole float holds that integer
        // (ruling 2026-11-24), before a count is held to its shape.
        // (The operands are cast where the call is known to be a
        // command: in the call form of an expression the first of
        // them is the input, `round(3.14159; 2)`.)
        cast_integer_options(&mut call);
        count_option_shape(&call).map_err(QuarbError::parse)?;
        Ok(call)
    }

    /// One command operand: a full value expression; a plain
    /// literal stays a literal. A range (`substr(2..4)`, `first(..3)`,
    /// either end optional) lexes as a single name token — digits,
    /// `-`, and `.` are all name characters — like the positional
    /// range predicate.
    /// One item of the record convention: `key = value`
    /// — a bare or quoted name followed by `=` names the value after
    /// it — or a value alone (auto-named). A grouping key may still
    /// be named by a preceding literal in the flat `k, v` list form
    /// (the Perl-list heritage); for a record that spelling is
    /// retired (2026-10-11), so a bare string in a record is refused
    /// where it was once the name of the field after it.
    fn record_item(&mut self, args: &mut Vec<Arg>, record: bool, head: bool) -> Result<()> {
        if record && let Some(opt) = self.option_item() {
            // `%(--keys=instant; --values=int)` declares every key and
            // every value (spec: Record, draft 166)
            if matches!(opt.as_str(), "--keys" | "--values") {
                self.pos += 2;
                if !matches!(self.peek(), Some(Token::OptEq)) {
                    return Err(QuarbError::parse(format!(
                        "'{opt}' takes a type word: '%({opt}=int)'"
                    )));
                }
                self.pos += 1;
                let word = match self.bump() {
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }) => text.clone(),
                    _ => {
                        return Err(QuarbError::parse(format!(
                            "'{opt}' takes a type word: '%({opt}=int)'"
                        )));
                    }
                };
                if ColumnType::from_word(&word).is_none() {
                    return Err(QuarbError::parse(format!(
                        "'{opt}={word}': '{word}' is no type; the types are {}",
                        ColumnType::words().join(", ")
                    )));
                }
                args.push(Arg::Opt {
                    name: opt,
                    value: Some(Operand::Lit(Value::Str(word))),
                });
                return Ok(());
            }
            return Err(QuarbError::parse(format!(
                "'%(…)' takes no option ('{opt}' given); its items are fields — a step as a \
                 field's value is written '%(k = (--x))'"
            )));
        }
        if let Some(Token::Name { text, quoted, .. }) = self.peek()
            && matches!(self.toks.get(self.pos + 1), Some(Token::Eq))
        {
            let key = text.clone();
            let quoted = *quoted;
            self.pos += 2;
            // a bare key that reads as a literal — a number, an
            // instant — is a typed key (`%(1 = "a"; 2013-01-01 = 5)`);
            // quoted it stays text ('2013-01-01' another field)
            let typed_key = (record && !quoted)
                .then(|| literal_value(&key, false, &|e| self.expander.unit_scale(e)))
                .map(|v| match v {
                    // an ISO date or instant written bare is an
                    // instant key (`2013-01-01 = 5`)
                    Value::Str(s) => crate::temporal::parse_iso(&s)
                        .map(|(secs, nanos, offset_min)| Value::Instant {
                            secs,
                            nanos,
                            offset_min,
                            calendar: Default::default(),
                        })
                        .unwrap_or(Value::Str(s)),
                    other => other,
                })
                .filter(|v| !matches!(v, Value::Str(_)));
            if let Some(k) = typed_key {
                args.push(Arg::Key(k));
                let value = value_in_unit(&key, self.field_value(head)?)?;
                args.push(value);
                return Ok(());
            }
            args.push(Arg::Lit(Value::Str(key.clone())));
            let value = value_in_unit(&key, self.field_value(head)?)?;
            args.push(value);
            return Ok(());
        }
        // `price<float> = ::price` — the declared field (spec:
        // Record, draft 166): the key with its trait, the value cast
        // into it
        if record && let Some((key, typing)) = self.typed_key()? {
            args.push(Arg::Lit(Value::Str(key)));
            let value = match self.field_value(head)? {
                Arg::Expr(e) => e,
                Arg::Lit(v) => Operand::Lit(v),
                _ => {
                    return Err(QuarbError::parse(
                        "a declared field takes a value on the right of '=': %(price<float> = ::price)",
                    ));
                }
            };
            args.push(Arg::Expr(Operand::Typed {
                inner: Box::new(value),
                typing,
            }));
            return Ok(());
        }

        // `@(a; b) = @(1; 2)` — a literal list of names on the left
        // of `=` reads its names bare or quoted, as a header does.
        if record
            && matches!(self.peek(), Some(Token::At))
            && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            && let Some(close) = self.matching_paren(self.pos + 1)
            && matches!(self.toks.get(close + 1), Some(Token::Eq))
        {
            self.pos += 2;
            let (items, _) = self.list_items(true, false)?;
            self.pos += 1; // the `=`
            let values = match self.field_value(head)? {
                Arg::Expr(e) => e,
                Arg::Lit(Value::List(items)) => {
                    Operand::List(items.iter().cloned().map(Operand::Lit).collect())
                }
                Arg::Lit(v) => Operand::Lit(v),
                _ => {
                    return Err(QuarbError::parse(
                        "the pairwise field takes a list of values on the right of '=': %(@(a; b) = @(1; 2))",
                    ));
                }
            };
            args.push(Arg::Pairs {
                keys: Operand::List(items),
                values,
            });
            return Ok(());
        }
        // `%(:props...)`, `%((fields)...)` — a spread item: the list
        // of projections it reads spreads into fields keyed by their
        // bare keys (spec: The Projection Operator). Tried first; an
        // item that is no spread parses again on the ordinary path.
        if record {
            let save = self.checkpoint();
            if let Ok(Arg::Expr(op)) = self.func_arg()
                && let Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }) = self.peek()
                && text == "..."
            {
                self.pos += 1;
                args.push(Arg::Expr(Operand::Spread(Box::new(op))));
                return Ok(());
            }
            self.rewind(&save);
        }
        // `$.k = $.v`, `$.k = $_` — any list expression on the left
        // of `=` takes a list of values pairwise. The left side is
        // read at the additive level, since a single `=` inside an
        // expression would compare; an unnamed item that is no pair
        // is read again the ordinary way.
        if record {
            let save = self.checkpoint();
            if let Ok(keys) = self.additive()
                && matches!(self.peek(), Some(Token::Eq))
            {
                self.pos += 1;
                let values = match self.field_value(head)? {
                    Arg::Expr(e) => e,
                    // (a list of literals arrives folded; keep its
                    // constructor so it prints back as one)
                    Arg::Lit(Value::List(items)) => {
                        Operand::List(items.iter().cloned().map(Operand::Lit).collect())
                    }
                    Arg::Lit(v) => Operand::Lit(v),
                    _ => {
                        return Err(QuarbError::parse(
                            "the pairwise field takes a list of values on the right of '=': %(@(a; b) = @(1; 2))",
                        ));
                    }
                };
                args.push(Arg::Pairs { keys, values });
                return Ok(());
            }
            self.rewind(&save);
        }
        let arg = self.field_value(head)?;
        if record && let Arg::Lit(Value::Str(name)) = &arg {
            return Err(QuarbError::parse(format!(
                "a record field needs a name: a leading string no longer names \
                 the field after it (retired); write the key, e.g. \
                 %(name = \"{name}\"; age = 22)"
            )));
        }
        args.push(arg);
        Ok(())
    }

    /// The index of the `)` closing the `(` at `open`, by token
    /// nesting; `None` when none closes it.
    fn matching_paren(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(open) {
            match t {
                Token::LParen => depth += 1,
                Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Whether the field that starts here holds a pipe at its own
    /// depth, before the `;` (or `,`) that ends it or the bracket
    /// that closes what it stands in: `f(a | g; b)`, `@(a | g; b)`,
    /// `%(k = a | g; b)`. Every pipe is spelled with the one token
    /// (`@|` and `$|` end in it), and nothing else at a field's own
    /// depth is: a pattern and a substitution are one token each.
    fn pipe_in_field_ahead(&self) -> bool {
        let mut depth = 0usize;
        for t in &self.toks[self.pos.min(self.toks.len())..] {
            match t {
                Token::LParen | Token::LBracket => depth += 1,
                Token::IdAnchorOpen => depth += 2,
                Token::RParen | Token::RBracket => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Token::Semi | Token::Comma if depth == 0 => return false,
                Token::Pipe if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    /// A field that holds a pipe at its own depth, read as the body
    /// it is: exactly what `( … )` reads between its parentheses
    /// (`unary_primary`), so `f(a | g; b)` and `f((a | g); b)` are
    /// one tree (the user's ruling of 2026-12-03, relayed by lang:
    /// inside parentheses a field runs to its `;` or to the closing
    /// parenthesis, pipes included). The body's grammar applies to
    /// it whole: a bare word at its head names a command, where in a
    /// field without a pipe it is a text.
    fn piped_field(&mut self) -> Result<Operand> {
        let saved_depth = self.arg_depth;
        self.arg_depth = 0;
        let parsed = (|| {
            // a filter at the head: the thread kept or dropped by
            // the condition, then the commands (`([cond] | …)`)
            if matches!(self.peek(), Some(Token::LBracket)) {
                let mut commands = vec![self.pipe_item(PipeMode::Nav)?];
                commands.extend(self.inline_pipe_tail()?);
                return Ok::<_, QuarbError>((Operand::Seed, commands));
            }
            let inner = self.cond_expr()?;
            // A field headed by a command written with its
            // parenthesis and no operand (`unique(--as=text) |
            // count`) is one pipeline on the topic, as a record's
            // field has read it since 2026-11-29 ([`func_arg`]): the
            // tail joins the command's own pipe.
            if let Operand::Piped { expr, mut commands } = inner {
                if matches!(*expr, Operand::Topic)
                    && matches!(
                        commands.as_slice(),
                        [Command::Func(call)]
                            if call.args.iter().all(|a| matches!(a, Arg::Opt { .. }))
                    )
                {
                    commands.extend(self.inline_pipe_tail()?);
                    return Ok((*expr, commands));
                }
                let tail = self.inline_pipe_tail()?;
                return Ok((Operand::Piped { expr, commands }, tail));
            }
            let commands = self.inline_pipe_tail()?;
            Ok((inner, commands))
        })();
        self.arg_depth = saved_depth;
        let (inner, commands) = parsed?;
        Ok(if commands.is_empty() {
            inner
        } else {
            Operand::Piped {
                expr: Box::new(inner),
                commands,
            }
        })
    }

    /// The value of a field of a structure, `head` saying that the
    /// structure stands in head position (see `head_at`): the value
    /// then starts in head position too.
    fn field_value(&mut self, head: bool) -> Result<Arg> {
        let outer = self.head_at;
        if head {
            self.head_at = Some(self.pos);
        }
        // A range as a field's value is the range it is at a head
        // (spec: par:ranges, "a value expression wherever one
        // stands"): `%(a = 1..5)` holds the list, `%(a = 1..5 <<=
        // 1..9)` the comparison, `%(a = 1..(n))` the range to a
        // computed end. (It was read as the slicing range of a
        // command's operand, `substr(2..4)`, for which the record's
        // build had null, in silence: lang's find of 2026-12-09. A
        // range with a stride, which is no slicing range, answered
        // its list in the same place.) A range open on one side has
        // no values, and is refused here as the evaluator refuses
        // it; a body, `1..5 | count`, is read as before.
        let ranged = match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                let int = |s: &str| s.parse::<i64>().is_ok();
                let open_start = text.strip_prefix("..").is_some_and(int);
                let open_end = text.strip_suffix("..").is_some_and(int)
                    && !matches!(self.toks.get(self.pos + 1), Some(Token::LParen));
                match (open_start || open_end, range_head(text).is_some()) {
                    (true, _) => Some(false),
                    (false, true) => Some(true),
                    (false, false) => None,
                }
            }
            _ => None,
        };
        let value = match ranged {
            Some(false) => Err(QuarbError::parse(crate::syntax::ast::OPEN_RANGE_AS_VALUE)),
            Some(true) if !self.pipe_in_field_ahead() => self.value_arg(),
            _ => self.field_arg(),
        };
        self.head_at = outer;
        value
    }

    /// Run `read`, which reads a value, with the value's first token
    /// marked as standing in head position where `head` says so.
    fn in_head<T>(&mut self, head: bool, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let outer = self.head_at;
        if head {
            self.head_at = Some(self.pos);
        }
        let value = read(self);
        self.head_at = outer;
        value
    }

    /// Whether the token the parser stands on starts a value in head
    /// position.
    fn head_here(&self) -> bool {
        self.head_at == Some(self.pos)
    }

    /// A field's value: the body it is where it holds a pipe
    /// ([`Parser::piped_field`]), else an operand as ever.
    fn field_arg(&mut self) -> Result<Arg> {
        if self.pipe_in_field_ahead() {
            return Ok(Arg::Expr(self.piped_field()?));
        }
        self.func_arg()
    }

    fn func_arg(&mut self) -> Result<Arg> {
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && let Some((a, b)) = text.split_once("..")
        {
            let start: Option<i64> = if a.is_empty() { None } else { a.parse().ok() };
            let end = if b.is_empty() { None } else { b.parse().ok() };
            if (a.is_empty() || start.is_some()) && (b.is_empty() || end.is_some()) {
                // `substr(..(n))`, `substr(2..(n))`: the end computed,
                // in parentheses as a bound of a range in brackets is
                // (`v[..(n)]`). It is the range of its bounds as read
                // ([`operand_read`](crate::pipeline::operand_read)),
                // never the list a range value yields. (The parse
                // stopped at the parenthesis: "expected ')' to close
                // the command's operands".)
                if self.range_operands && b.is_empty() {
                    match self.toks.get(self.pos + 1) {
                        Some(Token::LParen) => {
                            self.pos += 2;
                            let end = self.additive()?;
                            self.expect(Token::RParen, "')' to close the range's bound")?;
                            return Ok(Arg::Expr(Operand::Range {
                                from: start.map(|n| Box::new(Operand::Lit(Value::Int(n)))),
                                to: Some(Box::new(end)),
                                step: None,
                            }));
                        }
                        Some(Token::Dollar | Token::At) => {
                            return Err(QuarbError::parse(
                                "a range's computed bound stands in parentheses: '..($.n)', \
                                 '1..($.n)', '($.n)..'",
                            ));
                        }
                        _ => {}
                    }
                }
                self.pos += 1;
                return Ok(Arg::Range(start, end));
            }
        }
        self.value_arg()
    }

    /// An operand read as a value: [`Parser::func_arg`] past the
    /// slicing range, which a command's operand alone is
    /// (`substr(2..4)`, `first(..3)`).
    fn value_arg(&mut self) -> Result<Arg> {
        // `substr((n)..)`: the range open at its end, its start
        // computed; the `..` after the group's parenthesis is the one
        // that may end the operand.
        let open_end_was = self.open_end_at;
        if self.range_operands
            && matches!(self.peek(), Some(Token::LParen))
            && let Some(close) = self.matching_paren(self.pos)
            && matches!(
                self.toks.get(close + 1),
                Some(Token::Name { text, quoted: false, .. }) if text == ".."
            )
        {
            self.open_end_at = Some(close + 1);
        }
        let parsed = self.cond_expr();
        self.open_end_at = open_end_was;
        // A command written with its parenthesis and no operand,
        // `unique(--as=text)`, is the simple command the bare word
        // is (spec: "a command name followed by a parenthesis is a
        // simple command"), and in a body it takes the pipe after it
        // as the word does: `%(u = unique(--as=text) | count)`. The
        // bare `unique | count` was a body there and the call was
        // refused, "a pipe after a field's value stands in the
        // field's own parentheses" (lang's finding of 2026-11-29).
        let parsed = match parsed {
            Ok(Operand::Piped { expr, mut commands })
                if self.arg_depth == 0
                    && matches!(*expr, Operand::Topic)
                    && matches!(self.peek(), Some(Token::Pipe))
                    && matches!(
                        commands.as_slice(),
                        [Command::Func(call)]
                            if call.args.iter().all(|a| matches!(a, Arg::Opt { .. }))
                    ) =>
            {
                commands.extend(self.inline_pipe_tail()?);
                Ok(Operand::Piped { expr, commands })
            }
            other => other,
        };
        // Function parentheses already delimit each argument, so a
        // conditional argument needs no second pair:
        // `rec("age", ::Age ? ::Age * 1 : 1912 - $.born)`.
        match parsed? {
            // `%(${…})`, `f(${…})` — a sequence expansion among the
            // arguments (design paper: the quasiquote)
            Operand::Hole(h) => Ok(Arg::Hole(h)),
            // a quarq template among the arguments fills where it is
            // evaluated, so it stays an expression
            Operand::Lit(Value::Quarq(q)) if q.is_template() => {
                Ok(Arg::Expr(Operand::Lit(Value::Quarq(q))))
            }
            Operand::Lit(v) => Ok(Arg::Lit(v)),
            // `@("a"; "b")` of literals: the list as one literal
            // (`jaccard(@("cat"; "dog"))`).
            Operand::List(items) if items.iter().all(|i| matches!(i, Operand::Lit(_))) => {
                Ok(Arg::Lit(Value::list(
                    items
                        .into_iter()
                        .map(|i| match i {
                            Operand::Lit(v) => v,
                            _ => unreachable!(),
                        })
                        .collect(),
                )))
            }
            expr => Ok(Arg::Expr(expr)),
        }
    }

    /// Whether a lone colon stands next with a key held after it, in
    /// parentheses or in a regula (`:($.k)`, `:$.k`), where an
    /// operand starts: the topic's field of that name.
    fn leading_key_ahead(&self) -> bool {
        matches!(self.peek(), Some(Token::Colon { spaced: false }))
            && matches!(
                self.toks.get(self.pos + 1),
                Some(Token::LParen | Token::Dollar)
            )
    }

    /// Whether two or three colons stand next with a key held after
    /// them: an expression in parentheses, a regula, or a
    /// double-quoted name that interpolates (`::($.k)`, `::$.k`,
    /// `::"${$.k}_id"`). Nothing else was written so: a projection's
    /// name is a name, and the bare `::` takes no parenthesis.
    fn held_key_ahead(&self) -> bool {
        matches!(
            self.peek(),
            Some(Token::ColonColon | Token::ColonColonColon)
        ) && matches!(
            self.toks.get(self.pos + 1),
            Some(Token::LParen | Token::Dollar | Token::Interp(_))
        )
    }

    /// The key held after two or three colons, as the shape that
    /// reads it on a node (spec: Projection by the Glued Colon, the
    /// key held).
    fn held_key_shape(&mut self) -> Result<ProjShape> {
        let level = match self.bump() {
            Some(Token::ColonColon) => 2,
            _ => 3,
        };
        let saved_depth = self.arg_depth;
        self.arg_depth = 0;
        let key = self.unary_primary();
        self.arg_depth = saved_depth;
        Ok(ProjShape::Key {
            level,
            key: Box::new(key?),
        })
    }

    /// Parse an optional trailing projection (`:`, `::`, `:::`).
    fn projection(&mut self) -> Result<Option<Projection>> {
        // a key held after the colons is no projection of the path:
        // the operand that reads it takes the path as its base
        if self.held_key_ahead() {
            return Ok(None);
        }
        let proj = match self.peek() {
            // `:name` — the core rung (draft 157: the ladder counts
            // from the core); `:%provenance` the shaped read.
            Some(Token::Field) => {
                self.pos += 1;
                Projection::CoreMeta(canonical_core_field(
                    self.require_projection_name("the core field `:`")?,
                ))
            }
            Some(Token::ColonColon) => {
                self.pos += 1;
                // `::${…}` — a name expansion: the property named by
                // the value (design paper: the quasiquote)
                if let Some(Token::Expansion(t)) = self.peek() {
                    let t = t.clone();
                    self.pos += 1;
                    Projection::Property(Some(self.name_hole(&t)?))
                } else {
                    Projection::Property(self.opt_projection_name())
                }
            }
            Some(Token::ColonColonColon) => {
                // on a node path (after a step name, a wildcard, a
                // closed predicate or the root) the rung is the node's
                // metadata and the core-key guard holds; elsewhere (after
                // a pipe, an opening parenthesis, an option's `=`, a
                // separator) it is a descriptor of the value (`| :::index`,
                // `sort_by(:::index)`, `--to=:::index`, `:::name`, draft 166)
                let value_side = self.pos == 0
                    || !matches!(
                        self.toks.get(self.pos - 1),
                        Some(Token::Name { .. } | Token::RBracket | Token::Caret)
                    );
                self.pos += 1;
                let key = self.require_projection_name("adapter metadata `:::`")?;
                adapter_key(key, value_side)?
            }
            _ => return Ok(None),
        };
        Ok(Some(proj))
    }

    fn opt_projection_name(&mut self) -> Option<String> {
        if let Some(Token::Name {
            text,
            quoted,
            glued,
        }) = self.peek()
        {
            // A projection's key is written glued to its `::`
            // (`::price`); a spaced name is not the key but whatever
            // follows the bare projection — an arithmetic operator
            // (`/price:: * /qty::`), a keyword, a literal.
            if !glued {
                return None;
            }
            // `and`/`or`/`not` are predicate keywords; unquoted, they are
            // not property names, so a bare `::` before one is the
            // default projection (e.g. `$*1/id:: and …`). A field with
            // one of these names must be quoted (`::'and'`).
            if !quoted && is_bool_word(text) {
                return None;
            }
            let name = text.clone();
            self.pos += 1;
            Some(name)
        } else {
            None
        }
    }

    fn require_projection_name(&mut self, what: &str) -> Result<String> {
        self.opt_projection_name()
            .ok_or_else(|| QuarbError::parse(format!("{what} needs a key")))
    }

    /// Parse one path element: a resolution step, a path-pattern
    /// group (`(...)` in strict form), or a plain step. A nav-op
    /// directly before `(` is the tolerated group form (the op
    /// left-distributes over name-only alternatives); a nav-op or a
    /// named step directly before a brace quantifier is sugar for a
    /// one-element group (`/{2}` ≡ `(/.){2}`, `/div{2}` ≡
    /// `(/div){2}`).
    fn path_elem(&mut self) -> Result<PathElem> {
        self.descend()?;
        let r = grow_stack(|| self.path_elem_inner());
        self.nest_depth -= 1;
        r
    }

    fn path_elem_inner(&mut self) -> Result<PathElem> {
        // `${…}` where a path element stands: a node expansion
        // (design paper: the quasiquote) — steps, a predicate
        // refining the element before it, or a projection
        if let Some(Token::Expansion(text)) = self.peek() {
            let text = text.clone();
            self.pos += 1;
            return Ok(PathElem::Hole(self.expansion_hole(&text)?));
        }
        // Bare `.name` (no body) in path position marks the current
        // node — the context-typed push: nodes go to the mark
        // store, never the register. (`.name(` is a pattern push;
        // the group loop dispatches it before we get here.)
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && text.starts_with('.')
            && !text[1..].starts_with('.')
            && (self.pattern_depth == 0
                || !matches!(self.toks.get(self.pos + 1), Some(Token::LParen)))
        {
            // Bare `.` marks anonymously — the slot is still
            // `((.N))`-addressable, and `$$.`/`((@))` see it. A
            // mark name is an identifier or a quoted string glued
            // to the dot, like every push name.
            let name = if text == "." {
                match self.toks.get(self.pos + 1) {
                    Some(Token::Name {
                        text: q,
                        quoted: true,
                        glued: true,
                    }) => {
                        let q = q.clone();
                        self.pos += 1;
                        Some(q)
                    }
                    _ => None,
                }
            } else {
                let n = &text[1..];
                if !n
                    .strip_prefix(crate::syntax::ast::PRIVATE)
                    .unwrap_or(n)
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic())
                {
                    return Err(QuarbError::parse(format!(
                        "a mark name starts with a letter ('.name'); quote any other \
                         ('.\"{n}\"'), and recall by ordinal with ((.N))"
                    )));
                }
                Some(n.to_string())
            };
            self.pos += 1;
            return Ok(PathElem::Mark(name));
        }
        if self.is_resolution_ahead() {
            return Ok(PathElem::Step(self.resolution_step()?));
        }
        if matches!(self.peek(), Some(Token::Resolve | Token::ReverseResolve)) {
            return Ok(PathElem::Step(self.bare_resolution_step()?));
        }
        if matches!(self.peek(), Some(Token::LParen)) {
            // `/books/* .book(::title) /tags/*`: outside a group a
            // dotted name is a mark, and the parentheses after it are
            // read as a group of steps. Where that reading fails, the
            // writer meant a push with a body, which stands after a
            // pipe (the review of 2026-11-26, B2: it was "expected a
            // navigation operator").
            let mark = match self.pos.checked_sub(1).and_then(|at| self.toks.get(at)) {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if self.pattern_depth == 0
                    && text.len() > 1
                    && text.starts_with('.')
                    && !text[1..].starts_with('.') =>
                {
                    Some(text.clone())
                }
                _ => None,
            };
            return match (self.group(None), mark) {
                (Ok(group), _) => Ok(PathElem::Group(group)),
                (Err(e), None) => Err(e),
                (Err(e), Some(mark)) => {
                    let why = e.to_string();
                    Err(QuarbError::parse(format!(
                        "'{mark}(…)' between two steps is no push: a push with a body stands \
                         after a pipe, '| {mark}(…) | /step', and between steps a mark names \
                         the node, '/a/* .B /b/*[$$.B::x = …]' (read as the mark '{mark}' and \
                         a group of steps: {})",
                        why.trim_start_matches("parse error: ")
                    )))
                }
            };
        }
        // (the incoming arrow by its alias, `-:name`: kept for the
        // run's word where the step is evaluated on no node)
        let rounded = matches!(self.peek(), Some(Token::ArrowIn { rounded: true }));
        let axis = self.axis()?;
        if matches!(self.peek(), Some(Token::LParen)) {
            // `/(*.rs && !test_*)`, `->(a && !b)`: the name algebra
            // on any axis (spec: Name algebra), when the parentheses
            // hold a connective of it; a plain alternation `/(a|b)`
            // stays the path-pattern group it always was.
            if self.name_algebra_ahead() {
                let labels = self.name_selection(&axis)?;
                let mut step = self.finish_step(axis, Matcher::Any)?;
                step.labels = labels;
                if matches!(self.peek(), Some(Token::Quant { .. })) {
                    let quant = self.group_quant()?.expect("peeked a quantifier");
                    let (more, selectors) = self.more_braces(&quant, true)?;
                    let predicates = self.group_predicates()?;
                    let reach = self.reach();
                    selected_stack(&selectors, reach)?;
                    return Ok(PathElem::Group(Group {
                        alts: vec![vec![PathElem::Step(step)]],
                        quant,
                        more,
                        predicates,
                        traits: Vec::new(),
                        reach,
                        selectors,
                    }));
                }
                return Ok(PathElem::Step(step));
            }
            // `/(*)` — the degenerate list is the wildcard itself
            // (spec: Name algebra): the plain step, so an ordinal
            // predicate and a trailing projection read as on `/*`;
            // quantified, `(*){2}`, it stays a group of one.
            if matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, quoted: false, .. }) if text == "*")
                && matches!(self.toks.get(self.pos + 2), Some(Token::RParen))
                && !matches!(self.toks.get(self.pos + 3), Some(Token::Quant { .. }))
            {
                self.pos += 3;
                let step = self.finish_step(axis, Matcher::Any)?;
                return Ok(PathElem::Step(step));
            }
            return Ok(PathElem::Group(self.group(Some(axis))?));
        }
        if matches!(self.peek(), Some(Token::Quant { .. })) {
            // Bare-operator sugar: only a single-step operator
            // quantifies on its own (`//{2}` already means "any
            // depth" and refuses).
            if !matches!(
                axis,
                Axis::Child
                    | Axis::Parent
                    | Axis::NextSibling
                    | Axis::PrevSibling
                    | Axis::OutLink
                    | Axis::InLink
                    | Axis::Any
            ) {
                return Err(QuarbError::parse(
                    "a quantifier attaches to a single-step operator or a \
                     parenthesized group",
                ));
            }
            let step = Step {
                axis,
                matcher: Matcher::Dot,
                labels: Vec::new(),
                traits: Vec::new(),
                predicates: Vec::new(),
                rounded,
            };
            let braced = matches!(
                self.peek(),
                Some(Token::Quant { .. } | Token::Budget { .. })
            );
            let quant = self.group_quant()?.expect("peeked a quantifier");
            let (more, selectors) = self.more_braces(&quant, braced)?;
            let predicates = self.group_predicates()?;
            let reach = self.reach();
            selected_stack(&selectors, reach)?;
            return Ok(PathElem::Group(Group {
                alts: vec![vec![PathElem::Step(step)]],
                quant,
                more,
                predicates,
                traits: Vec::new(),
                reach,
                selectors,
            }));
        }
        let matcher = self.matcher_after(&axis)?;
        let mut step = self.finish_step(axis, matcher)?;
        step.rounded = rounded;
        // A brace quantifier after a named step wraps it
        // (`/div{2}` ≡ `(/div){2}`); `+`/`*` are name characters, so
        // those two spellings need the parentheses.
        if matches!(self.peek(), Some(Token::Quant { .. })) {
            let braced = matches!(
                self.peek(),
                Some(Token::Quant { .. } | Token::Budget { .. })
            );
            let quant = self.group_quant()?.expect("peeked a quantifier");
            let (more, selectors) = self.more_braces(&quant, braced)?;
            let predicates = self.group_predicates()?;
            let reach = self.reach();
            selected_stack(&selectors, reach)?;
            return Ok(PathElem::Group(Group {
                alts: vec![vec![PathElem::Step(step)]],
                quant,
                more,
                predicates,
                traits: Vec::new(),
                reach,
                selectors,
            }));
        }
        Ok(PathElem::Step(step))
    }

    /// Parse a path-pattern group after its opening `(`, through the
    /// closing `)` and any quantifier + reach selector. With a
    /// `pending` axis (the tolerated form `/(p|div)`), each
    /// alternative must start with a bare name for the axis to
    /// distribute over; mixing with strict alternatives refuses.
    fn group(&mut self, pending: Option<Axis>) -> Result<Group> {
        self.pos += 1; // consume '('
        self.pattern_depth += 1;
        let mut alts = Vec::new();
        let alts_result = loop {
            match self.group_alt(&pending) {
                Ok(alt) => alts.push(alt),
                Err(e) => break Err(e),
            }
            match self.peek() {
                Some(Token::Pipe) => self.pos += 1,
                Some(Token::RParen) => {
                    self.pos += 1;
                    break Ok(());
                }
                _ => {
                    break Err(QuarbError::parse(
                        "expected '|' or ')' in a path-pattern group",
                    ));
                }
            }
        };
        self.pattern_depth -= 1;
        alts_result?;
        let braced = matches!(
            self.peek(),
            Some(Token::Quant { .. } | Token::Budget { .. })
        );
        let quant = self.group_quant()?.unwrap_or(Quant {
            min: 1,
            max: Some(1),
            budget: None,
            function: None,
        });
        let (more, selectors) = self.more_braces(&quant, braced)?;
        // `<trait>` after a quantified group filters its matches
        // like a step's trait does, in the step's order (traits,
        // then predicates): `(>token){2}<word>[::lower != "the"]`.
        let traits = self.group_traits()?;
        let predicates = self.group_predicates()?;
        let reach = self.reach();
        selected_stack(&selectors, reach)?;
        Ok(Group {
            alts,
            quant,
            more,
            predicates,
            traits,
            reach,
            selectors,
        })
    }

    /// Parse the `<...>` trait clauses of a group (after the
    /// quantifier, before its predicates), as a step's.
    fn group_traits(&mut self) -> Result<Vec<TraitClause>> {
        let mut traits = Vec::new();
        while let Some(clauses) = self.try_trait()? {
            traits.extend(clauses);
        }
        Ok(traits)
    }

    /// Parse the `[...]` predicates of a group (between the
    /// quantifier and the reach selector). Conditional predicates only: an
    /// ordinal predicate has no defined ordering across repetition
    /// tiers.
    fn group_predicates(&mut self) -> Result<Vec<Predicate>> {
        let mut predicates = Vec::new();
        while matches!(self.peek(), Some(Token::LBracket)) {
            match self.predicate()? {
                // (a condition that reads its own ordinal selects as
                // a number in its place would)
                Predicate::Expr(e) if crate::syntax::local_ordinal::reads(&e) => {
                    return Err(QuarbError::parse(
                        "a group's condition has no ordinal of its own to read ('$ord'): \
                         an ordinal predicate has no order across repetition tiers",
                    ));
                }
                p @ Predicate::Expr(_) => predicates.push(p),
                _ => {
                    return Err(QuarbError::parse(
                        "a group takes conditional predicates only (an \
                         ordinal predicate has no order across \
                         repetition tiers)",
                    ));
                }
            }
        }
        Ok(predicates)
    }

    /// One alternative of a path-pattern group: a non-empty element
    /// sequence, ended by `|` or `)`.
    fn group_alt(&mut self, pending: &Option<Axis>) -> Result<Vec<PathElem>> {
        let mut elems = Vec::new();
        if let Some(axis) = pending {
            // Tolerated form: the axis before '(' distributes over a
            // leading bare name (`/(p|div)` ≡ `(/p|/div)`).
            match self.peek() {
                Some(Token::Name { .. } | Token::Regex(_)) => {
                    let matcher = self.matcher_after(&axis)?;
                    elems.push(PathElem::Step(self.finish_step(axis.clone(), matcher)?));
                }
                _ => {
                    return Err(QuarbError::parse(
                        "the operator before '(' distributes over name \
                         alternatives; write the strict form '(/p|/div)'",
                    ));
                }
            }
        }
        loop {
            match self.peek() {
                Some(Token::Pipe | Token::RParen) | None => break,
                // A fragment invocation splices into the alternative.
                Some(Token::Amp) => {
                    self.splice_path_fragment(&mut elems, SplicePos::GroupAlt)?;
                }
                // `.(body)` / `.name(body)` — a breadcrumb pushed as
                // the path walks.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.starts_with('.')
                    && matches!(self.toks.get(self.pos + 1), Some(Token::LParen)) =>
                {
                    elems.push(self.pattern_push()?);
                }
                // `.::name` — the property push as the path walks:
                // `.name(::name)`, the node's property a breadcrumb
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "."
                    && matches!(
                        self.toks.get(self.pos + 1),
                        Some(Token::ColonColon | Token::ColonColonColon)
                    ) =>
                {
                    self.pos += 1;
                    let key = self.property_push_key()?;
                    let read = self.property_push_trait()?;
                    elems.push(PathElem::Push {
                        body: PushBody::Query(Box::new(self.property_push_body(&key, &read)?)),
                        name: Some(key),
                    });
                }
                _ => elems.push(self.path_elem()?),
            }
        }
        // (an expansion counts: it fills with steps, or with the
        // alternatives themselves)
        if !elems.iter().any(|e| {
            matches!(
                e,
                PathElem::Step(_) | PathElem::Group(_) | PathElem::Hole(_) | PathElem::Param(_)
            )
        }) {
            return Err(QuarbError::parse(
                "a path-pattern alternative needs at least one step",
            ));
        }
        Ok(elems)
    }

    /// The key of a property push, `.::name` (the user's rulings of
    /// 2026-11-26: "I do like .::severity as an ergonomic shorthand
    /// for .severity(::severity)", named by him "property push" since
    /// "it only works with ::, not with : or :::"): the property of
    /// the thread's node pushed under the property's own name,
    /// `.name(::name)` exactly, wherever a named push stands. The
    /// cursor is on the colons, after the dot. Only the property
    /// projection: `.:name` is the attaching push, and `.:::name` is
    /// refused naming the long form. It takes no body, and no
    /// record, selector or span of its own. Where the long form is
    /// refused the short one is: a name that does not start with a
    /// letter is quoted, `.::"first name"`.
    /// The trait glued to a property push's name, `.::age<int>`,
    /// `.::took<_h>`, as its text; empty where none stands. The push
    /// is then `.age(::age<int>)`: the property read under the type
    /// or the unit, under the property's own name.
    fn property_push_trait(&mut self) -> Result<String> {
        if !matches!(self.peek(), Some(Token::Lt { spaced: false, .. })) {
            return Ok(String::new());
        }
        Ok(match self.typing_brackets()? {
            Some(typing) => typing.spelling(),
            None => String::new(),
        })
    }

    fn property_push_key(&mut self) -> Result<String> {
        let long = |key: &str, colons: &str| {
            if key.chars().next().is_some_and(char::is_alphabetic) {
                format!(".{key}({colons}{key})")
            } else {
                format!(".\"{key}\"({colons}\"{key}\")")
            }
        };
        if matches!(self.peek(), Some(Token::ColonColonColon)) {
            let key = match self.toks.get(self.pos + 1) {
                Some(Token::Name { text, .. }) => text.clone(),
                _ => "name".to_string(),
            };
            return Err(QuarbError::parse(format!(
                "'.:::{key}' is no push: the property push reads a property, '.::name'; a fact \
                 of the adapter is pushed in the long form, '{}'",
                long(&key, ":::")
            )));
        }
        self.pos += 1;
        let Some(Token::Name {
            text,
            quoted,
            glued: true,
        }) = self.peek()
        else {
            return Err(QuarbError::parse(
                "a property push names the property it reads and pushes under that name: \
                 '.::name' is '.name(::name)'; the node's own value is pushed under a name of \
                 yours, '.name(::)'",
            ));
        };
        let (key, quoted) = (text.clone(), *quoted);
        if !quoted && !key.chars().next().is_some_and(char::is_alphabetic) {
            return Err(QuarbError::parse(format!(
                "a push name starts with a letter ('.::name'); quote any other ('.::\"{key}\"'), \
                 and recall by ordinal with $.N or ((.N))"
            )));
        }
        self.pos += 1;
        if matches!(
            self.peek(),
            Some(Token::LParen | Token::Percent | Token::PushAt | Token::Quant { .. })
        ) {
            return Err(QuarbError::parse(format!(
                "a property push is whole as written: '.::{key}' is '{}'; a body, a record, a \
                 quantifier or a scope of its own is written in the long form",
                long(&key, "::")
            )));
        }
        Ok(key)
    }

    /// Parse a pattern push `.(body)` / `.name(body)` — the same
    /// query-then-value-expression fallback as a pipeline
    /// subcontext.
    fn pattern_push(&mut self) -> Result<PathElem> {
        let name = match self.bump() {
            Some(Token::Name { text, .. }) => {
                let rest = &text[1..];
                if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                }
            }
            _ => unreachable!("peeked a dot-leading name"),
        };
        self.pos += 1; // consume '('
        // The body is not pattern content: `.` inside it is a
        // literal name again, and its own patterns re-open scope.
        let depth = std::mem::take(&mut self.pattern_depth);
        let save = self.checkpoint();
        self.subquery_depth += 1;
        let tried = self.parse_query();
        self.subquery_depth -= 1;
        let body = if let Ok(q) = tried
            && matches!(self.peek(), Some(Token::RParen))
        {
            PushBody::Query(Box::new(q))
        } else {
            self.rewind(&save);
            match self.additive() {
                Ok(expr) => PushBody::Expr(expr),
                Err(e) => {
                    self.pattern_depth = depth;
                    return Err(e);
                }
            }
        };
        self.pattern_depth = depth;
        self.expect(Token::RParen, "')' to close a pattern push")?;
        Ok(PathElem::Push { name, body })
    }

    /// Consume an optional repetition quantifier after a group: a
    /// brace form (`{m,n}` — spacing free), or a glued `+` / `*`
    /// (name characters, so a spaced one is arithmetic, not a
    /// quantifier). Returns `None` when no quantifier is present.
    fn group_quant(&mut self) -> Result<Option<Quant>> {
        match self.peek() {
            // A budget (spec: The budget quantifier): the bounds as
            // written, resolved at the walk under the run's units.
            Some(Token::Budget {
                floor,
                ceiling,
                unit,
                function,
            }) => {
                let budget = Budget {
                    floor: floor.clone(),
                    ceiling: ceiling.clone(),
                    unit: unit.clone(),
                };
                let function = function
                    .as_deref()
                    .and_then(crate::syntax::ast::CostFunction::parse);
                self.pos += 1;
                Ok(Some(Quant {
                    min: 0,
                    max: None,
                    budget: Some(budget),
                    function,
                }))
            }
            Some(Token::Quant { min, max, function }) => {
                let (min, max) = (*min, *max);
                if let Some(r) = function {
                    return Err(QuarbError::parse(format!(
                        "'{r}:' is a cost function, and this brace counts steps: a cost function \
                         folds a weight's legs, so it takes a budget's bounds ('{{{r}:;12_m}}') \
                         or the star unit ('{{{r}:*_m}}'); a count of steps is '{{m;n}}'"
                    )));
                }
                if max.is_some_and(|n| n < min) {
                    return Err(QuarbError::parse(format!(
                        "quantifier {{{min};{}}} has max below min",
                        max.expect("checked")
                    )));
                }
                self.pos += 1;
                Ok(Some(Quant {
                    min,
                    max,
                    budget: None,
                    function: None,
                }))
            }
            Some(Token::Name {
                text,
                quoted: false,
                glued: true,
            }) if text == "+" => {
                self.pos += 1;
                Ok(Some(Quant {
                    min: 1,
                    max: None,
                    budget: None,
                    function: None,
                }))
            }
            Some(Token::Name {
                text,
                quoted: false,
                glued: true,
            }) if text == "*" => {
                self.pos += 1;
                Ok(Some(Quant {
                    min: 0,
                    max: None,
                    budget: None,
                    function: None,
                }))
            }
            _ => Ok(None),
        }
    }

    /// Parse a step's tail (traits, predicates) after its
    /// axis and matcher.
    /// The braces stacked after a group's first quantifier (spec: Def.
    /// Walk, the braces stack): each a condition of its own; a brace
    /// never follows `+` or `*`, two braces of one dimension are
    /// refused naming both. A reach selector directly after a brace
    /// that another brace follows is that brace's own (`{…}?{…}`,
    /// ruling 2026-11-10): the second answer holds one per brace but
    /// the last, empty where none is written. The selector after the
    /// last brace is the group's, read by the caller.
    fn more_braces(
        &mut self,
        first: &Quant,
        first_braced: bool,
    ) -> Result<(Vec<Quant>, Vec<Reach>)> {
        let mut more: Vec<Quant> = Vec::new();
        let mut selectors: Vec<Reach> = Vec::new();
        loop {
            // a reach selector belongs to the brace before it where a
            // brace follows; after the last brace it is the group's
            let selects = matches!(self.peek(), Some(Token::Question { .. } | Token::Bang))
                && matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Quant { .. } | Token::Budget { .. })
                );
            // `+?{…}`: the brace after a `+` with a selector is refused
            // as the brace after a bare one is
            if selects && !first_braced {
                return Err(QuarbError::parse(
                    "a brace never follows '+' or '*': write the count as a brace too, \
                     '{1;}{;10_km}'",
                ));
            }
            let selector = if selects { self.reach() } else { Reach::All };
            if !matches!(
                self.peek(),
                Some(Token::Quant { .. } | Token::Budget { .. })
            ) {
                break;
            }
            selectors.push(selector);
            if !first_braced {
                return Err(QuarbError::parse(
                    "a brace never follows '+' or '*': write the count as a brace too, \
                     '{1;}{;10_km}'",
                ));
            }
            let brace = self.group_quant()?.expect("peeked a brace");
            let dim = |q: &Quant| -> String {
                match &q.budget {
                    None => "the step count".to_string(),
                    Some(b) => {
                        let text = match (&b.unit, b.ceiling.as_deref().or(b.floor.as_deref())) {
                            (Some(u), _) => format!("1 {u}"),
                            (None, bound) => bound.unwrap_or("").replace('_', " "),
                        };
                        crate::value::quantity::parse_unit_text(&text)
                            .map(|(_, base, _, _)| base)
                            .unwrap_or_default()
                    }
                }
            };
            // a unit the run declares (`unit parasang …`) resolves only
            // at the walk, where the same check runs on the bases
            let d = dim(&brace);
            if !d.is_empty()
                && std::iter::once(first)
                    .chain(more.iter())
                    .any(|q| dim(q) == d)
            {
                return Err(QuarbError::parse(crate::syntax::ast::two_braces_of(&d)));
            }
            more.push(brace);
        }
        if selectors.iter().all(|m| *m == Reach::All) {
            selectors.clear();
        }
        Ok((more, selectors))
    }

    fn finish_step(&mut self, axis: Axis, matcher: Matcher) -> Result<Step> {
        let mut traits = Vec::new();
        while let Some(clauses) = self.try_trait()? {
            traits.extend(clauses);
        }
        let mut predicates = Vec::new();
        // (a step named by an interpolated text: the name is its
        // first condition, [`Parser::matcher`])
        if let Some(name) = self.computed_step_name.take() {
            predicates.push(Predicate::Expr(PredExpr::Compare(
                Operand::Rel {
                    steps: Vec::new(),
                    projection: Some(Projection::CoreMeta("name".to_string())),
                    anchor: Anchor::Current,
                },
                CmpOp::Eq,
                name,
            )));
        }
        while matches!(self.peek(), Some(Token::LBracket)) {
            predicates.push(self.predicate()?);
        }
        // A trailing `$` was the leaf anchor, the step kept where its
        // node has no children. It is retired (ruling 2026-11-24:
        // "retire it"): the test `[:is-leaf]` says the same, and the
        // anchor read two ways by what followed it, `/a/b$ | :name`
        // being `/a/b $| :name`. At pipeline level a `$` glued to a
        // pipe is the map pipe `$|`, a command the caller must see;
        // inside a path-pattern group (`pattern_depth > 0`) a
        // following `|` is the alternation separator, and the `$`
        // there was the anchor.
        let map_pipe_ahead =
            self.pattern_depth == 0 && matches!(self.toks.get(self.pos + 1), Some(Token::Pipe));
        // `/row $then` — a parameter in command position after the
        // step was no leaf anchor either (design paper: Arguments)
        let param_ahead = self.pattern_depth == 0
            && self.template_holes.is_some()
            && matches!(
                self.toks.get(self.pos + 1),
                Some(Token::Name { text, quoted: false, .. }) if self.def_params.iter().any(|p| p == text)
            );
        let step = Step {
            axis,
            matcher,
            labels: Vec::new(),
            traits,
            predicates,
            // (the alias of the incoming arrow is known to the step
            // reader, which sets it on the step it gets back)
            rounded: false,
        };
        // A definition's parameter glued to the step, outside a
        // template: the body is run, the parameter is a value there
        // and stands after a pipe. (It was told as the retired leaf
        // anchor, "'/row$' is retired", of an anchor nobody wrote.)
        if matches!(self.peek(), Some(Token::Dollar))
            && self.template_holes.is_none()
            && let Some(Token::Name {
                text,
                quoted: false,
                ..
            }) = self.toks.get(self.pos + 1)
            && self.def_params.iter().any(|p| p == text)
        {
            let written = crate::syntax::unparse::step(&step);
            return Err(QuarbError::parse(format!(
                "the parameter '${text}' is glued to the step '{written}': in a definition's \
                 body a parameter stands after a pipe, '{written} | ${text}'; a quarq's template \
                 takes it glued, 'q({written}${text})'"
            )));
        }
        if matches!(self.peek(), Some(Token::Dollar)) && !map_pipe_ahead && !param_ahead {
            let written = crate::syntax::unparse::step(&step);
            return Err(QuarbError::parse(format!(
                "'{written}$' is retired: a node with no children is '[:is-leaf]', \
                 '{written}[:is-leaf]'"
            )));
        }
        Ok(step)
    }

    /// Whether the `(` ahead opens a name algebra rather than a
    /// path-pattern group: an `&&` or `||` (or their words), or a
    /// `!` leading a designator, before its closing `)` — outside
    /// the brackets of a predicate and the angles of a trait block,
    /// whose own connectives are theirs. A plain alternation has
    /// none and stays a group.
    fn name_algebra_ahead(&self) -> bool {
        let mut depth = 0usize;
        let mut bracket = 0usize;
        let mut angle = 0usize;
        let mut i = self.pos;
        while let Some(t) = self.toks.get(i) {
            match t {
                Token::LBracket => bracket += 1,
                Token::RBracket => bracket = bracket.saturating_sub(1),
                _ if bracket > 0 => {}
                Token::Lt { .. } => angle += 1,
                Token::Gt { .. } => angle = angle.saturating_sub(1),
                _ if angle > 0 => {}
                Token::LParen => depth += 1,
                Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return false;
                    }
                }
                Token::AmpAmp | Token::PipePipe => return true,
                Token::Bang
                    if matches!(
                        self.toks.get(i - 1),
                        Some(Token::LParen | Token::AmpAmp | Token::PipePipe | Token::Pipe)
                    ) =>
                {
                    return true;
                }
                Token::Name {
                    text,
                    quoted: false,
                    ..
                } if (AND_WORDS.contains(&text.as_str())
                    || OR_WORDS.contains(&text.as_str())
                    || NOT_WORDS.contains(&text.as_str()))
                    && matches!(
                        self.toks.get(i + 1),
                        Some(Token::Name { .. } | Token::LParen | Token::Bang)
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// Parse `(expr)` after a navigation operator: the name algebra
    /// (spec: Name algebra) — `||` or `|` (OR), `&&` (AND), tight `!`
    /// (NOT), parentheses, the designators names, globs and regex
    /// literals — normalized to CNF like a trait filter, one
    /// [`LabelClause`] per conjunct. After a crosslink arrow it is
    /// the label selection, read over the labels.
    fn name_selection(&mut self, axis: &Axis) -> Result<Vec<LabelClause>> {
        self.pos += 1; // consume '('
        let what = if axis.is_link() {
            "a label selection holds label names joined by '&&', '||' and '!': ->(a && !b)"
        } else {
            "a name algebra holds designators — names, globs and regex literals — \
             joined by '&&', '||' and a leading '!': /(*.rs && !test_*)"
        };
        let Some(expr) = self.label_or() else {
            return Err(QuarbError::parse(what));
        };
        if !matches!(self.peek(), Some(Token::RParen)) {
            return Err(match self.peek() {
                Some(Token::Name { .. } | Token::Regex(_)) => QuarbError::parse(format!(
                    "two designators stand joined by '&&' or '||', spaced: {what}"
                )),
                _ => QuarbError::parse(format!("expected ')' closing the parenthesis: {what}")),
            });
        }
        self.pos += 1;
        let clauses = trait_cnf(expr)?;
        clauses
            .into_iter()
            .map(|c| {
                let alts = c
                    .alts
                    .into_iter()
                    .map(|alt| {
                        let (neg, name) = match alt.strip_prefix('!') {
                            Some(n) => (true, n),
                            None => (false, alt.as_str()),
                        };
                        let matcher = if let Some(pat) = name.strip_prefix(REGEX_MARK) {
                            Regex::new(pat).map(Matcher::Regex).map_err(|e| {
                                QuarbError::parse(format!("bad regex '/{pat}/': {e}"))
                            })?
                        } else if let Some(text) = name.strip_prefix(QUOTED_MARK) {
                            Matcher::Name(text.to_string())
                        } else {
                            matcher_for(name, false)?
                        };
                        Ok(LabelAlt { neg, matcher })
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(LabelClause { alts })
            })
            .collect()
    }

    fn label_or(&mut self) -> Option<TExpr> {
        let mut left = self.label_and()?;
        while matches!(self.peek(), Some(Token::PipePipe | Token::Pipe))
            || self.eat_word_if_followed(OR_WORDS)
        {
            if matches!(self.peek(), Some(Token::PipePipe | Token::Pipe)) {
                self.pos += 1;
            }
            let right = self.label_and()?;
            left = TExpr::Or(Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn label_and(&mut self) -> Option<TExpr> {
        let mut left = self.label_not()?;
        while matches!(self.peek(), Some(Token::AmpAmp)) || self.eat_word_if_followed(AND_WORDS) {
            if matches!(self.peek(), Some(Token::AmpAmp)) {
                self.pos += 1;
            }
            let right = self.label_not()?;
            left = TExpr::And(Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn label_not(&mut self) -> Option<TExpr> {
        if matches!(self.peek(), Some(Token::Bang)) {
            self.pos += 1;
            return Some(TExpr::Not(Box::new(self.label_not()?)));
        }
        if self.eat_word_if_followed(NOT_WORDS) {
            return Some(TExpr::Not(Box::new(self.label_not()?)));
        }
        match self.peek() {
            Some(Token::Name { text, quoted, .. }) => {
                let name = if *quoted {
                    format!("{QUOTED_MARK}{text}")
                } else {
                    text.clone()
                };
                self.pos += 1;
                Some(TExpr::Has(name))
            }
            Some(Token::Regex(pat)) => {
                let pat = format!("{REGEX_MARK}{pat}");
                self.pos += 1;
                Some(TExpr::Has(pat))
            }
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.label_or()?;
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return None;
                }
                self.pos += 1;
                Some(inner)
            }
            _ => None,
        }
    }

    /// Whether the next tokens are `::name-->` (a resolution step),
    /// `::name=>` (a value match), or `::name<--` (the retired
    /// spelling, refused with its replacement).
    fn is_resolution_ahead(&self) -> bool {
        matches!(self.toks.get(self.pos), Some(Token::ColonColon))
            && matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. }))
            && matches!(
                self.toks.get(self.pos + 2),
                Some(Token::Resolve | Token::ReverseResolve | Token::ValueMatch)
            )
    }

    /// Parse `::property-->label` (a resolution step; the name
    /// glued to the arrow is its reference label) or
    /// `::property=>(SCOPE::target)` (a value match). The retired
    /// `::property<--` is refused with its replacement: the property
    /// of the referring nodes goes in the arrow's argument.
    fn resolution_step(&mut self) -> Result<Step> {
        self.pos += 1; // consume '::'
        let property = match self.bump() {
            Some(Token::Name { text, .. }) => text.clone(),
            _ => {
                return Err(QuarbError::parse(
                    "expected a property name before '-->' or '=>'",
                ));
            }
        };
        match self.peek() {
            Some(Token::ReverseResolve) => Err(QuarbError::parse(format!(
                "a property before '<--' has no meaning: the property is the \
                 referring nodes' own and goes in the argument — write \
                 '<--(::{property})', or '<--(/scope/*::{property})' to bound \
                 the search"
            ))),
            Some(Token::ValueMatch) => {
                self.pos += 1;
                let (scope, target) = self.match_argument()?;
                if scope.is_none() && self.predicate_depth > 0 {
                    return Err(QuarbError::parse(
                        "an unscoped value match '=>(::b)' is not allowed inside a \
                         predicate (it would walk the whole arbor per node); give \
                         it a scope, '=>(/path/*::b)'",
                    ));
                }
                self.finish_step(
                    Axis::ValueMatch {
                        property,
                        scope,
                        target,
                    },
                    Matcher::Any,
                )
            }
            _ => self.resolution_tail(Some(property)),
        }
    }

    /// The bare arrow — `//a-->` with no property named: each node's
    /// own reference property (an html anchor's `href`) resolves, as
    /// the adapter declares it; or `<--`, the reverse arrow with its
    /// own forms.
    fn bare_resolution_step(&mut self) -> Result<Step> {
        if matches!(self.peek(), Some(Token::ReverseResolve)) {
            return self.reverse_step();
        }
        self.resolution_tail(None)
    }

    /// `-->hint`: the forward arrow's relation hint, then the step's
    /// tests.
    fn resolution_tail(&mut self, property: Option<String>) -> Result<Step> {
        self.pos += 1; // the arrow
        let hint = self.bare_hint();
        self.finish_step(
            Axis::Resolve {
                property,
                label: hint,
            },
            Matcher::Any,
        )
    }

    /// An optional relation hint: a bare name glued after an arrow.
    fn bare_hint(&mut self) -> Option<String> {
        match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => {
                let h = text.clone();
                self.pos += 1;
                Some(h)
            }
            _ => None,
        }
    }

    /// `<--`, `<--label`, `<--(ARG)`, `<--label(ARG)` — the reverse
    /// arrow. ARG is `::y`, `SCOPE::y`, `SCOPE::*` or `SCOPE`; the
    /// scope path is root-anchored. `::*` needs a scope; inside a
    /// predicate so does the arrow itself (the unscoped forms walk
    /// the whole arbor per node).
    fn reverse_step(&mut self) -> Result<Step> {
        self.pos += 1; // '<--'
        let hint = self.bare_hint();
        let (scope, property) = if matches!(self.peek(), Some(Token::LParen)) {
            let (scope, prop) = self.reverse_argument()?;
            (scope, prop)
        } else {
            (None, RefProp::Default)
        };
        if scope.is_none() && property == RefProp::Any {
            return Err(QuarbError::parse(
                "'<--(::*)' asks every property of every node: give it a scope, \
                 '<--(/path/*::*)'",
            ));
        }
        if scope.is_none() && self.predicate_depth > 0 {
            return Err(QuarbError::parse(
                "an unscoped reverse resolution '<--' is not allowed inside a \
                 predicate (it would walk the whole arbor per node); give it a \
                 scope, '<--(/path/*::y)', or use an incoming edge '<-'",
            ));
        }
        self.finish_step(
            Axis::ReverseResolve {
                label: hint,
                scope,
                property,
            },
            Matcher::Any,
        )
    }

    /// The parenthesized argument of the reverse arrow.
    fn reverse_argument(&mut self) -> Result<(Option<ScopePath>, RefProp)> {
        self.pos += 1; // '('
        let scope = self.scope_path()?;
        let property = if matches!(self.peek(), Some(Token::ColonColon)) {
            self.pos += 1;
            match self.bump() {
                Some(Token::Name { text, quoted, .. }) if text == "*" && !quoted => RefProp::Any,
                Some(Token::Name { text, .. }) => RefProp::Named(text.clone()),
                _ => {
                    return Err(QuarbError::parse(
                        "the reverse arrow's argument names a property after '::' \
                         ('<--(::y)', '<--(/scope/*::y)', '<--(/scope/*::*)')",
                    ));
                }
            }
        } else {
            RefProp::Default
        };
        if !matches!(self.bump(), Some(Token::RParen)) {
            return Err(QuarbError::parse(
                "expected ')' to close the reverse arrow's argument",
            ));
        }
        if scope.is_none() && property == RefProp::Default {
            return Err(QuarbError::parse(
                "'<--()' is empty: write '<--' for the whole arbor, '<--(::y)' \
                 for a property, or '<--(/scope/*)' for a scope",
            ));
        }
        Ok((scope, property))
    }

    /// The parenthesized argument of the value match: `(::b)` or
    /// `(SCOPE::b)`.
    fn match_argument(&mut self) -> Result<(Option<ScopePath>, String)> {
        if !matches!(self.bump(), Some(Token::LParen)) {
            return Err(QuarbError::parse(
                "the value match takes its argument in parentheses: \
                 '::a=>(/scope/*::b)' or '::a=>(::b)'",
            ));
        }
        let scope = self.scope_path()?;
        if !matches!(self.bump(), Some(Token::ColonColon)) {
            return Err(QuarbError::parse(
                "the value match names the property to compare after '::': \
                 '::a=>(/scope/*::b)'",
            ));
        }
        let target = match self.bump() {
            Some(Token::Name { text, .. }) if text != "*" => text.clone(),
            _ => {
                return Err(QuarbError::parse(
                    "the value match compares one named property ('::b')",
                ));
            }
        };
        if !matches!(self.bump(), Some(Token::RParen)) {
            return Err(QuarbError::parse(
                "expected ')' to close the value match's argument",
            ));
        }
        Ok((scope, target))
    }

    /// A root-anchored scope path inside an arrow's argument: the
    /// steps up to the `::` or the closing parenthesis; `None` when
    /// the argument opens with `::`. A leading `^` is accepted and
    /// means what it means.
    fn scope_path(&mut self) -> Result<Option<ScopePath>> {
        if matches!(self.peek(), Some(Token::ColonColon)) {
            return Ok(None);
        }
        if matches!(self.peek(), Some(Token::Caret)) {
            self.pos += 1;
        }
        let mut steps = Vec::new();
        while matches!(
            self.peek(),
            Some(
                Token::Slash
                    | Token::SlashSpace { .. }
                    | Token::SlashSlash
                    | Token::Backslash
                    | Token::BackslashBackslash
                    | Token::FollowingSiblings(_)
                    | Token::PrecedingSiblings(_)
                    | Token::NextSibling
                    | Token::PrevSibling
                    | Token::ArrowOut
                    | Token::ArrowIn { .. }
                    | Token::DashDash
                    | Token::Tilde
                    | Token::TildeTilde
                    | Token::LParen
            )
        ) {
            steps.push(self.path_elem()?);
        }
        if steps.is_empty() {
            return Err(QuarbError::parse(
                "the arrow's argument opens with a scope path ('/books/*', '//a') \
                 or with '::'",
            ));
        }
        Ok(Some(ScopePath(steps)))
    }

    /// Parse one `[...]` predicate: an index `[n]` / `[-n]`, a range
    /// `[a..b]` (either end optional), or an expression.
    /// A step's predicate: its subject is the node.
    fn predicate(&mut self) -> Result<Predicate> {
        self.predicate_of(false)
    }

    /// A bracket after a pipe (`| [cond]`, `@| [n]`, `$| [cond]`):
    /// its subject is the topic, a value.
    fn value_predicate(&mut self) -> Result<Predicate> {
        self.predicate_of(true)
    }

    fn predicate_of(&mut self, value: bool) -> Result<Predicate> {
        // A predicate's operand paths are not pattern content, even
        // on a step inside a group — `.` stays a literal name there
        // unless the operand opens a pattern of its own.
        let depth = std::mem::take(&mut self.pattern_depth);
        self.predicate_depth += 1;
        let deref_stood = std::mem::replace(&mut self.deref_stands, false);
        self.short_side.push((self.pos + 1, value));
        let result = self.predicate_inner();
        self.short_side.pop();
        self.predicate_depth -= 1;
        self.deref_stands = deref_stood;
        self.pattern_depth = depth;
        result
    }

    /// The short comparison (ruling 2026-11-21): a comparison whose
    /// left side is not written compares the bracket's subject,
    /// `| [> 10]` being `| [$_ > 10]` and `$.v[> 4]` `$.v[$_ > 4]`:
    /// the operator, the space, the right side. At the head of the
    /// bracket, and after `&&` or `||` at the bracket's own level
    /// (`[> 4 && < 9]`), each the same comparison missing the same
    /// side. The symbols of the comparison family only: a spelled
    /// comparison there is a word. At a step the subject is a node,
    /// which a comparison does not read: refused, naming the
    /// projection (`[:: > 10]`). `[>10]`, glued, stays the sibling
    /// step it was.
    fn short_left(&mut self) -> Result<Option<Operand>> {
        let Some(&(start, value)) = self.short_side.last() else {
            return Ok(None);
        };
        if matches!(self.peek(), Some(Token::Name { .. })) || !self.cmp_ahead() {
            return Ok(None);
        }
        let joined = || {
            let connective = match self.toks.get(self.pos - 1) {
                Some(Token::AmpAmp | Token::PipePipe) => true,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) => AND_WORDS.contains(&text.as_str()) || OR_WORDS.contains(&text.as_str()),
                _ => false,
            };
            // at the bracket's own level: nothing opened since its `[`
            // is still open
            let mut depth = 0i32;
            for t in &self.toks[start..self.pos] {
                match t {
                    Token::LParen | Token::LBracket | Token::MarkOpen | Token::IdAnchorOpen => {
                        depth += 1
                    }
                    Token::RParen | Token::RBracket => depth -= 1,
                    _ => {}
                }
            }
            connective && depth == 0
        };
        if self.pos != start && !(self.pos > start && joined()) {
            return Ok(None);
        }
        if value {
            return Ok(Some(Operand::Topic));
        }
        let member = Operand::Rel {
            steps: Vec::new(),
            projection: Some(Projection::Property(None)),
            anchor: Anchor::Current,
        };
        // the operator as it was written: the print is canonical, and
        // `[*= "x"]` was told as '[== *"x"*]', which nobody wrote
        let written = match self.peek() {
            Some(Token::Name { text, .. }) => text.clone(),
            Some(t) => t.written().trim_matches('\'').to_string(),
            None => String::new(),
        };
        let parsed = self.pred_primary_from(member)?;
        let named = match &parsed {
            PredExpr::Compare(_, _, r) if !written.is_empty() => {
                format!(":: {written} {}", crate::syntax::unparse::operand(r))
            }
            other => crate::syntax::unparse::pred_expr(other),
        };
        let short = named.strip_prefix("::").unwrap_or(&named).trim_start();
        let why = format!(
            "'[{short}]' at a step: the short comparison compares a value, and a step's \
             member is a node. Name what is compared: '[{named}]'"
        );
        self.short_refused = Some(why.clone());
        Err(QuarbError::parse(why))
    }

    fn predicate_inner(&mut self) -> Result<Predicate> {
        self.pos += 1; // consume '['
        // `[n]` / `[a..b]` — a lone bare number or range — is an
        // ordinal predicate. Both lex as a single name token
        // (digits, `-`, and `.` are all name characters).
        if let (
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }),
            Some(Token::RBracket),
        ) = (self.toks.get(self.pos), self.toks.get(self.pos + 1))
        {
            if let Ok(n) = text.parse::<i64>() {
                self.pos += 2;
                return Ok(Predicate::Index(n));
            }
            // A lone digit run that failed the i64 parse is an
            // overflowing index — error, rather than falling through
            // to a float operand whose truthiness keeps every node.
            let digits = text.strip_prefix('-').unwrap_or(text);
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(QuarbError::parse(format!(
                    "the ordinal [{text}] is out of range"
                )));
            }
            // a range of ordinals: both ends absent or whole
            // numbers, a stride after two of them (`2..x` is no
            // range, and `1.5..2` is refused)
            if let Some((start, end, stride)) = written_range(text)? {
                self.pos += 2;
                return Ok(Predicate::Range(start, end, stride));
            }
        }
        // `[..$n]`, `[$n..]`, `[1..$n]`, `[$a..$b]` — a positional
        // range with a parameter for a bound, inside a fragment body
        // (spec: Fragments): the form resolves at the invocation.
        if !self.def_params.is_empty()
            && let Some(pred) = self.range_form()
        {
            return Ok(pred);
        }
        // `[2; 4; 5]`, `[1; 3..4; -1]` — an ordinal list: ordinals
        // and ranges separated by `;`.
        if let Some(parts) = self.position_list()? {
            return Ok(Predicate::Positions(parts));
        }
        // `[..($.n)]` — a range open at its start with a computed
        // end, read as the other computed ranges are
        let expr = match self.open_start_range()? {
            Some(range) => PredExpr::Truthy(range),
            // The condition takes the null default at its own level,
            // as an expression after a pipe does (the user's ruling
            // of 2026-11-29, "the predicate reads what the pipe
            // reads"): `[::x ?? true]`, and `[!::x ?? true]`, the
            // negation's truth value defaulted. (A bracket read the
            // default only inside parentheses, and refused it bare:
            // "expected ']' to close a predicate".)
            None => {
                let condition = self.pred_or()?;
                self.coalesce_tail(condition)?
            }
        };
        self.expect(
            Token::RBracket,
            "']' to close a predicate (')' for the '(?' spelling)",
        )?;
        // Two ordinals joined by `||` / `&&` select nothing
        // sensible: the ordinal list is the spelling.
        if let PredExpr::Or(a, b) | PredExpr::And(a, b) = &expr
            && let (
                PredExpr::Truthy(Operand::Lit(Value::Int(x))),
                PredExpr::Truthy(Operand::Lit(Value::Int(y))),
            ) = (&**a, &**b)
        {
            return Err(QuarbError::parse(format!(
                "ordinals are listed with ';': write '[{x}; {y}]'"
            )));
        }
        // Brackets that look at no node — an expression of literals
        // and registers alone — are read at run time as an ordinal
        // or an ordinal list (spec: Ordinal Predicates), and at a step
        // a number made of an ordinal word other than the bracket's
        // own is one too: [`computed_ordinal`].
        // (a template's expansion alone is read the same way, once it
        // is filled: `q(… | [${$_}])`)
        let at_step = matches!(self.short_side.last(), Some(&(_, false)));
        if let PredExpr::Truthy(op) = &expr
            && (computed_ordinal(op, at_step) || matches!(op, Operand::Hole(_)))
        {
            return Ok(Predicate::Computed(op.clone()));
        }
        // A range is read once, before its candidates. One whose
        // bound reads the candidate (its node, the topic, at a step
        // the brackets' own ordinal) is no such range; it was judged
        // by its truth, a list that is never empty, and kept
        // everything. (After a pipe the brackets' own ordinal is
        // known where they are asked: `filter_command`.)
        if let PredExpr::Truthy(op @ Operand::Range { .. }) = &expr {
            let words = crate::syntax::local_ordinal::number(op);
            if at_step || words.is_none() {
                // (at a step the brackets' own ordinal is `$ord`)
                let own = words.is_some_and(|w| w.local).then_some("$ord");
                return Err(range_reads_a_candidate(op, own));
            }
        }
        Ok(Predicate::Expr(expr))
    }

    /// A positional range with a fragment parameter for a bound, the
    /// tokens after the `[`: `..` or `N..` then `$p`; `$p..`,
    /// `$p..N`, or `$p..` then `$q`; closed by the `]`. `None` leaves
    /// the tokens untouched.
    fn range_form(&mut self) -> Option<Predicate> {
        fn name_at(p: &Parser<'_>, i: usize) -> Option<String> {
            match p.toks.get(i) {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) => Some(text.clone()),
                _ => None,
            }
        }
        let is_param = |p: &Self, n: &str| p.def_params.iter().any(|d| d == n);
        let int_bound = |t: &str| -> Option<Bound> {
            if t.is_empty() {
                Some(Bound::Open)
            } else {
                t.parse::<i64>().ok().map(Bound::Int)
            }
        };
        let at = |p: &Self, i: usize, t: &Token| p.toks.get(i) == Some(t);
        // `..$p` / `N..$p`
        if let Some(text) = name_at(self, self.pos)
            && let Some(a) = text.strip_suffix("..")
            && let Some(start) = int_bound(a)
            && at(self, self.pos + 1, &Token::Dollar)
            && let Some(p) = name_at(self, self.pos + 2)
            && is_param(self, &p)
            && at(self, self.pos + 3, &Token::RBracket)
        {
            self.pos += 4;
            return Some(Predicate::RangeForm(start, Bound::Param(p)));
        }
        // `$p..` / `$p..N` / `$p..$q`
        if at(self, self.pos, &Token::Dollar)
            && let Some(text) = name_at(self, self.pos + 1)
            && let Some((p, b)) = text.split_once("..")
            && is_param(self, p)
        {
            let p = p.to_string();
            if b.is_empty()
                && at(self, self.pos + 2, &Token::Dollar)
                && let Some(q) = name_at(self, self.pos + 3)
                && is_param(self, &q)
                && at(self, self.pos + 4, &Token::RBracket)
            {
                self.pos += 5;
                return Some(Predicate::RangeForm(Bound::Param(p), Bound::Param(q)));
            }
            if let Some(end) = int_bound(b)
                && at(self, self.pos + 2, &Token::RBracket)
            {
                self.pos += 3;
                return Some(Predicate::RangeForm(Bound::Param(p), end));
            }
        }
        None
    }

    /// `..(expr)` where a bracket's index stands: a range open at its
    /// start whose end is computed (ruling 2026-11-24: a computed
    /// bound stands in parentheses, in the closed and the open
    /// forms), from the start to that ordinal. `None` leaves the
    /// tokens untouched. A bare `..$.n` is refused with the
    /// parentheses it wants.
    fn open_start_range(&mut self) -> Result<Option<Operand>> {
        if !matches!(
            self.peek(),
            Some(Token::Name { text, quoted: false, .. }) if text == ".."
        ) {
            return Ok(None);
        }
        match self.toks.get(self.pos + 1) {
            Some(Token::LParen) => {
                self.pos += 2;
                let end = self.additive()?;
                self.expect(Token::RParen, "')' to close the range's bound")?;
                Ok(Some(Operand::Range {
                    from: None,
                    to: Some(Box::new(end)),
                    step: None,
                }))
            }
            Some(Token::Dollar | Token::At) => Err(QuarbError::parse(
                "a range's computed bound stands in parentheses: '[..($.n)]', '[1..($.n)]', \
                 '[($.n)..]'",
            )),
            _ => Ok(None),
        }
    }

    /// The ordinal list after a `[`, when the brackets hold one:
    /// two or more bare ordinals / ranges separated by `;` (a
    /// single one is `Index` / `Range`, parsed by the caller).
    /// Consumes through the `]`; `None` leaves the tokens untouched.
    fn position_list(&mut self) -> Result<Option<Vec<Predicate>>> {
        let start = self.checkpoint();
        let mut parts = Vec::new();
        loop {
            let Some(Token::Name {
                text,
                quoted: false,
                ..
            }) = self.toks.get(self.pos)
            else {
                break;
            };
            let part = if let Ok(n) = text.parse::<i64>() {
                Predicate::Index(n)
            } else if text.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
                && !text.contains("..")
                && let Ok(f) = text.parse::<f64>()
                && let Some(n) = crate::pipeline::position_of_number(&Value::Float(f))
            {
                // a number that is no integer, by the rule of one
                // number (ruling 2026-11-24): `[1; 3.0]` is `[1; 3]`,
                // and a fraction picks nothing. (The list did not
                // parse with a float in it, at a step and after a
                // pipe.)
                Predicate::Index(n)
            } else if let Some((start, end, stride)) = written_range(text)? {
                Predicate::Range(start, end, stride)
            } else {
                break;
            };
            parts.push(part);
            self.pos += 1;
            match self.toks.get(self.pos) {
                Some(Token::Semi) => self.pos += 1,
                Some(Token::RBracket) if parts.len() >= 2 => {
                    self.pos += 1;
                    return Ok(Some(parts));
                }
                _ => break,
            }
        }
        self.rewind(&start);
        Ok(None)
    }

    /// A bare `and` / `or` / `not` where a connective may stand is
    /// refused with the pointer to the symbol and the dotted word.
    fn refuse_bare_bool_word(&self) -> Result<()> {
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && let Some((w, sym)) = BARE_BOOL_WORDS.iter().find(|(w, _)| w == text)
            // `not(x)` is the command `not` called on `x` (ruling
            // 2026-11-15); the bare word before an operand stays
            // retired
            && !(*w == "not" && matches!(self.toks.get(self.pos + 1), Some(Token::LParen)))
        {
            return Err(QuarbError::parse(format!(
                "the bare word '{w}' is retired: write '{sym}' (or the dotted '.{w}.')"
            )));
        }
        Ok(())
    }

    fn pred_or(&mut self) -> Result<PredExpr> {
        let first = self.pred_and()?;
        self.pred_or_from(first)
    }

    /// The rest of a disjunction after its first conjunction.
    fn pred_or_from(&mut self, first: PredExpr) -> Result<PredExpr> {
        let mut left = first;
        self.refuse_bare_bool_word()?;
        while self.eat_word(OR_WORDS)
            || matches!(self.peek(), Some(Token::PipePipe)) && {
                self.pos += 1;
                true
            }
        {
            let right = self.pred_and()?;
            self.refuse_bare_bool_word()?;
            left = PredExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn pred_and(&mut self) -> Result<PredExpr> {
        let first = self.pred_not()?;
        self.pred_and_from(first)
    }

    /// The rest of a conjunction after its first term.
    fn pred_and_from(&mut self, first: PredExpr) -> Result<PredExpr> {
        let mut left = first;
        while self.eat_word(AND_WORDS)
            || matches!(self.peek(), Some(Token::AmpAmp)) && {
                self.pos += 1;
                true
            }
        {
            let right = self.pred_not()?;
            left = PredExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn pred_not(&mut self) -> Result<PredExpr> {
        self.refuse_bare_bool_word()?;
        self.descend()?;
        let r = grow_stack(|| self.pred_not_inner());
        self.nest_depth -= 1;
        r
    }

    /// Whether a negation stands next: `!`, or its word in any of
    /// the languages (`.not.` is taken wherever `!` is, the user's
    /// ruling of 2026-11-29: "I would take .not. anywhere ! is
    /// taken").
    fn negation_ahead(&self) -> bool {
        matches!(self.peek(), Some(Token::Bang)) || self.peek_word(NOT_WORDS)
    }

    /// A negation binds to the atom after it (the user's ruling of
    /// 2026-11-29: "Users will expect tight binding, and it's more
    /// intuitive to require the parenthesis [!(...)]"): `[!::ok]`,
    /// `[!/child]`, `[!(::age > 18)]`. Where an operator follows the
    /// atom, the negation is that operator's left operand
    /// (`[!::age > 18]` compares the truth value of `::age`), which
    /// the run tells (`NEGATED_OPERAND`). It took the whole
    /// comparison after it.
    fn pred_not_inner(&mut self) -> Result<PredExpr> {
        if !self.negation_ahead() {
            return self.pred_primary();
        }
        // `[!> 3]` with a space lost (`[!>3]` is no following
        // sibling `3`) is not met here: the step is an atom
        let negated = self.negation_operand()?;
        // an operator after the atom takes the negation as its left
        // side: a comparison, or the arithmetic that opens one
        let arithmetic = self.concat_word_ahead().is_some()
            || matches!(self.peek(), Some(Token::SlashSpace { before: true }))
            || matches!(
                self.peek(),
                Some(Token::Name { text, quoted: false, .. })
                    if matches!(text.as_str(), "+" | "-" | "-." | "*" | "div" | "idiv" | "mod")
            );
        // (an ordering that lacks a space is told there, too)
        let ordering = matches!(self.peek(), Some(Token::Gt { .. } | Token::Lt { .. }));
        if arithmetic || ordering || self.cmp_ahead() {
            let left = self.multiplicative_from(negated)?;
            let left = self.additive_from(left)?;
            return self.pred_primary_from(left);
        }
        // alone, it is the condition's own negation
        fn condition(o: Operand) -> PredExpr {
            match o {
                Operand::Not(inner, _) => PredExpr::Not(Box::new(condition(*inner))),
                atom => PredExpr::Truthy(atom),
            }
        }
        Ok(condition(negated))
    }

    /// `!atom`, the negation with the one atom it takes; `!!atom`
    /// negates twice.
    fn negation_operand(&mut self) -> Result<Operand> {
        // the word it was written in, where it was one (`.not.`)
        let word = match self.peek() {
            Some(Token::Name { text, .. }) => Some(text.clone()),
            _ => None,
        };
        self.pos += 1;
        self.descend()?;
        let inner = if self.negation_ahead() {
            self.negation_operand()
        } else {
            self.unary()
        };
        self.nest_depth -= 1;
        Ok(Operand::Not(Box::new(inner?), word))
    }

    fn pred_primary(&mut self) -> Result<PredExpr> {
        if let Some(left) = self.short_left()? {
            return self.pred_primary_from(left);
        }
        let left = self.additive()?;
        self.pred_primary_from(left)
    }

    /// A comparison (or chain) whose left side is already parsed —
    /// the topic, after a pipe that opens with the operator.
    fn pred_primary_from(&mut self, left: Operand) -> Result<PredExpr> {
        // after a pipe or an opening parenthesis the operator opens
        // the command (`| > 3`, `map(> 0 ? …)`), after an opening
        // bracket the short comparison (`[> 3]`): no space before it
        let opens = self.pos > 0
            && matches!(
                self.toks.get(self.pos - 1),
                Some(Token::Pipe | Token::LParen | Token::LBracket)
            );
        // `::x!> 3`, `::x !>3` — a negated ordering that lacks a
        // space on one side: nothing else is written so after an
        // operand
        if matches!(self.peek(), Some(Token::Bang))
            && let Some(t @ (Token::Gt { .. } | Token::Lt { .. })) = self.toks.get(self.pos + 1)
        {
            let c = if matches!(t, Token::Gt { .. }) {
                '>'
            } else {
                '<'
            };
            return Err(QuarbError::parse(format!(
                "'!{c}' is an operator and takes a space on both sides: write ' !{c} '"
            )));
        }
        if let Some(t @ (Token::Gt { spaced: false, .. } | Token::Lt { spaced: false, .. })) =
            self.peek()
        {
            let c = if matches!(t, Token::Gt { .. }) {
                '>'
            } else {
                '<'
            };
            return Err(QuarbError::parse(format!(
                "'{c}' glued to what follows is the sibling step; the comparison \
                 is spaced: '::x {c} 3'"
            )));
        }
        // `::x> 3` — spaced on one side only: neither the step nor
        // the comparison (spec: Lexical Disambiguation).
        if !opens
            && let Some(t @ (Token::Gt { before: false, .. } | Token::Lt { before: false, .. })) =
                self.peek()
        {
            let c = if matches!(t, Token::Gt { .. }) {
                '>'
            } else {
                '<'
            };
            return Err(QuarbError::parse(format!(
                "'{c}' is an operator and takes a space on both sides: write ' {c} ' \
                 (the sibling step is glued to its name: '{c}name')"
            )));
        }
        if let Some(op) = self.cmp_op() {
            // `==` / `!==` are the pattern comparisons: a regex or
            // pattern literal rides them only. `=` / `!=` are
            // equality; a literal pattern after them is refused with
            // the pointer.
            match (op, self.peek()) {
                (CmpOp::Eq, Some(Token::Regex(_))) => {
                    return Err(QuarbError::parse(
                        "'= (/…/)' is retired: the pattern comparison is '== (/…/)'",
                    ));
                }
                (CmpOp::Ne, Some(Token::Regex(_))) => {
                    return Err(QuarbError::parse(
                        "'!= (/…/)' is retired: the pattern comparison is '!== (/…/)'",
                    ));
                }
                _ => {}
            }
            if matches!(op, CmpOp::Eq | CmpOp::Ne | CmpOp::Match | CmpOp::NotMatch)
                && let Some(right) =
                    self.pattern_operand(matches!(op, CmpOp::Match | CmpOp::NotMatch))?
            {
                if matches!(op, CmpOp::Eq | CmpOp::Ne) {
                    let eq = if matches!(op, CmpOp::Eq) { "==" } else { "!==" };
                    return Err(QuarbError::parse(format!(
                        "a pattern literal after '{}' is retired: the pattern comparison is '{eq}' ('{eq} {}')",
                        op.symbol(),
                        crate::syntax::unparse::operand_text(&right)
                    )));
                }
                let op = match op {
                    CmpOp::Match => CmpOp::Eq,
                    CmpOp::NotMatch => CmpOp::Ne,
                    op => op,
                };
                return Ok(PredExpr::Compare(left, op, right));
            }
            let right = self.additive()?;
            // A further operator continues a chain (spec: Chains in
            // Predicates): `a R b S c` is `a R b && b S c`, every
            // operand evaluated once, any comparison operators.
            let mut operands = vec![left, right];
            let mut ops = vec![op];
            while let Some(next) = self.cmp_op() {
                ops.push(next);
                operands.push(self.additive()?);
            }
            if ops.len() == 1 {
                let right = operands.pop().unwrap();
                let left = operands.pop().unwrap();
                return Ok(PredExpr::Compare(left, op, right));
            }
            Ok(PredExpr::Chain(operands, ops))
        } else {
            Ok(PredExpr::Truthy(left))
        }
    }

    /// Ruling #33 — a pattern literal after `=` / `!=`: a glued,
    /// strictly alternating chain of bare `*` and quoted strings —
    /// `*"sub"*` contains, `"app"*` prefix, `*".gz"` suffix,
    /// `*"a"*"b"*` multi-segment. Adjacency is the syntax: the
    /// first token may be spaced (it follows the operator), every
    /// later one must be glued — a spaced `*` is multiplication's
    /// spelling and never a pattern segment. Returns None (position
    /// restored) when the tokens aren't a pattern, so a plain
    /// string or arithmetic parses as before.
    ///
    /// After `==` / `!==` (`bare`), a quoted string with no star is
    /// a pattern too — the glob without a wildcard: literal text,
    /// anchored at both ends, as in the shell. It is not a regex.
    fn pattern_operand(&mut self, bare: bool) -> Result<Option<Operand>> {
        let start = self.checkpoint();
        let star = |t: &Token| matches!(t, Token::Name { text, quoted: false, .. } if text == "*");
        let is_glued = |t: &Token| match t {
            Token::Name { glued, .. } => *glued,
            _ => false,
        };
        let mut segs: Vec<PatSeg> = Vec::new();
        loop {
            let Some(tok) = self.peek() else { break };
            let first = segs.is_empty();
            if !first && matches!(tok, Token::Interp(_)) {
                return Err(QuarbError::parse(
                    "a pattern segment must be a literal string — \
                     an interpolated \"${...}\" hole cannot glob; \
                     use == with a path for a dynamic pattern",
                ));
            }
            if !first && !is_glued(tok) {
                break;
            }
            match tok {
                t if star(t) => {
                    if matches!(segs.last(), Some(PatSeg::Star)) {
                        break;
                    }
                    segs.push(PatSeg::Star);
                }
                Token::Name {
                    text, quoted: true, ..
                } => {
                    if matches!(segs.last(), Some(PatSeg::Lit(_))) {
                        break;
                    }
                    segs.push(PatSeg::Lit(text.clone()));
                }
                _ => break,
            }
            self.pos += 1;
        }
        let stars = segs.iter().filter(|s| matches!(s, PatSeg::Star)).count();
        let lits = segs.len() - stars;
        if stars >= 1 && lits >= 1 {
            // A glued tail that is neither a star nor a string
            // (`*"a"*x`, `*"a"3`) is a malformed segment, not a
            // separate token — refuse rather than half-match.
            if let Some(t) = self.peek()
                && is_glued(t)
            {
                return Err(QuarbError::parse(
                    "a pattern segment must be a quoted string or the \
                     glob star",
                ));
            }
            return Ok(Some(Operand::Pattern(segs)));
        }
        if bare && stars == 0 && lits == 1 {
            // `== "x"`: only when the string is the whole operand —
            // a glued or arithmetic continuation is an expression.
            let continues = match self.peek() {
                Some(Token::Name {
                    glued,
                    text,
                    quoted: false,
                    ..
                }) => *glued || matches!(text.as_str(), "+" | "-" | "*" | "div" | "mod"),
                Some(Token::Name {
                    glued,
                    quoted: true,
                    ..
                }) => *glued,
                Some(Token::SlashSpace { before: true }) => true,
                Some(Token::Interp(_)) => true,
                _ => false,
            };
            if !continues {
                return Ok(Some(Operand::Pattern(segs)));
            }
        }
        if stars == 1 && lits == 0 {
            // The bare `= *` (and the spaced `= * \"x\"`): a lone
            // star is not a pattern.
            return Err(QuarbError::parse(
                "a lone '*' is not a pattern — attach it to a string \
                 (*\"...\"*, \"...\"*), quote it ('*') to compare \
                 against the literal star, or test existence with the \
                 bare key",
            ));
        }
        self.rewind(&start);
        Ok(None)
    }

    /// A value expression at additive precedence: `term (+|- term)*`.
    /// The spaced `+` / `-` lex as lone name tokens (glued they are
    /// name characters), so the operator test is exact-text.
    fn additive(&mut self) -> Result<Operand> {
        let left = self.multiplicative()?;
        self.additive_from(left)
    }

    /// The additive loop from a left operand already read. The
    /// concatenation operators `++`, `++!` and `+@+` stand at this
    /// level with `+` and `-`, left-associative (spec: Concatenation).
    fn additive_from(&mut self, mut left: Operand) -> Result<Operand> {
        let mut links = 0usize;
        loop {
            links += 1;
            if links > MAX_CHAIN {
                return Err(chain_too_long());
            }
            if let Some(mode) = self.concat_word_ahead() {
                left = self.concat_rest(mode, left)?;
                continue;
            }
            let op = match self.peek() {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "+" => ArithOp::Add,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "-" => ArithOp::Sub,
                // `a -. b`: the monus (ruling 2026-11-21)
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "-." => ArithOp::Monus,
                // `a -::b`: the minus glued to a projection is the
                // descending key marker, never a one-sided minus
                Some(Token::Desc) => {
                    return Err(QuarbError::parse(
                        "a binary minus is spaced on both sides: write 'a - b' (a glued '-::key' is the descending sort key)",
                    ));
                }
                _ => {
                    self.one_sided_arith(&left)?;
                    break;
                }
            };
            self.refuse_glued_arith(&left)?;
            self.pos += 1;
            let right = self.multiplicative()?;
            self.refuse_glued_arith(&right)?;
            left = Operand::Arith {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    /// A concatenation operator at the cursor: the spaced word `++`
    /// (`++!` with the bang glued, as `+|!` was) or `+@+`.
    fn concat_word_ahead(&self) -> Option<ConcatMode> {
        let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
        else {
            return None;
        };
        match text.as_str() {
            "++" if matches!(self.toks.get(self.pos + 1), Some(Token::Bang)) => {
                Some(ConcatMode::Overwrite)
            }
            // `++?`, the question mark glued as the bang is
            "++" if matches!(
                self.toks.get(self.pos + 1),
                Some(Token::Question { spaced: false })
            ) =>
            {
                Some(ConcatMode::Keep)
            }
            "++" => Some(ConcatMode::Merge),
            "+@+" => Some(ConcatMode::Item),
            _ => None,
        }
    }

    /// The concatenation after its operator: the right side at the
    /// multiplicative level, or `%(…)` as a row under the table
    /// literal's rules (positional by the left side's header, named,
    /// or both).
    fn concat_rest(&mut self, mode: ConcatMode, left: Operand) -> Result<Operand> {
        self.pos += if matches!(mode, ConcatMode::Overwrite | ConcatMode::Keep) {
            2
        } else {
            1
        };
        let right = if matches!(self.peek(), Some(Token::Percent))
            && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
        {
            self.pos += 2;
            Operand::Row(self.record_row()?)
        } else {
            self.multiplicative()?
        };
        Ok(Operand::Concat {
            mode,
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    /// An arithmetic operator spaced on one side only, after a
    /// complete operand (spec: Lexical Disambiguation): `::v -1`
    /// lexes the sign into the literal, `::v- 1` the dash into the
    /// name. Neither is an operation; both get the pointer to the
    /// spaced spelling rather than a message about the stray
    /// literal.
    fn one_sided_arith(&self, left: &Operand) -> Result<()> {
        let Some(Token::Name {
            text,
            quoted: false,
            glued: false,
        }) = self.peek()
        else {
            return Ok(());
        };
        let numeric = |t: &str| t.starts_with(|c: char| c.is_ascii_digit() || c == '.');
        let mut chars = text.chars();
        let op = match (chars.next(), chars.as_str()) {
            (Some('-'), rest) if numeric(rest) && self.in_option_value => return Ok(()),
            (Some(c @ ('+' | '-' | '*')), rest) if numeric(rest) => c,
            (_, _) if numeric(text) => {
                match crate::syntax::unparse::operand_text(left).chars().last() {
                    Some(c @ ('+' | '-' | '*')) => c,
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        };
        Err(QuarbError::parse(format!(
            "'{op}' is an operator and takes a space on both sides: write ' {op} '"
        )))
    }

    /// An operation written as one word, `5-3`, `2*3`, `5.5+3`: the
    /// signs are name characters, so the word is a text, and
    /// `= 5-3` printed itself where `= 5-3 * 2` answered null, both
    /// without a word. Refused naming the spaced form in two places
    /// (the user's ruling of 2026-12-16, IM17 under AS253): the whole
    /// expression after `=`, and an operand of an arithmetic operator
    /// or of the sign. `o` is the operand just read, the parser
    /// standing after it; a group that holds the word alone counts as
    /// the word. Anywhere else the word is the text it was: a
    /// comparison's side (`[::isbn = 978-0]`), an item, a call's
    /// operand or option (`cut(-c=1-3)`), a side of `++`. A word that
    /// is a literal of the language (the period `2025-10`, the number
    /// `2.89e-82`) is that literal, and a quoted one a text.
    fn refuse_glued_arith(&self, o: &Operand) -> Result<()> {
        let Operand::Lit(Value::Str(text)) = o else {
            return Ok(());
        };
        let before = self.toks[..self.pos.min(self.toks.len())]
            .iter()
            .rev()
            .find(|t| !matches!(t, Token::RParen));
        match before {
            Some(Token::Name {
                text: word,
                quoted: false,
                ..
            }) if word == text => {}
            _ => return Ok(()),
        }
        let number = |t: &str| {
            matches!(
                literal_value(t, false, &|e| self.expander.unit_scale(e)),
                Value::Int(_) | Value::Float(_)
            )
        };
        // (a sign may open the first number, and the second)
        let parts = text
            .char_indices()
            .filter(|(at, c)| *at > 0 && matches!(c, '-' | '*' | '+'))
            .map(|(at, c)| (&text[..at], c, &text[at + 1..]))
            .find(|(a, _, b)| number(a) && number(b));
        match parts {
            Some((a, op, b)) => Err(QuarbError::parse(format!(
                "'{op}' is an operator and takes a space on both sides: write '{a} {op} {b}' \
                 ('{text}' is one word, a text; write it in quotes where the text is meant)"
            ))),
            None => Ok(()),
        }
    }

    /// `unary ((*|div|idiv|mod) unary)*`. A bare `*` here follows a
    /// complete operand, so it is multiplication, not the wildcard.
    fn multiplicative(&mut self) -> Result<Operand> {
        let left = self.unary()?;
        self.multiplicative_from(left)
    }

    /// The multiplicative loop from a left operand already read.
    fn multiplicative_from(&mut self, mut left: Operand) -> Result<Operand> {
        let mut links = 0usize;
        loop {
            links += 1;
            if links > MAX_CHAIN {
                return Err(chain_too_long());
            }
            let op = match self.peek() {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "*" => ArithOp::Mul,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "div" => ArithOp::Div,
                // `a / b`: the slash between white space after a value
                // is `div` (ruling AS174); the printer writes `div`
                Some(Token::SlashSpace { before: true }) => ArithOp::Div,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "idiv" => ArithOp::IDiv,
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "mod" => ArithOp::Mod,
                // `x` — the matrix product, at the level of `*`.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "x" => ArithOp::MatMul,
                _ => break,
            };
            // (the matrix product refuses a text in its own words)
            let numbers = op != ArithOp::MatMul;
            if numbers {
                self.refuse_glued_arith(&left)?;
            }
            self.pos += 1;
            let right = self.unary()?;
            if numbers {
                self.refuse_glued_arith(&right)?;
            }
            left = Operand::Arith {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    /// Unary minus, a parenthesized group, or a plain operand. A
    /// parenthesized boolean expression in operand position is its
    /// truth value, so `(a or b) and c` still groups as before.
    fn unary(&mut self) -> Result<Operand> {
        self.descend()?;
        let r = grow_stack(|| self.unary_inner());
        self.nest_depth -= 1;
        r
    }

    /// The node read glued to an operand (spec: Attached Regulae).
    fn node_read(&mut self, o: Operand) -> Result<Operand> {
        // `X:.name` / `X:%.` — the node read (spec: Attached
        // Regulae): an accessor glued to a node operand reads the
        // regula attached to the node it reaches, or the record of
        // them. The node side is a bare node operand — a path, a
        // mark, `$$_`, `$$N`, an edge's end `$-:source` — without
        // a projection (a projected path is a value, and a value
        // carries no attachments), or a record's field holding a
        // node reference (`:source` on an edges row).
        let Some(Token::Capsa(body)) = self.peek() else {
            return Ok(o);
        };
        let body = body.clone();
        let reg = attached_ref(&body)?;
        let bare = |o: &Operand| {
            matches!(
                o,
                Operand::Rel {
                    projection: None,
                    ..
                } | Operand::Ctx {
                    projection: None,
                    ..
                } | Operand::Field { .. }
            )
        };
        let ok = match &o {
            Operand::Invoking(inner) | Operand::Position(inner) | Operand::Driver(inner) => {
                bare(inner)
            }
            other => bare(other),
        };
        if !ok {
            return Err(QuarbError::parse(format!(
                "':{body}' reads what is attached to a node: write it after a node path (<-link:{body}, \\/*:{body}), an edge's end ($-:target:{body}), a node-valued field (:source:{body}), or alone for the current node (:{body})"
            )));
        }
        self.pos += 1;
        Ok(Operand::PeerReg {
            at: Some(Box::new(o)),
            reg,
        })
    }

    fn unary_inner(&mut self) -> Result<Operand> {
        // `base:name` — a record's field, chained for
        // nested records; a leading `:name` reads the topic's field.
        // a leading colon reads the topic's field bare; `$_:name`
        // writes the topic out (the flag tells them apart under a
        // row in reach, ruling 2026-11-05)
        let leading_colon = matches!(self.peek(), Some(Token::Field));
        let mut o = if leading_colon {
            Operand::Topic
        } else if self.leading_key_ahead() {
            // `:($.k)`, `:$.k` alone: the topic's field by a held
            // key (spec: Projection by the Glued Colon, the key
            // held), as the leading `:name` reads it by a written one
            self.pos += 1;
            let shape = self.project_shape()?;
            Operand::Projected {
                base: Box::new(Operand::Topic),
                shape,
            }
        } else if let Some(Token::Capsa(body)) = self.peek() {
            // `:.name` / `:%.` alone — the node read of the current
            // node (spec: Attached Regulae), inside a predicate as
            // in a command.
            let reg = attached_ref(&body.clone())?;
            self.pos += 1;
            Operand::PeerReg { at: None, reg }
        } else {
            self.unary_primary()?
        };
        // `VALUE-->` — a node reference resolved to its node (spec:
        // The Capsa, "Node references"): `$.Name-->`, `$.Name-->/kid::x`.
        // The value is the id anchor's expression; the path goes on
        // from the node it names. A path operand keeps its own
        // resolution axis (`$$.e-->ref`, `::ref-->`).
        if matches!(self.peek(), Some(Token::Resolve))
            && matches!(
                o,
                Operand::Recall(_) | Operand::Field { .. } | Operand::Index { .. }
            )
            && !matches!(
                self.toks.get(self.pos + 1),
                Some(Token::Name { glued: true, .. })
            )
        {
            self.pos += 1;
            if let Operand::Rel {
                steps, projection, ..
            } = self.rel_operand_continue(Vec::new())?
            {
                o = Operand::Rel {
                    steps,
                    projection,
                    anchor: Anchor::Id(Box::new(o)),
                };
            }
        }
        let mut o = self.node_read(o)?;
        let mut reads = 0usize;
        loop {
            reads += 1;
            if reads > MAX_CHAIN {
                return Err(reads_too_long());
            }
            match self.peek() {
                // `//speech::cite[3]`, `//x::head:year` — what is
                // glued to the projection of a path that walks is
                // read on each node the path reaches, on its own
                // value, as at the head of a query (the user's
                // ruling of 2026-11-27; it was read on the operand's
                // value, the list of every node's, so `[3]` was the
                // third NODE's whole value).
                Some(Token::LBracket | Token::Field)
                    if o.reads_each_node()
                        // (after a parenthesis the bracket reads what
                        // the group answers: `(//speech::cite)[3]`)
                        && !matches!(
                            self.pos.checked_sub(1).and_then(|at| self.toks.get(at)),
                            Some(Token::RParen)
                        )
                        && (matches!(self.peek(), Some(Token::LBracket))
                            || matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. }))) =>
                {
                    let glued = self.value_reads(false)?;
                    if glued.is_empty() {
                        break;
                    }
                    o = Operand::RelRead {
                        rel: Box::new(o),
                        reads: glued,
                    };
                }
                // `:source:.l` — a node read after a field chain
                // (the field holds a node reference).
                Some(Token::Capsa(_)) => {
                    o = self.node_read(o)?;
                }
                // `v:@(…)`, `v:%(…)`, `t:#(…)`, `v:(…)`, `t:$.proj` —
                // the projection operator (spec: The Projection
                // Operator): the shape applied to the value.
                Some(Token::ProjectColon) => {
                    self.pos += 1;
                    // `v:%(…)` — a record glued to a value by the
                    // colon is the record after the pipe, `v | %(…)`
                    // (0.79; the user's ruling of 2026-12-09, AS204),
                    // as a record glued to a path is (AS177).
                    if matches!(self.peek(), Some(Token::Percent))
                        && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                    {
                        o = self.record_after(o)?;
                    } else {
                        let shape = self.project_shape()?;
                        o = Operand::Projected {
                            base: Box::new(o),
                            shape,
                        };
                    }
                }
                // `v&$.f`, `v&$.f!`, `v&$.f!!` — the sigil glued to a
                // value applies the held quarq to it (spec: Quarqs,
                // the held quarq's recalls); `&&` lexes apart, and a
                // path takes its own `&` before this loop
                Some(Token::Amp) if matches!(self.toks.get(self.pos + 1), Some(Token::Dollar)) => {
                    self.pos += 1;
                    let reg = self.splice_register()?;
                    let shot = self.splice_suffix()?;
                    o = Operand::Apply {
                        base: Box::new(o),
                        reg,
                        shot,
                    };
                }
                // `/row::($.k)`, `/row::$.k`, `/row:::("ident")` — a
                // key held after the colons, read at their level on
                // each node the path reaches (the user's ruling of
                // 2026-11-29: "fill the gaps, including the computed
                // key")
                Some(Token::ColonColon | Token::ColonColonColon) if self.held_key_ahead() => {
                    if !matches!(
                        o,
                        Operand::Rel {
                            projection: None,
                            ..
                        }
                    ) {
                        return Err(QuarbError::parse(
                            "a key held after '::' or ':::' is read on a node: write it after a \
                             path ('/row::($.k)') or alone for the current node ('::($.k)'); a \
                             record's field by a held key takes one colon, 'v:($.k)'",
                        ));
                    }
                    let shape = self.held_key_shape()?;
                    o = Operand::Projected {
                        base: Box::new(o),
                        shape,
                    };
                }
                // `REF::prop`: a property read through the node the
                // value names (spec: reading through a reference)
                Some(Token::ColonColon) => {
                    self.pos += 1;
                    let name = self.opt_projection_name();
                    o = Operand::Through {
                        base: Box::new(o),
                        projection: Projection::Property(name),
                    };
                }
                // `v:"${$.k}_id"` — a double-quoted key interpolates,
                // as every double-quoted name does (the user's ruling
                // of 2026-11-29: "agreed, steps as well"): the text
                // it makes is the key held
                Some(Token::Field)
                    if matches!(self.toks.get(self.pos + 1), Some(Token::Interp(_))) =>
                {
                    self.pos += 1;
                    let key = self.unary_primary()?;
                    o = Operand::Projected {
                        base: Box::new(o),
                        shape: ProjShape::Value(Box::new(key)),
                    };
                }
                Some(Token::Field) => {
                    self.pos += 1;
                    let (name, quoted) = match self.bump() {
                        Some(Token::Name { text, quoted, .. }) => (text.clone(), *quoted),
                        _ => return Err(QuarbError::parse("expected a field name after ':'")),
                    };
                    // On a bare node path the single colon is the
                    // core rung (`/a/x:name`, `(-->):name`).
                    if let Operand::Rel {
                        projection: projection @ None,
                        ..
                    } = &mut o
                    {
                        *projection = Some(Projection::CoreMeta(canonical_core_field(name)));
                        continue;
                    }
                    // `:%provenance` / `:@origin` on a value: its
                    // provenance in the record or the list shape. A
                    // quoted name is a field so named (`:"@type"`, a
                    // JSON-LD block's).
                    if !quoted && name.starts_with(['%', '@']) {
                        o = Operand::ValueMeta {
                            base: Box::new(o),
                            key: name,
                        };
                        continue;
                    }
                    let bare = leading_colon && matches!(o, Operand::Topic);
                    o = Operand::Field {
                        base: Box::new(o),
                        name,
                        bare,
                    };
                    // `:Fare@{:Pclass}[-1]` — the windowed read
                    if matches!(self.peek(), Some(Token::PushAt)) {
                        o = self.windowed_read(o)?;
                    }
                }
                // `value[i]`, `value[a..b]`, `table[i; j]`, `t[[label]]`
                // — brackets after a value expression read inside it
                // (spec: Indexing a Value); a path step took its own
                // predicates already, and what a path projects is a
                // value (`::tags[1]`, ruling 2026-11-21).
                Some(Token::LBracket) if self.takes_brackets(&o) => {
                    o = self.bracket_on(o)?;
                }
                _ => break,
            }
        }
        // `value:::key` — a descriptor of the value, glued (draft
        // 166): `$,df:::index`, `$_:::dim`, `t:::header`, what the
        // pipe form `| :::key` answers, the value piped through it.
        // Any other key after a value is retired (draft 157): a
        // value's provenance reads through the shape sigils only. A
        // node path parsed its own `:::` as the adapter rung already.
        while matches!(self.peek(), Some(Token::ColonColonColon)) {
            if let Some(Token::Name {
                text,
                quoted: false,
                ..
            }) = self.toks.get(self.pos + 1)
                && matches!(
                    text.as_str(),
                    "fields"
                        | "keys"
                        | "header"
                        | "type"
                        | "dim"
                        | "nrows"
                        | "ncols"
                        | "index"
                        | "name"
                )
            {
                let key = text.clone();
                self.pos += 2;
                o = Operand::Piped {
                    expr: Box::new(o),
                    commands: vec![Command::Expr(Operand::Rel {
                        steps: Vec::new(),
                        projection: Some(Projection::AdapterMeta(key)),
                        anchor: Anchor::Current,
                    })],
                };
                continue;
            }
            if !matches!(
                o,
                Operand::Recall(_)
                    | Operand::Topic
                    | Operand::Field { .. }
                    | Operand::ValueMeta { .. }
                    | Operand::Piped { .. }
                    | Operand::PeerReg { .. }
            ) {
                return Err(QuarbError::parse(
                    "':::key' after a value is retired: its provenance reads as ':%provenance' (the record; ':%provenance:source' for one key), ':@provenance', ':%origin' or ':@origin'",
                ));
            }
            self.pos += 1;
            let key = self.require_projection_name("value provenance `:::`")?;
            // (the pointer named `:%provenance:KEY` for any key, a
            // spelling that reads null where the record has no such
            // field: `:::provenance` was sent to
            // `:%provenance:provenance`; lang's finding of
            // 2026-11-29)
            let field = matches!(
                key.as_str(),
                "source"
                    | "path"
                    | "field"
                    | "instant"
                    | "instant-from"
                    | "dpid"
                    | "claim"
                    | "count"
                    | "at-most"
                    | "query"
                    | "elided"
                    | "text"
            );
            return Err(QuarbError::parse(if field {
                format!(
                    "':::{key}' after a value is retired: its provenance reads as \
                     ':%provenance:{key}' (a field of the record ':%provenance'), \
                     ':@provenance', ':%origin' or ':@origin'"
                )
            } else {
                format!(
                    "':::{key}' after a value is retired: its provenance reads as \
                     ':%provenance' (the record; ':%provenance:source' for one field), \
                     ':@provenance', ':%origin' or ':@origin'"
                )
            }));
        }
        // `:A<int>`, `::price<float>`, `:A<*>` — the typed projector
        // (spec: Projectors, draft 166): the trait brackets glued to a
        // bare projection declare the field it names. The unit trait
        // `<_h>` (ruling 2026-11-08) glues to any projection spelling
        // — `::x`, `:x`, `$.x`, `$-::x`, `$-:total` — and never to a
        // literal or a parenthesized expression, whose road is
        // `| convert(h)`.
        let bracket_word = |starts: fn(&str) -> bool| {
            matches!(
                (self.peek(), self.toks.get(self.pos + 1)),
                (
                    Some(Token::Lt { spaced: false, .. }),
                    Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    })
                ) if starts(text)
            )
        };
        let unit_word = bracket_word(|t| t.starts_with('_'));
        // the offset trait (`<+02:00>`, `<Z>`, ruling 2026-11-10)
        // glues wherever the unit trait does
        let offset_word = bracket_word(|t| crate::value::offset_word(t).is_some());
        let any_word = bracket_word(|_| true);
        if is_bare_projection(&o)
            || unit_word
            || offset_word
            || (any_word && is_projection_spelling(&o))
        {
            let start = self.pos;
            if let Some(typing) = self.typing_brackets()? {
                // an offset trait on what is no projection: the
                // pointer at the command, as the unit trait's at
                // `convert`
                if let Some(m) = typing.declared().and_then(|t| t.offset())
                    && !is_projection_spelling(&o)
                {
                    let spelled = crate::syntax::unparse::operand(&o);
                    let word = crate::value::offset_spelling(m);
                    return Err(QuarbError::parse(format!(
                        "'{spelled}<{word}>' puts an offset trait on a value: the trait glues to \
                         a projection ('::at<{word}>'); a value takes the command, \
                         '{spelled} | offset({word})'"
                    )));
                }
                // the brackets after a list read, `:@marks<int>`, say
                // the type of the list's items (spec: "List columns")
                let typing = match is_list_read(&o) {
                    true => crate::value::Typing::of_list(Some(typing)),
                    false => typing,
                };
                let offset = typing.declared().is_some_and(|t| t.offset().is_some());
                // `-c=:bar:A<int>`: a column named by its path of
                // levels, in the table constructor's options
                let levelled = self.path_projectors && field_path(&o).is_some();
                match typing.unit() {
                    None if levelled && !offset => {
                        o = Operand::Typed {
                            inner: Box::new(o),
                            typing,
                        };
                    }
                    // an offset trait reads on any projection spelling
                    None if offset => {
                        o = Operand::Typed {
                            inner: Box::new(o),
                            typing,
                        };
                    }
                    // a type trait on a projection that is no bare one
                    // (`$-::price<float>`, `$.x<int>`) declares nothing
                    // here: the pointer at the cast (lang's note,
                    // 2026-11-08), where the brackets once fell through
                    // to "unexpected trailing input"
                    // a type on a projection that is no bare one,
                    // `$-::since<int>`, `$$0::n<float>`, `$.x<int>`:
                    // the read under the type (ruling 2026-11-29: "A
                    // type stands on a read in the same way"). It
                    // was refused below, "a trait describes a
                    // field, never a value".
                    None if !is_bare_projection(&o)
                        && is_projection_spelling(&o)
                        && typing.declared().is_some() =>
                    {
                        o = Operand::Typed {
                            inner: Box::new(o),
                            typing,
                        };
                    }
                    None if !is_bare_projection(&o) && is_projection_spelling(&o) => {
                        let spelled = crate::syntax::unparse::operand(&o);
                        // where the field is made, shown with the
                        // read as written; a typing that names no one
                        // type keeps the general pointer
                        let pointer = match crate::syntax::ast::declare_the_field(&o, &typing) {
                            p if p.is_empty() => format!(
                                " — a bare projection ('::price{}') or a key ('price{} = \
                                 {spelled}') declares one",
                                typing.spelling(),
                                typing.spelling()
                            ),
                            p => p,
                        };
                        return Err(QuarbError::parse(format!(
                            "'{spelled}{}' declares a column and reads nothing: a read has no \
                             column to declare{pointer}",
                            typing.spelling()
                        )));
                    }
                    None if !is_bare_projection(&o) => self.pos = start,
                    Some(u) if !is_projection_spelling(&o) => {
                        let spelled = crate::syntax::unparse::operand(&o);
                        return Err(QuarbError::parse(format!(
                            "'{spelled}<_{u}>' puts a unit trait on a value: the trait glues to a \
                             projection ('::time<_{u}>'); a value converts, '{spelled} | convert({u})'"
                        )));
                    }
                    // (a walk's facts take the trait as any held
                    // value does: `$total<_h>` and `@total<_h>` are
                    // conversions, rulings 2026-11-21)
                    _ => {
                        o = Operand::Typed {
                            inner: Box::new(o),
                            typing,
                        };
                    }
                }
            }
        }
        Ok(o)
    }

    /// The value of one option of the table constructor, the cursor
    /// on its `=` (or past the option, where it has none).
    fn table_option_value(&mut self, name: &str) -> Result<Option<Operand>> {
        let value = if matches!(self.peek(), Some(Token::OptEq)) {
            self.pos += 1;
            // The header's names read bare or quoted, as a
            // literal's header does; so does the header's name.
            if matches!(name, "--name" | "-n")
                && let Some(Token::Name { text, .. }) = self.peek()
            {
                let text = text.clone();
                self.pos += 1;
                Some(Operand::Lit(Value::Str(text)))
            } else if matches!(self.peek(), Some(Token::At))
                && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            {
                self.pos += 2;
                let (items, _) = self.list_items(true, false)?;
                Some(Operand::List(items))
            } else if matches!(self.peek(), Some(Token::Percent))
                && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
            {
                // the typed header, a record of names and types;
                // the dictionary of words (`--units=%(pounds =
                // _lb)`), whose `_lb` reads as the unit in an
                // option's value
                self.pos += 2;
                let outer = (self.in_option_value, self.option_value_from);
                self.in_option_value = true;
                self.option_value_from = self.pos;
                let row = self.record_row();
                (self.in_option_value, self.option_value_from) = outer;
                Some(Operand::Row(row?))
            } else if matches!(self.peek(), Some(Token::LParen)) && matches!(name, "--index" | "-i")
            {
                // `-i=(:first; :second)` — the composite index, the
                // levels outer first (spec: The Table, "The index")
                Some(self.projector_list()?)
            } else if matches!(self.peek(), Some(Token::LParen)) && self.option_tuple_ahead() {
                Some(self.option_tuple()?)
            } else {
                Some(self.unary()?)
            }
        } else {
            None
        };
        Ok(value)
    }

    /// `(:first; :second)` — a parenthesised list of projectors, the
    /// cursor on `(`: the composite index's levels, folded to the
    /// literal list of projectors they spell.
    fn projector_list(&mut self) -> Result<Operand> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            let mut item = self.unary()?;
            head_projections(&mut item);
            items.push(item);
            match self.peek() {
                Some(Token::Semi | Token::Comma) => self.pos += 1,
                _ => break,
            }
        }
        self.expect(Token::RParen, "')' to close the list of index columns")?;
        if items.iter().all(|i| matches!(i, Operand::Lit(_))) {
            let values = items
                .into_iter()
                .map(|i| match i {
                    Operand::Lit(v) => v,
                    _ => unreachable!(),
                })
                .collect();
            return Ok(Operand::Lit(Value::list(values)));
        }
        Ok(Operand::List(items))
    }

    /// Whether the operand just read takes the bracket ahead as a
    /// value's: anything but a path, whose last step took its own
    /// predicates. What a path PROJECTS is a value (ruling
    /// 2026-11-21: "value mode => predicate/indexing works on the
    /// list value"), so the bracket after a projection's name reads
    /// inside it, `::tags[1]`, and in its parenthesis too (the same
    /// day: "the group returns a value therefore (::tags)[1] should
    /// be allowed as indexing the result of the group").
    fn takes_brackets(&self, o: &Operand) -> bool {
        !matches!(
            o,
            Operand::Rel {
                projection: None,
                ..
            } | Operand::Ctx { .. }
                | Operand::Pattern(_)
        )
    }

    /// One pair of brackets on a value, the cursor on its `[`:
    /// `v[i]`, `v[a..b]`, `t[i; j]`, `v[cond]` the index (spec:
    /// Indexing a Value), `t[[label]]` the lookup by label (draft
    /// 166). White space before the bracket changes nothing (ruling
    /// 2026-11-21: "glued" meant "not through a pipe").
    fn bracket_on(&mut self, o: Operand) -> Result<Operand> {
        // `round(words[1] div n; 4)`: among a call's operands a bare
        // word is text, and the bracket indexes the text, which the
        // run refuses ("a string is not indexed"). Where the word is
        // a command's name the writer meant the command (the
        // articles' review of 2026-11-26, B11): told here, with the
        // spelling that names it.
        if let Operand::Lit(Value::Str(word)) = &o
            && let Some(Token::Name {
                text,
                quoted: false,
                ..
            }) = self.pos.checked_sub(1).and_then(|at| self.toks.get(at))
            && text == word
            && crate::syntax::registry::spec(word).is_some()
        {
            return Err(QuarbError::parse(format!(
                "'{word}[' indexes the text \"{word}\": among a call's operands a bare word \
                 is text. Where '{word}' is the command, the expression stands before the \
                 call and is piped into it, '({word}[1] … | call(…))'"
            )));
        }
        let o = spread_as_list(o);
        if matches!(self.toks.get(self.pos + 1), Some(Token::LBracket)) {
            let labels = self.label_brackets()?;
            return Ok(Operand::LabelIndex {
                base: Box::new(o),
                labels,
            });
        }
        self.pos += 1;
        self.short_side.push((self.pos, true));
        let read = (|| {
            let mut coords = vec![self.index_spec()?];
            while matches!(self.peek(), Some(Token::Semi | Token::Comma)) {
                self.pos += 1;
                coords.push(self.index_spec()?);
            }
            Ok(coords)
        })();
        self.short_side.pop();
        let mut coords: Vec<IndexSpec> = read?;
        self.expect(Token::RBracket, "']' to close the index")?;
        // one coordinate, or two (`t[i; j]`, the cell); three or more
        // are an ordinal list on a list
        let (rows, cols) = match coords.len() {
            1 => (coords.pop().unwrap(), None),
            2 => {
                let c = coords.pop().unwrap();
                (coords.pop().unwrap(), Some(c))
            }
            _ => (IndexSpec::Coords(coords), None),
        };
        Ok(Operand::Index {
            base: Box::new(o),
            rows,
            cols,
        })
    }

    /// What is read on a value the pipeline holds without a pipe
    /// between: the fields and brackets written after a projection
    /// (`::head:year`, `::tags[1]`, `::head:authors[1]`) or the
    /// brackets after a command (`transpose[1]`), each as the command
    /// the same read is over a pipe (`| :year`, `| $_[1]`). A field
    /// directly after a command is no read (`np:mean` is a library's
    /// command), so `bracket_first` asks for a bracket to open the
    /// chain.
    fn value_reads(&mut self, bracket_first: bool) -> Result<Vec<Command>> {
        let mut reads = Vec::new();
        // A trait glued to the projection a path ends in,
        // `/row::took<_h>`, `/row::age<int>` (spec: Projection
        // values; the user's ruling of 2026-11-29, relayed by lang:
        // "Also glued at a path's end"): the read under the unit, the
        // offset or the type, as `| ::took<_h>` is over the pipe. It
        // was "unexpected trailing input at '<'".
        if !bracket_first
            && matches!(self.peek(), Some(Token::Lt { spaced: false, .. }))
            && let Some(typing) = self.typing_brackets()?
        {
            let inner = Box::new(Operand::Topic);
            let read = match (typing.unit(), typing.declared()) {
                (Some(unit), _) => Operand::InUnit {
                    inner,
                    unit: unit.to_string(),
                },
                (None, Some(ty)) => match ty.offset() {
                    Some(minutes) => Operand::InOffset { inner, minutes },
                    None => Operand::InType {
                        inner,
                        ty,
                        site: None,
                    },
                },
                (None, None) => {
                    return Err(QuarbError::parse(format!(
                        "'{}' declares a column and stands on no read: a path's projection takes \
                         a unit, an offset or a type, '::took<_h>', '::age<int>'",
                        typing.spelling()
                    )));
                }
            };
            reads.push(Command::Expr(read));
        }
        loop {
            match self.peek() {
                Some(Token::LBracket) => {
                    reads.push(Command::Expr(self.bracket_on(Operand::Topic)?));
                }
                Some(Token::Field)
                    if !(bracket_first && reads.is_empty())
                        && matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. })) =>
                {
                    self.pos += 1;
                    if let Some(Token::Name { text, quoted, .. }) = self.bump() {
                        reads.push(field_of_topic((text.clone(), *quoted)));
                    }
                }
                _ => break,
            }
        }
        Ok(reads)
    }

    /// `[[x; y]]`, `[[a..b]]` — the labels of a double-bracket lookup
    /// (spec: Indexing a Value, draft 166), the cursor on the first
    /// `[`; each label the literal it spells, a range of two both
    /// ends in.
    fn label_brackets(&mut self) -> Result<Vec<Operand>> {
        self.pos += 2;
        let mut labels = Vec::new();
        loop {
            if matches!(self.peek(), Some(Token::RBracket)) {
                break;
            }
            // a bare word reads as the literal it spells (an ISO date
            // the instant); a quoted label is text
            let bare = matches!(self.peek(), Some(Token::Name { quoted: false, .. }));
            let label = self.additive()?;
            labels.push(if bare {
                label_range(label, &|e| self.expander.unit_scale(e))
            } else {
                label
            });
            match self.peek() {
                Some(Token::Semi | Token::Comma) => self.pos += 1,
                Some(Token::RBracket) => {}
                _ => {
                    return Err(QuarbError::parse(
                        "the double bracket holds labels apart by ';': t[[x; y]], a range t[[a..b]]",
                    ));
                }
            }
        }
        if labels.is_empty() {
            return Err(QuarbError::parse(
                "the double bracket names a label: t[[2013-01-02]], r[[\"a\"]]",
            ));
        }
        self.pos += 1;
        if !matches!(self.peek(), Some(Token::RBracket)) {
            return Err(QuarbError::parse("the double bracket closes with ']]'"));
        }
        self.pos += 1;
        Ok(labels)
    }

    /// The trait brackets of a typed projector, glued: `<int>`,
    /// `<*>`, `<*; float>` (spec: Projectors, draft 166). `None`
    /// without consuming where no bracket opens here; a word that is
    /// no type is refused naming the types.
    fn typing_brackets(&mut self) -> Result<Option<crate::value::Typing>> {
        use crate::value::Typing;
        if !matches!(self.peek(), Some(Token::Lt { spaced: false, .. })) {
            return Ok(None);
        }
        let start = self.checkpoint();
        self.pos += 1;
        let word = |t: Option<&Token>| match t {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) => Some(text.clone()),
            _ => None,
        };
        // `<(int; text)>` — the tuple type, its words in parentheses
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            let mut words = Vec::new();
            loop {
                let Some(w) = word(self.peek()) else {
                    return Err(QuarbError::parse(
                        "a tuple type lists its types in parentheses: '<(int; text)>'",
                    ));
                };
                self.pos += 1;
                words.push(w);
                match self.peek() {
                    Some(Token::Semi | Token::Comma) => self.pos += 1,
                    _ => break,
                }
            }
            self.expect(Token::RParen, "')' to close the tuple type")?;
            let spelled = format!("({})", words.join("; "));
            let ty = ColumnType::from_word(&spelled).ok_or_else(|| {
                QuarbError::parse(format!(
                    "'<{spelled}>': a tuple's types are {}",
                    ColumnType::words().join(", ")
                ))
            })?;
            if !matches!(self.peek(), Some(Token::Gt { .. })) {
                return Err(QuarbError::parse(
                    "the trait brackets of a projector close with '>'",
                ));
            }
            self.pos += 1;
            let typing = Typing::Declared(ty);
            self.check_unit_typing(&typing)?;
            return Ok(Some(typing));
        }
        let Some(first) = word(self.peek()) else {
            self.rewind(&start);
            return Ok(None);
        };
        self.pos += 1;
        let typing = if first == "*" {
            let reported = if matches!(self.peek(), Some(Token::Semi | Token::Comma)) {
                self.pos += 1;
                let Some(w) = word(self.peek()) else {
                    // `<*; _h>` — the unit word after the star lexes as
                    // the rounded `$h`: the star reports a type, never
                    // a unit (ruling 2026-11-08)
                    if let (Some(Token::Dollar), Some(Token::Name { text, .. })) =
                        (self.peek(), self.toks.get(self.pos + 1))
                    {
                        return Err(QuarbError::parse(format!(
                            "'<*; _{text}>': the star reports a type, and '_{text}' is a unit; a \
                             unit is declared, '<_{text}>'"
                        )));
                    }
                    return Err(QuarbError::parse(
                        "'<*; type>' reports the inferred type after the star: '<*; float>'",
                    ));
                };
                self.pos += 1;
                let reported = ColumnType::from_word(&w).ok_or_else(|| {
                    QuarbError::parse(format!(
                        "'<*; {w}>': '{w}' is no type; the types are {}",
                        ColumnType::words().join(", ")
                    ))
                })?;
                if let Some(u) = reported.unit() {
                    return Err(QuarbError::parse(format!(
                        "'<*; _{u}>': the star reports a type, and '_{u}' is a unit; a unit is \
                         declared, '<_{u}>'"
                    )));
                }
                Some(reported)
            } else {
                None
            };
            Typing::Star(reported)
        } else {
            match ColumnType::from_word(&first) {
                Some(t) => Typing::Declared(t),
                None => {
                    // an offset's shape that names none (`<+19>`)
                    if let Some(Err(why)) = crate::value::offset_word(&first) {
                        return Err(QuarbError::parse(format!("'<{first}>': {why}")));
                    }
                    if matches!(self.peek(), Some(Token::Gt { .. })) {
                        return Err(QuarbError::parse(format!(
                            "'<{first}>' on a projector declares its type, and '{first}' is none; the types are {}; a unit is written with its underscore, '<_{first}>'; '<*>' declares nothing",
                            ColumnType::words().join(", ")
                        )));
                    }
                    self.rewind(&start);
                    return Ok(None);
                }
            }
        };
        if !matches!(self.peek(), Some(Token::Gt { .. })) {
            // `::a<-3`, a comparison against a negative number, where
            // the number has an offset's shape
            if typing.declared().is_some_and(|t| t.offset().is_some()) {
                self.rewind(&start);
                return Ok(None);
            }
            return Err(QuarbError::parse(format!(
                "the trait brackets of a projector close with '>': '{}'",
                typing.spelling()
            )));
        }
        self.pos += 1;
        self.check_unit_typing(&typing)?;
        Ok(Some(typing))
    }

    /// The unit of a unit trait (`<_h>`, ruling 2026-11-08) must name
    /// a unit the query knows, as convert's operand must (spec: The
    /// conversion): the built-in table, a model's declarations, an
    /// adapter's minted units; an unknown or opaque name is refused
    /// with the nearest known symbols. With a dataset at hand the
    /// unit is judged here; a fragment body parsed without one
    /// records it for the splice site.
    fn check_unit_typing(&mut self, typing: &crate::value::Typing) -> Result<()> {
        fn units(t: &ColumnType, out: &mut Vec<String>) {
            match t {
                ColumnType::Unit(u) => out.push(u.to_string()),
                ColumnType::Tuple(items) => items.iter().for_each(|i| units(i, out)),
                ColumnType::List(item) => units(item, out),
                _ => {}
            }
        }
        let mut found = Vec::new();
        if let crate::value::Typing::Declared(t) = typing {
            units(t, &mut found);
        }
        for u in found {
            let spelled = format!("<_{u}>");
            match self.expander.unit_names() {
                Some(names) => {
                    if let Some(why) = unit_operand_refusal(&spelled, &u, &names) {
                        return Err(QuarbError::parse(why));
                    }
                }
                None if self.in_def_body => self.body_unit_operands.push((spelled, u)),
                None => {}
            }
        }
        Ok(())
    }

    /// `name<type> =` — a record key written with its trait (spec:
    /// Record, draft 166): the key and its typing, consumed with the
    /// `=`; `None` without consuming otherwise.
    fn typed_key(&mut self) -> Result<Option<(String, crate::value::Typing)>> {
        let start = self.pos;
        let start_mark = self.checkpoint();
        let Some(Token::Name { text, .. }) = self.peek() else {
            return Ok(None);
        };
        if !matches!(
            self.toks.get(self.pos + 1),
            Some(Token::Lt { spaced: false, .. })
        ) {
            return Ok(None);
        }
        let key = text.clone();
        self.pos += 1;
        let typing = match self.typing_brackets() {
            Ok(Some(t)) if matches!(self.peek(), Some(Token::Eq)) => t,
            Ok(_) => {
                self.rewind(&start_mark);
                return Ok(None);
            }
            Err(e) => {
                if self.toks[start + 1..self.pos.max(start + 1)]
                    .iter()
                    .any(|t| matches!(t, Token::Gt { .. }))
                    || matches!(self.toks.get(self.pos), Some(Token::Gt { .. }))
                {
                    return Err(e);
                }
                self.rewind(&start_mark);
                return Ok(None);
            }
        };
        self.pos += 1; // the `=`
        Ok(Some((key, typing)))
    }

    fn unary_primary(&mut self) -> Result<Operand> {
        // `1..5`, `0..8..2`, `1..(n + 1)`: the range, glued around
        // its dots; the first bound rides the token, the rest may
        // be parenthesized expressions.
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && let Some((from, rest)) = range_head(text)
        {
            self.pos += 1;
            return self.range_rest(Operand::Lit(Value::Int(from)), rest);
        }
        // `x` is the matrix product, a reserved word of the value
        // grammar: it stands between two operands and nowhere else
        // (the string is written quoted; names behind a sigil are
        // untouched).
        if matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "x")
            && self.toks.get(self.pos + 1).is_none_or(|t| {
                !matches!(
                    t,
                    Token::RParen | Token::Semi | Token::Comma | Token::RBracket | Token::Pipe
                )
            })
        {
            return Err(QuarbError::parse(
                "'x' is the matrix product and stands between two operands; the string is written quoted (\"x\")",
            ));
        }
        if matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == "-") {
            self.pos += 1;
            let negated = self.unary()?;
            self.refuse_glued_arith(&negated)?;
            return Ok(Operand::Neg(Box::new(negated)));
        }
        // `-::fare` — the glued minus on a projection: the
        // descending key marker (spec: Keyed Aggregates).
        if matches!(self.peek(), Some(Token::Desc)) {
            self.pos += 1;
            return Ok(Operand::Desc(Box::new(self.unary()?)));
        }
        // `-:col` opening a keyed aggregate's argument: the
        // descending marker on a core field (the incoming arrow is
        // written pointy there, `<-col`; the rounded `-:` stays the
        // arrow everywhere else).
        if self.keyed_args
            && self.pos > 0
            && matches!(
                self.toks.get(self.pos - 1),
                Some(Token::LParen | Token::Semi | Token::Comma)
            )
            && let (
                Some(Token::ArrowIn { rounded: true }),
                Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }),
            ) = (self.toks.get(self.pos), self.toks.get(self.pos + 1))
        {
            let name = text.clone();
            self.pos += 2;
            return Ok(Operand::Desc(Box::new(Operand::Field {
                base: Box::new(Operand::Topic),
                name,
                bare: true,
            })));
        }
        if matches!(self.peek(), Some(Token::MarkOpen)) {
            // `$$.name` followed by a path continuation is the mark
            // anchor — dispatch before the group readings claim it.
            return self.operand();
        }
        if matches!(self.peek(), Some(Token::LParen)) {
            self.refuse_single_paren_anchor()?;
            // A `(` here may open a path-pattern group (`[(->ref)+]`)
            // or a boolean/value group (`(::a or ::b)`). Try the path
            // reading first and back off on failure — a bare `(path)`
            // parses both ways with the same meaning, so preferring
            // the path changes nothing observable.
            let start = self.pos;
            // A leading `:name` after the paren is the topic's field
            // (`(:t | ngrams(3))`), never a path: skip the path
            // reading, which would otherwise swallow the pipe.
            if !matches!(self.toks.get(self.pos + 1), Some(Token::Field)) {
                match self.rel_from_group() {
                    Ok(op) => return Ok(op),
                    Err(_) => self.pos = start,
                }
            }
            self.pos += 1;
            // `([cond] | …)` — an inline pipe headed by a filter: the
            // thread as it stands, kept or dropped by the condition,
            // then the commands (design paper's ninth recipe: the
            // literal's case as an inline pipe that yields null
            // elsewhere)
            if matches!(self.peek(), Some(Token::LBracket)) {
                let saved_depth = self.arg_depth;
                self.arg_depth = 0;
                let parsed = (|| {
                    let mut commands = vec![self.pipe_item(PipeMode::Nav)?];
                    commands.extend(self.inline_pipe_tail()?);
                    Ok::<_, QuarbError>(commands)
                })();
                self.arg_depth = saved_depth;
                let commands = parsed?;
                self.close_group()?;
                return Ok(Operand::Piped {
                    expr: Box::new(Operand::Seed),
                    commands,
                });
            }
            // A parenthesised operand is a body, in a command's
            // parentheses too (`tree(0; (fields))`,
            // `project((fields); -r)`): inside it the expression
            // grammar applies and a bare word names a command, where
            // among the command's own operands it is a string.
            let saved_depth = self.arg_depth;
            self.arg_depth = 0;
            let parsed = (|| {
                let inner = self.cond_expr()?;
                // An operand may carry a pipe tail inside its parens:
                // `(expr | f @| g)` — command semantics, mirrored.
                let commands = self.inline_pipe_tail()?;
                Ok::<_, QuarbError>((inner, commands))
            })();
            self.arg_depth = saved_depth;
            let (inner, commands) = parsed?;
            self.close_group()?;
            // `(n)..5` — a parenthesized lower bound of a range.
            if commands.is_empty()
                && let Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) = self.peek()
                && let Some(rest) = text.strip_prefix("..")
                && rest
                    .split("..")
                    .all(|p| p.is_empty() || p.parse::<i64>().is_ok())
            {
                let rest: Vec<String> = rest.split("..").map(str::to_string).collect();
                self.pos += 1;
                return self.range_rest(inner, rest);
            }
            return Ok(if commands.is_empty() {
                inner
            } else {
                Operand::Piped {
                    expr: Box::new(inner),
                    commands,
                }
            });
        }
        self.operand()
    }

    /// The bounds of a range after its first: each an integer that
    /// rode the token, or an empty part standing for a parenthesized
    /// expression that follows; a step may ride the next token
    /// (`1..(n)..2`). One bound is the end, two the end and the step.
    fn range_rest(&mut self, from: Operand, mut parts: Vec<String>) -> Result<Operand> {
        // (the token that held the dots was the last one read)
        let dots_at = self.pos.checked_sub(1);
        let mut bounds: Vec<Operand> = Vec::new();
        let mut i = 0;
        while i < parts.len() {
            let p = parts[i].clone();
            i += 1;
            if p.is_empty() {
                // `[($.n)..]`, `[2..]` read as an operand: open at
                // its end, which only brackets close (ruling
                // 2026-11-24: a computed bound in the open forms too)
                // (and the range operand of a command that takes
                // one, `substr((n)..)`: [`Parser::func_arg`])
                let operand_ends = self.open_end_at.is_some()
                    && self.open_end_at == dots_at
                    && !matches!(self.peek(), Some(Token::LParen));
                if parts.len() == 1
                    && (matches!(self.peek(), Some(Token::RBracket)) || operand_ends)
                {
                    return Ok(Operand::Range {
                        from: Some(Box::new(from)),
                        to: None,
                        step: None,
                    });
                }
                if !matches!(self.peek(), Some(Token::LParen)) {
                    return Err(QuarbError::parse(
                        "a range's bound is an integer or a parenthesized expression: 1..5, 1..(n + 1)",
                    ));
                }
                self.pos += 1;
                let e = self.additive()?;
                self.expect(Token::RParen, "')' to close the range's bound")?;
                bounds.push(e);
                // the step may ride the next token: `..2`, `..(s)`
                if i == parts.len()
                    && bounds.len() == 1
                    && let Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }) = self.peek()
                    && let Some(rest) = text.strip_prefix("..")
                    && (rest.is_empty() || rest.parse::<i64>().is_ok())
                {
                    parts.push(rest.to_string());
                    self.pos += 1;
                }
            } else {
                let n: i64 = p.parse().map_err(|_| {
                    QuarbError::parse(format!("a range's bound is an integer: '{p}' is not one"))
                })?;
                bounds.push(Operand::Lit(Value::Int(n)));
            }
        }
        let mut bounds = bounds.into_iter();
        let to = bounds
            .next()
            .ok_or_else(|| QuarbError::parse("a range needs its end: 1..5"))?;
        let step = bounds.next().map(Box::new);
        if bounds.next().is_some() {
            return Err(QuarbError::parse(
                "a range has at most three parts: start..end..stride",
            ));
        }
        Ok(Operand::Range {
            from: Some(Box::new(from)),
            to: Some(Box::new(to)),
            step,
        })
    }

    /// A conditional-bearing expression: a predicate expression,
    /// optionally followed by `? then : else`. Both branches parse
    /// this same rule, so chains need no inner parens (right-
    /// associative, as in Perl). Without a `?`, a truthy operand
    /// unwraps to itself and a genuinely boolean expression stays
    /// a boolean group — the established paren-group rule.
    /// The pipe tail an expression may carry inside its own
    /// parentheses — a group's, or a push body's: `| f`, `@| g`,
    /// `$| h`, and fragment invocations, up to the closing paren.
    fn inline_pipe_tail(&mut self) -> Result<Vec<Command>> {
        let mut commands = Vec::new();
        // The static mode along the tail (spec: Execution Modes): an
        // inline pipe starts on the scalar plane, and a command that
        // leaves the thread on a node — `graft(NOTATION)`, standing
        // on the parsed document's root — opens the way for a step in
        // the next command, as it does at the top level.
        let mut mode = PipeMode::Value;
        loop {
            match self.peek() {
                Some(Token::Pipe) if matches!(self.toks.get(self.pos + 1), Some(Token::Amp)) => {
                    self.pos += 1;
                    self.invoke_inline_fragment("|", &mut commands)?;
                    mode = PipeMode::Value;
                }
                Some(Token::Pipe) => {
                    self.pos += 1;
                    // `(t |{:k} command)` — the fold over the rows,
                    // as after a top-level pipe
                    if let Some(command) = self.row_fold()? {
                        mode = command_mode_out(&command, mode);
                        commands.push(command);
                        continue;
                    }
                    self.before_pipe = commands.last().and_then(bracket_base);
                    let command = self.inline_command_in(mode);
                    self.before_pipe = None;
                    let command = command?;
                    mode = command_mode_out(&command, mode);
                    // `(:: | words[1])` — a command's brackets read
                    // inside its answer, as after a top-level pipe
                    let command = self.command_brackets(command)?;
                    mode = command_mode_out(&command, mode);
                    commands.push(command);
                }
                Some(Token::At)
                    if matches!(self.toks.get(self.pos + 1), Some(Token::Pipe))
                        && matches!(self.toks.get(self.pos + 2), Some(Token::Amp)) =>
                {
                    self.pos += 2;
                    self.invoke_inline_fragment("@|", &mut commands)?;
                }
                Some(Token::At) if matches!(self.toks.get(self.pos + 1), Some(Token::Pipe)) => {
                    self.pos += 2;
                    let command = self.inline_agg_command()?;
                    let answers = self.reduction_before_bracket(&command)?;
                    commands.push(command);
                    if answers {
                        commands.extend(self.value_reads(true)?);
                    }
                }
                Some(Token::Dollar) if matches!(self.toks.get(self.pos + 1), Some(Token::Pipe)) => {
                    self.pos += 2;
                    commands.push(Command::MapPipe(Box::new(self.map_pipe_command()?)));
                }
                _ => break,
            }
        }
        Ok(commands)
    }

    /// A headless body pipeline: `name` applied to the body's seed
    /// as `| name` applies to its input, with whatever pipe tail
    /// follows (`cc`, `unique @| count`). `in_head`: the word stands
    /// in head position (see `head_at`), where a pipe does fill the
    /// slot.
    fn headless_body(&mut self, name: String, in_head: bool) -> Result<Operand> {
        // a unit in its suffix form (`_lb`, `_t/a`) stands as a value
        // where an option or a record field takes a unit
        // (`--unit:Weight=_lb`, `%(pounds = _lb)`; the header-units
        // round): the word, not a command
        if let Some(unit) = name.strip_prefix('_')
            && !unit.is_empty()
            && unit.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, '^' | '/' | '*' | '%' | '$' | '€' | '£')
            })
            && crate::syntax::registry::spec(&name).is_none()
        {
            return Ok(Operand::Lit(Value::Str(name)));
        }
        if crate::syntax::registry::split_env(&name).is_none()
            && crate::syntax::registry::spec(&name).is_none()
            && retired_command(&name).is_none()
        {
            // a parameter in scope and an accessor's word stand
            // alone in an expansion's braces (`${col}`, `${THREAD}`;
            // the user's ruling of 2026-11-29); in an expression
            // they are the operands they are anywhere
            let named = if self.def_params.iter().any(|p| *p == name) {
                Some("parameter")
            } else if lexer::is_accessor_word(&name) {
                Some("accessor")
            } else {
                None
            };
            if let Some(kind) = named {
                return Err(QuarbError::parse(format!(
                    "'{name}' is not a command; the {kind} is '${name}' in an expression \
                     (its name alone stands only as the whole of an expansion's braces, \
                     '${{{name}}}')"
                )));
            }
            return Err(QuarbError::parse(format!(
                "'{name}' is not a command; a bare word in a body names one: \
                 quote a string \"{name}\""
            )));
        }
        // A retired command is refused here as after a pipe, with its
        // pointer (`%(a = strip)` reached the evaluator, which has
        // none; `%(a = rec)` still answered the empty record).
        if crate::syntax::registry::split_env(&name).is_none()
            && let Some(pointer) = retired_command(&name)
        {
            return Err(QuarbError::parse(pointer));
        }
        // A prefixed command keeps its own parentheses in a body
        // (`%(pos = morph:pos(--lang=ru))`): operands and options
        // of the command, the seed its input. A built-in with
        // parentheses is the call operand, read before this arm
        // (`upper(x)` is `(x | upper)`).
        // Headless (spec: The stdin slot, ruling 2026-11-02): no pipe
        // fills the slot here, so the first operand does when the
        // operands reach the parameters, the seed otherwise.
        let mut call = if crate::syntax::registry::split_env(&name).is_some()
            && matches!(self.peek(), Some(Token::LParen))
        {
            self.call_with_name(name)?
        } else {
            FnCall {
                // an alias is spelled canonical here as after a pipe
                // (`%(a = avg)` kept the alias: the one call
                // the evaluator met under a second name)
                name: crate::syntax::registry::canonical(&name).to_string(),
                args: Vec::new(),
                headless: false,
            }
        };
        // In head position the pipe fills the slot (0.79; the user's
        // rulings of 2026-12-08, "head position (immediately
        // following the pipe) is stdin ... Structured commands fall
        // under this rule", and of 12-09, IM23: "agreed, a"): a
        // library's or an environment's command at the head of a
        // stage's expression, of a field or of an item is the stage
        // it would be after the pipe, `| %(up = sh:tr(a-z; A-Z))`
        // handing the program the topic and `| sh:tr(a-z; A-Z) ++
        // "!"` being `| sh:tr(a-z; A-Z) | ++ "!"`. A library's
        // command has the count there, where its signature closes
        // (`library::operands_fill_the_slot`); a program has no
        // signature, and every written operand is a word. Until
        // 0.79 such a command at a field's head took its first
        // operand for its input, as it still does in an operand
        // position: a parenthesis, a push's body, a structure that
        // follows no pipe.
        call.headless = !in_head;
        let mut commands = vec![func_command(call)?];
        commands.extend(self.inline_pipe_tail()?);
        Ok(Operand::Piped {
            expr: Box::new(Operand::Seed),
            commands,
        })
    }

    /// `a ?? b` after a boolean-level expression: the null default,
    /// grouping to the right (`a ?? b ?? c` is `a ?? (b ?? c)`), below
    /// arithmetic and comparison, above the conditional, so
    /// `(a + b ?? c ? x : y)` is `((a + b) ?? c) ? x : y`.
    fn coalesce_tail(&mut self, left: PredExpr) -> Result<PredExpr> {
        if !matches!(self.peek(), Some(Token::Coalesce)) {
            return Ok(left);
        }
        self.pos += 1;
        let right = self.pred_or()?;
        let right = self.coalesce_tail(right)?;
        let as_operand = |p: PredExpr| match p {
            PredExpr::Truthy(op) => op,
            other => Operand::Group(Box::new(other)),
        };
        Ok(PredExpr::Truthy(Operand::Coalesce {
            left: Box::new(as_operand(left)),
            right: Box::new(as_operand(right)),
        }))
    }

    fn cond_expr(&mut self) -> Result<Operand> {
        let cond = self.pred_or()?;
        let cond = self.coalesce_tail(cond)?;
        self.cond_expr_from(cond)
    }

    /// The conditional after its condition: a switch (`?= k ?
    /// r : else`), the plain `? a : b`, or the condition alone.
    fn cond_expr_from(&mut self, cond: PredExpr) -> Result<Operand> {
        if matches!(self.peek(), Some(Token::QuestionEq)) {
            self.pos += 1;
            let PredExpr::Truthy(scrutinee) = cond else {
                return Err(QuarbError::parse(
                    "the switch compares a VALUE: '(x ?= k ? r : else)'                      — a boolean condition belongs to the plain conditional",
                ));
            };
            // `true`/`false` as the scrutinee is a condition, and the
            // switch compares a value (the review's row 9039)
            if matches!(scrutinee, Operand::Lit(Value::Bool(_))) {
                return Err(QuarbError::parse(
                    "the switch compares a VALUE, and 'true'/'false' is a condition: \
                     the plain conditional is '(cond ? a : b)'",
                ));
            }
            let mut arms = Vec::new();
            let other = loop {
                let (test, regex) = if let Some(Token::Regex(pat)) = self.peek() {
                    let pat = pat.clone();
                    Regex::new(&pat).map_err(|e| {
                        QuarbError::parse(format!("bad regex '/{pat}/': {}", regex_reason(&e)))
                    })?;
                    self.pos += 1;
                    (Operand::Lit(Value::Str(pat)), true)
                } else {
                    (self.additive()?, false)
                };
                if !matches!(self.peek(), Some(Token::Question { .. })) {
                    // The first expression not followed by `?` is
                    // the else.
                    if regex {
                        return Err(QuarbError::parse(
                            "a switch needs a final else after the regex arm: '(x ?= (/pat/) ? r : else)'",
                        ));
                    }
                    break test;
                }
                self.binary_marker('?')?;
                let result = self.additive()?;
                self.expect_else("':' after a switch's arm")?;
                arms.push((test, regex, result));
            };
            if arms.is_empty() {
                return Err(QuarbError::parse(
                    "a switch needs at least one arm: '(x ?= k ? r : else)'",
                ));
            }
            return Ok(Operand::Match {
                scrutinee: Box::new(scrutinee),
                arms,
                other: Box::new(other),
            });
        }
        if matches!(self.peek(), Some(Token::Question { .. })) {
            self.binary_marker('?')?;
            let then = self.cond_expr()?;
            self.expect_else("':' between the conditional's branches")?;
            self.arm_depth += 1;
            if self.arm_depth > MAX_ARMS {
                return Err(QuarbError::parse(format!(
                    "a conditional chains more than {MAX_ARMS} arms: a switch '(x ?= k ? r : …)' or a lookup in a record reads the same choice"
                )));
            }
            // each arm is a level of this parser too: the stack grows
            // where it runs short
            let other = grow_stack(|| self.cond_expr())?;
            self.arm_depth -= 1;
            return Ok(Operand::Cond {
                cond: Box::new(cond),
                then: Box::new(then),
                other: Box::new(other),
            });
        }
        Ok(match cond {
            PredExpr::Truthy(op) => op,
            other => Operand::Group(Box::new(other)),
        })
    }

    /// A fragment invocation inside an inline pipe: splice its
    /// commands, holding them to the inline rules — a pipe inside an
    /// expression transforms a value, so a spliced command may not
    /// push or navigate.
    fn invoke_inline_fragment(
        &mut self,
        pipe: &'static str,
        commands: &mut Vec<Command>,
    ) -> Result<()> {
        let before = commands.len();
        self.invoke_pipeline_fragment(pipe, commands)?;
        for command in &commands[before..] {
            if matches!(
                command,
                Command::Push(_)
                    | Command::ExprPush { .. }
                    | Command::RecordPush { .. }
                    | Command::FieldsPush
                    | Command::Subcontext { .. }
                    | Command::Attach { .. }
                    | Command::AggPush { .. }
                    | Command::Nav(_)
            ) {
                return Err(QuarbError::parse(
                    "a fragment spliced inside an expression pipe may \
                     not push or navigate (a push goes into a thread's \
                     capsa; use it as a pipeline command instead)",
                ));
            }
        }
        Ok(())
    }

    /// One `| ...` command of an inline pipe. The pipeline's own
    /// command parser, minus what needs a real thread: pushes and
    /// subcontexts refuse.
    fn inline_command(&mut self) -> Result<Command> {
        self.inline_command_in(PipeMode::Value)
    }

    /// One `| ...` command of an inline pipe in the static mode the
    /// tail stands in: the scalar plane, where a path-shaped command
    /// errors in pipe_item before it can become navigation, or the
    /// node a graft left the thread on, where a step is the next
    /// command.
    fn inline_command_in(&mut self, mode: PipeMode) -> Result<Command> {
        let command = self.pipe_item(mode)?;
        match &command {
            Command::Push(_)
            | Command::ExprPush { .. }
            | Command::RecordPush { .. }
            | Command::FieldsPush
            | Command::Subcontext { .. }
            | Command::AggPush { .. }
            | Command::Attach { .. } => Err(QuarbError::parse(
                "a pipe inside an expression transforms a value; \
                     a push goes into a thread's capsa (use a command)",
            )),
            _ => Ok(command),
        }
    }

    /// The command a `$|` maps over the topic's elements: an
    /// ordinal predicate slices the list, an expression
    /// predicate filters its elements (`$_` = the element), and
    /// any per-value command transforms them. Pushes and subcontexts
    /// refuse, as in inline pipes.
    fn map_pipe_command(&mut self) -> Result<Command> {
        // Steps are per-thread; `$|` transforms elements of a list
        // topic in place. (The division's slash is no step: `$| / 2`
        // divides each element, as `$| div 2` does. Nor is a spaced
        // ordering sign, which opens the comparison of each element
        // as it does after the plain pipe: `$| > 6` was refused as
        // navigation, where `$| $_ > 6` answered.)
        if self.nav_command_ahead() && !self.division_opener_ahead() && !self.cmp_ahead() {
            return Err(QuarbError::parse(
                "navigation does not stand after the map pipe; '$|' transforms \
                 the elements of a list topic — write '| /path' as its \
                 own command",
            ));
        }
        if matches!(self.peek(), Some(Token::LBracket)) {
            let pred = self.value_predicate()?;
            return Ok(match pred {
                Predicate::Expr(e) => Command::Filter(e),
                positional => Command::Select(positional),
            });
        }
        // `$| words[1]` — the command's brackets on each element's
        // answer, as after a plain pipe
        let command = self.inline_command()?;
        self.command_brackets(command)
    }

    /// One `@| ...` command of an inline pipe: an aggregate call, or
    /// selection by ordinal.
    fn inline_agg_command(&mut self) -> Result<Command> {
        // The same discipline as the top-level `@|`: selection
        // by ordinal only in brackets, known aggregates only, shapes
        // validated — an unchecked inline form would parse queries
        // whose conditions the executor silently ignores.
        if matches!(self.peek(), Some(Token::LBracket)) {
            return match self.value_predicate()? {
                pred @ (Predicate::Index(_)
                | Predicate::Range(..)
                | Predicate::RangeForm(_, _)
                | Predicate::Positions(_)
                | Predicate::Computed(_)) => Ok(Command::Select(pred)),
                // `(… @| [cond] …)` — the thread filter, as at the
                // top level
                pred @ Predicate::Expr(_) => Ok(Command::Select(pred)),
            };
        }
        match self.agg_sigil_command()? {
            Some(Command::AggPush { .. }) => {
                return Err(QuarbError::parse(
                    "a pipe inside an expression transforms a value; \
                     a push goes into a thread's capsa (use a command)",
                ));
            }
            Some(command) => return Ok(command),
            None => {}
        }
        if let Some(refusal) = self.projector_after_agg_pipe() {
            return Err(refusal);
        }
        self.agg_call_command()
    }

    /// The command a call is after `@|`. An operator after it makes
    /// the command the head of an expression over the context (0.79;
    /// AS200, "stage and fields alike"): `@| count > 2` is read as
    /// the field of `@| %(n = count > 2)` is, the command over the
    /// context and the operator on its answer. The call is held to
    /// what a command after `@|` is first, so a word that is none
    /// keeps its refusal. Until 0.79 no operator followed it there.
    fn agg_call_command(&mut self) -> Result<Command> {
        let head = self.checkpoint();
        let call = self.func_call()?;
        let command = agg_command(call)?;
        if self.head_expr_continues() {
            self.rewind(&head);
            return Ok(Command::AggExpr(self.in_head(true, Self::expr_head)?));
        }
        Ok(command)
    }

    /// Whether an operator of the expression's grammar stands next,
    /// after a command at the head of a stage: what `expr_continues`
    /// names, a comparison, the null default, a logical operator, the
    /// switch.
    fn head_expr_continues(&mut self) -> bool {
        self.expr_continues()
            || self.cmp_ahead()
            || matches!(
                self.peek(),
                Some(Token::Coalesce | Token::AmpAmp | Token::PipePipe | Token::QuestionEq)
            )
            || self.peek_word(AND_WORDS)
            || self.peek_word(OR_WORDS)
    }

    /// A projector standing as the command after `@|`: it reads one
    /// node at a time, as a command of one value does, and is refused
    /// with that command's words (`@| upper`: "'upper' takes one value
    /// at a time: write '| upper'"). It met the general line,
    /// "expected a command name after '|'", which named no remedy
    /// (lang's question of 2026-12-08). Inside a structure after `@|`
    /// a projector is the list of its reads, one a thread, so the
    /// refusal names the pipeline that answers that list.
    fn projector_after_agg_pipe(&mut self) -> Option<QuarbError> {
        if !matches!(
            self.peek(),
            Some(Token::Field | Token::ColonColon | Token::ColonColonColon)
        ) {
            return None;
        }
        let save = self.checkpoint();
        let read = self.projection();
        self.rewind(&save);
        let text = crate::syntax::unparse::projection(&read.ok()??);
        Some(QuarbError::parse(format!(
            "'{text}' reads one node at a time: write '| {text}', and '| {text} @| @' for the list of \
             the reads"
        )))
    }

    /// The sigil forms after `@|`: the aggregate push `.name(body)`,
    /// the aggregate record `%(…)` / `%%(…)`, and the once-read
    /// register accessors `%.`, `%%.`, `$.name`, `$.`, `$.N`, `@.`.
    /// `None` when a command name follows instead.
    fn agg_sigil_command(&mut self) -> Result<Option<Command>> {
        match self.peek() {
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text.starts_with('.') => {
                let text = text.clone();
                self.pos += 1;
                let mut name = if text == "." {
                    None
                } else {
                    Some(text[1..].to_string())
                };
                if name.is_none()
                    && let Some(Token::Name {
                        text: q,
                        quoted: true,
                        glued: true,
                    }) = self.peek()
                {
                    name = Some(q.clone());
                    self.pos += 1;
                }
                if !matches!(self.peek(), Some(Token::LParen)) {
                    return Err(QuarbError::parse(
                        "the aggregate push takes a body: '@| .name(body)' pushes the body's \
                         value into the capsa of the one thread the pipe answers; \
                         '| .name@(body)' into every thread's (a plain '| .name' pushes each topic)",
                    ));
                }
                self.pos += 1;
                let body = self.agg_push_body()?;
                self.expect(Token::RParen, "')' to close the aggregate push's body")?;
                // the aggregation pipe's push (ruling 2026-11-04): the
                // context collapses to the one thread the pipe answers
                Ok(Some(Command::AggPush {
                    name,
                    body,
                    regs: Vec::new(),
                    keep: false,
                    window: None,
                }))
            }
            // `@| #.`, `@| #.*`, `@| ##.`, `@| #_` — the context's
            // tables as the aggregation's expression, read once over
            // the context (ruling 2026-11-05: the context accessors
            // stand as a command after either pipe)
            Some(Token::Matrix { .. } | Token::NodeMatrix { .. } | Token::CtxTable) => {
                Ok(Some(Command::AggExpr(self.expr_head()?)))
            }
            Some(Token::Percent) => {
                let head = self.checkpoint();
                self.pos += 1;
                let enriched = if matches!(self.peek(), Some(Token::Percent)) {
                    self.pos += 1;
                    true
                } else {
                    false
                };
                if matches!(self.peek(), Some(Token::LParen)) {
                    // (the record stands in head position)
                    let call = self.record_args_in(!enriched)?;
                    // `@| %(v = $_) ++ %(w = 1)` — the constructor
                    // heads an expression over the context.
                    if !enriched && self.expr_continues() {
                        self.rewind(&head);
                        return Ok(Some(Command::AggExpr(self.in_head(true, Self::additive)?)));
                    }
                    validate_record(&call)?;
                    return Ok(Some(Command::AggRecord { call, enriched }));
                }
                // `@| %,` — the session memory as a record (draft 166)
                if !enriched
                    && matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if text == ",")
                {
                    self.pos += 1;
                    return Ok(Some(Command::AggRecall(RegRef::SessionRecord)));
                }
                // `@| %` bare — the column reading of the stream.
                if !enriched && !self.at_view_dots() {
                    return Ok(Some(Command::Agg(FnCall {
                        headless: false,
                        name: "%".into(),
                        args: Vec::new(),
                    })));
                }
                let dots = self.view_dots(if enriched { "%%" } else { "%" })?;
                Ok(Some(Command::AggRecall(match (enriched, dots) {
                    (false, 1) => RegRef::Record,
                    (false, _) => RegRef::FullRecord,
                    (true, 1) => RegRef::NodeRecord,
                    (true, _) => RegRef::NodeFullRecord,
                })))
            }
            Some(Token::Dollar) => {
                let save = self.checkpoint();
                match self.additive()? {
                    Operand::Recall(r) => Ok(Some(Command::AggRecall(r))),
                    _ => {
                        self.rewind(&save);
                        Err(QuarbError::parse(
                            "after '@|' a capsa accessor reads once ('@| $.name', '@| %.'); \
                             an expression over it belongs to '|' or to a body",
                        ))
                    }
                }
            }
            Some(Token::At) if matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, .. }) if text == ".") =>
            {
                self.pos += 2;
                Ok(Some(Command::AggRecall(RegRef::Whole)))
            }
            Some(Token::AtAt) if matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, .. }) if text == ".") =>
            {
                self.pos += 2;
                Ok(Some(Command::AggRecall(RegRef::NodeWhole)))
            }
            _ => Ok(None),
        }
    }

    /// An operand-position relative path that begins with a
    /// path-pattern group, continued like any `Rel` operand.
    fn rel_from_group(&mut self) -> Result<Operand> {
        let mut steps = vec![PathElem::Group(self.group(None)?)];
        loop {
            if self.is_resolution_ahead() {
                steps.push(self.path_elem()?);
                continue;
            }
            if self.path_continues(false) {
                steps.push(self.path_elem()?);
                continue;
            }
            break;
        }
        let projection = self.projection()?;
        Ok(Operand::Rel {
            steps,
            projection,
            anchor: Anchor::Current,
        })
    }

    /// Parse a comparison operand: a relative path/projection, or a
    /// literal.
    /// Parse one `${...}` hole's source, in the same fragment table
    /// and parameter scope. Ruling #34: the hole may carry a glued
    /// bash operator — `expr:?` / `expr:?message` (the strict expansion)
    /// or `expr:-fallback` (the default hole) — or a pipe tail
    /// (`expr | command ...`); mixing them wants the piped side
    /// parenthesized.
    /// `$name` standing alone where a command stands — a declared
    /// parameter followed by a pipe, a closing parenthesis or the
    /// end: the parameter in command position. A parameter opening
    /// an expression (`$col + 1`) is not it.
    fn lone_param_ahead(&self) -> Option<String> {
        // inside a template only: in a body outside `q(…)`, `| $col`
        // is the operand it always was, projecting by the argument
        if self.template_holes.is_none() || !matches!(self.peek(), Some(Token::Dollar)) {
            return None;
        }
        let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.toks.get(self.pos + 1)
        else {
            return None;
        };
        if !self.def_params.iter().any(|p| p == text) {
            return None;
        }
        match self.toks.get(self.pos + 2) {
            None | Some(Token::Pipe | Token::RParen | Token::At | Token::Semi) => {
                Some(text.clone())
            }
            _ => None,
        }
    }

    /// A `${…}` in syntax position: a template expansion (design
    /// paper: the quasiquote), legal inside a quarq only, holding
    /// one value expression parsed here, at the definition, and
    /// evaluated when the literal is.
    fn expansion_hole(&mut self, text: &str) -> Result<Hole> {
        if self.template_holes.is_none() {
            return Err(QuarbError::parse(format!(
                "an expansion '${{{text}}}' stands inside a quarq template 'q(…)' or \
                 inside a string; here write the value itself"
            )));
        }
        // An expansion read twice is one expansion. A reading the
        // parser backs out of left its hole in the list, with an
        // index of its own, and the reading that stood took the next:
        // nothing ever filled the first, and an unfilled expansion
        // is refused (`q(| %(${/cols/*}))` was, of a template that
        // fills). The token just read is the expansion's place.
        let site = self
            .pos
            .checked_sub(1)
            .filter(|&p| matches!(self.toks.get(p), Some(Token::Expansion(t)) if t == text));
        if let Some(site) = site
            && let Some(i) = self.hole_sites.iter().position(|s| *s == site)
            && let Some(hole) = self.template_holes.as_ref().and_then(|h| h.get(i))
        {
            return Ok(hole.clone());
        }
        // the body is read as a string's braces read it: a lone name
        // without its dollar, the doubled form told deprecated
        let expr = match told_doubled(self.parse_hole(&self.hole_source(text))?, text, false) {
            InterpSeg::Expr(e) => e,
            _ => {
                return Err(QuarbError::parse(format!(
                    "in '${{{text}}}': a template expansion holds one value \
                     expression; ':?' and ':-' belong to the interpolated string"
                )));
            }
        };
        // canonical text writes a doubled form as the form that
        // replaces it
        let written = match &expr {
            Operand::Doubled { .. } => text.trim_start()[1..].to_string(),
            _ => text.to_string(),
        };
        let holes = self.template_holes.as_mut().expect("checked above");
        let hole = Hole {
            text: written,
            expr: Box::new(expr),
            index: holes.len(),
        };
        holes.push(hole.clone());
        self.hole_sites.push(site.unwrap_or(usize::MAX));
        Ok(hole)
    }

    /// A `${…}` where a name stands — a push, a step matcher, a
    /// property key: the hole is recorded and the name carries its
    /// index and text in the reserved spelling.
    fn name_hole(&mut self, text: &str) -> Result<String> {
        let hole = self.expansion_hole(text)?;
        Ok(hole_name(hole.index, text))
    }

    /// A hole of an interpolated string. A body that opens with a
    /// dot is the regula of that name, with whatever the braces
    /// carry after it (`${.k}`, `${.n:-none}`, and the `$.k` the
    /// lexer reads without braces), and a regula written with its
    /// sigil inside the braces, `${$.n}`, is the deprecated doubled
    /// form (the user's ruling of 2026-11-29: "together with ${.n},
    /// deprecate ${$.n}").
    /// A double-quoted string's parts as segments. A `$word` is the
    /// parameter in scope whose name is the longest head of the word
    /// (`"$col-1"` is `col` and the text `-1` where no `col-1` is in
    /// scope); a word that names none is the text it was written as,
    /// one text with the texts beside it.
    fn interp_segments(&mut self, parts: Vec<lexer::InterpPart>) -> Result<Vec<InterpSeg>> {
        fn text(segs: &mut Vec<InterpSeg>, t: &str) {
            match segs.last_mut() {
                Some(InterpSeg::Text(before)) => before.push_str(t),
                _ => segs.push(InterpSeg::Text(t.to_string())),
            }
        }
        let mut segs = Vec::new();
        for part in parts {
            match part {
                lexer::InterpPart::Text(t) => text(&mut segs, &t),
                lexer::InterpPart::Hole(src) => segs.push(self.interp_hole(&src)?),
                lexer::InterpPart::Word(w) => {
                    let params = &self.def_params;
                    match lexer::parameter_head(&w, |n| params.iter().any(|p| p == n)) {
                        Some(head) => {
                            segs.push(InterpSeg::Expr(Operand::Param(head.to_string())));
                            if head.len() < w.len() {
                                text(&mut segs, &w[head.len()..]);
                            }
                        }
                        None => text(&mut segs, &format!("${w}")),
                    }
                }
            }
        }
        Ok(segs)
    }

    fn interp_hole(&mut self, src: &str) -> Result<InterpSeg> {
        let seg = self.parse_hole(&self.hole_source(src))?;
        Ok(told_doubled(seg, src, true))
    }

    /// A hole's body as it is read, in a string's braces and in a
    /// quarq's (the user's rulings of 2026-11-29: "${.2} should be
    /// the shorter spelling, just like ${.n} is"; "only "$col" and
    /// "${col}" should remain"). A body that is one name stands
    /// without its dollar: `.name` and `.N` the regula, by name and
    /// by ordinal; a parameter in scope by its bare name, which wins
    /// over a command of that name; an accessor's word (`THREAD`,
    /// `ord`, a quantifier's fact). A name before a glued bash
    /// operator is read the same (`${.n:-none}`, `${col:?}`). A body
    /// that opens with a dot and a letter is the regula whatever
    /// follows it, as it was (`${.n + 1}`); one that opens with a dot
    /// and a digit and goes on is the decimal it was (`${.5 * 2}`).
    /// The topic and a capture keep their dollar (`${$_}`, `${$1}`):
    /// a lone `_` and a numeral are values in braces.
    fn hole_source(&self, src: &str) -> String {
        let head = hole_head(src);
        let mut opening = head.chars();
        let (first, second) = (opening.next(), opening.next());
        let regula = first == Some('.')
            && match second {
                Some(c) if c.is_alphabetic() || matches!(c, '_' | '"' | '\'') => true,
                // by ordinal: the digits alone
                Some(c) if c.is_ascii_digit() => head[1..].chars().all(|c| c.is_ascii_digit()),
                // the dot alone: the top regula (the user's ruling
                // of 2026-11-29 on `${.}`, relayed by lang: "Yes,
                // like the others"; it spliced a dot)
                None => true,
                _ => false,
            };
        let word = first.is_some_and(|c| c.is_alphabetic() || c == '_')
            && head.chars().all(|c| c.is_alphanumeric() || c == '_');
        let named = word
            && head != "_"
            && (self.def_params.iter().any(|p| p == head) || lexer::is_accessor_word(head));
        if regula || named {
            format!("${src}")
        } else {
            src.to_string()
        }
    }

    fn parse_hole(&mut self, src: &str) -> Result<InterpSeg> {
        if let Some((idx, which)) = top_level_bash_op(src) {
            if idx == 0 || src[..idx].ends_with(|c: char| c.is_whitespace()) {
                return Err(QuarbError::parse(format!(
                    "in '${{{src}}}': '{which}' glues to its expression \
                     (`${{expr{which}...}}`)"
                )));
            }
            let expr = self.hole_expr(&src[..idx], src, false)?;
            let tail = &src[idx + 2..];
            return Ok(if which == ":?" {
                let msg = tail.trim();
                InterpSeg::Strict(expr, (!msg.is_empty()).then(|| msg.to_string()))
            } else {
                // The default is a shell word, as `${var:-word}`
                // spells it: a bare word is text, not a command.
                InterpSeg::Default(expr, self.hole_expr(tail, src, true)?)
            });
        }
        let context = |e: QuarbError| QuarbError::parse(format!("in '${{{src}}}': {e}"));
        let tokens = lexer::lex_in(src, &self.def_params).map_err(context)?;
        let mut p = self.child(&tokens, self.defs.clone())?;
        p.def_params = self.def_params.clone();
        let expr = p.additive().map_err(context)?;
        // A pipe tail: the operand-pipe commands, exactly
        // as a parenthesized `(expr | f @| g)` carries them.
        let mut commands = Vec::new();
        loop {
            match p.peek() {
                Some(Token::Pipe) if matches!(p.toks.get(p.pos + 1), Some(Token::Amp)) => {
                    p.pos += 1;
                    p.invoke_inline_fragment("|", &mut commands)
                        .map_err(context)?;
                }
                Some(Token::Pipe) => {
                    p.pos += 1;
                    commands.push(p.inline_command().map_err(context)?);
                }
                Some(Token::At)
                    if matches!(p.toks.get(p.pos + 1), Some(Token::Pipe))
                        && matches!(p.toks.get(p.pos + 2), Some(Token::Amp)) =>
                {
                    p.pos += 2;
                    p.invoke_inline_fragment("@|", &mut commands)
                        .map_err(context)?;
                }
                Some(Token::At) if matches!(p.toks.get(p.pos + 1), Some(Token::Pipe)) => {
                    p.pos += 2;
                    commands.push(p.inline_agg_command().map_err(context)?);
                }
                _ => break,
            }
        }
        if p.pos != tokens.len() {
            return Err(QuarbError::parse(format!(
                "in '${{{src}}}': an interpolation hole holds one value \
                 expression (with an optional pipe tail or glued ':?' / ':-')"
            )));
        }
        Ok(InterpSeg::Expr(if commands.is_empty() {
            expr
        } else {
            Operand::Piped {
                expr: Box::new(expr),
                commands,
            }
        }))
    }

    /// One side of a hole's bash operator: a value expression with
    /// no top-level pipe (the operator and a tail combine only with
    /// the piped side parenthesized).
    /// One side of a hole's bash operator. With `word`, a bare word
    /// reads as text (the shell's `${var:-word}`), as a command's
    /// option does.
    fn hole_expr(&mut self, part: &str, whole: &str, word: bool) -> Result<Operand> {
        let context = |e: QuarbError| QuarbError::parse(format!("in '${{{whole}}}': {e}"));
        let tokens = lexer::lex_in(part, &self.def_params).map_err(context)?;
        let mut depth = 0i32;
        for t in &tokens {
            match t {
                Token::LParen => depth += 1,
                Token::RParen => depth -= 1,
                Token::Pipe if depth == 0 => {
                    return Err(QuarbError::parse(format!(
                        "in '${{{whole}}}': a bash operator and a pipe tail \
                         are one or the other in a hole (parenthesize the \
                         piped expression)"
                    )));
                }
                _ => {}
            }
        }
        let mut p = self.child(&tokens, self.defs.clone())?;
        p.def_params = self.def_params.clone();
        p.arg_depth = usize::from(word);
        let expr = p.additive().map_err(context)?;
        if p.pos != tokens.len() {
            return Err(QuarbError::parse(format!(
                "in '${{{whole}}}': each side of ':?' / ':-' holds one \
                 value expression"
            )));
        }
        Ok(expr)
    }

    /// A relative path operand that opens with a step (`/`, `//`,
    /// `\\`, a sibling step, an arrow): steps as long as they come,
    /// then the projection.
    fn rel_operand_from_step(&mut self) -> Result<Operand> {
        self.rel_operand_continue(Vec::new())
    }

    /// Whether a path goes on at the token ahead: a step's operator
    /// or a group, the reverse arrow where `reverse` admits it. One
    /// rule for every operand path (a relative one, one from a group,
    /// a root-anchored one, one from a mark, a resolution chain):
    /// each had a copy of the token list, and only the relative one
    /// knew an option segment. At the top of an option's value a
    /// dash pair ends the path: it opens the next option of the
    /// segment, a flag as much as a valued one (`count(--of=/tag
    /// --values)` read `--values` as an undirected step, and
    /// `--from=^/a --weight=km` was refused). Inside a group, a
    /// predicate or a parenthesis of that value the dash pair is the
    /// step it is anywhere, so an undirected step in an option's value
    /// is written in a group: `--of=(/a--road)`.
    fn path_continues(&self, reverse: bool) -> bool {
        match self.peek() {
            Some(Token::DashDash) => !(self.in_option_value && self.at_option_value_top()),
            Some(
                Token::Slash
                | Token::SlashSpace { .. }
                | Token::SlashSlash
                | Token::Backslash
                | Token::BackslashBackslash
                | Token::FollowingSiblings(_)
                | Token::PrecedingSiblings(_)
                | Token::NextSibling
                | Token::PrevSibling
                | Token::ArrowOut
                | Token::ArrowIn { .. }
                | Token::Tilde
                | Token::TildeTilde
                | Token::LParen,
            ) => true,
            // (the bare forward arrow mid-path, as a branch's walk
            // takes it: `(//ref--> @| count)` was "expected ')' to
            // close a group", where the same path stands at the top
            // of a query and in a push's body; the review of
            // 2026-11-26, A10)
            Some(Token::ReverseResolve | Token::Resolve) => reverse,
            // The bare sibling steps, glued to the name they step to
            // (spec: Spacing: "glued to what follows they are the
            // sibling steps", "in every position"). An operand's path
            // could open with one and not go on with one: inside a
            // predicate `[/token>token]` was refused with the
            // comparison's pointer, where the same path stands at the
            // top of a query, and the printer writes the rounded
            // `;-` as `>`, so what it printed did not read back. With
            // the trait filter's closer (the user's ruling of
            // 2026-11-29) `[/token<word>>token<word>]` is two
            // filtered steps inside a predicate as outside. Before a
            // number, a string or a read the sign is taken for the
            // comparison written glued, and its pointer stands
            // (`[/price>3]`, `[/shelf>"m"]`): a sibling of such a
            // name is stepped to in parentheses or by `;-`.
            Some(Token::Gt { spaced: false, .. } | Token::Lt { spaced: false, .. }) => {
                matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Name { text, quoted: false, .. })
                        if !text.starts_with(|c: char| c.is_ascii_digit())
                            && text.parse::<f64>().is_err()
                )
            }
            _ => false,
        }
    }

    /// Whether the parser stands at the top of the option's value it
    /// is in: no parenthesis, bracket or mark opened since the value
    /// began is still open.
    fn at_option_value_top(&self) -> bool {
        let mut depth = 0i32;
        for t in &self.toks[self.option_value_from.min(self.pos)..self.pos] {
            match t {
                Token::LParen | Token::LBracket | Token::MarkOpen | Token::IdAnchorOpen => {
                    depth += 1
                }
                Token::RParen | Token::RBracket => depth -= 1,
                _ => {}
            }
        }
        depth <= 0
    }

    fn rel_operand_continue(&mut self, mut steps: Vec<PathElem>) -> Result<Operand> {
        loop {
            if self.is_resolution_ahead() {
                steps.push(self.path_elem()?);
                continue;
            }
            // `--from=/a --weight=km`: a dash pair followed by a
            // glued word and `=` is the next option of the segment,
            // never an undirected step (`--weight=` is none)
            if matches!(self.peek(), Some(Token::DashDash))
                && matches!(
                    self.toks.get(self.pos + 1),
                    Some(Token::Name {
                        quoted: false,
                        glued: true,
                        ..
                    })
                )
                && matches!(self.toks.get(self.pos + 2), Some(Token::OptEq))
            {
                break;
            }
            if self.path_continues(true) {
                steps.push(self.path_elem()?);
                continue;
            }
            // A fragment invocation splices into the walk, as it does
            // in a branch's: a predicate fragment refines the step
            // before it (`/span&cls("price")::`), a path fragment
            // extends the path, and a projection its body carries
            // ends it. (An operand's path did not read it: "expected
            // ')' to close the record".) `&$.f` and `&::n` are no
            // invocations.
            if !steps.is_empty()
                && matches!(self.peek(), Some(Token::Amp))
                && matches!(self.toks.get(self.pos + 1), Some(Token::Name { .. }))
            {
                if let Some(projection) =
                    self.splice_path_fragment(&mut steps, SplicePos::MidPath)?
                {
                    return Ok(Operand::Rel {
                        steps,
                        projection: Some(projection),
                        anchor: Anchor::Current,
                    });
                }
                continue;
            }
            break;
        }
        let projection = self.projection()?;
        Ok(Operand::Rel {
            steps,
            projection,
            anchor: Anchor::Current,
        })
    }

    /// Where a reading that may not stand begins: the cursor, and how
    /// much stood in each of the lists a reading writes on its way.
    fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            pos: self.pos,
            holes: self.template_holes.as_ref().map(Vec::len),
            hole_sites: self.hole_sites.len(),
            unit_operands: self.body_unit_operands.len(),
            captures: self.captures.borrow().len(),
            first_steps: self.first_steps.borrow().len(),
        }
    }

    /// Back to a checkpoint: the cursor, and what the reading wrote
    /// since is forgotten, so the reading taken instead writes it
    /// once. (The cursor alone went back: a macro expanded in a
    /// reading that did not stand was counted twice by the capture
    /// sweep and printed twice by `--expand-1`, and a fragment body's
    /// unit operand was held twice.)
    fn rewind(&mut self, to: &Checkpoint) {
        self.pos = to.pos;
        if let (Some(holes), Some(held)) = (self.template_holes.as_mut(), to.holes) {
            holes.truncate(held);
        }
        self.hole_sites.truncate(to.hole_sites);
        self.body_unit_operands.truncate(to.unit_operands);
        self.captures.borrow_mut().truncate(to.captures);
        self.first_steps.borrow_mut().truncate(to.first_steps);
    }

    fn operand(&mut self) -> Result<Operand> {
        match self.peek() {
            // A rounded-anchor operand path — `(name)`, `(N)`,
            // `(.)`, `(@)`, `(@name)`, `()` — navigates from the
            // anchored node(s). Same lookahead as the branch form;
            // parenthesized expressions keep `(` otherwise. The
            // plural forms gather values from every matching mark
            // (existential, like any multi-valued operand).
            Some(Token::MarkOpen | Token::IdAnchorOpen) if self.mark_anchor_ahead() => {
                let Some(anchor) = self.mark_anchor()? else {
                    return Err(QuarbError::parse(
                        "expected a mark or a node-id anchor: '((name))', '((N))', '((!id))'",
                    ));
                };
                let mut steps = Vec::new();
                loop {
                    if self.is_resolution_ahead() {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    if self.path_continues(false) {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    break;
                }
                let projection = self.projection()?;
                Ok(Operand::Rel {
                    steps,
                    projection,
                    anchor,
                })
            }
            // `^` — a root-anchored operand path: navigate from the
            // arbor root rather than the current node, mirroring the
            // branch anchor. Comparisons stay existential, so
            // `[::x = ^/set/*::x]` reads "equals SOME of them".
            // `*//name` opens one too: the universal search as an
            // operand (`(*//p @| count)`), root-anchored as in a
            // branch head.
            // `^\name` opens one as well: the metadata step.
            Some(Token::Caret) | Some(Token::RootOut) | Some(Token::Name { quoted: false, .. })
                if matches!(self.peek(), Some(Token::Caret | Token::RootOut))
                    || (matches!(self.peek(), Some(Token::Name { text, .. }) if text == "*")
                        && matches!(self.toks.get(self.pos + 1), Some(Token::SlashSlash))) =>
            {
                let mut steps = Vec::new();
                if matches!(self.peek(), Some(Token::Caret)) {
                    self.pos += 1;
                } else if matches!(self.peek(), Some(Token::RootOut)) {
                    steps.push(self.metadata_head()?);
                } else {
                    // The `*` of `*//`: the head step follows.
                    self.pos += 1;
                    let mut elem = self.path_elem()?;
                    universalize(&mut elem)?;
                    steps.push(elem);
                }
                loop {
                    if self.is_resolution_ahead() {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    if self.path_continues(false) {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    break;
                }
                let projection = self.projection()?;
                if steps.is_empty() && projection.is_none() {
                    return Err(QuarbError::parse(
                        "'^' in operand position starts a root-anchored path; follow it with steps or a projection",
                    ));
                }
                Ok(Operand::Rel {
                    steps,
                    projection,
                    anchor: Anchor::Root,
                })
            }
            // A relative path operand. It may descend (`/`, `//`),
            // ascend (`\`, `\\`), step sideways (`>>`, `<<`, the
            // rounded `;-` / `-;`), or follow a crosslink (`->`,
            // `<-`, `--`), so a structural predicate can ask "has any
            // outgoing link?" with `[->*]` and a record can carry the
            // parent's name with `rec(dir, \*:name)`. The bare
            // `>` / `<` glued to a name are the sibling steps here as
            // anywhere: spacing decides (a spaced `>` is the
            // comparison, and cannot open an operand).
            Some(Token::Gt { spaced: false, .. } | Token::Lt { spaced: false, .. }) => {
                let first = self.path_elem()?;
                self.rel_operand_continue(vec![first])
            }
            // `<--(/scope/*::y)` opens an operand path too: a scoped
            // reverse resolution as a structural test (`[<--(...)]`,
            // `(<--(...) @| count)`); the unscoped form is refused in
            // a predicate by the step parser.
            // The bare forward arrow likewise: `[-->]` is "refers
            // somewhere", `%(t = -->::title)` the target's title.
            Some(Token::ReverseResolve | Token::Resolve) => {
                let first = self.path_elem()?;
                self.rel_operand_continue(vec![first])
            }
            Some(
                Token::Slash
                | Token::SlashSpace { .. }
                | Token::SlashSlash
                | Token::Backslash
                | Token::BackslashBackslash
                | Token::FollowingSiblings(_)
                | Token::PrecedingSiblings(_)
                | Token::NextSibling
                | Token::PrevSibling
                | Token::ArrowOut
                | Token::ArrowIn { .. }
                | Token::DashDash
                | Token::Tilde
                | Token::TildeTilde,
            ) => self.rel_operand_from_step(),
            // A resolution chain in operand position: follow the
            // reference(s), then project (`::album_id-->::title`).
            Some(Token::ColonColon) if self.is_resolution_ahead() => {
                let mut steps = Vec::new();
                loop {
                    if self.is_resolution_ahead() {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    if self.path_continues(false) {
                        steps.push(self.path_elem()?);
                        continue;
                    }
                    break;
                }
                let projection = self.projection()?;
                Ok(Operand::Rel {
                    steps,
                    projection,
                    anchor: Anchor::Current,
                })
            }
            // `::($.k)` alone: the node the read stands on is the
            // base, and the loop of reads takes the key
            Some(Token::ColonColon | Token::ColonColonColon) if self.held_key_ahead() => {
                Ok(Operand::Rel {
                    steps: Vec::new(),
                    projection: None,
                    anchor: Anchor::Current,
                })
            }
            Some(Token::ColonColon | Token::ColonColonColon) => {
                let projection = self.projection()?.expect("projection start");
                Ok(Operand::Rel {
                    steps: Vec::new(),
                    projection: Some(projection),
                    anchor: Anchor::Current,
                })
            }
            // `q(cmd)` — the quarq literal (spec: Quarqs, draft 166):
            // the body, a command as it stands after a pipe (the pipe
            // may be written), read as Quarb and not run. Its value is
            // the quarq — or the projector the body spells when it
            // spells nothing else (`q(::x)`, `q(%(::Name; ::Fare))`),
            // a projector being the simplest quarq.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "q" && matches!(self.toks.get(self.pos + 1), Some(Token::LParen)) => {
                self.pos += 2;
                let piped = matches!(self.peek(), Some(Token::Pipe));
                if piped {
                    self.pos += 1;
                }
                let saved_depth = self.arg_depth;
                let saved_keyed = self.keyed_args;
                self.arg_depth = 0;
                self.keyed_args = false;
                let saved_sub = self.subquery_depth;
                self.subquery_depth = 0;
                // the template's expansions collect here (design
                // paper: the quasiquote); a nested quarq keeps its own
                let saved_holes = self.template_holes.replace(Vec::new());
                let saved_sites = std::mem::take(&mut self.hole_sites);
                // the body may navigate (`q(//item[::n > 3])`, spliced
                // later with `| &$.p`) and push: it is a pipeline's
                // tail, read as the pipeline would read it
                self.quarq_depth += 1;
                let parsed = (|| {
                    let mut commands = Vec::new();
                    if piped && let Some(Token::Expansion(text)) = self.peek() {
                        // `q(| ${…})` — an expansion heads the body as
                        // a command; `q(${…})` is the literal expansion
                        // (`| q(${$_})` makes the string literal)
                        let text = text.clone();
                        self.pos += 1;
                        commands.push(Command::Hole {
                            hole: self.expansion_hole(&text)?,
                            agg: false,
                        });
                    } else if matches!(self.peek(), Some(Token::Amp))
                        && matches!(
                            self.peek_invocation_body(),
                            Some(DefBody::Query(_) | DefBody::Macro(_))
                        )
                    {
                        // `q(&adults @| count)` — a query fragment (or
                        // a macro) heads the body as it heads a query:
                        // its branch is the navigation, its pipeline
                        // follows (design paper: Arguments)
                        let (name, q, quant) = self.invoke_query_fragment()?;
                        if quant.is_some() || !q.correlations.is_empty() || q.branches.len() != 1 {
                            return Err(QuarbError::parse(format!(
                                "'&{name}' heads a quarq; one branch stands \
                                 there, without a quantifier or a correlation"
                            )));
                        }
                        commands.push(Command::Nav(q.branches.into_iter().next().expect("one")));
                        commands.extend(q.pipeline);
                    } else if matches!(self.peek(), Some(Token::Amp)) {
                        self.invoke_pipeline_fragment("|", &mut commands)?;
                    } else if piped
                        && matches!(self.peek(), Some(Token::Dollar))
                        && let Some(Token::Name {
                            text,
                            quoted: false,
                            ..
                        }) = self.toks.get(self.pos + 1)
                        && self.def_params.iter().any(|p| p == text)
                        && matches!(
                            self.toks.get(self.pos + 2),
                            Some(Token::RParen | Token::Pipe | Token::At)
                        )
                    {
                        // `q(| $then)` — the parameter in command
                        // position heads the quarq (design paper:
                        // Arguments); unpiped, `q($col)` is the quarq
                        // of the operand
                        commands.push(Command::Param {
                            name: text.clone(),
                            agg: false,
                        });
                        self.pos += 2;
                    } else if !piped
                        && matches!(self.peek(), Some(Token::At))
                        && matches!(self.toks.get(self.pos + 1), Some(Token::Pipe))
                    {
                        // `q(@| count)`: the aggregation pipe heads
                        // the body, and the pipeline's own reader
                        // takes it as it takes one after any command:
                        // `q($_ @| count)` written short (the user's
                        // ruling of 2026-11-28, relayed by lang:
                        // "Agreed"). The head was read as one pipe
                        // item, and `@` alone is one, the row
                        // reading: so the body was the view and then
                        // a plain pipe, `count` on each thread, and
                        // `q(@| count)` over three titles answered 1,
                        // 1, 1. The space is not read here, as it is
                        // not after a command (`/x @ | count` is the
                        // aggregation): the view at a body's head
                        // stands after the body's own pipe, `q(| @ |
                        // count)`.
                        //
                        // `q(@|{.k} count)`: a fold heads the body.
                        // The pipeline's own reader takes it below,
                        // the selector and its property pushes with
                        // it, as it takes a fold after any command.
                        // (The head was read as one command, and a
                        // selector there was "expected a command
                        // name after '|'", where `q(@| count)`
                        // parsed.)
                    } else {
                        // (a push that heads the body takes its
                        // quantifier as one after a pipe does:
                        // `q(.t(1){3} | $.t)` was "expected ')' to
                        // close the quarq")
                        let item = self.pipe_item(PipeMode::Nav)?;
                        commands.extend(self.selector_pushes_first()?);
                        commands.push(self.quantified_push(item)?);
                    }
                    let mode = commands
                        .iter()
                        .fold(PipeMode::Nav, |m, c| command_mode_out(c, m));
                    self.pipeline_items(&mut commands, mode)?;
                    Ok::<_, QuarbError>(commands)
                })();
                self.arg_depth = saved_depth;
                self.keyed_args = saved_keyed;
                self.subquery_depth = saved_sub;
                let holes =
                    std::mem::replace(&mut self.template_holes, saved_holes).unwrap_or_default();
                self.hole_sites = saved_sites;
                self.quarq_depth -= 1;
                let mut commands = parsed?;
                self.expect(Token::RParen, "')' to close the quarq")?;
                // a quarq written outside a definition: its private
                // binders are its locals, named where the outermost
                // literal closes (ruling 2026-11-25); inside a
                // definition's body they wait for the splice or the
                // graft, which names the body's with them
                //
                // The literal keeps the spelling it was written in:
                // a quarq prints as its source, and `q(.&t(1) |
                // $.&t)` reads back as the quarq it is, where the
                // fresh name (`.t·1`) reads as nothing. The fresh
                // name is the body's, and an expansion's to show.
                let mut written: Option<String> = None;
                if self.private_seen
                    && !self.in_macro_body
                    && !self.in_def_body
                    && self.quarq_depth == 0
                {
                    let before = crate::syntax::unparse::quarq_source(&commands);
                    let mut renamed = false;
                    self.freshen_private(&mut |f| {
                        rename_in_commands(&mut commands, &mut |n: &str| {
                            let fresh = f(n);
                            renamed |= fresh != n;
                            fresh
                        })
                    });
                    if renamed {
                        written = Some(before);
                    }
                }
                // a macro's own template: its binders and their
                // recalls are marked template-born, for the graft to
                // rename unless invited (design paper: Hygiene)
                if self.in_macro_body {
                    rename_in_commands(&mut commands, &mut |n: &str| {
                        crate::syntax::ast::template_name(n)
                    });
                }
                let mut literal = if holes.is_empty() {
                    quarq_literal(commands)
                } else {
                    Value::quarq_template(commands, holes)
                };
                if let (Some(written), Value::Quarq(q)) = (written, &mut literal) {
                    q.source = written;
                }
                Ok(Operand::Lit(literal))
            }
            // A call operand: a command word glued to `(` — the
            // pipe–call duality, `f(x, args) ≡ (x | f(args))`, the
            // first argument riding as the topic. `now()` is the one
            // nullary call (the invocation instant). A bare name
            // stays a string literal; the word operators never reach
            // here (eaten at the predicate/arithmetic level).
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
                && text.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !text.chars().next().is_some_and(|c| c.is_ascii_digit()) =>
            {
                let in_head = self.head_here();
                let at_stage = self.stage_at == Some(self.pos);
                let call = self.func_call()?;
                if call.name == "now" {
                    if !call.args.is_empty() {
                        return Err(QuarbError::parse(
                            "now() takes no operand (it is the invocation instant)",
                        ));
                    }
                    return Ok(Operand::Now);
                }
                // The record convention breaks the call-operand
                // duality: `rec("name", x)` reads name-first, but
                // `(x0 | rec(rest))` rides the first argument as the
                // topic — the field name becomes data and the record
                // silently re-keys. Refuse rather than re-key; the
                // pipe form spells the topic-riding meaning outright.
                if let Some(pointer) = retired_command(&call.name) {
                    return Err(QuarbError::parse(pointer));
                }
                if matches!(call.name.as_str(), "rec" | "record") {
                    return Err(QuarbError::parse(format!(
                        "'{n}(...)' as an operand would take its first \
                         field as the topic ('{n}(x, ...)' is \
                         '(x | {n}(...))'), silently re-keying the \
                         record; spell the pipe form '(x | {n}(...))' \
                         explicitly if that is meant",
                        n = call.name
                    )));
                }
                // A call with no operand to ride — none at all, or
                // options alone (`max(--by=:Sex)`) — reads the topic
                // as its stdin: the pipe form `($_ | max(--by=:Sex))`
                // (the stdin-slot ruling 2026-11-02; ruling
                // 2026-11-05: `min(--by=:Sex) ++ max(--by=:Sex)`).
                // `map(body)` rides the topic too: its first argument
                // is the command it applies, never a topic to ride
                // (finding 2026-11-05: `(x | map(datetime) | min)`).
                // `rnd(1..6)` (alias `random`) reads no topic at
                // all: its operand is what it draws from, never a
                // topic to ride (ruling 2026-11-15), so the call
                // stands over the topic as a call with no operand
                // does.
                let draws = call.name == "rnd";
                if call.name == "map"
                    || draws
                    || matches!(call.args.first(), None | Some(Arg::Opt { .. }))
                {
                    if draws {
                        validate_window_shift(&call)?;
                    }
                    return Ok(Operand::Piped {
                        expr: Box::new(Operand::Topic),
                        commands: vec![Command::Func(call)],
                    });
                }
                // An association pairs two reads over the threads it
                // is handed (`spearman{stream}(a; b)`): both operands
                // are its keys and none is a topic to ride, so the
                // call stands over the topic as a call with no operand
                // does, `($_ | spearman(a; b))` (ruling 2026-11-22:
                // "(a) as you recommend, in 0.73"). Read as the call
                // form it lost its first key to the topic and answered
                // null without a word, through a spelling the parser
                // refuses when it is written out, `(a | spearman(b))`.
                // The keys are held to what `| spearman(a; b)` takes.
                if crate::stdlib::association(&call.name) {
                    self.check_unit_call(&call)?;
                    let command = func_command_at(call, true)?;
                    return Ok(Operand::Piped {
                        expr: Box::new(Operand::Topic),
                        commands: vec![command],
                    });
                }
                // IN HEAD POSITION the pipe fills the call's input, as
                // it does after a pipe, and the items are operands:
                // `| %(p90 = percentile(90); r = round(1))` asks each
                // command of the pipe's value, `| round(1) + 1` rounds
                // it and adds one. The one exception is the count
                // rule: a call written with exactly one operand over
                // the most its command takes is the nested form, its
                // first operand its input, `n = upper(::Name)`, `r =
                // round($.f; 1)` (the user's rulings of 2026-12-08,
                // AS171 and AS180, and of 12-09; announced in 0.78's
                // notes). Until 0.79 a call in a field took its first
                // item for its input whatever their number, so `r =
                // round(1)` answered 1 in silence and `p90 =
                // percentile(90)` was refused. The command is held to
                // what it takes after a pipe, and the thread is
                // handed to it as the pipe hands it (the seed).
                // At the head of a stage's expression the count is
                // the stage's own (`nested_at_a_stage`), so that a
                // call an operator follows is read as it is alone:
                // `| sum($_) + 1` keeps the refusal of `| sum($_)`.
                let nested = if at_stage {
                    nested_at_a_stage(&call)
                } else {
                    one_over(&call)
                };
                // (a call whose operand is the regex literal,
                // `captures((/…/))`, has no input among its operands
                // wherever it stands: it reads the topic)
                let pattern_alone = matches!(
                    call.args.as_slice(),
                    [Arg::Named { name, .. }] if name == "regex"
                );
                if (in_head && !nested) || pattern_alone {
                    self.check_unit_call(&call)?;
                    let command = func_command_at(call, false)?;
                    return Ok(Operand::Piped {
                        expr: Box::new(Operand::Seed),
                        commands: vec![command],
                    });
                }
                let mut args = call.args.into_iter();
                let first = match args.next() {
                    Some(Arg::Lit(v)) => Operand::Lit(v),
                    Some(Arg::Expr(e)) => e,
                    Some(Arg::Range(..))
                    | Some(Arg::Key(_))
                    | Some(Arg::Named { .. })
                    | Some(Arg::Opt { .. })
                    | Some(Arg::Pairs { .. })
                    | Some(Arg::Hole(_))
                    | None => {
                        return Err(QuarbError::parse(format!(
                            "'{}(...)' as an operand cannot take a range or a key as its topic",
                            call.name
                        )));
                    }
                };
                // `(round(&::p))`, `| upper(&::name)`: the ampersand
                // marks a VALUE among a call's operands, and here the
                // first item is the call's input: the call stands in
                // a value position, or it is written with one operand
                // over the most its command takes (the count rule).
                // Refused, naming the read written bare, which is the
                // input, and the read before a pipe. (0.78's text
                // named '| upper(&::name)' for a remedy, which is the
                // spelling refused, and an older one '&::name |
                // upper', which is no spelling at all.)
                if let Operand::Deref(inner) = &first {
                    let read = crate::syntax::unparse::operand_text(inner);
                    let rest: Vec<Arg> = args.collect();
                    let spelled = |first: Option<Operand>| {
                        crate::syntax::unparse::fn_call_text(&FnCall {
                            headless: false,
                            name: call.name.clone(),
                            args: first
                                .map(Arg::Expr)
                                .into_iter()
                                .chain(rest.iter().cloned())
                                .collect(),
                        })
                    };
                    return Err(QuarbError::parse(format!(
                        "'{}': the ampersand marks a value among a call's operands, and the \
                         first item of this call is its input, which is written bare: '{}', \
                         or before a pipe, '{read} | {}'",
                        spelled(Some(first.clone())),
                        spelled(Some((**inner).clone())),
                        spelled(None)
                    )));
                }
                // The duality must hold at parse time too: validate
                // the command half exactly as `| f(rest)` would be —
                // otherwise `foo(::x)` parses here and its unparse
                // `(::x | foo)` fails its own reparse.
                let command_call = FnCall {
                    headless: false,
                    name: call.name,
                    args: args.collect(),
                };
                // A reducing callee takes the values its first
                // argument reaches gathered into one list, as its
                // input would be (`sum(/*::n)` = 6, `count(/*)` = 3);
                // a scalar callee takes them one at a time and forks
                // (`upper(/*::k)`) — draft 164.
                // A list command's call form with a lone literal first:
                // the literal is taken for the input, and the command
                // is then held to what is left. Where that is refused
                // the refusal names the spelling with the input first
                // (the user's "1. ok." of 2026-11-26): `percentile(50)`
                // was told "percentile takes a number from 0 to 100",
                // `top(1)` "top takes a count or a rank range first".
                let input_first = match &first {
                    Operand::Lit(v)
                        if !crate::pipeline::iterable(v)
                            && crate::pipeline::takes_a_list(&command_call.name) =>
                    {
                        Some(crate::syntax::unparse::call_form_spellings(
                            &command_call,
                            v,
                        ))
                    }
                    _ => None,
                };
                let first = if crate::syntax::registry::takes_of(&command_call.name) {
                    Operand::Gathered(Box::new(first))
                } else {
                    first
                };
                self.check_unit_call(&command_call)?;
                let command =
                    func_command_at(command_call, true).map_err(|e| match &input_first {
                        Some((written, spelled)) => {
                            let why = e.to_string();
                            QuarbError::parse(format!(
                                "{}; '{written}' takes its first operand for its input: the input \
                             stands first, '{spelled}'",
                                why.trim_start_matches("parse error: ")
                            ))
                        }
                        None => e,
                    })?;
                Ok(Operand::Piped {
                    expr: Box::new(first),
                    commands: vec![command],
                })
            }
            // `s/pat/repl/mods` at the head of a body — `map(s/, m$//)`,
            // `map(s/a/b/; --to=:::keys)` — is the substitution command
            // headless, as a bare command name is (2026-11-09; before
            // it, only `map(lower | s/a/b/)` parsed)
            Some(Token::Subst {
                pattern,
                replacement,
                mods,
            }) if self.arg_depth == 0 => {
                let flags = super::lexer::subst_flags(mods);
                Regex::new(&format!("{flags}{pattern}"))
                    .map_err(|e| QuarbError::parse(format!("bad substitution pattern: {e}")))?;
                let call = FnCall {
                    headless: true,
                    name: "s".to_string(),
                    args: vec![
                        Arg::Lit(Value::Str(pattern.clone())),
                        Arg::Lit(Value::Str(replacement.clone())),
                        Arg::Lit(Value::Str(mods.clone())),
                    ],
                };
                self.pos += 1;
                let mut commands = vec![func_command(call)?];
                commands.extend(self.inline_pipe_tail()?);
                Ok(Operand::Piped {
                    expr: Box::new(Operand::Seed),
                    commands,
                })
            }
            Some(Token::Name { text, quoted, .. }) => {
                // `1_KB` is refused at the literal, as `convert(KB)` is:
                // the kilobyte is ambiguous (the review's row 15489)
                if !*quoted && let Some(msg) = crate::value::quantity::refused_literal(text) {
                    return Err(QuarbError::parse(msg));
                }
                let value = literal_value(text, *quoted, &|e| self.expander.unit_scale(e));
                // In a body a bare word names a command applied to
                // the body's seed (`.n(cc)`, `%(total = count)`);
                // an unknown one is refused with its name, never
                // read as text. A command's own parentheses are the one
                // exception (`stem(ru)`): there it is the short
                // spelling of a quoted string.
                // (`syntax:compare(…)` among a constructor's operands:
                // a library's call stands as an operand there too,
                // the prefix and the parentheses telling it apart
                // from a bare word)
                let prefixed_call = self.arg_depth > 0
                    && matches!(
                        (
                            self.toks.get(self.pos + 1),
                            self.toks.get(self.pos + 2),
                            self.toks.get(self.pos + 3)
                        ),
                        (
                            Some(Token::Field | Token::Colon { spaced: false }),
                            Some(Token::Name {
                                quoted: false,
                                glued: true,
                                ..
                            }),
                            Some(Token::LParen)
                        )
                    );
                if !*quoted
                    && (self.arg_depth == 0 || prefixed_call)
                    && is_word(text)
                    && matches!(value, Value::Str(_))
                {
                    let in_head = self.head_here();
                    let mut name = text.clone();
                    self.pos += 1;
                    // `lib:name` — a library's or an environment's
                    // command stands headless in a body too
                    // (`%(lemma = morph:lemma)`).
                    if let (
                        Some(Token::Field | Token::Colon { spaced: false }),
                        Some(Token::Name {
                            text: cmd,
                            quoted: false,
                            glued: true,
                        }),
                    ) = (self.peek(), self.toks.get(self.pos + 1))
                    {
                        name = format!("{name}:{cmd}");
                        self.pos += 2;
                    }
                    return self.headless_body(name, in_head);
                }
                self.pos += 1;
                Ok(Operand::Lit(value))
            }
            // `"text ${expr} text"` — an interpolated string: each
            // hole's source is lexed and parsed as a full value
            // expression, in the same parameter scope.
            // `${…}` where an operand stands: a literal expansion
            // (design paper: the quasiquote)
            Some(Token::Expansion(text)) => {
                let text = text.clone();
                self.pos += 1;
                Ok(Operand::Hole(self.expansion_hole(&text)?))
            }
            Some(Token::Interp(parts)) => {
                let parts = parts.clone();
                self.pos += 1;
                let segs = self.interp_segments(parts)?;
                // (every `$word` of it was a word of another scope:
                // the text it was written as)
                Ok(match segs.as_slice() {
                    [] => Operand::Lit(Value::Str(String::new())),
                    [InterpSeg::Text(t)] => Operand::Lit(Value::Str(t.clone())),
                    _ => Operand::Interp(segs),
                })
            }
            Some(Token::Regex(pat)) => {
                // a construct the regex has no reading of (look-around,
                // a back-reference) refuses here, naming it, rather than
                // matching nothing (the review's row 6674)
                Regex::new(pat).map_err(|e| match swallowed_path(pat) {
                    Some(why) => QuarbError::parse(why),
                    None => QuarbError::parse(format!("bad regex '/{pat}/': {}", regex_reason(&e))),
                })?;
                // A regex literal is a pattern and no value (the
                // user's ruling AS235 of 2026-12-10, (b)): here it is
                // the right operand of `==` / `!==`, and anywhere
                // else it is refused when the query is read: at a
                // head, as a field or an item, in a push, in an
                // expansion, on the left of a comparison, alone in a
                // bracket. (It was the text of its source there: a
                // literal alone in a bracket was true of every item,
                // in silence.) The name position, the switch's arm
                // and `captures` read the literal themselves.
                let after_match = self.pos > 0
                    && matches!(
                        self.toks.get(self.pos - 1),
                        Some(Token::MatchEq | Token::NotMatchEq)
                    );
                if !after_match {
                    let alone_in_bracket = self.pos > 0
                        && matches!(self.toks.get(self.pos - 1), Some(Token::LBracket))
                        && matches!(self.toks.get(self.pos + 1), Some(Token::RBracket));
                    return Err(QuarbError::parse(regex_as_value(pat, alone_in_bracket)));
                }
                let value = Value::Str(pat.clone());
                self.pos += 1;
                Ok(Operand::Lit(value))
            }
            // `%+` — the named-captures record.
            Some(Token::PercentPlus) => {
                self.pos += 1;
                Ok(Operand::NamedCaptures)
            }
            // `%,` — the session memory as a record, a value wherever
            // a register stands (draft 166)
            Some(Token::Percent) if matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, quoted: false, .. }) if text == ",") =>
            {
                self.pos += 2;
                Ok(Operand::Recall(RegRef::SessionRecord))
            }
            // `%.`, `%.*`, `%%.`, `%%.*` — the register views as
            // values: an accessor is an operand wherever `$.name` is
            // — a field, a list item, a push body, a template hole,
            // a side of `++` (finding 2026-11-05)
            Some(Token::Percent)
                if matches!(self.toks.get(self.pos + 1), Some(Token::Percent))
                    && self.view_dots_at(self.pos + 2) =>
            {
                self.pos += 2;
                Ok(Operand::Recall(match self.view_dots("%%")? {
                    1 => RegRef::NodeRecord,
                    _ => RegRef::NodeFullRecord,
                }))
            }
            Some(Token::Percent) if self.view_dots_at(self.pos + 1) => {
                self.pos += 1;
                Ok(Operand::Recall(match self.view_dots("%")? {
                    1 => RegRef::Record,
                    _ => RegRef::FullRecord,
                }))
            }
            // `%(a = 1; ::x)` — the record literal as a value: a
            // field of another record, an item of a list, an
            // expression head. It is built where it stands — the
            // topic and the current node are the enclosing ones — so
            // it is the pipe form `($_ | %(...))` without the pipe.
            Some(Token::Percent) if matches!(self.toks.get(self.pos + 1), Some(Token::LParen)) => {
                // (a record in head position: each field's value
                // stands there)
                let head = self.head_here();
                self.pos += 1;
                let call = self.record_args_in(head)?;
                validate_record(&call)?;
                Ok(Operand::Piped {
                    expr: Box::new(Operand::Topic),
                    commands: vec![Command::Func(call)],
                })
            }
            // `#(…)` — the table literal; `#(--width=n)` /
            // `#(--header=list)` the reshape of the topic where it
            // stands, as `%(…)` reads its topic there.
            Some(Token::Hash) => {
                if let Some(err) = self.retired_table_count() {
                    return Err(err);
                }
                if self.table_option_ahead() {
                    let call = self.table_options()?;
                    return Ok(Operand::Piped {
                        expr: Box::new(Operand::Topic),
                        commands: vec![Command::Func(call)],
                    });
                }
                self.pos += 1;
                return self.table_literal();
            }
            // The context family (spec: Context Accessors): `@_` the
            // topics, `@@_` the positions with an optional glued
            // projection, `#*` / `##*` the context as a table.
            Some(Token::Topics) => {
                self.pos += 1;
                Ok(Operand::Topics)
            }
            Some(Token::Positions) => {
                self.pos += 1;
                let projection = self.projection()?;
                Ok(Operand::Positions { projection })
            }
            Some(Token::Matrix { full }) => {
                let full = *full;
                self.pos += 1;
                Ok(Operand::Matrix { node: false, full })
            }
            Some(Token::NodeMatrix { full }) => {
                let full = *full;
                self.pos += 1;
                Ok(Operand::Matrix { node: true, full })
            }
            Some(Token::CtxTable) => {
                self.pos += 1;
                Ok(Operand::CtxTable)
            }
            // `@-` — all arrived-by edges (bare: labels; projected:
            // each edge's property); `@.` — the value regulae; `@@.`
            // — the node references; `@(…)` — the list literal.
            Some(Token::AtAt) if matches!(self.toks.get(self.pos + 1), Some(Token::Name { text, quoted: false, .. }) if text == ".") =>
            {
                self.pos += 2;
                Ok(Operand::Recall(RegRef::NodeWhole))
            }
            Some(Token::At) => self.at_operand(),
            // The cursor operands, projected or navigated like any
            // node (`$$_::prop`, `$$__/child::x`); bare, the node
            // itself as a reference: `$$_` the position, `$$__` the
            // invoking position, `$$0` the driver.
            Some(Token::Position) => {
                self.pos += 1;
                return self.position();
            }
            // `_` — the cursor record; `_:topic` is `$_`, `_:position`
            // is `$$_` with its tail, any other `_:k` a field miss.
            Some(Token::Cursor) => {
                self.pos += 1;
                if matches!(
                    self.peek(),
                    Some(Token::ColonColon | Token::ColonColonColon)
                ) {
                    return Err(QuarbError::parse(CURSOR_PROJECTION));
                }
                if matches!(self.peek(), Some(Token::Field)) {
                    match self.toks.get(self.pos + 1) {
                        Some(Token::Name {
                            text,
                            quoted: false,
                            ..
                        }) if text == "position" => {
                            self.pos += 2;
                            return self.position();
                        }
                        Some(Token::Name {
                            text,
                            quoted: false,
                            ..
                        }) if text == "topic" => {
                            self.pos += 2;
                            return Ok(Operand::Topic);
                        }
                        _ => {}
                    }
                }
                return Ok(Operand::Cursor);
            }
            Some(Token::Invoking) => {
                self.pos += 1;
                return self.invoking_position();
            }
            Some(Token::Driver) => {
                self.pos += 1;
                return self.driver();
            }
            Some(Token::Dollar) => self.dollar_operand(),
            // A fragment invocation as an operand: a predicate
            // fragment reads as a boolean, a navigation body as a
            // relative path (a bare one is an existence test, like
            // any path operand), a piped body under the inline
            // rules, a macro by its expansion.
            Some(Token::Amp) => self.splice_operand_fragment(),
            None => Err(QuarbError::parse(
                "the query ends where a value is expected: a binary operator takes a right \
                 side (12 x @(1; 2)); a quantity literal is written 12_h, a text \"12 h\"",
            )),
            Some(other) => Err(QuarbError::parse(format!(
                "expected a value or path in a predicate, found {}",
                other.written()
            ))),
        }
    }

    /// An operand that opens with `@`: a list constructor, a
    /// context accessor, a walk's plural fact. The word after the
    /// sigil decides; it shares only the cursor with the other
    /// arms of [`Self::operand`].
    fn at_operand(&mut self) -> Result<Operand> {
        // (a list in head position: each item's value stands there)
        let head = self.head_here();
        self.pos += 1;
        if matches!(self.peek(), Some(Token::LParen)) {
            self.pos += 1;
            let (items, _) = self.list_items(false, head)?;
            return Ok(Operand::List(items));
        }
        // `@%(…)` — the record array, a list of records in
        // the table literal's shape.
        if matches!(self.peek(), Some(Token::Percent))
            && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
        {
            self.pos += 1;
            return self.record_array();
        }
        match self.peek() {
            // `@total`, `@total2` — the totals under every
            // brace of a quantifier that encloses the read,
            // a list as the `@` says (ruling 2026-11-21:
            // "Let's use @total"). A macro's
            // rest parameter is declared with the sigil and
            // read as a node, never written `@name` in a
            // body, and none may be named `total`.
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if !matches!(crate::syntax::ast::WalkFact::list_of_name(text), Ok(None)) => {
                let level = crate::syntax::ast::WalkFact::list_of_name(text)
                    .map_err(QuarbError::parse)?
                    .expect("matched above");
                self.pos += 1;
                Ok(Operand::WalkFact {
                    fact: crate::syntax::ast::WalkFact::Totals,
                    level,
                })
            }
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "-" => {
                self.pos += 1;
                let projection = self.projection()?;
                if matches!(
                    projection,
                    Some(Projection::CoreMeta(_) | Projection::AdapterMeta(_))
                ) {
                    return Err(QuarbError::parse(
                        "an edge carries plain properties only (@-::prop)",
                    ));
                }
                Ok(Operand::Edges { projection })
            }
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "." => {
                self.pos += 1;
                Ok(Operand::Recall(RegRef::Whole))
            }
            Some(Token::Name {
                text,
                quoted: false,
                ..
            }) if text == "*" => Err(QuarbError::parse(
                "'@*' is retired: the context is '@_' (the topics), '@@_' \
                 (the positions; '@@_::prop' maps over them), '#.*' (the \
                 table of the value regulae) or '##.*' (of the node regulae)",
            )),
            _ => Err(QuarbError::parse(
                "expected '-' (arrived edges), '.' (the pushed values), '_' (the \
                 topics), '@_' (the positions) or 'total' (a walk's totals under \
                 its braces) after '@' in an operand",
            )),
        }
    }

    /// An operand that opens with `$`: the ordinals, the walk
    /// facts, the captures, the edge and its facts, a recall, an
    /// outer scope's operand, and the retired words with their
    /// pointers. The word after the sigil decides; it shares only
    /// the cursor with the other arms of [`Self::operand`].
    fn dollar_operand(&mut self) -> Result<Operand> {
        self.pos += 1;
        // `$$N` — the join's N-th bound node: the driver's
        // doubled sigil with the position (`$*N` and the
        // candidate's `$*` are retired: a node is `$$`, a
        // value `$`). Any other `$$…` is the same
        // thread-scope operand one scope out (the invoking
        // thread of the enclosing subcontext); each extra `$`
        // steps out one more level.
        let mut joined: Option<usize> = None;
        if matches!(self.peek(), Some(Token::Dollar)) {
            let digits = match self.toks.get(self.pos + 1) {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) => {
                    Some(text.clone())
                }
                _ => None,
            };
            match digits {
                Some(d) => {
                    let k = d
                        .parse::<usize>()
                        .map_err(|_| QuarbError::parse(format!("bad join position '$${d}'")))?;
                    self.pos += 2;
                    if k == 0 {
                        // `$$0` — the driver.
                        return self.driver();
                    }
                    joined = Some(k);
                }
                None => {
                    // the ordinals have no outer form: the
                    // thread at the top of the query is one
                    // at every depth (ruling 2026-11-23)
                    if let Some(Token::Name {
                        text,
                        quoted: false,
                        ..
                    }) = self.toks.get(self.pos + 1)
                        && matches!(text.as_str(), "THREAD" | "thread" | "ord")
                    {
                        return Err(QuarbError::parse(format!(
                            "'$${text}': an ordinal has no outer form. '$THREAD' is the \
                             thread at the top of the query at any depth; a level between \
                             is carried in by a push"
                        )));
                    }
                    return Err(QuarbError::parse(
                        "the capsa is shared: '$.name' and '$_' read the same capsa \
                         inside a body or a join condition; '$$_' is the position, '$$__' the \
                         invoking position, '$$0' the driver, '$$N' a bound node, '$$.name' a mark",
                    ));
                }
            }
        }
        let index = if joined.is_some() {
            joined
        } else {
            match self.peek() {
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.starts_with('*') => {
                    let digits = text[1..].to_string();
                    self.pos += 1;
                    if digits.is_empty() {
                        // `$*`, the join's candidate, is retired
                        // (ruling 2026-11-11): the one single-sigil
                        // spelling that named a node. A condition
                        // reads its candidate bare, or as the
                        // position.
                        return Err(QuarbError::parse(
                            "'$*' is retired: a join condition reads its candidate bare \
                             ('::limit') or as the position ('$$_::limit'); '$$0' is the \
                             driver, '$$N' a bound node",
                        ));
                    } else {
                        return Err(QuarbError::parse(format!(
                            "'$*{digits}' is retired: the join's N-th node is '$${digits}'"
                        )));
                    }
                }
                // `$.name` / `$.` — a register recall as an
                // operand (the value pushed under that name).
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.starts_with('.') => {
                    let rest = text[1..].to_string();
                    self.pos += 1;
                    // `$."3"` — the recall of a push named by a quoted
                    // string glued to the dot, as `."3"(…)` pushes it
                    if rest.is_empty()
                        && let Some(Token::Name {
                            text: q,
                            quoted: true,
                            glued: true,
                        }) = self.peek()
                    {
                        let q = q.clone();
                        self.pos += 1;
                        return Ok(Operand::Recall(RegRef::Named(q)));
                    }
                    return Ok(Operand::Recall(reg_ref(&rest)?));
                }
                // `$,name` — the session read (draft 166)
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.starts_with(',') => {
                    let rest = text[1..].to_string();
                    self.pos += 1;
                    if rest.is_empty() {
                        return Err(QuarbError::parse(
                            "the session read names its value: '$,df' (the capsa's regula is '$.df')",
                        ));
                    }
                    return Ok(Operand::Recall(RegRef::Session(rest)));
                }
                // `$_` — the topic (the current pipeline value).
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "_" => {
                    self.pos += 1;
                    return Ok(Operand::Topic);
                }
                // `$THREAD` — the ordinal of the thread at
                // the top of the query. In capitals as a
                // global of the language (ruling 2026-11-21:
                // "shell-like ALLCAPS" for the globals;
                // ruling 2026-11-23: "So $ORD becomes $THREAD").
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "THREAD" => {
                    self.pos += 1;
                    return Ok(Operand::ThreadOrdinal);
                }
                // `$thread` — the ordinal among the threads
                // that the parentheses around it have in
                // flight; the check after the parse refuses
                // it with none.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "thread" => {
                    self.pos += 1;
                    return Ok(Operand::GroupOrdinal);
                }
                // `$NTHREADS` — how many threads the query's
                // context holds, the number `$THREAD` runs up
                // to; `$nthreads` — how many the parentheses
                // around it have in flight, where `$thread`
                // counts (the user's rulings of 2026-12-01).
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "NTHREADS" => {
                    self.pos += 1;
                    return Ok(Operand::ThreadCount);
                }
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "nthreads" => {
                    self.pos += 1;
                    return Ok(Operand::GroupCount);
                }
                // `$ord` — the ordinal within a construct
                // (ruling 2026-11-23): of the nearest
                // condition in brackets or map pipe
                // around it; the check after the parse
                // refuses it with neither. (It was the
                // thread ordinal's own spelling through
                // 0.72, and refused as retired in 0.73.)
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "ord" => {
                    self.pos += 1;
                    return Ok(Operand::LocalOrdinal);
                }
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "ORD" || text == "ordinal" => {
                    return Err(QuarbError::parse(format!(
                        "'${text}' is retired: the thread's ordinal is '$THREAD'"
                    )));
                }
                // `$STEPS` — the steps the thread has taken
                // since the query began (ruling 2026-11-21).
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "STEPS" => {
                    self.pos += 1;
                    return Ok(Operand::StepsTaken);
                }
                // `$iter`, `$steps`, `$total` and their
                // numbered forms (`@total` under its own
                // sigil) — a fact of a
                // quantifier that encloses the read (rulings
                // 2026-11-21). A definition's parameter of
                // one of these names is refused where it is
                // declared, so the word is the fact here.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if !matches!(crate::syntax::ast::WalkFact::of_name(text), Ok(None)) => {
                    let (fact, level) = crate::syntax::ast::WalkFact::of_name(text)
                        .map_err(QuarbError::parse)?
                        .expect("matched above");
                    self.pos += 1;
                    return Ok(Operand::WalkFact { fact, level });
                }
                // `$1` … `$9` — a regex capture from the last
                // successful `=~` match in a predicate command.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text.chars().all(|c| c.is_ascii_digit()) => {
                    let n: usize = text.parse().map_err(|_| {
                        QuarbError::parse(format!("bad capture reference '${text}'"))
                    })?;
                    if n == 0 {
                        return Err(QuarbError::parse("capture references are 1-based ('$1')"));
                    }
                    self.pos += 1;
                    return Ok(Operand::Capture(n));
                }
                // `$-` — the arrived-by edge; bare or with an
                // edge-property projection (`$-::since`).
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if text == "-" => {
                    self.pos += 1;
                    let projection = self.projection()?;
                    // The edge's core fields ride the glued colon
                    // (spec: Edge facts): its ends `$-:source`,
                    // `$-:target` (node references), the walk's
                    // `$-:round`, `$-:steps`, `$-:total`.
                    // The ends are node operands (`Anchor::EdgeEnd`):
                    // a path, a projection or a node read may follow.
                    if let Some(Projection::CoreMeta(k)) = &projection
                        && let Some(end) = match k.as_str() {
                            "source" => Some(End::Source),
                            "target" => Some(End::Target),
                            _ => None,
                        }
                    {
                        let anchor = Anchor::EdgeEnd(end);
                        return Ok(match self.rel_operand_continue(Vec::new())? {
                            Operand::Rel {
                                steps, projection, ..
                            } => Operand::Rel {
                                steps,
                                projection,
                                anchor,
                            },
                            _ => Operand::Rel {
                                steps: Vec::new(),
                                projection: None,
                                anchor,
                            },
                        });
                    }
                    match &projection {
                        Some(Projection::CoreMeta(k))
                            if matches!(k.as_str(), "label" | "weights") => {}
                        // the walk's facts were read off the
                        // edge until 0.73 (rulings 2026-11-21:
                        // `$iter`, "move $steps, $total,
                        // $costs off the edge", and `@total`
                        // for the list)
                        Some(Projection::CoreMeta(k))
                            if matches!(k.as_str(), "round" | "steps" | "total" | "costs") =>
                        {
                            let (what, now) = match k.as_str() {
                                "round" => ("the repetition a quantifier is making is", "$iter"),
                                "steps" => ("the steps a walk took are", "$steps"),
                                "total" => ("the weight a walk has folded is", "$total"),
                                _ => ("a walk's totals under its braces are", "@total"),
                            };
                            return Err(QuarbError::parse(format!(
                                "'$-:{k}' is retired: {what} '{now}'"
                            )));
                        }
                        // the fact's name until 0.67 (the term
                        // was renamed, ruling 2026-11-17)
                        Some(Projection::CoreMeta(k)) if k == "hops" => {
                            return Err(QuarbError::parse(
                                "'$-:hops' is retired: the steps a walk took are '$steps'",
                            ));
                        }
                        Some(Projection::CoreMeta(k)) => {
                            return Err(QuarbError::parse(format!(
                                "an edge carries plain properties ($-::{k}), its ends ':source' and ':target', its label ':label' and its weights ':weights'; ':{k}' is none of them (a walk's facts are '$iter', '$steps', '$total', '@total')"
                            )));
                        }
                        Some(Projection::AdapterMeta(_)) => {
                            return Err(QuarbError::parse(
                                "an edge carries plain properties ($-::prop), its ends ':source', ':target', its label ':label', its weights ':weights'",
                            ));
                        }
                        _ => {}
                    }
                    return Ok(Operand::Edge { projection });
                }
                // `$name` — a fragment parameter, inside a def
                // body whose parameter list declares it.
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if self.def_params.iter().any(|p| p == text) => {
                    let name = text.clone();
                    self.pos += 1;
                    return Ok(Operand::Param(name));
                }
                // `_lb` in an option's value (`--units=%(pounds =
                // _lb)`, the dictionary of the header-units
                // round): the lexer reads the suffix form as a
                // parameter; where no parameter of that name
                // stands, the word is the unit
                Some(Token::Name {
                    text,
                    quoted: false,
                    glued: true,
                }) if self.in_option_value => {
                    let unit = format!("_{text}");
                    self.pos += 1;
                    return Ok(Operand::Lit(Value::Str(unit)));
                }
                // a name in capitals is the language's, and
                // this one is none it has
                Some(Token::Name {
                    text,
                    quoted: false,
                    ..
                }) if in_capitals(text) => {
                    return Err(QuarbError::parse(format!(
                        "'${text}': after '$' a name in capitals is the language's, and \
                         it has '$THREAD' and '$STEPS'"
                    )));
                }
                _ => {
                    return Err(QuarbError::parse(
                        "expected '.name', '_', '-', 'THREAD', 'thread', 'ord', 'STEPS', 'iter', 'steps', 'total', ',name' or a number after '$' in an operand",
                    ));
                }
            }
        };
        // Optional descending navigation from the bound context
        // node, then a projection — the same shape as a `Rel`
        // operand from the current node.
        let mut steps = Vec::new();
        while matches!(
            self.peek(),
            Some(
                Token::Slash
                    | Token::SlashSpace { .. }
                    | Token::SlashSlash
                    | Token::Backslash
                    | Token::BackslashBackslash
                    | Token::FollowingSiblings(_)
                    | Token::PrecedingSiblings(_)
                    | Token::NextSibling
                    | Token::PrevSibling
                    | Token::LParen
            )
        ) {
            steps.push(self.path_elem()?);
        }
        let projection = self.projection()?;
        Ok(Operand::Ctx {
            index,
            steps,
            projection,
        })
    }

    /// `:Fare@{:Pclass}[-1]` — the windowed read (spec: Table
    /// Construction, "Windowed reads"), read after the column read
    /// its `@` is glued to: a selector, a span or both. It stands on
    /// the bare read of the row's cell alone: on a column read from
    /// a table as a value (`t:Fare@[..]`) it is refused, naming the
    /// places. The push's condition has no counterpart, so a bracket
    /// after the span is refused, and a bracket glued after the
    /// selector is the span.
    fn windowed_read(&mut self, read: Operand) -> Result<Operand> {
        self.pos += 1;
        let keys = match self.peek() {
            Some(Token::FoldSel { text, .. }) => {
                let keys = selector_columns(text, true)?;
                self.pos += 1;
                keys
            }
            _ => Vec::new(),
        };
        let span = match self.peek() {
            Some(Token::PushSpan(text)) => {
                let span = crate::syntax::ast::Span::parse(text).map_err(|_| {
                    QuarbError::parse(format!(
                        "'[{text}]' is no span: a windowed read takes the offsets from the row, \
                         one ('[-1]', a cell) or a range with either end open ('[-1..1]', \
                         '[..0]', '[0..]', '[..]', a list); 0 is the row itself"
                    ))
                })?;
                self.pos += 1;
                Some(span)
            }
            _ => None,
        };
        let column = match read {
            Operand::Field {
                base,
                name,
                bare: true,
            } if matches!(*base, Operand::Topic) => name,
            other => {
                return Err(QuarbError::parse(format!(
                    "{}: '{}' reads a value's field or a table's column as a value",
                    crate::syntax::lexer::WINDOWED_READ_PLACES,
                    crate::syntax::unparse::operand_text(&other)
                )));
            }
        };
        let read = Operand::WindowedRead { column, keys, span };
        if matches!(self.peek(), Some(Token::LBracket)) {
            let written = crate::syntax::unparse::operand_text(&read);
            return Err(QuarbError::parse(format!(
                "a windowed read takes a selector and a span and no condition: a bracket after \
                 '{written}' is refused, and an item of the list it reads is read through \
                 parentheses, '({written})[1]'"
            )));
        }
        Ok(read)
    }

    /// `|{:k} command` — the fold over the rows (spec: Table
    /// Construction, "The fold over the rows"), read after its pipe:
    /// the selector's columns and the one command that runs over
    /// each partition, wrapped. The command is the plain pipe's over
    /// a table, a value, so a step is refused as after any value; a
    /// push has no answer to bind into the table, and a bracket is
    /// no command. `None` where no selector stands after the pipe.
    fn row_fold(&mut self) -> Result<Option<Command>> {
        let Some(Token::FoldSel { text, glued }) = self.peek() else {
            return Ok(None);
        };
        let (text, glued) = (text.clone(), *glued);
        let keys = selector_columns(&text, false)?;
        if !glued {
            return Err(QuarbError::parse(format!(
                "the selector of the fold over the rows is glued to the pipe: write '|{{{}}}'",
                text.trim()
            )));
        }
        self.pos += 1;
        if matches!(self.peek(), Some(Token::Amp | Token::Expansion(_)))
            || self.lone_param_ahead().is_some()
        {
            return Err(QuarbError::parse(
                "the fold's selector takes a command written out (|{:k} count); a fragment, \
                 an expansion or a parameter stands after a bare '|'",
            ));
        }
        if matches!(
            self.peek(),
            None | Some(Token::Pipe | Token::RParen | Token::LBracket)
        ) || (matches!(self.peek(), Some(Token::At | Token::Dollar))
            && matches!(self.toks.get(self.pos + 1), Some(Token::Pipe)))
        {
            return Err(QuarbError::parse(format!(
                "after the selector of the fold over the rows stands the command that runs \
                 over each partition: 't |{{{}}} count'",
                text.trim()
            )));
        }
        self.before_pipe = None;
        let command = self.pipe_item(PipeMode::Value)?;
        if matches!(
            command,
            Command::Push(_)
                | Command::ExprPush { .. }
                | Command::RecordPush { .. }
                | Command::FieldsPush
                | Command::Subcontext { .. }
                | Command::AggPush { .. }
                | Command::Attach { .. }
                | Command::SessionPush(_)
        ) {
            return Err(QuarbError::parse(format!(
                "the fold over the rows binds its command's answers into one table, and a \
                 push answers nothing: push the table after the fold, 't |{{{}}} count | .n'",
                text.trim()
            )));
        }
        let command = self.command_brackets(command)?;
        Ok(Some(Command::RowFold {
            keys,
            command: Box::new(command),
        }))
    }

    /// Expand a fragment invocation in operand position.
    /// The register after `&`: `&$.p` splices the quarq it holds.
    /// The fold's selector glued to the aggregation pipe (spec: The
    /// Pipeline, the fold by a regula): `{.name}`, `{.}` the last
    /// push, `{.N}` and `{.-N}` by ordinal, read as the capsa
    /// reference is without its `$`; several references separated
    /// by `;` (`{.who; .w}`) fold by the tuple of their values; the
    /// rounded form `*__(.who; .w)` (parentheses, either pipe
    /// spelling) lexes to the same token. None when no selector
    /// stands.
    fn fold_selector(&mut self) -> Result<Option<Vec<RegRef>>> {
        let Some(Token::FoldSel { text, glued }) = self.peek() else {
            return Ok(None);
        };
        if !glued {
            return Err(QuarbError::parse(
                "the fold's selector is glued to the pipe; write @|{.g} or *__(.g)",
            ));
        }
        let text = text.clone();
        self.pos += 1;
        let mut regs = Vec::new();
        for part in text.split(';') {
            let part = part.trim();
            // `.::name` — a property push in the selector: the
            // property pushed on every thread before the command,
            // which then goes by the regula it made
            match Self::selector_property(part)? {
                Some((key, read)) => {
                    regs.push(RegRef::Named(key.clone()));
                    self.selector_pushes.push((key, read));
                }
                None => regs.push(Self::fold_reference(part)?),
            }
        }
        Ok(Some(regs))
    }

    /// The property a selector's item pushes, `.::name` (the user's
    /// ruling of 2026-11-26: "@|{.::name} as syntactic sugar for
    /// .name(::name) @|{.name} - which pushes and groups all in
    /// one"): `@|{.::name}` is `| .::name @|{.name}`, in the fold's
    /// selector, the aggregate push's and the windowed push's alike,
    /// beside plain references and its like (`@|{.a; .::b}`). The
    /// property push's own limits hold: a property only, a name
    /// that is no word quoted, nothing after it.
    fn selector_property(item: &str) -> Result<Option<(String, String)>> {
        // with no dot the item is no selector's: told the form
        if let Some(name) = item.strip_prefix("::")
            && !name.starts_with(':')
        {
            return Err(QuarbError::parse(format!(
                "a selector's item starts with its dot: the property push is '.::{name}' \
                 ('@|{{.::{name}}}' pushes the property on every thread and goes by it)"
            )));
        }
        let Some(rest) = item.strip_prefix(".::") else {
            return Ok(None);
        };
        // `.::when<instant>`, `.::size<_MB>` — the property read
        // under a type or a unit, the key the fold goes by (spec:
        // the keyed commands, "it is how a fold's key is read")
        let (rest, read) = match rest.find('<') {
            Some(at) if rest.ends_with('>') && !rest.starts_with('"') => rest.split_at(at),
            _ => (rest, ""),
        };
        if let Some(name) = rest.strip_prefix(':') {
            return Err(QuarbError::parse(format!(
                "'.:::{name}' is no push: the property push reads a property, '.::name'; a \
                 fact of the adapter is pushed before the pipe, '| .{name}(:::{name})', and \
                 the selector names the regula, '.{name}'"
            )));
        }
        let key = match rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            Some(quoted) if !quoted.is_empty() && !quoted.contains('"') => quoted,
            Some(_) => {
                return Err(QuarbError::parse(format!(
                    "'{item}' names no property: a property push in a selector is '.::name', \
                     a name that is no word quoted, '.::\"first name\"'"
                )));
            }
            None if rest.chars().next().is_some_and(char::is_alphabetic)
                && rest.chars().all(crate::syntax::lexer::is_name_char) =>
            {
                rest
            }
            None if rest.is_empty() => {
                return Err(QuarbError::parse(
                    "a property push names the property it reads and pushes under that name: \
                     '@|{.::name}' is '| .name(::name) @|{.name}'",
                ));
            }
            None => {
                return Err(QuarbError::parse(format!(
                    "'{item}' is no selector's item: a property push is whole as written, \
                     '.::name' (a name that is no word quoted, '.::\"first name\"'); a key that \
                     is computed is pushed before the pipe, '| .k(…) @|{{.k}}'"
                )));
            }
        };
        Ok(Some((key.to_string(), read.to_string())))
    }

    /// The property pushes the selector just read holds, as the
    /// commands they are, to stand before the command the selector
    /// is on.
    fn selector_pushes_first(&mut self) -> Result<Vec<Command>> {
        let keys: Vec<(String, String)> = self.selector_pushes.drain(..).collect();
        keys.into_iter()
            .map(|(key, read)| {
                Ok(Command::Subcontext {
                    body: Box::new(self.property_push_body(&key, &read)?),
                    name: Some(key),
                })
            })
            .collect()
    }

    /// The body of a property push, as the long form's is read: the
    /// one projection `::name`, parsed as the query a push's
    /// parentheses hold. `.::name` is `.name(::name)` exactly, so it
    /// builds what that text parses to, and the reflection, a plan
    /// and the planner's notes name one command for both spellings.
    /// (It built an expression push, and OPERATOR_NOT_PUSHED named
    /// "the 'expr-push' command" for the short form where the long
    /// one was "the 'subcontext' command".)
    fn property_push_body(&self, key: &str, read: &str) -> Result<Query> {
        // (`read`: the trait glued to the property, `<int>`, `<_h>`,
        // or nothing; `.::age<int>` is `.age(::age<int>)`)
        let text = format!(
            "{}{read}",
            crate::syntax::unparse::projection(&Projection::Property(Some(key.to_string())))
        );
        let tokens = lexer::lex(&text)?;
        let mut p = self.child(&tokens, self.defs.clone())?;
        p.subquery_depth = 1;
        p.parse_query()
    }

    /// One thread reference of the selector, without its `$`.
    fn fold_reference(text: &str) -> Result<RegRef> {
        let Some(rest) = text.strip_prefix('.') else {
            return Err(QuarbError::parse(
                "the selector names a regula as the capsa does: @|{.name}, @|{.} for the last push, @|{.-1}",
            ));
        };
        let reg = if rest.is_empty() {
            RegRef::Top
        } else if let Some(n) = rest.strip_prefix('-') {
            match n.parse::<usize>() {
                Ok(n) if n > 0 => RegRef::Back(n),
                _ => {
                    return Err(QuarbError::parse(
                        "the selector names a regula as the capsa does: @|{.name}, @|{.} for the last push, @|{.-1}",
                    ));
                }
            }
        } else if let Ok(n) = rest.parse::<usize>() {
            if n == 0 {
                return Err(QuarbError::parse(
                    "the selector names a regula as the capsa does: @|{.name}, @|{.} for the last push, @|{.-1}",
                ));
            }
            RegRef::Index(n)
        } else if rest.chars().next().is_some_and(char::is_alphabetic)
            && rest.chars().all(crate::syntax::lexer::is_name_char)
        {
            // a regula and nothing more: no projection or expression
            // rides the selector (categories are pushed before the fold)
            RegRef::Named(rest.to_string())
        } else {
            return Err(QuarbError::parse(
                "the selector names a regula as the capsa does: @|{.name}, @|{.} for the last push, @|{.-1}",
            ));
        };
        Ok(reg)
    }

    fn splice_register(&mut self) -> Result<RegRef> {
        match self.operand()? {
            Operand::Recall(r) => Ok(r),
            _ => Err(QuarbError::parse(
                "'&' before a capsa accessor splices the quarq it reads: &$.p, &$.",
            )),
        }
    }

    /// The applier's suffix after a held quarq's register (spec:
    /// Quarqs, the held quarq's appliers): `!` applies it under the
    /// capsa windowed before the regula with the applying cursor,
    /// `!!` (true) with the cursor recorded at the push, the frozen
    /// closure; none is the late-bound application.
    ///
    /// The frozen closure was written `#` through 0.74 (the user's
    /// ruling of 2026-11-25: the session's `&N#` replayed a stored
    /// result and ran nothing, the quarq's `&$.f#` ran the body, and
    /// `#` is the table's sigil; "if they are that different, it
    /// makes no sense to use the same syntax"). `#` there is refused,
    /// naming the spelling.
    fn splice_suffix(&mut self) -> Result<Option<bool>> {
        match self.peek() {
            Some(Token::Hash) => Err(QuarbError::parse(
                "'#' after a held quarq is retired: the frozen closure is '!!', as in '&$.f!!'",
            )),
            Some(Token::Bang) => {
                self.pos += 1;
                if matches!(self.peek(), Some(Token::Bang)) {
                    self.pos += 1;
                    Ok(Some(true))
                } else {
                    Ok(Some(false))
                }
            }
            _ => Ok(None),
        }
    }

    /// A fragment where an operand stands. One that is a bare path
    /// goes on as a path does: `&inf::price` is `/info::price`,
    /// `&inf/price::` and `&inf&vis::price` likewise, as they are in
    /// a path. (The fragment was the whole operand, and a projection
    /// written after it was read as a projection of the operand's
    /// VALUE, a path's existence: `%(p = &inf::price)` and
    /// `[&inf::price > 10]` answered null and nothing, in silence,
    /// where `--expand` printed the path that answers.)
    fn splice_operand_fragment(&mut self) -> Result<Operand> {
        match self.fragment_operand()? {
            Operand::Rel {
                steps,
                projection: None,
                anchor,
            } => Ok(match self.rel_operand_continue(steps)? {
                Operand::Rel {
                    steps, projection, ..
                } => Operand::Rel {
                    steps,
                    projection,
                    anchor,
                },
                other => other,
            }),
            other => Ok(other),
        }
    }

    fn fragment_operand(&mut self) -> Result<Operand> {
        // `&::n` — the dereferenced projection: the projector read
        // once on the thread for a value. In a value's brackets where
        // an ordinal stands, `v[&::n]`, `v[&::n + 1]`, `v[..(&::n)]`,
        // and among a call's operands, `round(&::places)`, where it
        // answers what the bare projector answers (the wrapped
        // projector, for which the ampersand was to mark the value,
        // was withdrawn by the user on 2026-12-09). It takes the
        // three colons: the property's and the adapter key's as in
        // the brackets, and the single colon, which follows the
        // topic (`| file(&:name)`). A typed read and a held key are
        // not dereferenced.
        if matches!(
            self.toks.get(self.pos + 1),
            Some(Token::Field | Token::ColonColon | Token::ColonColonColon)
        ) {
            let at = self.pos;
            self.pos += 1;
            // (a leading single colon is read by the function that
            // reads a field of the topic)
            let inner = match self.peek() {
                Some(Token::Field) => self.unary()?,
                _ => self.operand()?,
            };
            let written = crate::syntax::unparse::operand_text(&inner);
            // `round(&::n<int>)`: a trait glued to the read. The read
            // ends at its name here, and the `<` left over met the
            // refusal of a comparison written without its spaces,
            // which sends the reader to a comparison (lang's finding
            // of 2026-12-08). The typed read is the bare projector
            // among the operands, or a value pushed before the call.
            if matches!(self.peek(), Some(Token::Lt { spaced: false, .. })) {
                self.pos = at;
                return Err(QuarbError::parse(format!(
                    "'&{written}<…>': the ampersand dereferences a projection written with \
                     no trait. A typed read stands bare among a call's operands, \
                     'round({written}<int>)', or is pushed before the call, \
                     '| .n({written}<int>)', and read as '$.n'"
                )));
            }
            if !projector_alone(&inner) {
                self.pos = at;
                return Err(QuarbError::parse(format!(
                    "'&{written}': the ampersand dereferences one projection of the thread's \
                     own node, '&::name'"
                )));
            }
            if !self.deref_stands {
                self.pos = at;
                return Err(QuarbError::parse(format!(
                    "'&{written}' is read once for a value's brackets, where an ordinal \
                     stands: 'v[&{written}]', 'v[&{written} + 1]', 'v[..(&{written})]', and \
                     for an operand of a call, 'round(&{written})'. In a \
                     condition of such brackets the projection written bare reads the \
                     thread's node already, 'v[$_ = {written}]'. At a step and after a pipe \
                     the form is not read: push the value first, '| .n({written})', and \
                     write '[$.n]'"
                )));
            }
            return Ok(Operand::Deref(Box::new(inner)));
        }
        // `&$.p` as an operand: the held quarq run on the thread, as
        // a piped body would be (spec: Quarqs)
        if matches!(self.toks.get(self.pos + 1), Some(Token::Dollar)) {
            self.pos += 1;
            let r = self.splice_register()?;
            let command = match self.splice_suffix()? {
                Some(shot) => Command::SpliceAs { reg: r, shot },
                None => Command::Splice(r),
            };
            return Ok(Operand::Piped {
                expr: Box::new(Operand::Seed),
                commands: vec![command],
            });
        }
        let (name, args, bang, quant) = self.invocation()?;
        let Some(def) = self.defs.get(&name).cloned() else {
            return Err(QuarbError::parse(format!("unknown fragment '&{name}'")));
        };
        if quant.is_some() {
            return Err(QuarbError::parse(format!(
                "a quantifier has no place on '&{name}' in operand position; \
                 put the quantified group inside the definition"
            )));
        }
        self.check_bang(&name, &def, bang)?;
        match def.body {
            DefBody::Predicates(preds) => {
                // a short comparison compares the subject of the
                // bracket the condition stands in: a value's bracket
                // has one
                if let Some(why) = &def.short_at_step
                    && !matches!(self.short_side.last(), Some(&(_, true)))
                {
                    return Err(QuarbError::parse(format!("'&{name}': {why}")));
                }
                let map = self.bind(&name, &def.params, args)?;
                let subst = Subst {
                    outer: &map,
                    hole: &map,
                };
                let mut conj: Option<PredExpr> = None;
                for pred in preds {
                    let Predicate::Expr(mut e) = pred else {
                        return Err(QuarbError::parse(format!(
                            "the predicate fragment '&{name}' is an \
                             ordinal predicate; a condition operand \
                             needs an expression"
                        )));
                    };
                    subst_pred_expr(&mut e, &subst);
                    conj = Some(match conj {
                        Some(prev) => PredExpr::And(Box::new(prev), Box::new(e)),
                        None => e,
                    });
                }
                let conj = conj.expect("a predicate body holds at least one predicate");
                Ok(Operand::Group(Box::new(conj)))
            }
            DefBody::Pipeline(_) => Err(QuarbError::parse(format!(
                "'&{name}' is a pipeline fragment; invoke it after a pipe"
            ))),
            DefBody::Query(mut q) => {
                let map = self.bind(&name, &def.params, args)?;
                subst_query(
                    &mut q,
                    &Subst {
                        outer: &map,
                        hole: &map,
                    },
                );
                resolve_range_forms_query(&mut q, &name, &map)?;
                refuse_leftover(&name, leftover_param(&q))?;
                revalidate_records_query(&q)?;
                self.operand_from_query(&name, q)
            }
            DefBody::Macro(_) => {
                let invited = invites_of(self.expander, &args);
                let answers = self.expand_macro_answers(&name, &def, args)?;
                let op = match self.split_answers(&name, answers)? {
                    Split::Forms(forms) => {
                        let mut op = self.graft_operand(&name, forms)?;
                        self.rename_binders(&invited, &mut |f| rename_in_operand(&mut op, f));
                        op
                    }
                    Split::Texts(texts) => {
                        let text = self.join_path_text(&name, texts)?;
                        self.reparse_operand(&name, &text)?
                    }
                };
                self.record_captures(&name, &invited, self.expander.usage_of_operand(&op));
                Ok(op)
            }
        }
    }

    /// A macro's text answer in operand position, reparsed as one
    /// operand under the splice site's scopes.
    fn reparse_operand(&self, name: &str, text: &str) -> Result<Operand> {
        let wrap = |e: QuarbError| {
            QuarbError::expansion(format!("in expansion of '&{name}' ('{text}')")).wrapping(e)
        };
        let tokens = lexer::lex(text).map_err(wrap)?;
        let mut p = self.child(&tokens, self.defs.before(name))?;
        // Predicates reset pattern scope; the predicate
        // scope itself is inherited, so generated text
        // obeys the same restrictions hand-written
        // operands would (`<--` stays refused).
        p.predicate_depth = self.predicate_depth;
        let op = p.cond_expr().map_err(wrap)?;
        if p.pos != tokens.len() {
            return Err(QuarbError::parse(format!(
                "macro '&{name}' expanded to text with trailing \
                 content ('{text}')"
            )));
        }
        Ok(op)
    }

    /// A navigation body as an operand: a relative path — any
    /// anchor, operand paths carry them — with the body's pipeline
    /// (if any) riding as an operand pipe tail under the inline
    /// rules.
    fn operand_from_query(&self, name: &str, q: Query) -> Result<Operand> {
        if !q.correlations.is_empty() {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' carries a correlation; a chain \
                 splices at driver position only"
            )));
        }
        let rel = if q.branches.len() == 1 {
            let b = q.branches.into_iter().next().expect("non-empty");
            Operand::Rel {
                steps: b.steps,
                projection: b.projection,
                anchor: b.anchor,
            }
        } else {
            if q.branches
                .iter()
                .any(|b| b.anchor != Anchor::Current || b.projection.is_some())
            {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' is a projected or anchored union; \
                     in operand position a union body must be plain \
                     navigation from the current node"
                )));
            }
            let alts: Vec<Vec<PathElem>> = q.branches.into_iter().map(|b| b.steps).collect();
            Operand::Rel {
                steps: vec![PathElem::Group(Group {
                    alts,
                    quant: Quant {
                        min: 1,
                        max: Some(1),
                        budget: None,
                        function: None,
                    },
                    more: Vec::new(),
                    predicates: Vec::new(),
                    traits: Vec::new(),
                    reach: Reach::All,
                    selectors: Vec::new(),
                })],
                projection: None,
                anchor: Anchor::Current,
            }
        };
        // A def body parses at predicate depth zero, so re-validate
        // the one contextual restriction a splice could smuggle into
        // a predicate: reverse resolution scans the whole arbor per
        // candidate node.
        if self.predicate_depth > 0
            && let Operand::Rel { steps, .. } = &rel
            && walks_reverse_resolve(steps)
        {
            return Err(QuarbError::parse(format!(
                "fragment '&{name}' walks reverse resolution '<--', \
                 which is not allowed inside a predicate (it would scan \
                 the whole arbor per node); rewrite as a descending path \
                 or an incoming edge '<-'"
            )));
        }
        if q.pipeline.is_empty() {
            return Ok(rel);
        }
        for command in &q.pipeline {
            if matches!(
                command,
                Command::Push(_)
                    | Command::ExprPush { .. }
                    | Command::RecordPush { .. }
                    | Command::FieldsPush
                    | Command::Subcontext { .. }
                    | Command::Attach { .. }
                    | Command::AggPush { .. }
                    | Command::Nav(_)
            ) {
                return Err(QuarbError::parse(format!(
                    "fragment '&{name}' carries a pipeline that pushes or \
                     navigates; an operand pipe transforms a value \
                     (a push goes into a thread's capsa)"
                )));
            }
        }
        Ok(Operand::Piped {
            expr: Box::new(rel),
            commands: q.pipeline,
        })
    }

    /// `base:%(…)`, read at the `%`: the record after the pipe applied
    /// to `base`, `base | %(…)` (the user's ruling of 2026-12-09,
    /// AS204: "ok, (b)"). Its fields stand in head position, a
    /// command at a field's head reading the value: `$.r:%(g =
    /// round(1))` rounds what `.r` holds, where until 0.79 it rounded
    /// 1, the reading of an operand position, and `$.r | %(g =
    /// round(1))` read otherwise from 0.79 without a word.
    ///
    /// As after the pipe (`pipe_item`), a record with a projection
    /// among its items is the projector applied to the value, on a
    /// list of records each item, and any other is the constructor on
    /// the value as a whole: `$_:%(n = count)` on a list counts the
    /// list (it built a record an item). On the topic the constructor
    /// is the headless body, which prints as the record after the
    /// pipe.
    fn record_after(&mut self, base: Operand) -> Result<Operand> {
        if self.projector_items_ahead() {
            let shape = self.project_shape_at(false, true)?;
            return Ok(Operand::Projected {
                base: Box::new(base),
                shape,
            });
        }
        let saved_depth = self.arg_depth;
        self.arg_depth = 0;
        self.pos += 1;
        let call = self.record_args_in(true).and_then(|call| {
            validate_record(&call)?;
            Ok(call)
        });
        self.arg_depth = saved_depth;
        let expr = match base {
            Operand::Topic => Operand::Seed,
            other => other,
        };
        Ok(Operand::Piped {
            expr: Box::new(expr),
            commands: vec![Command::Func(call?)],
        })
    }

    /// The shape after the projection operator's colon: `#(…)` the
    /// table of the named columns (bare projections or `name =
    /// expr`), else a constructor, a parenthesised expression or a
    /// register, read as an operand.
    fn project_shape(&mut self) -> Result<ProjShape> {
        self.project_shape_folding(true)
    }

    /// [`Self::project_shape`], the typed items of the shape folded to
    /// typed projectors or left the typed reads they are written as
    /// (a record glued to a path, which is the record after the
    /// pipe).
    fn project_shape_folding(&mut self, fold: bool) -> Result<ProjShape> {
        self.project_shape_at(fold, false)
    }

    /// [`Self::project_shape_folding`], `head` saying that the shape
    /// stands in head position (a shape glued to a path, which is the
    /// shape after the pipe: see `head_at`).
    fn project_shape_at(&mut self, fold: bool, head: bool) -> Result<ProjShape> {
        let saved_depth = self.arg_depth;
        self.arg_depth = 0;
        let shape = if matches!(self.peek(), Some(Token::Hash))
            && matches!(self.toks.get(self.pos + 1), Some(Token::LParen))
        {
            self.pos += 2;
            self.shape_columns_in(head)
        } else {
            // a typed projector in the shape is the typed value, so
            // the shape applied casts the column it reads (`t:@(:A<int>)`)
            self.in_head(head, Self::unary).and_then(|mut v| {
                if fold {
                    fold_typed(&mut v);
                }
                // the colon projects and takes no suffix: the recalls
                // are the sigil's (spec: Quarqs, the held quarq's
                // recalls)
                if matches!(v, Operand::Recall(_))
                    && matches!(self.peek(), Some(Token::Hash | Token::Bang))
                {
                    return Err(QuarbError::parse(
                        "the colon projects and takes no suffix; the recalls are the sigil's: \
                         v&$.f!, v&$.f!! (or v | &$.f!)",
                    ));
                }
                Ok(ProjShape::Value(Box::new(v)))
            })
        };
        self.arg_depth = saved_depth;
        shape
    }

    /// A negation heading an expression (`| !::ok`, `= !true`): the
    /// condition it opens, with the connectives, the null default
    /// and the conditional that may follow it as after any first
    /// operand. The same tree as the parenthesized `(!::ok)`.
    fn negated_head(&mut self) -> Result<Operand> {
        let first = self.pred_not()?;
        let first = self.pred_and_from(first)?;
        let cond = self.pred_or_from(first)?;
        let cond = self.coalesce_tail(cond)?;
        self.cond_expr_from(cond)
    }

    /// An expression heading a command (`| $_ + 1`, `| :n ?? 0`):
    /// the additive expression with a null-default tail.
    fn expr_head(&mut self) -> Result<Operand> {
        let left = self.additive()?;
        self.expr_head_from(left)
    }

    /// The rest of an expression head after its first operand.
    fn expr_head_from(&mut self, left: Operand) -> Result<Operand> {
        // a comparison, a boolean connective, a null default or a
        // conditional may follow (`| $_ = null`, `| $_ > 3 ? $_ :
        // null`, `| $_ ?? 0`): the full expression. A connective's
        // word stands where its symbol does (`= true .and. false`
        // was "unexpected trailing input": the look-ahead knew the
        // symbols alone; lang's finding of 2026-11-29).
        if self.cmp_ahead()
            || matches!(
                self.peek(),
                Some(
                    Token::Coalesce
                        | Token::AmpAmp
                        | Token::PipePipe
                        | Token::Question { .. }
                        | Token::QuestionEq
                )
            )
            || self.peek_word(AND_WORDS)
            || self.peek_word(OR_WORDS)
        {
            let first = self.pred_primary_from(left)?;
            let first = self.pred_and_from(first)?;
            let cond = self.pred_or_from(first)?;
            let cond = self.coalesce_tail(cond)?;
            return self.cond_expr_from(cond);
        }
        Ok(left)
    }

    /// Whether a comparison operator stands next (without taking it).
    fn cmp_ahead(&mut self) -> bool {
        let save = self.checkpoint();
        let ahead = self.cmp_op().is_some();
        self.rewind(&save);
        ahead
    }

    fn cmp_op(&mut self) -> Option<CmpOp> {
        // after a pipe or an opening parenthesis the operator opens
        // the command (`| > 3`, `map(> 0 ? …)`), after an opening
        // bracket the short comparison (`[> 3]`): nothing stands
        // before it to be spaced from
        let opens = self.pos > 0
            && matches!(
                self.toks.get(self.pos - 1),
                Some(Token::Pipe | Token::LParen | Token::LBracket)
            );
        let op = match self.peek()? {
            Token::Eq => CmpOp::Eq,
            Token::Ne => CmpOp::Ne,
            Token::Lt {
                spaced: true,
                before,
            } if *before || opens => CmpOp::Lt,
            Token::Le => CmpOp::Le,
            Token::Gt {
                spaced: true,
                before,
            } if *before || opens => CmpOp::Gt,
            Token::Ge => CmpOp::Ge,
            Token::MatchEq => CmpOp::Match,
            Token::NotMatchEq => CmpOp::NotMatch,
            Token::Contains => CmpOp::Contains,
            Token::NotContains => CmpOp::NotContains,
            Token::Within => CmpOp::Within,
            Token::Encloses => CmpOp::Encloses,
            Token::NotWithin => CmpOp::NotWithin,
            Token::NotEncloses => CmpOp::NotEncloses,
            Token::Meets => CmpOp::Meets,
            Token::NotMeets => CmpOp::NotMeets,
            Token::NotLt => CmpOp::NotLt,
            Token::NotLe => CmpOp::NotLe,
            Token::NotGt => CmpOp::NotGt,
            Token::NotGe => CmpOp::NotGe,
            // The spelled ordering comparisons — a bare word in
            // operator position, like `and` / `or` / `not`.
            Token::Name {
                text,
                quoted: false,
                ..
            } => cmp_word(text)?,
            _ => return None,
        };
        self.pos += 1;
        Some(op)
    }

    /// A definition's head separator: the colon, spaced or glued
    /// (`def &f: body`, `def &f:body` — a glued colon lexes as the
    /// field colon, which reads the same here).
    fn expect_separator(&mut self, what: &str) -> Result<()> {
        if matches!(self.peek(), Some(Token::Field)) {
            self.pos += 1;
            return Ok(());
        }
        if matches!(self.peek(), Some(Token::Colon { .. })) {
            self.pos += 1;
            return Ok(());
        }
        Err(QuarbError::parse(format!("expected {what}")))
    }

    /// The conditional's `?` or `:` (spec: Lexical Disambiguation):
    /// written with a space on both sides, like every operator of
    /// the value grammar; glued on either side it is refused with
    /// the spaced spelling.
    fn binary_marker(&mut self, c: char) -> Result<()> {
        let spaced = match self.peek() {
            Some(Token::Question { spaced }) if c == '?' => *spaced,
            Some(Token::Colon { spaced }) if c == ':' => *spaced,
            _ => return Err(QuarbError::parse(format!("expected '{c}'"))),
        };
        if !spaced {
            return Err(QuarbError::parse(format!(
                "'{c}' is an operator and takes a space on both sides: write ' {c} '"
            )));
        }
        self.pos += 1;
        Ok(())
    }

    /// The conditional's else colon. A glued `:name` lexes as a
    /// field, `:0` as the colon glued to the literal; both are the
    /// else written without its spaces, and get the pointer.
    fn expect_else(&mut self, what: &str) -> Result<()> {
        match self.peek() {
            Some(Token::Colon { .. }) => self.binary_marker(':'),
            Some(Token::Field) => Err(QuarbError::parse(
                "':' is an operator and takes a space on both sides: write ' : '",
            )),
            _ => Err(QuarbError::parse(format!("expected {what}"))),
        }
    }

    /// Consume a bare word from `words` when an operand follows it
    /// — a name or an opening paren — so that a lone word closing a
    /// trait (`<and>`) stays a trait name.
    fn eat_word_if_followed(&mut self, words: &[&str]) -> bool {
        let followed = matches!(
            self.toks.get(self.pos + 1),
            Some(Token::Name { .. } | Token::LParen | Token::Bang)
        );
        followed && self.eat_word(words)
    }

    /// The tail of a cursor operand after its token: an optional
    /// relative path and projection (`$$__::prop`, `$$_/child::x`),
    /// else the node itself.
    fn cursor_tail(&mut self) -> Result<Box<Operand>> {
        let mut steps = Vec::new();
        while matches!(
            self.peek(),
            Some(Token::Slash | Token::SlashSpace { .. } | Token::SlashSlash)
        ) {
            steps.push(self.path_elem()?);
        }
        let projection = self.projection()?;
        Ok(Box::new(Operand::Rel {
            steps,
            projection,
            anchor: Anchor::Current,
        }))
    }

    /// `$$__` — the invoking position.
    fn invoking_position(&mut self) -> Result<Operand> {
        Ok(Operand::Invoking(self.cursor_tail()?))
    }

    /// `$$_` — the position.
    fn position(&mut self) -> Result<Operand> {
        Ok(Operand::Position(self.cursor_tail()?))
    }

    /// `$$0` — the driver, legal inside a join condition only: the
    /// enclosing correlation is lexically decidable, so the miss is
    /// a parse error rather than a silent null.
    fn driver(&mut self) -> Result<Operand> {
        if self.correlation_depth == 0 {
            if !self.in_def_body {
                return Err(QuarbError::parse(DRIVER_PLACEMENT));
            }
            // Inside a body, outside any join of the body's own:
            // the splice site decides.
            self.body_uses_driver = true;
        }
        Ok(Operand::Driver(self.cursor_tail()?))
    }

    /// Is the next token a bare word from `words`?
    fn peek_word(&self, words: &[&str]) -> bool {
        matches!(self.peek(), Some(Token::Name { text, quoted: false, .. }) if words.contains(&text.as_str()))
    }

    /// Consume the next token if it is a bare word from `words`.
    fn eat_word(&mut self, words: &[&str]) -> bool {
        if let Some(Token::Name {
            text,
            quoted: false,
            ..
        }) = self.peek()
            && words.contains(&text.as_str())
        {
            self.pos += 1;
            return true;
        }
        false
    }

    fn expect(&mut self, tok: Token, what: &str) -> Result<()> {
        if self.peek() == Some(&tok) {
            self.pos += 1;
            Ok(())
        } else if let Some(e) = self.foreign_arithmetic() {
            Err(e)
        } else {
            Err(QuarbError::parse(format!("expected {what}")))
        }
    }

    /// Another language's arithmetic sign standing where nothing
    /// continues: `/` and `//` written for a division, `%` for a
    /// remainder. In Quarb the three are words (`div`, `idiv`,
    /// `mod`); the signs are a path's steps and the record's opener,
    /// so after a value they continue nothing, and the refusal said
    /// "unexpected trailing input at '/'" or "expected ']' to close
    /// a predicate" and named no remedy. `None` at any other token
    /// and at a query's first. A `%` counts only before an operand
    /// that is no parenthesis: `%(` is a record that lost its
    /// separator as likely as a remainder.
    fn foreign_arithmetic(&self) -> Option<QuarbError> {
        if self.pos == 0 {
            return None;
        }
        let message = match self.peek()? {
            // (glued on either side: `6/2`, `6 /2`, `6/ 2`)
            Token::Slash | Token::SlashSpace { before: false } => {
                "'/' divides with a space on both sides, ' / ', or as the word 'div' ('3 / 4', \
                 '3 div 4'; 'idiv' truncates, 'mod' is the remainder); glued, '/' is a path's \
                 child step and follows a node"
            }
            Token::SlashSlash => {
                "'//' is no division: divide and truncate with the word 'idiv' ('7 idiv 2'; \
                 'div' divides, 'mod' is the remainder); '//' is a path's descendant step and \
                 follows a node"
            }
            Token::Percent
                if !matches!(
                    self.toks.get(self.pos + 1),
                    None | Some(
                        Token::LParen
                            | Token::RParen
                            | Token::RBracket
                            | Token::Semi
                            | Token::Comma
                            | Token::Pipe
                    )
                ) =>
            {
                "'%' is no remainder: the remainder is the word 'mod' ('7 mod 2'); '%' opens a \
                 record, '%(a = 1)'"
            }
            _ => return None,
        };
        Some(QuarbError::parse(message))
    }

    /// Try to parse a `<expr>` trait filter at the current position:
    /// a boolean expression over trait names — `||` (OR), `&&`
    /// (AND), tight `!` (NOT), parentheses — normalized to CNF at
    /// parse time, one [`TraitClause`] per conjunct (negated
    /// literals carry a leading `!`; `!*` = traitless). Returns
    /// `None` (without consuming) if what follows is not a
    /// well-formed trait\,---\,e.g. a bare `<name` that is really a
    /// previous-sibling step.
    fn try_trait(&mut self) -> Result<Option<Vec<TraitClause>>> {
        if !matches!(self.peek(), Some(Token::Lt { spaced: false, .. })) {
            return Ok(None);
        }
        let start = self.checkpoint();
        self.pos += 1; // consume '<'
        let Some(expr) = self.trait_or() else {
            self.rewind(&start);
            return Ok(None);
        };
        if !matches!(self.peek(), Some(Token::Gt { .. })) {
            self.rewind(&start);
            return Ok(None);
        }
        self.pos += 1;
        trait_cnf(expr).map(Some)
    }

    // The trait algebra takes the boolean words too (`<admin and
    // not banned>`, and their spellings in the family's languages):
    // a word in operator position is the operator; a lone word is
    // still a trait name.
    fn trait_or(&mut self) -> Option<TExpr> {
        let mut left = self.trait_and()?;
        while matches!(self.peek(), Some(Token::PipePipe)) || self.eat_word_if_followed(OR_WORDS) {
            if matches!(self.peek(), Some(Token::PipePipe)) {
                self.pos += 1;
            }
            let right = self.trait_and()?;
            left = TExpr::Or(Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn trait_and(&mut self) -> Option<TExpr> {
        let mut left = self.trait_not()?;
        while matches!(self.peek(), Some(Token::AmpAmp)) || self.eat_word_if_followed(AND_WORDS) {
            if matches!(self.peek(), Some(Token::AmpAmp)) {
                self.pos += 1;
            }
            let right = self.trait_not()?;
            left = TExpr::And(Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn trait_not(&mut self) -> Option<TExpr> {
        if matches!(self.peek(), Some(Token::Bang)) {
            self.pos += 1;
            return Some(TExpr::Not(Box::new(self.trait_not()?)));
        }
        if self.eat_word_if_followed(NOT_WORDS) {
            return Some(TExpr::Not(Box::new(self.trait_not()?)));
        }
        match self.peek() {
            Some(Token::Name { text, .. }) => {
                let mut name = text.clone();
                self.pos += 1;
                // A namespaced trait — `<tag:pandas>`,
                // `<category:Guides>`: inside the angle brackets no
                // record is in scope, so a glued colon joins the
                // name rather than reading a field. The segment
                // wildcards ride the same glue: `:*` lexes as a
                // glued colon and the name `*`, `:.` as the
                // node read `.` — here both are one more
                // segment (`<tag:*>`, `<tag:.>`, `<a:.:b>`).
                loop {
                    match (self.peek(), self.toks.get(self.pos + 1)) {
                        (
                            Some(Token::Field | Token::Colon { spaced: false }),
                            Some(Token::Name { text, .. }),
                        ) => {
                            let text = text.clone();
                            self.pos += 2;
                            name.push(':');
                            name.push_str(&text);
                        }
                        (Some(Token::Capsa(c)), _) if c == "." => {
                            self.pos += 1;
                            name.push_str(":.");
                        }
                        _ => break,
                    }
                }
                Some(TExpr::Has(name))
            }
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.trait_or()?;
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return None;
                }
                self.pos += 1;
                Some(inner)
            }
            _ => None,
        }
    }

    fn axis(&mut self) -> Result<Axis> {
        // a `[` that follows the reach selector of a group: the token
        // before the selector closes a quantifier or the parentheses
        let filter_after_mark = self.pos >= 2
            && matches!(
                self.toks.get(self.pos - 1),
                Some(Token::Question { .. } | Token::Bang)
            )
            && matches!(
                self.toks.get(self.pos - 2),
                Some(
                    Token::Quant { .. }
                        | Token::Budget { .. }
                        | Token::RParen
                        | Token::Name { glued: true, .. }
                )
            );
        // the selector written, for the refusal's pointer
        let distal = filter_after_mark && matches!(self.toks.get(self.pos - 1), Some(Token::Bang));
        // (a name right after the root's anchor: for the pointer)
        let after_root = matches!(
            self.pos.checked_sub(1).and_then(|at| self.toks.get(at)),
            Some(Token::Caret)
        );
        // (read before the token is taken: the refusal of a bare
        // name words itself by it)
        let in_def_body = self.in_def_body;
        let axis = match self.bump() {
            // `^\` — the metadata step, where a path begins
            Some(Token::RootOut) => Axis::Metadata,
            Some(Token::Slash) => Axis::Child,
            // `/books / 1`, `/ books`: where a glued slash is a step,
            // the slash before white space is refused (ruling AS174,
            // 2026-12-08: "a path's slash before white space refused
            // naming the glued form"); it divides after a value
            Some(Token::SlashSpace { .. }) => {
                return Err(QuarbError::parse(
                    "'/' before a space is no step: the child step is glued to its name, \
                     '/name' ('/*' for any); between spaces '/' divides a value",
                ));
            }
            Some(Token::SlashSlash) => Axis::Descendant(self.reach()),
            Some(Token::Backslash) => Axis::Parent,
            Some(Token::BackslashBackslash) => Axis::Ancestor(self.reach()),
            Some(Token::Gt { spaced: false, .. }) | Some(Token::NextSibling) => Axis::NextSibling,
            Some(Token::Lt { spaced: false, .. }) | Some(Token::PrevSibling) => Axis::PrevSibling,
            Some(t @ (Token::Gt { spaced: true, .. } | Token::Lt { spaced: true, .. })) => {
                let c = if matches!(t, Token::Gt { .. }) {
                    '>'
                } else {
                    '<'
                };
                return Err(QuarbError::parse(format!(
                    "'{c}' followed by a space is the comparison; the sibling step \
                     is glued to its name: '{c}name' ('{c}*' for any)"
                )));
            }
            Some(Token::FollowingSiblings(selector)) => {
                Axis::FollowingSiblings(reach_of(*selector))
            }
            Some(Token::PrecedingSiblings(selector)) => {
                Axis::PrecedingSiblings(reach_of(*selector))
            }
            Some(Token::ArrowOut) => Axis::OutLink,
            Some(Token::ArrowIn { .. }) => Axis::InLink,
            Some(Token::DashDash) => Axis::BothLink,
            Some(Token::Tilde) => Axis::Any,
            Some(Token::TildeTilde) => Axis::AnyDeep(self.reach()),
            // `^name`: the root, and a name with no step between.
            // A backslash is what a host language's string eats
            // (`"^\name"` hands over `^name`), so the pointer names
            // it (the user's ruling of 2026-11-27).
            Some(Token::Name { text, .. }) if after_root => {
                return Err(QuarbError::parse(format!(
                    "'^' is the root, and '{text}' follows it with no step between: \
                     '^/{text}' is its child, '^\\{text}' its metadata (in a \
                     string of a host language the backslash is written twice, \
                     \"^\\\\{text}\")"
                )));
            }
            // (in a definition's body the expression head is no
            // advice to give: behind '=' the body is read from the
            // root wherever it is invoked)
            Some(Token::Name { text, .. }) if in_def_body => {
                return Err(QuarbError::parse(format!(
                    "expected a navigation operator before '{text}' (a path starts with '/')"
                )));
            }
            Some(Token::Name { text, .. }) => {
                return Err(QuarbError::parse(format!(
                    "expected a navigation operator before '{text}' \
                     (queries are root-anchored; start with '/', or open \
                     with an expression head: '= expr')"
                )));
            }
            // `:name` spaced after a step: a core field glues to it.
            Some(Token::Field) => {
                let name = match self.peek() {
                    Some(Token::Name { text, .. }) => text.clone(),
                    _ => "name".to_string(),
                };
                return Err(QuarbError::parse(format!(
                    "':{name}' stands apart from its step: a core field glues to it \
                     ('/x:{name}'; ':fields' lists them), a property is '::{name}'"
                )));
            }
            // `(…)+?[P]`: a filter after the reach selector of a group
            // (the token before the `?` or `!` closes its quantifier
            // or its parentheses)
            // (The pointer keeps the selector written: it named
            // `?` and the nearest match after a `!` too.)
            Some(Token::LBracket) if filter_after_mark => {
                let (selector, which) = match distal {
                    true => ('!', "farthest"),
                    false => ('?', "nearest"),
                };
                return Err(QuarbError::parse(format!(
                    "a group's predicates stand between its quantifier and its reach selector, \
                     and '[' follows the selector: write '(…)+[P]{selector}', the {which} \
                     match that satisfies P"
                )));
            }
            _ => {
                return Err(QuarbError::parse(
                    "expected a navigation operator ('/', '//', '\\', …)",
                ));
            }
        };
        Ok(axis)
    }

    /// Consume an optional `?` (proximal) or `!` (distal) suffix.
    fn reach(&mut self) -> Reach {
        match self.peek() {
            Some(Token::Question { .. }) => {
                self.pos += 1;
                Reach::Proximal
            }
            Some(Token::Bang) => {
                self.pos += 1;
                Reach::Distal
            }
            _ => Reach::All,
        }
    }

    /// The matcher after an axis. The parent and ancestor axes take
    /// no name: the parent is one node and the ancestors are all of
    /// them, so a bare `\` / `\\` (or `\\?` / `\\!`) implies the
    /// wildcard — the one exception to "a step names or patterns".
    /// A name after them is still the check it always was (`\x`).
    fn matcher_after(&mut self, axis: &Axis) -> Result<Matcher> {
        if matches!(axis, Axis::Parent | Axis::Ancestor(_))
            && (!matches!(
                self.peek(),
                Some(Token::Name { .. } | Token::Regex(_) | Token::Lt { .. })
            ) || self.peek_word(OR_WORDS))
        {
            return Ok(Matcher::Any);
        }
        self.matcher()
    }

    fn matcher(&mut self) -> Result<Matcher> {
        let in_pattern = self.pattern_depth > 0;
        // `/<block>` is sugar for `/*<block>`: a trait block directly
        // after an axis matches any node, the traits filtering it.
        // Leave the `<` for finish_step's trait parser to consume.
        if matches!(self.peek(), Some(Token::Lt { .. })) {
            return Ok(Matcher::Any);
        }
        // (whether a slash stands before the name's place: what a
        // path that ends in one, `split(/b/)`, is refused by)
        let after_slash = self.pos > 0
            && matches!(
                self.toks.get(self.pos - 1),
                Some(Token::Slash | Token::SlashSpace { .. })
            );
        match self.bump() {
            Some(Token::Name { text, quoted, .. }) => {
                // Inside a path pattern, a bare `.` is the dot
                // wildcard (any step name); quote it for the literal.
                if !*quoted && text == "." && in_pattern {
                    return Ok(Matcher::Dot);
                }
                // Outside a group a lone dot named a node called "."
                // and matched nothing, silently; refused with the
                // three readings it could have meant (ruling
                // 2026-11-08).
                if !*quoted && text == "." {
                    return Err(QuarbError::parse(
                        "'.' alone names no node here: any name is '*' ('/employees/*'), the \
                         pattern's dot stands inside a group ('(/.)*'), and a node called \".\" \
                         is the quoted name ('/\".\"')",
                    ));
                }
                // A lone `+` or `-` named a node so called and
                // matched nothing, in silence: `/books/+` is "one or
                // more steps" to a reader of regular expressions and
                // answered no node, exit 0 (the user's ruling of
                // 2026-11-28, relayed by lang: "agreed"). Glued to a
                // name either is part of it, as before (`/a-b`,
                // `/c++`).
                if !*quoted && text == "+" {
                    return Err(QuarbError::parse(
                        "'+' alone names no node here: one or more steps is the quantifier \
                         after a group ('(/*)+'), and a node called \"+\" is the quoted name \
                         ('/\"+\"')",
                    ));
                }
                if !*quoted && text == "-" {
                    return Err(QuarbError::parse(
                        "'-' alone names no node here: a node called \"-\" is the quoted \
                         name ('/\"-\"'), and a quantifier stands after a group ('(/*)+', \
                         '(/*){2;}')",
                    ));
                }
                matcher_for(text, *quoted)
            }
            // `/${…}` — a name expansion: the value spelled as the
            // step's name (design paper: the quasiquote)
            Some(Token::Expansion(text)) => {
                let text = text.clone();
                Ok(Matcher::Name(self.name_hole(&text)?))
            }
            // `/"${.k}"` — a step named by an interpolated text (spec:
            // Escaping, "double quotes are interpolated"; the user's
            // ruling of 2026-11-29, relayed by lang: "agreed, steps
            // as well", and of its first cut "If there is a quick
            // fix ... let's make it work even if it doesn't cover
            // all cases for now"). It is read as any node on the
            // axis whose name is that text, `/*[:name = "${.k}"]`:
            // nothing new walks, the text is read for each thread
            // from its regulae, and the step is no name the planner
            // could look up or push. (It was a parse error.)
            Some(Token::Interp(parts)) => {
                let parts = parts.clone();
                let segs = self.interp_segments(parts)?;
                match segs.as_slice() {
                    // (every `$word` of it was a word of another
                    // scope: the quoted name it was written as)
                    [] => matcher_for("", true),
                    [InterpSeg::Text(t)] => matcher_for(t, true),
                    _ => {
                        self.computed_step_name = Some(Operand::Interp(segs));
                        Ok(Matcher::Any)
                    }
                }
            }
            Some(Token::Regex(pat)) => Regex::new(pat)
                .map(Matcher::Regex)
                .map_err(|e| QuarbError::parse(format!("bad regex '(/{pat}/)': {e}"))),
            // a bare `/` before a pipe or at the end: the root alone
            // is the anchor `^` (`^ | …` is what `= …` sugars)
            Some(Token::Pipe) | None => Err(QuarbError::parse(
                "a navigation operator must be followed by a name; the root alone is the \
                 anchor '^' ('^ | …')",
            )),
            // `split(/b/)`: a slash before the end of an operand. A
            // path does not end in one, and the pattern that was
            // meant has parentheses of its own (lang's wording of
            // 2026-12-09; no command is named, AS228 being open).
            Some(Token::RParen | Token::Semi | Token::Comma) if after_slash => {
                Err(QuarbError::parse(
                    "a path does not end in a slash, and a regular expression is written with \
                     its own parentheses, '(/b/)', where a pattern is taken",
                ))
            }
            _ => Err(QuarbError::parse(
                "a navigation operator must be followed by a name",
            )),
        }
    }
}

/// A token that opens a range (`1..5`, `1..`, `0..8..2`, `1..5..`):
/// its first bound, and the parts after it (an empty part stands for
/// a parenthesized expression that follows the token).
fn range_head(text: &str) -> Option<(i64, Vec<String>)> {
    let (first, rest) = text.split_once("..")?;
    let from: i64 = first.parse().ok()?;
    let parts: Vec<String> = rest.split("..").map(str::to_string).collect();
    if parts.len() > 2
        || parts
            .iter()
            .any(|p| !p.is_empty() && p.parse::<i64>().is_err())
    {
        return None;
    }
    Some((from, parts))
}

/// The arithmetic operator a bare word spells, for the operator in
/// after a pipe.
fn arith_word(text: &str) -> Option<ArithOp> {
    ArithOp::from_symbol(text)
}

/// The marks a name algebra's designators carry through the CNF
/// normalizer, whose literals are strings: a regex designator's
/// body, and a quoted name (taken literally, never as a glob).
/// Neither character occurs in a designator.
const REGEX_MARK: char = '\u{1}';
const QUOTED_MARK: char = '\u{2}';

/// A trait boolean expression, as parsed; normalized to CNF
/// before it leaves the parser.
enum TExpr {
    Has(String),
    Not(Box<TExpr>),
    And(Box<TExpr>, Box<TExpr>),
    Or(Box<TExpr>, Box<TExpr>),
}

/// The clause count past which CNF conversion refuses: distributing
/// OR over AND is exponential, so an adversarial trait filter of a
/// few dozen OR'd conjunct pairs would otherwise hang the parse.
/// Real filters produce a handful of clauses.
const MAX_TRAIT_CLAUSES: usize = 512;

/// Normalize a trait expression to CNF: one clause per conjunct,
/// each a disjunction of literals (`name` / `!name`). This is what
/// lets the full algebra ride the executor's existing
/// AND-of-OR-clauses shape unchanged.
fn trait_cnf(e: TExpr) -> Result<Vec<TraitClause>> {
    // Negation-normal form first (De Morgan, double-negation).
    fn nnf(e: TExpr, neg: bool) -> TExpr {
        match e {
            TExpr::Not(inner) => nnf(*inner, !neg),
            TExpr::And(a, b) => {
                let (a, b) = (Box::new(nnf(*a, neg)), Box::new(nnf(*b, neg)));
                if neg {
                    TExpr::Or(a, b)
                } else {
                    TExpr::And(a, b)
                }
            }
            TExpr::Or(a, b) => {
                let (a, b) = (Box::new(nnf(*a, neg)), Box::new(nnf(*b, neg)));
                if neg {
                    TExpr::And(a, b)
                } else {
                    TExpr::Or(a, b)
                }
            }
            TExpr::Has(n) => {
                if neg {
                    TExpr::Has(format!("!{n}"))
                } else {
                    TExpr::Has(n)
                }
            }
        }
    }
    // Then distribute OR over AND, refusing past the clause budget.
    fn clauses(e: TExpr) -> Result<Vec<Vec<String>>> {
        let out = match e {
            TExpr::Has(n) => vec![vec![n]],
            TExpr::And(a, b) => {
                let mut out = clauses(*a)?;
                out.extend(clauses(*b)?);
                out
            }
            TExpr::Or(a, b) => {
                let (ca, cb) = (clauses(*a)?, clauses(*b)?);
                let mut out = Vec::with_capacity(ca.len().saturating_mul(cb.len()));
                for x in &ca {
                    for y in &cb {
                        let mut alt = x.clone();
                        alt.extend(y.iter().cloned());
                        out.push(alt);
                    }
                }
                out
            }
            TExpr::Not(_) => unreachable!("nnf removed compound negation"),
        };
        if out.len() > MAX_TRAIT_CLAUSES {
            return Err(QuarbError::parse(format!(
                "trait filter too complex: its normal form exceeds \
                 {MAX_TRAIT_CLAUSES} clauses"
            )));
        }
        Ok(out)
    }
    Ok(clauses(nnf(e, false))?
        .into_iter()
        .map(|alts| TraitClause { alts })
        .collect())
}

/// A range of ordinals written as one word in brackets: `2..4`,
/// `..3`, `2..`, `5..1..-2`, a bound a whole float too (`1..3.0`,
/// ruling 2026-11-24: "a whole float end counts as its integer; an
/// end with a fraction is refused"). `Ok(None)` for a word that is
/// no range of numbers; a parse error for a range of numbers that is
/// no range of ordinals: a bound with a fraction, a stride of zero,
/// a stride beside a bound left open.
fn written_range(text: &str) -> Result<Option<(Option<i64>, Option<i64>, Option<i64>)>> {
    if !text.contains("..") {
        return Ok(None);
    }
    let parts: Vec<&str> = text.split("..").collect();
    if !(2..=3).contains(&parts.len()) {
        return Ok(None);
    }
    let mut ends: Vec<Option<i64>> = Vec::with_capacity(3);
    for p in &parts {
        if p.is_empty() {
            ends.push(None);
        } else if let Ok(n) = p.parse::<i64>() {
            ends.push(Some(n));
        } else if p.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
            && let Ok(f) = p.parse::<f64>()
        {
            if !(f.is_finite() && f.fract() == 0.0) {
                return Err(QuarbError::parse(format!(
                    "'{text}': a range's bound is a whole number, and {p} is not"
                )));
            }
            ends.push(Some(f as i64));
        } else {
            return Ok(None);
        }
    }
    match ends.as_slice() {
        [a, b] => Ok(Some((*a, *b, None))),
        [_, _, Some(0)] => Err(QuarbError::parse(format!(
            "'{text}': a range's stride is not zero"
        ))),
        [Some(a), Some(b), Some(s)] => Ok(Some((Some(*a), Some(*b), Some(*s)))),
        _ => Err(QuarbError::parse(format!(
            "'{text}': a stride stands after two bounds, '1..9..2'"
        ))),
    }
}

/// The refusal of a range in brackets one of whose bounds is read on
/// each candidate: a node, the topic, or the brackets' own ordinal,
/// `own`, the word named where it is the one (`$ord` at a step and
/// under the map pipe, `$THREAD` after a pipe at the top of
/// the query, `$thread` after one inside parentheses). A range is
/// read once, before the candidates (it was taken for a value and
/// judged by its truth, a list that is never empty, so the brackets
/// kept everything).
pub(crate) fn range_reads_a_candidate(range: &Operand, own: Option<&str>) -> QuarbError {
    let written = crate::syntax::unparse::operand_text(range);
    QuarbError::parse(match own {
        Some(word) => format!(
            "'[{written}]': a range in brackets is read once, before its candidates, and \
             '{word}' is these brackets' own ordinal, one for each candidate. A bound is a \
             number, a regula or an ordinal of what stands around the brackets; a test on each \
             candidate compares the ordinal: '[{word} >= 2]'"
        ),
        None => format!(
            "'[{written}]': a range in brackets is read once, before its candidates: a bound \
             is a number, a regula or an ordinal of what stands around the brackets, never a \
             read of a node or the topic. Push what the bound reads first ('.n(::n)', then \
             '[1..($.n)]'), or test each candidate by its ordinal ('[$ord <= ::n]')"
        ),
    })
}

/// Whether a bare word is a range of integers as an operand reads
/// one: `1..5`, `0..8..2`, and `1..` before a parenthesized bound.
fn range_word(text: &str) -> bool {
    let mut parts = text.split("..");
    let whole = |p: &str| p.parse::<i64>().is_ok();
    let Some(first) = parts.next() else {
        return false;
    };
    let rest: Vec<&str> = parts.collect();
    whole(first) && (1..=2).contains(&rest.len()) && rest.iter().all(|p| p.is_empty() || whole(p))
}

/// The refusal of a word that names no command: it says so, and
/// names the nearest commands where there are any. (It read "not
/// yet supported: pipeline command 'prod'", the words of a feature
/// on its way, and named nothing: `product` was there.)
fn no_such_command(name: &str, agg_only: bool) -> QuarbError {
    QuarbError::parse(no_such_command_text(name, agg_only))
}

/// The words of [`no_such_command`] for a name that is no command of
/// either pipe, `None` for one that is: what the command constructor
/// refuses a built name with (`syntax:cmd("nosuchcommand")`).
pub(crate) fn names_no_command(name: &str) -> Option<String> {
    (crate::syntax::registry::split_env(name).is_none()
        && crate::syntax::registry::spec(name).is_none())
    .then(|| no_such_command_text(name, false))
}

fn no_such_command_text(name: &str, agg_only: bool) -> String {
    let near = crate::syntax::registry::nearest(name, agg_only);
    if near.is_empty() {
        // the manual's door as the host has it (`qua man` at the
        // shell, `man` in a session): the hint was a literal `man`
        // in every host
        format!(
            "'{name}' is not a command ('{}' lists the commands)",
            crate::diagnostic::manual_door()
        )
    } else {
        format!(
            "'{name}' is not a command; the nearest: {}",
            near.join(", ")
        )
    }
}

/// The refusal of `@| shift`, with the push that reads the same
/// neighbour and the command that stays.
const SHIFT_RETIRED: &str = "'@| shift' is retired: the windowed push with a single offset \
     reads a thread's neighbour, '| .name@[-1]($_)' for the thread before, and files its \
     topic under the name on each thread, null at the edge; by a key, '| .k(key) | \
     .name@{.k}[-1]($_)'. A list is shifted by '| shift(n)'";

/// An `@|` command: the name must be an aggregate (any family), and
/// its arguments pass the registry's check.
fn agg_command(mut call: FnCall) -> Result<Command> {
    // An environment command runs once over the context after `@|`.
    if crate::syntax::registry::split_env(&call.name).is_some() {
        return Ok(Command::Agg(call));
    }
    // `@| shift` is retired at 0.76 (the user's rulings of 2026-11-25,
    // the windowed push replaces it, and of 2026-12-01: "`| shift(n)`
    // on a value stays, and `@| shift` leaves in 0.76 as planned"). It
    // answered through 0.75 with a warning that said so.
    if call.name == "shift" {
        return Err(QuarbError::parse(SHIFT_RETIRED));
    }
    cast_integers(&mut call);
    if let Some(why) = fraction_refusal(&call) {
        return Err(QuarbError::parse(why));
    }
    let Some(spec) = crate::syntax::registry::spec(&call.name).filter(|s| s.agg.is_some()) else {
        // A command of one value after `@|`: it exists, and the
        // refusal says where it is written, as a command of the
        // whole context says after `|`.
        if crate::syntax::registry::known_scalar(&call.name) {
            return Err(QuarbError::parse(format!(
                "'{0}' takes one value at a time: write '| {0}'",
                call.name
            )));
        }
        return Err(no_such_command(&call.name, true));
    };
    if spec.agg == Some(crate::syntax::registry::Agg::Reducing)
        && let Some(why) = by_after_the_aggregation_pipe(&call)
    {
        return Err(QuarbError::parse(why));
    }
    of_by_the_count(&mut call);
    check_operand_bound(&call, false, true)?;
    // The shape checks see the operands; `--of=expr` is read apart.
    let shaped = if crate::syntax::registry::takes_of(&call.name) {
        call.without_of()
    } else {
        call.clone()
    };
    match spec.check {
        crate::syntax::registry::Check::Command => validate_window_shift(&shaped)?,
        crate::syntax::registry::Check::Keyed => validate_keyed(&shaped)?,
        _ => {}
    }
    Ok(Command::Agg(call))
}

/// A reducer's grouping option after the aggregation pipe (ruling
/// 2026-11-12): `--by` groups a table's rows, the reduction over a
/// table that the plain pipe runs; after `@|` the reduction runs over
/// the threads, and those the fold groups. Nothing read the option
/// there: `@| count(--by=::author)` counted the threads, `@| # @|
/// count(--by=:author)` answered 1. The refusal names both spellings,
/// with the key where the option names one column or property.
fn by_after_the_aggregation_pipe(call: &FnCall) -> Option<String> {
    let is_by = |a: &Arg| matches!(a, Arg::Opt { name, .. } if name == "--by" || name == "-b");
    let by: Vec<&Arg> = call.args.iter().filter(|a| is_by(a)).collect();
    if by.is_empty() {
        return None;
    }
    // the reduction as the fold takes it: the call without the option
    let mut alone = call.clone();
    alone.args.retain(|a| !is_by(a));
    let rest = if alone.args.is_empty() { "" } else { "… " };
    let alone = crate::syntax::unparse::fn_call_text(&alone);
    let named = match by.as_slice() {
        [Arg::Opt { value: Some(v), .. }] => match v {
            Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
                Some(name.clone())
            }
            Operand::Rel {
                steps,
                projection: Some(Projection::Property(Some(name))),
                anchor: Anchor::Current,
            } if steps.is_empty() => Some(name.clone()),
            _ => None,
        }
        .filter(|n| {
            n.chars().next().is_some_and(char::is_alphabetic)
                && n.chars().all(|c| c.is_alphanumeric() || c == '_')
        })
        .map(|n| (n, crate::syntax::unparse::operand_text(v))),
        _ => None,
    };
    let name = &call.name;
    let (column, push, selector) = match &named {
        Some((k, written)) => (format!(":{k}"), format!(".{k}({written})"), format!(".{k}")),
        None => (":col".to_string(), ".k(KEY)".to_string(), ".k".to_string()),
    };
    // a property is pushed by the selector itself (the property push
    // in a selector, ruling 2026-11-26): the short form is the one
    // the pages teach
    let fold = match &named {
        Some((k, written)) if *written == format!("::{k}") => {
            format!("@|{{.::{k}}} {alone}")
        }
        _ => format!("| {push} @|{{{selector}}} {alone}"),
    };
    Some(format!(
        "--by groups a table's rows, and after '@|' the reduction runs over the threads: write \
         '| {name}({rest}--by={column})' on the table, or group the threads with the fold, \
         '{fold}'"
    ))
}

/// A `|` command: a scalar, or an aggregate that also works per thread
/// — a reducing one on a list topic (`| :rows | mean`). A
/// whole-context command (`shift`, `zscore`) never takes the plain
/// pipe. The arguments pass the registry's check.
/// The refusal of a unit operand nobody knows, in the command's
/// words: `convert(KB): no unit 'KB' (kB is 1000 B, KiB is 1024 B)`.
fn unit_operand_refusal(command: &str, operand: &str, names: &[String]) -> Option<String> {
    crate::value::quantity::unit_operand_refusal(operand, names).map(|why| {
        // the unit trait names itself whole (`<_KB>`), a command its
        // operand
        if command.starts_with('<') {
            format!("'{command}': {why}")
        } else {
            format!("{command}({operand}): {why}")
        }
    })
}

/// A typed operand right of `=`: the unit trait stands as a value
/// (ruling 2026-11-08) and becomes the reading under its unit, the
/// key undeclared, and the offset trait likewise (ruling 2026-11-10),
/// the reading at its offset; a type is the read under the type
/// (ruling 2026-11-29: "A type stands on a read in the same way"),
/// the value cast and the key undeclared, where it was refused. A
/// star or a level declares a column and is refused there still,
/// with the pointer at the declared key.
/// Whether an item is `:*`, the rest of a projector's columns or
/// fields.
fn is_rest_item(o: &Operand) -> bool {
    matches!(o, Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) && name == "*")
}

fn value_in_unit(key: &str, arg: Arg) -> Result<Arg> {
    match arg {
        Arg::Expr(Operand::Typed { inner, typing }) => match typing.unit() {
            Some(u) => Ok(Arg::Expr(Operand::InUnit {
                inner,
                unit: u.to_string(),
            })),
            None if let Some(minutes) = typing.declared().and_then(|t| t.offset()) => {
                Ok(Arg::Expr(Operand::InOffset { inner, minutes }))
            }
            None if let Some(ty) = typing.declared() => Ok(Arg::Expr(Operand::InType {
                inner,
                ty,
                site: None,
            })),
            None => Err(typed_value_refusal(key, &inner, typing.clone())),
        },
        other => Ok(other),
    }
}

/// A projection spelling a unit trait glues to (ruling 2026-11-08):
/// `::x`, `:x`, `$.x`, `$-::x`, `$total`, `$_:x`, `REF::x` — a value
/// read off a node, an edge, a walk, a record or a register; never a literal
/// or a parenthesized expression, whose road is `| convert(h)`.
fn is_projection_spelling(o: &Operand) -> bool {
    matches!(
        o,
        Operand::Rel {
            projection: Some(_),
            ..
        } | Operand::Field { .. }
            | Operand::Through { .. }
            | Operand::Recall(_)
            | Operand::Edge {
                projection: Some(_)
            }
            | Operand::WalkFact { .. }
            | Operand::PeerReg { .. }
            | Operand::ValueMeta { .. }
            | Operand::Projected { .. }
    ) || slot_read(o)
}

/// The trait read glued to a path's projection, as `value_reads`
/// hands it over: a unit, an offset or a type on the topic.
fn trait_read(first: Option<&Command>) -> Option<&Operand> {
    match first {
        Some(Command::Expr(
            read @ (Operand::InType { inner, .. }
            | Operand::InUnit { inner, .. }
            | Operand::InOffset { inner, .. }),
        )) if matches!(**inner, Operand::Topic) => Some(read),
        _ => None,
    }
}

/// That read as the read of the projection itself over the pipe:
/// `::age<int>` from the thread's node, what `| ::age<int>` parses
/// to.
fn piped_trait_read(read: &Operand, projection: Option<Projection>) -> Option<Operand> {
    let typing = match read {
        Operand::InType { ty, .. } => crate::Typing::Declared(ty.clone()),
        Operand::InUnit { unit, .. } => {
            crate::Typing::Declared(ColumnType::Unit(unit.as_str().into()))
        }
        Operand::InOffset { minutes, .. } => crate::Typing::Declared(ColumnType::Offset(*minutes)),
        _ => return None,
    };
    Some(Operand::Typed {
        inner: Box::new(Operand::Rel {
            steps: Vec::new(),
            projection: Some(projection?),
            anchor: Anchor::Current,
        }),
        typing,
    })
}

/// The type glued to a projection in a union's branch is told of
/// under the projection it was written on, `::age<int>`: the read is
/// held as one of the topic, whose own text is `$_<int>`.
fn site_of_trait_read(reads: &mut [Command], projection: Option<&Projection>) {
    if let (Some(Command::Expr(Operand::InType { inner, ty, site })), Some(p)) =
        (reads.first_mut(), projection)
        && matches!(**inner, Operand::Topic)
    {
        *site = Some(format!(
            "{}<{}>",
            crate::syntax::unparse::projection(p),
            ty.trait_word()
        ));
    }
}

/// A projector alone: one read of the thread's own node with
/// nothing combined. `::name`, `:name`, `:::name` and `::`; the
/// same under a type, a unit or an offset, `::n<int>`; a key held
/// after two or three colons, `::("k")`, `::$.k`; and any of them
/// with a chain of its own value's fields and brackets, `::a:b`,
/// `::tags[1]`. A structure, a path that walks, the topic, a
/// regula, an expression and a literal are none.
///
/// It is what the ampersand dereferences (`&::name`), and what a
/// call after a pipe will read its input through from 0.79 (the
/// user's ruling of 2026-12-08, AS171 (C); the list is lang's
/// AS182, which he discusses with lang: the node's regula `:.name`
/// is left out here).
fn projector_alone(o: &Operand) -> bool {
    match o {
        Operand::Rel {
            steps,
            projection: Some(_),
            anchor: Anchor::Current,
        } => steps.is_empty(),
        Operand::InType { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. }
        | Operand::Typed { inner, .. } => projector_alone(inner),
        Operand::Projected {
            base,
            shape: ProjShape::Key { .. },
        } => matches!(
            &**base,
            Operand::Rel {
                steps,
                projection: None,
                anchor: Anchor::Current,
            } if steps.is_empty()
        ),
        // `:name` written bare, the single colon, which follows the
        // topic (`$_:name` writes the topic out and is a field read)
        Operand::Field {
            base, bare: true, ..
        } if matches!(**base, Operand::Topic) => true,
        Operand::Field { base, .. } | Operand::Index { base, .. } => projector_alone(base),
        _ => false,
    }
}

/// The command a projector glued to a path is after the pipe (the
/// user's ruling of 2026-12-08, AS177). A structured shape, a
/// computed core key and a held list of keys are the projector on
/// the topic, the tree `| %(:a; :b)` and `| #(:a; :b)` parse to
/// (ruling 2026-11-01): on a thread that stands at a node and holds
/// no value the node is read. A key held after two or three colons
/// is read on the node the thread stands on, the tree `| ::("k")`
/// parses to: its own text has no topic before the colons.
fn glued_projector(shape: ProjShape) -> Operand {
    let base = match shape {
        ProjShape::Key { .. } => Operand::Rel {
            steps: Vec::new(),
            projection: None,
            anchor: Anchor::Current,
        },
        _ => Operand::Topic,
    };
    Operand::Projected {
        base: Box::new(base),
        shape,
    }
}

/// A projection read off the node a slot holds, `$$0::span`,
/// `$$.A::span`: data read where it is, as `$-::duration` is read
/// off the edge (spec: "Where data is read, glued to a projection or
/// a field"). The trait on it was refused as on a held value.
fn slot_read(o: &Operand) -> bool {
    match o {
        Operand::Ctx {
            projection: Some(_),
            ..
        } => true,
        // (the cursors hold their tail as a path from the node)
        Operand::Invoking(inner) | Operand::Position(inner) | Operand::Driver(inner) => {
            matches!(
                **inner,
                Operand::Rel {
                    projection: Some(_),
                    ..
                }
            ) || slot_read(inner)
        }
        _ => false,
    }
}

/// The adjacency rule (spec: Pipelines, "Stdin"): a built-in after
/// a pipe reads its input from the pipe and never names it, so a
/// surplus operand is refused with the synopsis — and when the
/// surplus is `$_`, the pointer says where the input comes from.
/// (After a plain pipe a call exactly one operand over is the nested
/// form before it comes here: the count rule, [`one_over`].)
/// Inside an expression the first operand is the input, and the
/// rest is held to the same bound. Environment callees (`py:`,
/// `sh:`) keep the `$_` input-slot placement, and a library's own
/// gate counts its operands.
fn check_operand_bound(call: &FnCall, nested: bool, agg: bool) -> Result<()> {
    if !call.name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Ok(());
    }
    let Some(max) = crate::syntax::man::operand_bound(&call.name) else {
        return Ok(());
    };
    // The retired positional word `sample` points at its switch
    // before any count is held against it (draft 164).
    if sample_word(call) {
        return Err(QuarbError::parse(format!(
            "'sample' is an option: write {0}(--sample)",
            call.name
        )));
    }
    // A reducing aggregate reads the field to reduce through its
    // `--of=expr` option (draft 164: `@| group(::k) | sum(--of=:n)`);
    // a key written as an operand is a surplus operand, refused with
    // the synopsis, and `$_` among them is the input misplaced.
    let spec = crate::syntax::registry::spec(&call.name);
    let reducing =
        spec.is_some_and(|s| matches!(s.agg, Some(crate::syntax::registry::Agg::Reducing)));
    // A keyed aggregate (`sort_by`, `top`, `unique_by`)
    // takes `$_` as a key — the topic itself — never as the input
    // placed: a surplus there is a count, not a misplaced input.
    let keyed_agg =
        spec.is_some_and(|s| matches!(s.agg, Some(crate::syntax::registry::Agg::Keyed)));
    let places_input = !keyed_agg
        && call
            .args
            .iter()
            .any(|a| matches!(a, Arg::Expr(Operand::Topic)));
    let is_operand = |a: &Arg| !matches!(a, Arg::Opt { .. } | Arg::Named { .. });
    let written = call.args.iter().filter(|a| is_operand(a)).count();
    if written <= max && !(reducing && places_input && !nested) {
        return Ok(());
    }
    let signature = crate::syntax::man::synopsis(&call.name).unwrap_or_default();
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    // (the pointer names the call without its `$_`, so it is given
    // where that call stands: `| sum($_; 1)` named `| sum(1)`, which
    // the count reads as 1 summed)
    let topics = call
        .args
        .iter()
        .filter(|a| matches!(a, Arg::Expr(Operand::Topic)))
        .count();
    if !nested && places_input && written - topics <= max {
        let stripped = FnCall {
            headless: false,
            name: call.name.clone(),
            args: call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Expr(Operand::Topic)))
                .cloned()
                .collect(),
        };
        let command = if agg {
            Command::Agg(stripped)
        } else {
            Command::Func(stripped)
        };
        return Err(QuarbError::parse(format!(
            "{} reads its input from the pipe: write {}",
            call.name,
            crate::syntax::unparse::command(&command)
        )));
    }
    // `datetime(LOCALE)` named a locale and read nothing by it
    // (ruling 2026-11-10): the operand is gone, and the refusal
    // points at the parser that reads a locale's words.
    if call.name == "datetime" {
        return Err(QuarbError::parse(
            "'datetime' takes no operand: it reads ISO 8601 text; \
             a locale's words are read by strptime(fmt; LOCALE)",
        ));
    }
    let takes = match max {
        0 => "no operand".to_string(),
        n => format!("{n} operand{} at most", plural(n)),
    };
    // One operand more than the command takes, the first of them
    // written as its input (`substr(::; 1..3)`, `abs(3 - 5)`; the
    // review of 2026-11-26, B3): the refusal names the spelling with
    // the input before the pipe. After a plain pipe the count rule
    // reads such a call as the nested form from 0.79
    // (`nested_at_a_stage`) and it does not come here; two operands
    // more are refused with the signature alone, the spelling this
    // would name being refused too.
    let a_read = |o: &Operand| {
        matches!(
            o,
            Operand::Rel {
                steps,
                projection: Some(_),
                anchor: Anchor::Current,
            } if steps.is_empty()
        )
    };
    if !nested
        && !keyed_agg
        && !reducing
        && let Some(at) = call.args.iter().position(|a| is_operand(a))
        && let Arg::Expr(read) = &call.args[at]
        && written == max + 1
    {
        let mut rest = call.args.clone();
        rest.remove(at);
        let stripped = FnCall {
            headless: false,
            name: call.name.clone(),
            args: rest,
        };
        let command = if agg {
            Command::Agg(stripped)
        } else {
            Command::Func(stripped)
        };
        let what = if a_read(read) { "read" } else { "value" };
        let read = crate::syntax::unparse::operand_text(read);
        return Err(QuarbError::parse(format!(
            "'{}' takes {takes}, {written} given: after a pipe its input is the pipe's, so \
             the {what} stands before the pipe, '{read} {}', and inside an expression the \
             call takes it first, '({})'; the signature: {signature}",
            call.name,
            crate::syntax::unparse::command(&command),
            crate::syntax::unparse::fn_call_text(call)
        )));
    }
    Err(QuarbError::parse(if nested {
        format!(
            "'{}' inside an expression takes its input and {takes} after it, {written} given; the signature: {signature}",
            call.name
        )
    } else {
        format!(
            "'{}' takes {takes}, {written} given; the signature: {signature}",
            call.name
        )
    }))
}

/// The count rule (the user's ruling of 2026-12-08, AS180: "yes,
/// every value"): whether a call is written with exactly one operand
/// over the most its command takes. In head position such a call is
/// the nested form, its first operand its input. Known here for a
/// built-in whose synopsis closes. A command with an open synopsis
/// has no most, nor has an environment's program. A library's
/// command is counted where its signature is known, at the call
/// (`library::operands_fill_the_slot`).
fn one_over(call: &FnCall) -> bool {
    if !call.name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return false;
    }
    let Some(max) = crate::syntax::man::operand_bound(&call.name) else {
        return false;
    };
    let written = call
        .args
        .iter()
        .filter(|a| !matches!(a, Arg::Opt { .. } | Arg::Named { .. }))
        .count();
    written == max + 1
}

/// Whether a call that is one over ([`one_over`]) is the nested form
/// where it stands as a stage after the plain pipe: its first operand
/// is a value. A reducer among them (the user's ruling of 2026-12-09,
/// AS201): `| sum(:x)` is `| :x | sum`. Until then a reducer's surplus
/// operand kept a refusal of its own, which named `--of`.
///
/// A refusal that says what the written word was meant for stays
/// ([`points`]).
fn nested_at_a_stage(call: &FnCall) -> bool {
    let first = call
        .args
        .iter()
        .find(|a| !matches!(a, Arg::Opt { .. } | Arg::Named { .. }));
    one_over(call) && !points(call) && matches!(first, Some(Arg::Expr(_) | Arg::Lit(_)))
}

/// Whether a call one over is refused with a pointer to the spelling
/// its word was meant for, where the count would read the word as an
/// input and answer null in silence: a text handed to `datetime`
/// (`| datetime(ru)` names `strptime`, ruling 2026-11-10), and the
/// words that became flags (`| scale(binary)` names `--binary`,
/// `@| std(sample)` names `--sample`, `@| sort(atergo; ru-RU)` is
/// left to `sort`'s own refusals).
fn points(call: &FnCall) -> bool {
    let first = call
        .args
        .iter()
        .find(|a| !matches!(a, Arg::Opt { .. } | Arg::Named { .. }));
    let word = |w: &str| {
        call.args
            .iter()
            .any(|a| matches!(a, Arg::Lit(Value::Str(s)) if s == w))
    };
    retired_word_pointer(call).is_some()
        || sample_word(call)
        || (call.name == "sort" && word("atergo"))
        || (call.name == "datetime" && matches!(first, Some(Arg::Lit(Value::Str(_)))))
}

/// The retired positional word `sample` written to a command whose
/// switch it became (draft 164).
fn sample_word(call: &FnCall) -> bool {
    crate::syntax::man::options_of(&call.name)
        .is_some_and(|o| o.iter().any(|s| s.long.as_deref() == Some("--sample")))
        && call
            .args
            .iter()
            .any(|a| matches!(a, Arg::Lit(Value::Str(s)) if s == "sample"))
}

/// The count after the aggregation pipe (0.79; the user's ruling of
/// 2026-12-09, AS201: "agreed, (a)"): a reducer written with exactly
/// one operand over the most it takes reads that operand on each
/// member, as its `--of` reads its key. `@| sum(::pages)` is `@|
/// sum(--of=::pages)`, and the call is made that one here. A reducer
/// with an operand of its own counts from there: `@| first(::title;
/// 1)` is `@| first(1; --of=::title)`, where `@| first(::title)`
/// writes the title for the number. A literal written there is no
/// key and stays refused (AS205). Until 0.79 the operand was
/// refused, the refusal naming `--of`.
fn of_by_the_count(call: &mut FnCall) {
    if !one_over(call)
        || points(call)
        || !crate::syntax::registry::takes_of(&call.name)
        || call.of_expr().is_some()
    {
        return;
    }
    let Some(at) = call
        .args
        .iter()
        .position(|a| !matches!(a, Arg::Opt { .. } | Arg::Named { .. }))
    else {
        return;
    };
    // A literal is no key (the user's ruling of 2026-12-09, AS205:
    // "ok"): a constant read on each member is never meant, and the
    // operand keeps its refusal with the signature, `@| sort(ru-RU;
    // sv-SE)` naming the one locale `sort` takes.
    let read = match &call.args[at] {
        Arg::Expr(Operand::Lit(_)) => return,
        Arg::Expr(e) => e.clone(),
        _ => return,
    };
    call.args.remove(at);
    call.args.push(Arg::Opt {
        name: "--of".to_string(),
        value: Some(read),
    });
}

/// The canonical spelling of a core field (draft 164): `:props` for
/// `:properties`, `:meta` for `:metadata`; unparse prints the short
/// forms.
fn canonical_core_field(name: String) -> String {
    match name.as_str() {
        "properties" => "props".to_string(),
        "metadata" => "meta".to_string(),
        _ => name,
    }
}

fn func_command(call: FnCall) -> Result<Command> {
    func_command_at(call, false)
}

/// Whether a command's `--to` names the part of a structure it
/// applies to, read as `map`'s is: `map` itself, and the three
/// quantity words (rulings 2026-11-24: "--to agreed", "yes, convert
/// and magnitude take --to as well"; `unit(KiB; --to=:size)`).
pub(crate) fn names_a_part(command: &str) -> bool {
    matches!(command, "map" | "unit" | "convert" | "magnitude")
}

/// A bare word where a flag now stands (draft 203): `dfmt(iso)`,
/// `scale(binary)`; the pointer names the flag.
fn retired_word_pointer(call: &FnCall) -> Option<String> {
    let word = call.args.iter().find_map(|a| match a {
        Arg::Lit(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    })?;
    match (call.name.as_str(), word) {
        ("dfmt", "iso") => Some("'iso' is a flag: write dfmt(--iso)".to_string()),
        ("scale", "binary") => Some("'binary' is a flag: write scale(--binary)".to_string()),
        _ => None,
    }
}

/// `duration` / `td` take `--from` or `--to`, one instant beside the
/// topic, never both (draft 203).
fn duration_takes_one_end(call: &FnCall) -> Option<String> {
    if call.name != "duration" {
        return None;
    }
    let has = |which: &str| {
        call.args
            .iter()
            .any(|a| matches!(a, Arg::Opt { name, .. } if name == which))
    };
    (has("--from") && has("--to")).then(|| {
        format!(
            "{} takes --from or --to, not both: the topic is the other instant",
            call.name
        )
    })
}

fn func_command_at(mut call: FnCall, nested: bool) -> Result<Command> {
    use crate::syntax::registry::{Agg, Check};
    // An environment command runs once per thread after `|`.
    if crate::syntax::registry::split_env(&call.name).is_some() {
        return Ok(Command::Func(call));
    }
    cast_integers(&mut call);
    if let Some(why) = fraction_refusal(&call) {
        return Err(QuarbError::parse(why));
    }
    // The words that became flags (draft 203) point at the flag
    // before any count is held against them.
    if let Some(pointer) = retired_word_pointer(&call).or_else(|| duration_takes_one_end(&call)) {
        return Err(QuarbError::parse(pointer));
    }
    check_operand_bound(&call, nested, false)?;
    let spec = crate::syntax::registry::spec(&call.name);
    let stands = spec.is_some_and(|s| {
        s.scalar
            || matches!(
                s.agg,
                Some(Agg::Reducing | Agg::Keyed | Agg::Association { .. })
            )
    });
    if !stands {
        if let Some(pointer) = retired_command(&call.name) {
            return Err(QuarbError::parse(pointer));
        }
        // `| 12h`: a number glued to a unit is a bare word, a
        // command lookup; the quantity literal takes the underscore.
        let digits: String = call
            .name
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let unit = &call.name[digits.len()..];
        if !digits.is_empty()
            && digits.starts_with(|c: char| c.is_ascii_digit())
            && !unit.is_empty()
            && unit.chars().all(char::is_alphabetic)
            && !matches!(
                literal_value(&format!("{digits}_{unit}"), false, &|_| None),
                Value::Str(_)
            )
        {
            return Err(QuarbError::parse(format!(
                "'{0}' is not a command (a bare word after a pipe names a command; the \
                 quantity literal is written {digits}_{unit}, the text \"{0}\")",
                call.name
            )));
        }
        // A command of the whole context after a plain pipe: it
        // exists, and the refusal says where it is written.
        if spec.is_some_and(|s| s.agg == Some(Agg::Context)) {
            return Err(QuarbError::parse(format!(
                "'{0}' takes the whole context: write '@| {0}'",
                call.name
            )));
        }
        return Err(no_such_command(&call.name, false));
    }
    // The shape checks see the operands; `--of=expr` is read apart.
    let shaped = if crate::syntax::registry::takes_of(&call.name) {
        call.without_of()
    } else {
        call.clone()
    };
    match spec.map(|s| s.check) {
        Some(Check::Keyed) => validate_keyed(&shaped)?,
        _ => validate_record(&shaped)?,
    }
    Ok(Command::Func(call))
}

/// Check `record(...)`'s argument shape at parse time: fields come
/// either as a literal-string name followed by any argument, or as a
/// projection that names itself (`::href` → `href`); anything else
/// has no field name and is an error.
fn validate_record(call: &FnCall) -> Result<()> {
    // `decode`/`dec` take one argument: a bare scheme name that
    // must be reversible (`sha256` is one-way, so it is refused).
    if call.name == "decode" {
        match call.args.as_slice() {
            [Arg::Lit(v)]
                if crate::value::encoding::is_decodable(&v.to_string())
                    || crate::value::encoding::is_structured_format(&v.to_string())
                    // a character encoding's name: what a bytes
                    // value spells in it (spec: Bytes)
                    || crate::value::encoding::encoding_for_label(&v.to_string()).is_some() =>
            {
                return Ok(());
            }
            [Arg::Lit(v)] => {
                return Err(QuarbError::parse(format!(
                    "decode: '{}' is not a decodable format \
                     (base64, base64url, base32, crockford32, hex, \
                      json, yaml, toml, xml) and no character encoding \
                      (utf-8, windows-1251, …)",
                    v
                )));
            }
            _ => {
                return Err(QuarbError::parse(
                    "decode takes one scheme name, e.g. decode(base64)",
                ));
            }
        }
    }
    if !matches!(call.name.as_str(), "record" | "rec") {
        return Ok(());
    }
    validate_record_convention(call, "record")
}

/// The pointer a retired command's refusal gives. The registry's
/// table names every retired command once (`registry::RETIRED`):
/// this function held a second list of them, and the registry's
/// rows a third, by a prefix of their doc line.
pub(crate) fn retired_command(name: &str) -> Option<String> {
    crate::syntax::registry::retired(name).map(str::to_string)
}

/// The record-convention argument check, for `record(...)`.
/// The calls that follow the record convention — `key = value`
/// items, the flat `k, v` list, `;` separators.
fn is_record_convention(name: &str) -> bool {
    matches!(name, "rec" | "record")
}

fn validate_record_convention(call: &FnCall, what: &str) -> Result<()> {
    // `%()` is the empty record, the value the engine prints as `%()`
    // (a printed value reads back as itself; the review's row 3160,
    // 2026-11-06): nothing to check.
    if call.args.is_empty() {
        return Ok(());
    }
    // Field names are fully static — literals or auto-named
    // projections — so a collision is a parse error, never a
    // record with duplicate keys.
    let mut names: Vec<String> = Vec::new();
    let mut check = |name: &str| -> Result<()> {
        if names.iter().any(|n| n == name) {
            return Err(QuarbError::parse(format!(
                "{what} names the field '{name}' twice — name one \
                 explicitly: other-{name} = …"
            )));
        }
        names.push(name.to_string());
        Ok(())
    };
    // the keys that are no text, by their values
    let mut keys: Vec<&Value> = Vec::new();
    let mut i = 0;
    while i < call.args.len() {
        match &call.args[i] {
            // A literal string names the following argument (the
            // parser's spelling of `key = value`); a typed key (draft
            // 166) likewise.
            Arg::Lit(Value::Str(name)) => {
                if i + 1 >= call.args.len() {
                    return Err(QuarbError::parse(format!(
                        "{what} has a trailing field name with no value"
                    )));
                }
                check(name)?;
                i += 2;
            }
            Arg::Key(key) => {
                if i + 1 >= call.args.len() {
                    return Err(QuarbError::parse(format!(
                        "{what} has a trailing field name with no value"
                    )));
                }
                // Keys are equal as values (spec: sec:record-scalar):
                // a number written twice names one field twice, as a
                // text key does, where `1` beside `"1"` is two keys.
                // (The check held for a text key alone, and
                // `%(1 = "a"; 1 = "b")` answered a record no record
                // can be; lang's find of 2026-12-10.)
                if keys.contains(&key) {
                    return Err(QuarbError::parse(format!(
                        "{what} names the field {} twice: a key names one field",
                        key.to_quarb()
                    )));
                }
                keys.push(key);
                i += 2;
            }
            // `--keys=T` / `--values=T` declare the fields (draft 166)
            Arg::Opt { name, .. } if matches!(name.as_str(), "--keys" | "--values") => {
                i += 1;
            }
            // a spread item names its fields by their projections
            Arg::Expr(Operand::Spread(_)) => {
                i += 1;
            }
            // a sequence expansion fills fields when the template is
            // (design paper: the quasiquote); the fields it brings
            // name themselves or are refused then
            Arg::Hole(_) => {
                i += 1;
            }
            // a fragment parameter: the form it binds names the field
            // at the invocation, where the convention is checked again
            Arg::Expr(Operand::Param(_)) => {
                i += 1;
            }
            // `-:b` — the field the star leaves out (ruling AS144):
            // it names a field of the topic and makes none
            Arg::Expr(Operand::MinusItem { .. }) => {
                i += 1;
            }
            // a node as an item (ruling 2026-11-18): all of its
            // property projections, each naming itself. The names
            // are the node's, known when the record is built, where a
            // name met twice is refused.
            Arg::Expr(e)
                if crate::syntax::ast::auto_field_name(e).is_none()
                    && crate::syntax::ast::node_item(e) =>
            {
                i += 1;
            }
            Arg::Expr(e) => {
                let Some(name) = crate::syntax::ast::auto_field_name(e) else {
                    return Err(QuarbError::parse(format!(
                        "a {what} field needs a name: give a computed value a key, \
                         e.g. %(total = ::price * ::qty)"
                    )));
                };
                let name = name.to_string();
                check(&name)?;
                i += 1;
            }
            // The pairwise fields: a literal list of names is
            // checked here; computed names at run time.
            Arg::Pairs { keys, .. } => {
                if let Operand::List(items) = keys {
                    for item in items {
                        if let Operand::Lit(v) = item {
                            check(&v.to_string())?;
                        }
                    }
                }
                i += 1;
            }
            _ => {
                return Err(QuarbError::parse(format!(
                    "a {what} field needs a name: give a computed value a key, \
                     e.g. %(total = ::price * ::qty)"
                )));
            }
        }
    }
    Ok(())
}

/// Syntactic shape of a Unicode locale identifier (BCP 47):
/// hyphen-separated ASCII alphanumeric subtags of 1–8 chars, the
/// leading language subtag alphabetic of 2–8. Catches typos like
/// `sort(ru_RU!)` at parse time without deciding which locales
/// the collator actually supports.
fn valid_locale_tag(tag: &str) -> bool {
    let mut subtags = tag.split('-');
    let Some(lang) = subtags.next() else {
        return false;
    };
    (2..=8).contains(&lang.len())
        && lang.bytes().all(|b| b.is_ascii_alphabetic())
        && subtags
            .all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Check a keyed aggregate's argument shape at parse time: every
/// keyed command needs at least one expression key, and `top` /
/// `bottom` take a literal integer count first.
fn validate_keyed(call: &FnCall) -> Result<()> {
    // `sort` takes a Unicode locale identifier selecting the
    // collation (`sort(ru-RU)`), the word `atergo` selecting the
    // inverse-lexicographic order, or both, locale first
    // (`sort(ru-RU; atergo)`). The tag is validated here so a
    // typo fails the parse, not the sort. The check is syntactic
    // (BCP 47 shape) and deliberately feature-independent: a
    // query parses identically whether or not collation is
    // compiled in; existence and support are the collator's
    // concern at sort time.
    if call.name == "sort" {
        let locale = |v: &Value| -> Result<()> {
            let tag = v.to_string();
            // `"C"` and `"POSIX"` name the code-point order
            if !valid_locale_tag(&tag) && !crate::stdlib::code_point_order(&tag) {
                return Err(QuarbError::parse(format!(
                    "sort: '{tag}' is not a Unicode locale identifier \
                     (try ru-RU, de-DE, zh-Hant, ...; \"C\" for the code-point order)"
                )));
            }
            Ok(())
        };
        let atergo = |v: &Value| matches!(v, Value::Str(s) if s == "atergo");
        // `--desc` and `--atergo` are options, not locale words
        let positional: Vec<&Arg> = call
            .args
            .iter()
            .filter(|a| !matches!(a, Arg::Opt { .. }))
            .collect();
        match positional.as_slice() {
            [] => return Ok(()),
            // the word is retired (draft 203): the flag
            [Arg::Lit(v)] | [_, Arg::Lit(v)] if atergo(v) => {
                return Err(QuarbError::parse(
                    "'atergo' is a flag: write sort(--atergo) or sort(-a), sort(ru-RU; -a)",
                ));
            }
            [Arg::Lit(v)] => return locale(v),
            _ => {
                return Err(QuarbError::parse(
                    "sort takes a locale identifier, then the flags --atergo (-a) and \
                     --desc (-d): sort, sort(ru-RU), sort(-a), sort(ru-RU; -a); keyed \
                     sorting is sort_by",
                ));
            }
        }
    }
    let keyed = matches!(
        call.name.as_str(),
        "sort_by" | "unique_by" | "min_by" | "max_by" | "top" | "bottom"
    );
    if !keyed {
        return Ok(());
    }
    let mut args = call.args.iter();
    // the count may be an expression, read where the command runs
    // (ruling 2026-11-24); a key follows it, so one expression alone
    // is a key with no count before it
    if matches!(call.name.as_str(), "top" | "bottom") {
        let operands = call
            .args
            .iter()
            .filter(|a| !matches!(a, Arg::Opt { .. }))
            .count();
        let counted = match args.next() {
            Some(Arg::Lit(Value::Int(_)) | Arg::Range(_, _)) => true,
            Some(Arg::Expr(_)) => operands >= 2,
            _ => false,
        };
        if !counted {
            return Err(QuarbError::parse(format!(
                "{} takes a count or a rank range first: {}(3; ::key), {}(11..20; ::key), {}(-10; ::key)",
                call.name, call.name, call.name, call.name
            )));
        }
    }
    // `--locale=tag` (ruling 2026-11-11): the tag's shape is held
    // here, as `sort`'s operand is, so a typo fails the parse
    if let Some(tag) = call.args.iter().find_map(|a| match a {
        Arg::Opt {
            name,
            value: Some(Operand::Lit(v)),
        } if name == "--locale" => Some(v.to_string()),
        _ => None,
    }) && !valid_locale_tag(&tag)
        && !crate::stdlib::code_point_order(&tag)
    {
        return Err(QuarbError::parse(format!(
            "{}: '{tag}' is not a Unicode locale identifier \
             (try ru-RU, de-DE, zh-Hant, ...; \"C\" for the code-point order)",
            call.name
        )));
    }
    // the options (`--desc`, `--locale=`) are not keys
    let mut keys = args.filter(|a| !matches!(a, Arg::Opt { .. })).peekable();
    // a quarq written as a key is applied on each thread (spec: Quarqs)
    if keys.peek().is_none()
        || keys.any(|a| matches!(a, Arg::Lit(v) if !matches!(v, Value::Quarq(_))))
    {
        return Err(QuarbError::parse(format!(
            "{} needs value-expression keys, e.g. {}(::age)",
            call.name, call.name
        )));
    }
    Ok(())
}

/// A call whose computed operands have been read, held to the shape
/// The whole floats of a call that stand where an integer is
/// expected, each written as its integer (ruling 2026-11-24:
/// "commands that expect an integer operand should cast to int and
/// refuse in case of fractional floats"): `first(2.0)` is `first(2)`.
/// The registry says which operands and options expect one
/// ([`integer_operand`](crate::syntax::registry::integer_operand),
/// [`integer_option`](crate::syntax::registry::integer_option)).
/// Asked where a call is parsed, for the numbers written, and where
/// its computed values have been read (`first(4 div 2)`).
pub(crate) fn cast_integers(call: &mut FnCall) {
    use crate::syntax::registry::integer_operand;
    cast_integer_options(call);
    let command = call.name.clone();
    let mut place = 0;
    for a in call.args.iter_mut() {
        match a {
            Arg::Opt { .. } | Arg::Named { .. } => {}
            positional => {
                place += 1;
                if let Arg::Lit(v) = positional
                    && integer_operand(&command, place - 1)
                    && let Some(i) = whole_float(v)
                {
                    *v = i;
                }
            }
        }
    }
}

/// A whole float, as the integer it is.
fn whole_float(v: &Value) -> Option<Value> {
    match v {
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.0e15 => {
            Some(Value::Int(*f as i64))
        }
        _ => None,
    }
}

/// The options' half of [`cast_integers`]: asked where a call's
/// tokens are read, whatever the call turns out to be.
fn cast_integer_options(call: &mut FnCall) {
    let command = call.name.clone();
    for a in call.args.iter_mut() {
        if let Arg::Opt {
            name,
            value: Some(Operand::Lit(v)),
        } = a
            && crate::syntax::registry::integer_option(&command, name)
            && let Some(i) = whole_float(v)
        {
            *v = i;
        }
    }
}

/// The refusal of a float with a fraction where an integer is
/// expected, the value named: `first(2.5)`. Read after
/// [`cast_integers`], so a float still there is no whole number. A
/// count option keeps its own sentence (`count_option_shape`), which
/// names the value too.
pub(crate) fn fraction_refusal(call: &FnCall) -> Option<String> {
    use crate::syntax::registry::{count_option, integer_operand, integer_option, long_option};
    let mut place = 0;
    for a in &call.args {
        match a {
            Arg::Opt {
                name,
                value: Some(Operand::Lit(v @ Value::Float(_))),
            } if integer_option(&call.name, name) && !count_option(&call.name, name) => {
                return Some(format!(
                    "{}: {} takes a whole number: {}",
                    call.name,
                    long_option(&call.name, name),
                    no_whole_number(v)
                ));
            }
            Arg::Opt { .. } | Arg::Named { .. } => {}
            positional => {
                place += 1;
                if let Arg::Lit(v @ Value::Float(_)) = positional
                    && integer_operand(&call.name, place - 1)
                {
                    return Some(format!(
                        "{}: operand {place} takes a whole number: {}",
                        call.name,
                        no_whole_number(v)
                    ));
                }
            }
        }
    }
    None
}

/// What is wrong with a value where a whole number is expected, the
/// value named: "2.5 has a fraction", "-1 is below zero", "\"x\" is
/// no number".
pub(crate) fn no_whole_number(v: &Value) -> String {
    let shown = crate::syntax::unparse::literal(v);
    match v {
        Value::Float(f) if f.is_finite() && f.fract() != 0.0 => format!("{shown} has a fraction"),
        Value::Int(n) if *n < 0 => format!("{shown} is below zero"),
        Value::Float(f) if f.is_finite() && *f < 0.0 => format!("{shown} is below zero"),
        Value::Int(_) | Value::Float(_) => format!("{shown} is no whole number"),
        _ => format!("{shown} is no number"),
    }
}

/// a written call is held to: a count that comes to no whole number,
/// or to one out of the command's bounds, meets the command as that
/// literal does. The parse error's words, for a refusal at the run.
/// `whole_context` says the pipe: after `@|` the command's own shape
/// is checked as it is when written there.
pub(crate) fn resolved_shape(
    call: &FnCall,
    whole_context: bool,
) -> std::result::Result<(), String> {
    use crate::syntax::registry::Check;
    // (a whole float was cast where the value was read: a float
    // still standing where an integer is expected has a fraction)
    if let Some(why) = fraction_refusal(call) {
        return Err(why);
    }
    let shaped = if crate::syntax::registry::takes_of(&call.name) {
        call.without_of()
    } else {
        call.clone()
    };
    let checked = match crate::syntax::registry::spec(&call.name).map(|s| s.check) {
        Some(Check::Keyed) => validate_keyed(&shaped),
        Some(Check::Command) if whole_context => validate_window_shift(&shaped),
        _ => Ok(()),
    };
    checked.map_err(|e| {
        e.to_string()
            .trim_start_matches("parse error: ")
            .to_string()
    })?;
    count_option_shape(call)
}

/// An option that holds a count, held to one: a whole number, zero
/// or more. Checked where the call is written and again where an
/// expression has been read into it. A value of another kind was
/// taken for no option: `threads(--depth="x")` and `tree(--sample=
/// 1.5)` answered as if the option were not there.
pub(crate) fn count_option_shape(call: &FnCall) -> std::result::Result<(), String> {
    for a in &call.args {
        let Arg::Opt {
            name,
            value: Some(Operand::Lit(v)),
        } = a
        else {
            continue;
        };
        if crate::syntax::registry::count_option(&call.name, name)
            && !matches!(v, Value::Int(n) if *n >= 0)
        {
            // (the tree's depth has its own sentence, with the forms)
            if call.name == "tree"
                && crate::syntax::registry::long_option(&call.name, name) == "--depth"
            {
                return Err("tree's depth is a count: tree(-d=2), tree(--depth=0)".to_string());
            }
            return Err(format!(
                "{}: {} takes a whole number, zero or more: {}",
                call.name,
                crate::syntax::registry::long_option(&call.name, name),
                no_whole_number(v)
            ));
        }
    }
    Ok(())
}

/// Check the argument shapes of the commands that declare a check
/// of their own at parse time. `shift` takes an integer distance
/// (positive moves the values down, negative up).
fn validate_window_shift(call: &FnCall) -> Result<()> {
    // a size: a written integer no less than `least`, or an
    // expression read where the command runs
    let at_least = |a: &Arg, least: i64| match a {
        Arg::Lit(Value::Int(n)) => *n >= least,
        Arg::Expr(_) => true,
        _ => false,
    };
    match call.name.as_str() {
        // `rank`, `rank(--desc)`, `x | rank(v)`: at most one
        // operand, the list the topic is ranked in
        "rank" => {
            let operands: Vec<&Arg> = call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { .. }))
                .collect();
            match operands.as_slice() {
                [] | [Arg::Expr(_)] | [Arg::Lit(Value::List(_))] => Ok(()),
                _ => Err(QuarbError::parse(
                    "rank takes at most one operand, the list the topic is ranked in: \
                     'v | rank', '@| rank', 'x | rank(v)'; '--desc' counts the greater",
                )),
            }
        }
        // (a distance written as an expression is read where the
        // command runs: ruling 2026-11-24, here and below)
        // (the partition key was `@| shift`'s, retired at 0.76)
        "shift" => match call.args.as_slice() {
            [] | [Arg::Lit(Value::Int(_)) | Arg::Expr(_)] => Ok(()),
            _ => Err(QuarbError::parse(
                "shift takes the number of places to move the values of a list, a record or \
                 a table: shift(1), shift(-1)",
            )),
        },
        // `ngrams(n)`, and its two named sizes; `frequencies[(k)]`.
        "ngrams" => match call.args.as_slice() {
            [Arg::Lit(Value::Int(n))] if *n >= 1 => Ok(()),
            [Arg::Expr(_)] => Ok(()),
            _ => Err(QuarbError::parse(
                "ngrams takes the size of the window: ngrams(2)",
            )),
        },
        "bigrams" | "trigrams" => {
            if call.args.is_empty() {
                Ok(())
            } else {
                Err(QuarbError::parse(format!(
                    "'{}' takes no operand; a window of another size is ngrams(n)",
                    call.name
                )))
            }
        }
        "skipgrams" => match call.args.as_slice() {
            [n, k] if at_least(n, 1) && at_least(k, 0) => Ok(()),
            _ => Err(QuarbError::parse(
                "skipgrams takes the window size and the skips allowed: skipgrams(2; 1)",
            )),
        },
        // the switches (--nulls / --values) stand beside the operand
        "frequencies" => match call
            .args
            .iter()
            .filter(|a| !matches!(a, Arg::Opt { .. }))
            .collect::<Vec<_>>()
            .as_slice()
        {
            [] => Ok(()),
            [Arg::Lit(Value::Int(k))] if *k != 0 => Ok(()),
            [Arg::Range(_, _)] | [Arg::Expr(_)] => Ok(()),
            _ => Err(QuarbError::parse(
                "frequencies takes nothing, how many to keep, or a rank range: \
                 frequencies(10), frequencies(11..20), frequencies(-10)",
            )),
        },
        // `combinations(n)`, and its two named sizes. The size may
        // be an expression, read where the command runs
        // (`combinations($.k)`), and zero asks for the one empty
        // subset (rulings 2026-11-15).
        "combinations" => match call.args.as_slice() {
            [Arg::Lit(Value::Int(n))] if *n >= 0 => Ok(()),
            [Arg::Expr(_)] => Ok(()),
            _ => Err(QuarbError::parse(
                "combinations takes the size of the subset: combinations(2)",
            )),
        },
        // `permutations` orders every value, `permutations(n)` every
        // n of them; the size may be an expression too.
        "permutations" => match call.args.as_slice() {
            [] => Ok(()),
            [Arg::Lit(Value::Int(n))] if *n >= 0 => Ok(()),
            [Arg::Expr(_)] => Ok(()),
            _ => Err(QuarbError::parse(
                "permutations takes the size of the ordering, or none for every value: \
                 permutations, permutations(2)",
            )),
        },
        // `rnd()`, `rnd(a..b)`, `rnd(list)`, `rnd(record)`; `random`
        // the alias.
        "rnd" => match call.args.as_slice() {
            [] | [Arg::Expr(_)] | [Arg::Lit(Value::List(_) | Value::Record(_))] => Ok(()),
            [Arg::Range(Some(a), Some(b))] if a <= b => Ok(()),
            _ => Err(QuarbError::parse(
                "rnd takes nothing, a range of integers that rises, a list or a record: \
                 rnd(), rnd(1..6), rnd(@(\"a\"; \"b\"))",
            )),
        },
        // `sample`, `sample(n)`, with its options beside the count.
        "sample" => match call
            .args
            .iter()
            .filter(|a| !matches!(a, Arg::Opt { .. }))
            .collect::<Vec<_>>()
            .as_slice()
        {
            [] | [Arg::Expr(_)] => Ok(()),
            [Arg::Lit(Value::Int(n))] if *n >= 0 => Ok(()),
            _ => Err(QuarbError::parse(
                "sample takes the count to draw, or a share of the stream: sample(3), \
                 sample(--share=0.1)",
            )),
        },
        "pairs" | "triples" => {
            if call.args.is_empty() {
                Ok(())
            } else {
                Err(QuarbError::parse(format!(
                    "'{}' takes no operand; a subset of another size is combinations(n)",
                    call.name
                )))
            }
        }
        // `csv[(a; b; …)]` / `pretty[(a; b; …)]` — the columns by name.
        // (The options stand beside them and are held to the
        // signature where the call is read: `@| pretty(--precision=1)`
        // was refused here as no column name, the option the plain
        // pipe takes.)
        "csv" | "table" | "pretty" => {
            if call.args.iter().all(|a| {
                matches!(a, Arg::Lit(Value::Str(_)) | Arg::Opt { .. })
                    || matches!(a, Arg::Named { name, .. } if name == "delimiter")
                    // (the mark of a closing table a tool draws, which
                    // no query writes)
                    || matches!(a, Arg::Named { name, .. } if name == crate::stdlib::ROWS_FOR_RENDERING)
            }) {
                Ok(())
            } else {
                Err(QuarbError::parse(format!(
                    "{0} takes column names: {0}, {0}(year; title)",
                    call.name
                )))
            }
        }
        // `number[(LOCALE)]` — the locale cast alone (the outline
        // numbering of `@| number` is retired: `outline(…;
        // --style="1.")` numbers an outline).
        "number" => match call.args.as_slice() {
            [] | [Arg::Lit(Value::Str(_))] => Ok(()),
            _ => Err(QuarbError::parse(
                "number takes a locale: number, number(fr); an outline is numbered by outline(…; --style=\"1.\")",
            )),
        },
        // `timeline[(EXPR[; ANCHOR]; --forward)]` — the thread's time
        // expression, an anchor expression, and the flag (draft 203:
        // the word `forward` is retired).
        "timeline" => {
            if call
                .args
                .iter()
                .any(|a| matches!(a, Arg::Lit(Value::Str(w)) if w == "forward"))
            {
                return Err(QuarbError::parse(
                    "'forward' is a flag: write timeline(expr; --forward), timeline(expr; anchor; --forward)",
                ));
            }
            let args: Vec<&Arg> = call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { .. }))
                .collect();
            if args.len() <= 2 && args.iter().all(|a| !matches!(a, Arg::Range(..))) {
                Ok(())
            } else {
                Err(QuarbError::parse(
                    "timeline takes the time expression, an optional anchor, then \
                     the flag --forward: timeline($_), timeline($_; $.d), \
                     timeline($_; $.d; --forward)",
                ))
            }
        }
        // `tree[(operands; switches)]` — a depth and column
        // expressions in any order, then the display switches
        // `--traits` (`-t`), `--props` (`-p`), `--record` (`-r`)
        // (draft 164: a bare word in a parenthesis is a string, so
        // the former words refuse with the switch).
        "tree" => {
            for a in &call.args {
                if let Arg::Lit(Value::Str(s)) = a {
                    let switch = match s.as_str() {
                        "kind" => Some("--kind or -k"),
                        "traits" => Some("--traits or -t"),
                        "props" => Some("--props or -p"),
                        "%" | "record" => Some("--record or -r"),
                        _ => None,
                    };
                    return Err(QuarbError::parse(match switch {
                        // `tree(%)`: the sign now lexes as the percent
                        // unit's name, the retired operand keeps its
                        // pointer
                        Some(_) if s == "%" => {
                            "'%' is retired as tree's operand: write --record or -r for the properties record"
                                .to_string()
                        }
                        Some(sw) => format!("'{s}' is a string here: write {sw}"),
                        None => format!(
                            "tree takes column expressions, then the options -d=n (--depth=n), \
                             --kind, --traits, --props, --record: tree(-d=2 -t), tree(::mtime; -d=0 -r) \
                             ('{s}' is a string here)"
                        ),
                    }));
                }
                // The depth is an option (draft 203): a bare number
                // was it.
                if let Arg::Lit(Value::Int(n)) = a {
                    return Err(QuarbError::parse(format!(
                        "tree's depth is an option: write tree(-d={n}) or tree(--depth={n})"
                    )));
                }
                // (an expression there is read where the command
                // runs, and held to a count then: `count_option_shape`)
                if let Arg::Opt { name, value } = a
                    && (name == "-d" || name == "--depth")
                    && matches!(value, None | Some(Operand::Lit(_)))
                    && !matches!(value, Some(Operand::Lit(Value::Int(n))) if *n >= 0)
                {
                    return Err(QuarbError::parse(
                        "tree's depth is a count: tree(-d=2), tree(--depth=0)",
                    ));
                }
            }
            let ok = call
                .args
                .iter()
                .all(|a| matches!(a, Arg::Expr(_) | Arg::Opt { .. }));
            if ok {
                Ok(())
            } else {
                Err(QuarbError::parse(
                    "tree takes column expressions, then the options -d=n (--depth=n), \
                     --kind (-k), --traits (-t), --props (-p), --record (-r): tree(-d=2 -t), \
                     tree(::mtime; -d=0 -r), tree((/* @| count); -d=0 -t)",
                ))
            }
        }
        // `outline[(level; text; --style="1.")]` — the two expressions,
        // then the numbering style as an option (draft 203); bare
        // over a record stream.
        "outline" => {
            let positional: Vec<&Arg> = call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { .. }))
                .collect();
            if let Some(Arg::Opt { value, .. }) = call
                .args
                .iter()
                .find(|a| matches!(a, Arg::Opt { name, .. } if name == "--style"))
                && !matches!(value, Some(Operand::Lit(Value::Str(s))) if s == "1.")
            {
                return Err(QuarbError::parse(
                    "outline's numbering style is \"1.\": outline(:depth; ::lemma; --style=\"1.\")",
                ));
            }
            // The text is optional (`outline{stream}(level?; text?; …)`):
            // a level alone under `--style` is the number-only line
            // `@| number` used to print.
            match positional.as_slice() {
                [Arg::Expr(_), Arg::Expr(_), Arg::Lit(Value::Str(_))] => Err(QuarbError::parse(
                    "outline's numbering style is an option: outline(:depth; ::lemma; --style=\"1.\")",
                )),
                [] | [_] | [_, _] => Ok(()),
                _ => Err(QuarbError::parse(
                    "outline takes a level and an optional text, then the numbering style as an \
                     option: outline(:depth; ::lemma), outline(:depth; --style=\"1.\")",
                )),
            }
        }
        // `zscore([key]; [--sample])` — the switch selects the n − 1
        // spread (draft 164; the positional word is retired), an
        // expression partitions the standardizing.
        "zscore" => {
            let operands: Vec<&Arg> = call
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Opt { .. }))
                .collect();
            if operands
                .iter()
                .any(|a| matches!(a, Arg::Lit(Value::Str(s)) if s == "sample"))
            {
                return Err(QuarbError::parse(
                    "'sample' is an option: write zscore(--sample), zscore(key; --sample)",
                ));
            }
            let ok = match operands.as_slice() {
                [] => true,
                [Arg::Expr(_)] => true,
                _ => false,
            };
            if ok {
                Ok(())
            } else {
                Err(QuarbError::parse(
                    "zscore takes a partition key and the switch --sample: \
                     zscore, zscore($.w), zscore(--sample), zscore($.w; --sample)",
                ))
            }
        }
        _ => Ok(()),
    }
}

/// Check the statistics round's argument shapes wherever a call is
/// parsed (`|`, `@|`, the operand form): the dispersion measures
/// take an optional leading topic field and then only
/// the word `sample`; the association aggregates take exactly two
/// value expressions.
fn validate_stat_args(call: &FnCall) -> Result<()> {
    match call.name.as_str() {
        "std" | "var" => {
            // The positional word is retired (draft 164): the n − 1
            // spread is the switch; the field to reduce is `--of`.
            if call
                .args
                .iter()
                .any(|a| matches!(a, Arg::Lit(Value::Str(s)) if s == "sample"))
            {
                return Err(QuarbError::parse(format!(
                    "'sample' is an option: write {0}(--sample)",
                    call.name
                )));
            }
            // An operand is the operand bound's to judge, as any
            // reducer's is (0.79; AS201, the count): one is the
            // measure's input, `| std(:x)` being `| :x | std` and
            // `@| var(::x)` reading `::x` on each member, and the
            // call form stands in a value position as `sum(:x)`
            // does. Until then the measures refused every operand
            // here, in every position.
            Ok(())
        }
        // `copy` — the output to the clipboard (spec: Output
        // Commands, The clipboard): no operand, no option; the tool
        // that prints applies it, so it stands last.
        "copy" => {
            if call.args.is_empty() {
                Ok(())
            } else {
                Err(QuarbError::parse(
                    "copy takes no operand and no option: it copies the output exactly as it would have printed ('… @| json | copy')",
                ))
            }
        }
        // `encoding(LABEL)` — the output boundary: one label the
        // Encoding Standard knows. The command stands last; the tool
        // that prints applies it (the engine has no byte value).
        "encoding" => match call.args.as_slice() {
            [Arg::Lit(Value::Str(label))] => {
                if crate::value::encoding::encoding_for_label(label).is_some() {
                    Ok(())
                } else {
                    Err(QuarbError::parse(format!(
                        "encoding: unknown label {label:?} (labels are the Encoding \
                         Standard's: utf-8, windows-1251, koi8-r, iso-8859-2, …)"
                    )))
                }
            }
            _ => Err(QuarbError::parse(
                "encoding takes one label: encoding(windows-1251)",
            )),
        },
        "corr" | "spearman" | "cosine" | "delta" | "dp" | "kappa" | "precision" | "recall"
        | "f1" => {
            if matches!(call.args.as_slice(), [Arg::Expr(_), Arg::Expr(_)]) {
                Ok(())
            } else {
                Err(QuarbError::parse(format!(
                    "{0} needs two value-expression keys: {0}(:a; :b), {0}(::x; ::y)",
                    call.name
                )))
            }
        }
        _ => Ok(()),
    }
}

/// The reach a lexed sibling-family selector carries.
fn reach_of(selector: char) -> Reach {
    match selector {
        '?' => Reach::Proximal,
        '!' => Reach::Distal,
        _ => Reach::All,
    }
}

/// The one-line reason of a regex compile error: the library's
/// message spans lines with the pattern and a caret; the last line
/// names the construct ("look-around … is not supported").
/// What to say of a regex literal that is a path the lexer took for
/// one: `(/rack[::name == (/1/)] | count)` reads as a regex from
/// `(/` to the first `/)`, the one that closes the regex written
/// inside, and what was refused then named a regex's fault or a
/// missing command (lang's request of 2026-11-29: "a reader ... gets
/// a regex error that names the wrong thing"). The sign of it is a
/// regex's opener inside the body.
fn swallowed_path(pat: &str) -> Option<String> {
    if !pat.contains("(/") {
        return None;
    }
    let head: String = pat
        .chars()
        .take_while(|c| !matches!(c, '[' | ' ' | '|'))
        .take(24)
        .collect();
    Some(format!(
        "'(/{head}…' is read as a regex literal, from '(/' to the first '/)', which is the one \
         that closes the regex written inside it: a path that opens a parenthesis takes a space \
         after the parenthesis, '( /{head}…'"
    ))
}

fn regex_reason(e: &regex::Error) -> String {
    let text = e.to_string();
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    last.trim().trim_start_matches("error: ").to_string()
}

/// An identifier-shaped word: a letter or `_` first, then letters,
/// digits and `_`.
fn is_word(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Interpret a name token as a predicate literal. A quoted name is
/// always a string; a bare name is a number, `true`/`false`/`null`, or
/// else a string.
pub(crate) fn literal_value(
    text: &str,
    quoted: bool,
    scale: &dyn Fn(&str) -> Option<(f64, String)>,
) -> Value {
    if quoted {
        return Value::Str(text.to_string());
    }
    // `5_km`, `12_EUR/kg` — the quantity literal (spec: Physical
    // Quantities), read with the source's units; a pure-time unit
    // is a Duration; a unit nothing reads leaves the text.
    if crate::syntax::lexer::is_quantity_head(text) {
        if let Some((value, base, wv, wu)) =
            crate::value::quantity::parse_unit_text_with(text, scale)
        {
            return Value::Quantity {
                value,
                base,
                written: Some((wv, wu.into())),
                glued: false,
            };
        }
        let glued = text.replacen('_', "", 1);
        if let Some((secs, nanos)) = Value::Str(glued.clone())
            .durational_reading()
            .or_else(|| crate::temporal::span_from_units(&glued, scale))
        {
            return Value::seconds(secs, nanos);
        }
        return Value::Str(text.to_string());
    }
    match text {
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        "null" => return Value::Null,
        // the float literals a printed value reads back as (spec:
        // Numbers, draft 166)
        "nan" => return Value::Float(f64::NAN),
        "inf" => return Value::Float(f64::INFINITY),
        "-inf" => return Value::Float(f64::NEG_INFINITY),
        _ => {}
    }
    // A date written bare at reduced precision is the period it
    // writes (the user's ruling of 2026-11-29, relayed by lang:
    // "agreed"): a year with its dash, `2025-`, a year and a month,
    // `2025-10`, a date and an hour, `2025-10-31T10`. It was a text,
    // which a comparison beside another text read as a period all
    // the same; two texts compare as texts now, so the query's own
    // literal says what it is, as a full date written bare is the
    // instant: `"2025-10-31" <<= 2025-10` holds by the typed side.
    if text.len() >= 5
        && text.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && text.as_bytes()[4] == b'-'
        && crate::temporal::parse_iso(text).is_none()
        && let Some(period) = Value::Str(text.to_string()).calendar_reading()
    {
        return Value::Period {
            start: period.start,
            grain: period.grain,
            calendar: period.calendar,
        };
    }
    // an ISO date or instant written bare is the instant literal
    // (spec: Numbers, draft 166: a literal of any kind)
    if text.len() >= 10
        && text.as_bytes()[4] == b'-'
        && let Some((secs, nanos, offset_min)) = crate::temporal::parse_iso(text)
    {
        return Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        };
    }
    if let Some(norm) = numeric_text(text) {
        if let Ok(n) = norm.parse::<i64>() {
            return Value::Int(n);
        }
        if let Ok(f) = norm.parse::<f64>()
            && f.is_finite()
        {
            return Value::Float(f);
        }
    }
    if let Ok(n) = text.parse::<i64>() {
        return Value::Int(n);
    }
    // The float reading is for digits only: Rust's f64 parser also
    // accepts the words `inf` / `infinity` / `NaN`, but a bare word
    // is a string literal here (`[::status = inf]` compares text).
    if text.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+' || c == '.')
        && let Ok(f) = text.parse::<f64>()
        && f.is_finite()
    {
        return Value::Float(f);
    }
    // A GLUED LITERAL (spec: Glued literals; the user's ruling of
    // 2026-11-29, relayed by lang: "agreed on both. Note that the
    // first one applies only on built in units, not custom units"):
    // a bare word that glues a magnitude to a built-in unit is the
    // value it writes, where it is written, and its text is as
    // written. It was a text that arithmetic alone read, and a
    // comparison of two texts read both; with two texts compared as
    // texts, `[::took > 2h]` needs the literal to say what it is. A
    // unit a source declares makes no glued literal (`3U` is the
    // text it spells; its quantity is written `3_U`): the built-in
    // table alone is asked, never `scale`.
    if text.starts_with(|c: char| c.is_ascii_digit()) && !text.contains(|c: char| c.is_whitespace())
    {
        if let Some((value, base, wv, wu)) =
            crate::value::quantity::parse_unit_text_with(text, &|e| {
                crate::value::quantity::scale_expr(e)
            })
            // (a calendar offset is a whole number of months or
            // years: `1.5y` makes no literal and stays the text)
            .filter(|(_, base, wv, _)| {
                base != crate::value::quantity::CALENDAR_BASE || wv.fract() == 0.0
            })
        {
            return Value::Quantity {
                value,
                base,
                written: Some((wv, wu.into())),
                glued: true,
            };
        }
        // a span of several units, `5d3h`, has no one unit to stay
        // glued to: the duration, which prints as a computed span
        if let Some((secs, nanos)) = crate::temporal::parse_span(text) {
            return Value::seconds(secs, nanos);
        }
    }
    Value::Str(text.to_string())
}

/// A number's text in the parser's form: `_` group separators
/// stripped (they stand only between digits) and the decimal comma
/// read as the decimal point — `1_000,5` is `1000.5`. `None` when
/// the text is not shaped as a number this way.
fn numeric_text(text: &str) -> Option<String> {
    let body = text.strip_prefix('-').unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    if text.starts_with('-') {
        out.push('-');
    }
    let mut seen_point = false;
    let chars: Vec<char> = body.chars().collect();
    if chars.first().is_none_or(|c| !c.is_ascii_digit()) {
        return None;
    }
    for (k, &c) in chars.iter().enumerate() {
        match c {
            d if d.is_ascii_digit() => out.push(d),
            '_' => {
                let between = k > 0
                    && chars[k - 1].is_ascii_digit()
                    && chars.get(k + 1).is_some_and(|n| n.is_ascii_digit());
                if !between {
                    return None;
                }
            }
            '.' | ',' => {
                if seen_point || !chars.get(k + 1).is_some_and(|n| n.is_ascii_digit()) {
                    return None;
                }
                seen_point = true;
                out.push('.');
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Whether `tok` begins a projection (ending the navigation part).
/// The adapter rung with a core key is refused: the core names are
/// reserved on the adapter level (spec: Metadata, draft 157), so an
/// old `:::name` points at `:name` instead of reading metadata.
fn adapter_key(key: String, value_side: bool) -> Result<Projection> {
    // `:::index` is a table's labels and `:::name` its header's name
    // (draft 166), value-side forms: the guard that points a core
    // property back to `:` does not fire on them after a pipe (nor
    // glued to a value, which never reaches it)
    if crate::syntax::ast::CORE_KEYS.contains(&key.as_str())
        && !(value_side && matches!(key.as_str(), "index" | "name"))
    {
        return Err(QuarbError::parse(format!(
            "':::{key}' is the adapter metadata, and '{key}' is a core property: write ':{key}' (the ladder counts from the core: ':name', '::p', ':::k')"
        )));
    }
    Ok(Projection::AdapterMeta(key))
}

fn is_projection_start(tok: &Token) -> bool {
    matches!(tok, Token::ColonColon | Token::ColonColonColon)
}

/// Build a [`Matcher`] from a name token. A quoted name is always a
/// literal; a bare name containing `*` is a glob.
pub(crate) fn matcher_for(text: &str, quoted: bool) -> Result<Matcher> {
    if quoted {
        return Ok(Matcher::Name(text.to_string()));
    }
    if text == "*" {
        return Ok(Matcher::Any);
    }
    if text.contains('*') {
        let glob =
            Glob::new(text).map_err(|e| QuarbError::parse(format!("bad glob '{text}': {e}")))?;
        return Ok(Matcher::Glob(glob.compile_matcher()));
    }
    Ok(Matcher::Name(text.to_string()))
}

/// Replace `$param` operands with the invocation's argument forms,
/// recursively through a cloned fragment body.
/// Parameter substitution maps: `outer` applies outside
/// interpolation holes, `hole` inside them. A template fragment
/// passes the same map for both (its holes evaluate the argument
/// form per thread at run time); a macro binds the argument *form*
/// outside holes and its *text* (literals: their value) inside —
/// a hole is where syntax becomes text.
struct Subst<'a> {
    outer: &'a HashMap<String, Operand>,
    hole: &'a HashMap<String, Operand>,
}

fn subst_query(q: &mut Query, map: &Subst<'_>) {
    for corr in &mut q.correlations {
        subst_query(corr, map);
    }
    let mut trailing: Vec<Command> = Vec::new();
    for b in &mut q.branches {
        if let Anchor::Id(op) = &mut b.anchor {
            subst_operand(op, map);
        }
        if let Some(cmds) = subst_branch(b, map) {
            trailing.extend(cmds);
        }
        // what the branch reads after its projection: a parameter
        // written there stayed a parameter and reached the run
        subst_commands(&mut b.fields, map);
    }
    // a quarq that ended a head branch: its commands head the
    // pipeline (`/row $then | ::x` is `/row | <then> | ::x`)
    if !trailing.is_empty() {
        trailing.extend(std::mem::take(&mut q.pipeline));
        q.pipeline = trailing;
    }
    subst_commands(&mut q.pipeline, map);
}

/// A branch substituted: its elements as such, and a parameter
/// standing in it replaced by the argument's form — a relative
/// path's steps and projection continue the walk; a quarq ends it,
/// and its commands are answered for the caller to run after the
/// branch. A parameter whose argument is neither stays, for the
/// caller to refuse.
fn subst_branch(b: &mut Branch, map: &Subst<'_>) -> Option<Vec<Command>> {
    let mut out: Vec<PathElem> = Vec::with_capacity(b.steps.len());
    let mut trailing: Option<Vec<Command>> = None;
    for mut elem in std::mem::take(&mut b.steps) {
        if let PathElem::Param(p) = &elem {
            match map.outer.get(p) {
                Some(Operand::Rel {
                    steps,
                    projection,
                    anchor: Anchor::Current,
                }) => {
                    out.extend(steps.iter().cloned());
                    if projection.is_some() {
                        b.projection = projection.clone();
                    }
                    continue;
                }
                Some(Operand::Lit(Value::Quarq(q))) => {
                    trailing
                        .get_or_insert_with(Vec::new)
                        .extend(q.body.iter().cloned());
                    continue;
                }
                _ => {}
            }
        }
        subst_elem(&mut elem, map);
        out.push(elem);
    }
    b.steps = out;
    trailing
}

/// A quarq's body substituted (a def's parameters are spliced into
/// it as into any body) and the literal rebuilt; a template keeps
/// its holes, their expressions substituted too.
fn subst_quarq(q: &crate::value::Quarq, map: &Subst<'_>) -> Value {
    let mut body = (*q.body).clone();
    subst_commands(&mut body, map);
    let mut holes = (*q.holes).clone();
    for h in &mut holes {
        subst_operand(&mut h.expr, map);
    }
    if holes.is_empty() {
        quarq_literal(body)
    } else {
        Value::quarq_template(body, holes)
    }
}

/// A command sequence substituted: every command as such, and a
/// parameter standing in command position replaced by the commands
/// of the quarq its argument holds (a parameter whose argument is
/// no quarq stays, for the caller to refuse).
fn subst_commands(commands: &mut Vec<Command>, map: &Subst<'_>) {
    let mut out: Vec<Command> = Vec::with_capacity(commands.len());
    for mut command in std::mem::take(commands) {
        // a quarq ending a step's branch: the step, then its commands
        if let Command::Nav(b) = &mut command
            && let Some(cmds) = subst_branch(b, map)
        {
            subst_command(&mut command, map);
            out.push(command);
            out.extend(cmds);
            continue;
        }
        if let Command::Param { name, agg } = &command
            && let Some(Operand::Lit(Value::Quarq(q))) = map.outer.get(name)
        {
            if *agg {
                // `@| $agg` with `q(count)`: the one command the quarq
                // holds, as the aggregate; a quarq holding more keeps
                // the parameter for the refusal
                match q.body.as_slice() {
                    [Command::Func(call)] => out.push(Command::Agg(call.clone())),
                    [Command::Expr(e)] => out.push(Command::AggExpr(e.clone())),
                    [Command::Agg(_) | Command::AggExpr(_) | Command::AggPush { .. }] => {
                        out.extend(q.body.iter().cloned())
                    }
                    _ => out.push(command),
                }
            } else {
                out.extend(q.body.iter().cloned());
            }
            continue;
        }
        subst_command(&mut command, map);
        out.push(command);
    }
    *commands = out;
}

fn subst_elem(elem: &mut PathElem, map: &Subst<'_>) {
    match elem {
        PathElem::Param(_) => {}
        PathElem::Hole(h) => subst_operand(&mut h.expr, map),
        PathElem::Mark(_) => {}
        PathElem::Step(step) => subst_step(step, map),
        PathElem::Group(group) => {
            for alt in &mut group.alts {
                for elem in alt {
                    subst_elem(elem, map);
                }
            }
            for pred in &mut group.predicates {
                if let Predicate::Expr(e) = pred {
                    subst_pred_expr(e, map);
                }
            }
        }
        PathElem::Push { body, .. } => match body {
            PushBody::Query(q) => subst_query(q, map),
            PushBody::Expr(e) => subst_operand(e, map),
        },
    }
}

fn subst_step(step: &mut Step, map: &Subst<'_>) {
    for pred in &mut step.predicates {
        if let Predicate::Expr(e) = pred {
            subst_pred_expr(e, map);
        }
    }
}

/// Whether a command's answer after `@|` is one value, inside which a
/// bracket written after it reads (ruling 2026-11-21): the
/// inventory's typed column says so. A reduction answers one (`list
/// → int`, `list(record) → table`); the commands that hand the
/// context back, reordered, filtered or spread (`list(T) → list(T)`,
/// `text → text…`, kind `thread`), answer threads, and a command with
/// any such signature is taken as one of them. The sigils build one
/// value from the context, and a library's or an environment's
/// command, which the inventory does not type, runs once and is
/// taken as one.
fn reduces_to_one_value(name: &str) -> bool {
    if matches!(name, "#" | "%" | "@" | "rec" | "record")
        || crate::syntax::registry::split_env(name).is_some()
    {
        return true;
    }
    let Some(entry) = crate::syntax::man::row(name) else {
        return true;
    };
    entry.kind != "thread"
        && !entry
            .typed
            .split(';')
            .filter_map(|signature| signature.split('→').nth(1))
            .map(str::trim)
            .any(|answer| answer.starts_with("list") || answer.contains('…'))
}

/// What a bracket is written on, without a pipe, after this command
/// (see `Parser::before_pipe`): a command that answers one value, a
/// navigation's projection, a held value read alone.
fn bracket_base(command: &Command) -> Option<String> {
    use crate::syntax::unparse;
    // a command as it is written, without its pipe: the call's own
    // form spelled `%(a = 1)` as `rec("a"; 1)` and `s/a/b/` as
    // `s("a"; "b"; "")`, neither of them a spelling that is read
    let written = |command: &Command| {
        let text = unparse::command(command);
        text.strip_prefix("@|")
            .or_else(|| text.strip_prefix('|'))
            .unwrap_or(&text)
            .trim_start()
            .to_string()
    };
    match command {
        Command::Func(call) if call.name != "[]" => Some(written(command)),
        Command::Agg(call) if reduces_to_one_value(&call.name) => Some(written(command)),
        Command::Nav(b) => b.projection.as_ref().map(unparse::projection),
        Command::Expr(
            o @ (Operand::Recall(_)
            | Operand::Field { .. }
            | Operand::Index { .. }
            | Operand::LabelIndex { .. }
            | Operand::Rel {
                projection: Some(_),
                ..
            }),
        ) => Some(unparse::operand_text(o)),
        _ => None,
    }
}

/// What a bracket reads inside, where it is written on a pipe whose
/// last command always spreads one value into several (`words`,
/// `split`: every signature of the inventory answers `…`): the list
/// of what it spread, of one item too. Left to the gathering of
/// several values, `words[1]` was the first word of a text of two
/// words and a refusal on a text of one ("a string is not indexed").
/// The list literal gathers every value its item yields, so the
/// command's answer stands as its one item.
fn spread_as_list(o: Operand) -> Operand {
    match &o {
        Operand::Piped { commands, .. }
            if matches!(commands.last(), Some(Command::Func(call))
                if crate::syntax::man::always_spreads(&call.name)) =>
        {
            Operand::List(vec![o])
        }
        _ => o,
    }
}

/// The bracket of a read of the topic (`$_[..3]`, `$_[[x]]`) as it
/// is written: `[..3]`, `[[x]]`.
fn bracket_text(read: &Operand) -> String {
    let text = crate::syntax::unparse::operand_text(read);
    text.strip_prefix("$_").unwrap_or(&text).to_string()
}

/// The columns a row fold's selector names (spec: Table
/// Construction, "The fold over the rows"), and a windowed read's
/// (`read`), which names them as the fold's does: `:k`, several
/// separated by `;`, each as a read names a column, a name that is
/// no word quoted and an ordinal on a headerless table. It names
/// columns and nothing more: a regula is refused naming the form
/// that partitions threads, and an expression naming the column it
/// is made first.
fn selector_columns(text: &str, read: bool) -> Result<Vec<String>> {
    let no_column = |item: &str| {
        QuarbError::parse(match read {
            true => format!(
                "'{item}' is no column: a windowed read's selector names columns, \
                 ':c@{{:a; :b}}', and a key that is computed is made a column first, \
                 't:#(:*; k = (…))'"
            ),
            false => format!(
                "'{item}' is no column: the selector of the fold over the rows names columns, \
                 '|{{:a; :b}}', and a key that is computed is made a column first, \
                 't:#(:*; k = (…)) |{{:k}} count'"
            ),
        })
    };
    // the items, split at the semicolons outside a quoted name
    let mut items: Vec<String> = vec![String::new()];
    let (mut quoted, mut escaped) = (false, false);
    for c in text.chars() {
        let last = items.last_mut().expect("one item at least");
        match c {
            _ if escaped => {
                escaped = false;
                last.push(c);
            }
            '\\' if quoted => {
                escaped = true;
                last.push(c);
            }
            '"' => {
                quoted = !quoted;
                last.push(c);
            }
            ';' if !quoted => items.push(String::new()),
            _ => last.push(c),
        }
    }
    let mut keys: Vec<String> = Vec::new();
    for item in &items {
        let item = item.trim();
        if item.starts_with('.') {
            return Err(QuarbError::parse(match read {
                true => format!(
                    "'{item}' is a regula, and a regula partitions the threads of the context, \
                     in a windowed push ('.n@{{{}}}(body)'): a windowed read partitions the \
                     rows of its table by a column, ':c@{{:k}}'",
                    text.trim()
                ),
                false => format!(
                    "'{item}' is a regula, and a regula partitions the threads of the context: \
                     '@|{{{}}}' (the plain pipe's braces partition the rows of a table by a \
                     column, '|{{:k}}')",
                    text.trim()
                ),
            }));
        }
        let Some(name) = item.strip_prefix(':') else {
            return Err(no_column(item));
        };
        // (the list sigil before a quoted name, `:@"my tags"`: the
        // key keeps it, as the bare form's does)
        let (sigil, written) = match name.strip_prefix('@') {
            Some(rest) if rest.starts_with('"') => ("@", rest),
            _ => ("", name),
        };
        let key = match written.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            Some(inner) if !inner.is_empty() => {
                let mut out = String::from(sigil);
                let mut chars = inner.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => return Err(no_column(item)),
                        _ => out.push(c),
                    }
                }
                out
            }
            Some(_) => return Err(no_column(item)),
            None if !name.is_empty()
                && name != "*"
                && !name.starts_with(':')
                && name.chars().all(crate::syntax::lexer::is_name_char) =>
            {
                name.to_string()
            }
            // a list column by its projector, `:@tags` (spec: The
            // Table, "List columns": it "keys a fold by the whole
            // list"); the key keeps its sigil, which says the column
            // is one of lists
            None if crate::syntax::ast::list_read_key(name)
                .is_some_and(crate::syntax::ast::bare_after_list_sigil) =>
            {
                name.to_string()
            }
            None => return Err(no_column(item)),
        };
        // a column named twice is the key once
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The command a fold selector heads, wrapped: the one command the
/// `@|` branch pushed after the selector was read.
fn wrap_fold(pipeline: &mut Vec<Command>, before: usize, fold: Option<Vec<RegRef>>) {
    if let Some(regs) = fold
        && pipeline.len() == before + 1
    {
        let command = pipeline.pop().expect("one command pushed");
        pipeline.push(Command::Fold {
            regs,
            command: Box::new(command),
        });
    }
}

fn subst_command(command: &mut Command, map: &Subst<'_>) {
    match command {
        Command::SessionPush(_) => {}
        Command::Hole { hole, .. } => subst_operand(&mut hole.expr, map),
        Command::Func(call) | Command::Agg(call) => {
            for arg in &mut call.args {
                match arg {
                    Arg::Expr(e) => {
                        let was_param = matches!(e, Operand::Param(_));
                        subst_operand(e, map);
                        // a parameter bound to a literal stands as the
                        // literal argument the parser reads written
                        // (`first($n)` → `first(3)`, `first($r)` →
                        // `first(2..3)`): the form where the form
                        // stands (spec: Fragments)
                        if was_param && let Some(folded) = literal_arg(e) {
                            *arg = folded;
                        }
                    }
                    Arg::Opt { value: Some(e), .. } => subst_operand(e, map),
                    Arg::Hole(h) => subst_operand(&mut h.expr, map),
                    // `syntax:compare(">"; q($col); …)` — a quarq held
                    // as an argument takes the parameters as a body
                    Arg::Lit(Value::Quarq(q)) => *arg = Arg::Lit(subst_quarq(q, map)),
                    _ => {}
                }
            }
        }
        Command::RecordWith(call) | Command::RecordPush { call, .. } => {
            for arg in &mut call.args {
                match arg {
                    Arg::Expr(e) | Arg::Opt { value: Some(e), .. } => subst_operand(e, map),
                    Arg::Hole(h) => subst_operand(&mut h.expr, map),
                    // `syntax:compare(">"; q($col); …)` — a quarq held
                    // as an argument takes the parameters as a body
                    Arg::Lit(Value::Quarq(q)) => *arg = Arg::Lit(subst_quarq(q, map)),
                    _ => {}
                }
            }
        }
        Command::Expr(e)
        | Command::AggExpr(e)
        | Command::ExprPush { expr: e, .. }
        | Command::AggPush {
            body: e,
            window: None,
            ..
        } => subst_operand(e, map),
        Command::AggPush {
            body: e,
            window: Some(w),
            ..
        } => {
            subst_operand(e, map);
            if let Some(cond) = &mut w.cond {
                subst_pred_expr(cond, map);
            }
        }
        Command::AggRecord { call, .. } => {
            for arg in &mut call.args {
                match arg {
                    Arg::Expr(e) | Arg::Opt { value: Some(e), .. } => subst_operand(e, map),
                    Arg::Hole(h) => subst_operand(&mut h.expr, map),
                    // `syntax:compare(">"; q($col); …)` — a quarq held
                    // as an argument takes the parameters as a body
                    Arg::Lit(Value::Quarq(q)) => *arg = Arg::Lit(subst_quarq(q, map)),
                    _ => {}
                }
            }
        }
        Command::Nav(b) => {
            if let Anchor::Id(op) = &mut b.anchor {
                subst_operand(op, map);
            }
            // (a quarq argument here is answered by subst_commands,
            // which sees the step in its sequence)
            subst_branch(b, map);
        }
        Command::Subcontext { body, .. } => subst_query(body, map),
        Command::Filter(e) => subst_pred_expr(e, map),
        Command::Select(Predicate::Expr(e)) => subst_pred_expr(e, map),
        Command::MapPipe(inner)
        | Command::Repeat { command: inner, .. }
        | Command::Attach { command: inner, .. }
        | Command::Fold { command: inner, .. }
        | Command::RowFold { command: inner, .. } => subst_command(inner, map),
        Command::Select(_)
        | Command::Push(_)
        | Command::FieldsPush
        | Command::Recall(_)
        | Command::Splice(_)
        | Command::SpliceAs { .. }
        | Command::Param { .. }
        | Command::AggRecall(_)
        | Command::Spread { .. } => {}
    }
}

fn subst_pred_expr(e: &mut PredExpr, map: &Subst<'_>) {
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => {
            subst_pred_expr(a, map);
            subst_pred_expr(b, map);
        }
        PredExpr::Not(a) => subst_pred_expr(a, map),
        PredExpr::Compare(l, _, r) => {
            subst_operand(l, map);
            subst_operand(r, map);
        }
        PredExpr::Chain(operands, _) => operands.iter_mut().for_each(|o| subst_operand(o, map)),
        PredExpr::Truthy(o) => subst_operand(o, map),
    }
}

/// The literal argument a bound scalar folds to, as the parser reads
/// it written: a scalar literal, or a closed integer range (`2..3`).
/// A quarq, a list, a projector and anything computed stay
/// expressions (a template fills where it is evaluated).
fn literal_arg(op: &Operand) -> Option<Arg> {
    match op {
        Operand::Lit(
            v @ (Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_) | Value::Null),
        ) => Some(Arg::Lit(v.clone())),
        Operand::Range {
            from: Some(from),
            to: Some(to),
            step: None,
        } => match (&**from, &**to) {
            (Operand::Lit(Value::Int(a)), Operand::Lit(Value::Int(b))) => {
                Some(Arg::Range(Some(*a), Some(*b)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The positional ranges with a parameter for a bound (`[..$n]`),
/// resolved against the invocation's arguments: a parameter bound to
/// an integer literal is that integer; anything else is refused
/// naming the parameter (spec: Fragments, call by name).
fn resolve_range_forms_query(
    q: &mut Query,
    name: &str,
    map: &HashMap<String, Operand>,
) -> Result<()> {
    for corr in &mut q.correlations {
        resolve_range_forms_query(corr, name, map)?;
    }
    for b in &mut q.branches {
        resolve_range_forms_elems(&mut b.steps, name, map)?;
        resolve_range_forms_commands(&mut b.fields, name, map)?;
    }
    resolve_range_forms_commands(&mut q.pipeline, name, map)
}

fn resolve_range_forms_elems(
    elems: &mut [PathElem],
    name: &str,
    map: &HashMap<String, Operand>,
) -> Result<()> {
    for elem in elems.iter_mut() {
        match elem {
            PathElem::Step(step) => {
                for p in &mut step.predicates {
                    resolve_range_form(p, name, map)?;
                    settle_bound_bracket(p, true);
                }
            }
            PathElem::Group(group) => {
                for alt in &mut group.alts {
                    resolve_range_forms_elems(alt, name, map)?;
                }
                for p in &mut group.predicates {
                    resolve_range_form(p, name, map)?;
                }
            }
            PathElem::Push {
                body: PushBody::Query(q),
                ..
            } => resolve_range_forms_query(q, name, map)?,
            _ => {}
        }
    }
    Ok(())
}

fn resolve_range_forms_commands(
    cmds: &mut [Command],
    name: &str,
    map: &HashMap<String, Operand>,
) -> Result<()> {
    for c in cmds.iter_mut() {
        resolve_range_forms_command(c, name, map)?;
    }
    Ok(())
}

fn resolve_range_forms_command(
    c: &mut Command,
    name: &str,
    map: &HashMap<String, Operand>,
) -> Result<()> {
    match c {
        Command::Select(p) => {
            resolve_range_form(p, name, map)?;
            settle_bound_bracket(p, false);
            Ok(())
        }
        // `| [$n]` bound to what looks at no node is the written
        // `| [2]`, `| [$.k]`: an ordinal after the plain pipe is
        // refused as the written one is, an expression of registers
        // is read per thread at the run
        Command::Filter(PredExpr::Truthy(op)) if node_free(op) => {
            if matches!(
                op,
                Operand::Lit(Value::Int(_) | Value::List(_)) | Operand::List(_)
            ) {
                let bracket = format!("[{}]", crate::syntax::unparse::operand_text(op));
                return Err(QuarbError::parse(format!(
                    "'&{name}' puts an ordinal predicate after the plain pipe ('| {bracket}'), where a \
                     bracket is a condition on the thread; the threads are selected after \
                     the aggregation pipe, '@| {bracket}'"
                )));
            }
            *c = Command::Func(FnCall {
                headless: false,
                name: "[]".into(),
                args: vec![Arg::Expr(op.clone())],
            });
            Ok(())
        }
        Command::Nav(b) => resolve_range_forms_elems(&mut b.steps, name, map),
        Command::Subcontext { body, .. } => resolve_range_forms_query(body, name, map),
        // `$| [$n]` bound is the slice `$| [2]` is
        Command::MapPipe(inner) if matches!(&**inner, Command::Filter(PredExpr::Truthy(op)) if node_free(op)) =>
        {
            if let Command::Filter(cond) = &**inner {
                let mut p = Predicate::Expr(cond.clone());
                settle_bound_bracket(&mut p, false);
                **inner = Command::Select(p);
            }
            Ok(())
        }
        Command::MapPipe(inner)
        | Command::Repeat { command: inner, .. }
        | Command::Attach { command: inner, .. }
        | Command::RowFold { command: inner, .. } => resolve_range_forms_command(inner, name, map),
        _ => Ok(()),
    }
}

/// A bracket whose parameter is bound reads as the written bracket
/// does (spec: Fragments, "a bound form stands wherever the written
/// form would stand"): `[$n]` bound to 2 is the ordinal `[2]`, and
/// bound to an expression of literals and registers the computed
/// ordinal `[$.k + 1]` is. A body's lone parameter parses as a
/// condition, the form being unknown there; until 0.73 it stayed one
/// when bound, so `&nth(2)` kept every thread while its expansion
/// printed `[2]`.
///
/// At a step the written rule has a second half (ruling 2026-11-23):
/// a number made of an ordinal word other than the bracket's own
/// picks by the bracket's own ordinal, `$ord`. A parameter inside
/// such a number (`/*[$THREAD + $n]`) left the bracket a condition,
/// true of every node, where the expansion printed picks one.
fn settle_bound_bracket(p: &mut Predicate, at_step: bool) {
    let Predicate::Expr(PredExpr::Truthy(op)) = p else {
        return;
    };
    if !computed_ordinal(op, at_step) {
        return;
    }
    *p = match op {
        Operand::Lit(Value::Int(n)) => Predicate::Index(*n),
        other => Predicate::Computed(other.clone()),
    };
}

/// A predicate fragment's brackets after a pipe, as the commands the
/// brackets written there are (ruling 2026-11-22: "@| &pred should
/// work exactly like pred's actual expansion in that position"). A
/// run of conditional predicates is the thread filter, one command as `[a][b]`
/// is: canonical after `@|`, the accepted spelling after `|`. One
/// ordinal predicate selects threads after `@|`; after `|` it is refused as
/// the written ordinal is, naming the invocation that selects. An
/// ordinal predicate beside other brackets is refused after either pipe, as
/// written (`@| [cond][n]`).
fn piped_brackets(
    name: &str,
    mut preds: Vec<Predicate>,
    map: &HashMap<String, Operand>,
    pipe: &str,
) -> Result<Vec<Command>> {
    let subst = Subst {
        outer: map,
        hole: map,
    };
    for p in &mut preds {
        if let Predicate::Expr(e) = p {
            subst_pred_expr(e, &subst);
        }
        resolve_range_form(p, name, map)?;
        settle_bound_bracket(p, false);
        // A predicate fragment's body is read as a step's brackets,
        // its site being unknown where it is defined, and a number
        // made of an ordinal word is a computed ordinal there. After
        // a pipe the same text is a condition, and what it picks by
        // is read where it stands (the bracket's own ordinal is the
        // pipe's): the form the parser gives it written here. Left an
        // ordinal, `@| &k` with `def &k: [$THREAD]` kept every
        // thread where the expansion printed is refused.
        if let Predicate::Computed(op) = p
            && !node_free(op)
            && !matches!(op, Operand::Hole(_))
        {
            *p = Predicate::Expr(PredExpr::Truthy(op.clone()));
        }
    }
    let written = preds
        .iter()
        .map(crate::syntax::unparse::predicate)
        .collect::<String>();
    let positions = preds
        .iter()
        .filter(|p| !matches!(p, Predicate::Expr(_)))
        .count();
    if positions > 0 && preds.len() > 1 {
        return Err(QuarbError::parse(format!(
            "the predicate fragment '&{name}' is an ordinal predicate beside other brackets \
             ('{written}'); after a pipe each selection is written after its own pipe, \
             '@| [cond] @| [n]'"
        )));
    }
    if positions == 1 {
        let p = preds.pop().expect("one");
        if pipe != "|" {
            return Ok(vec![Command::Select(p)]);
        }
        return match p {
            // as `| [$.pos]` is: read per thread at the run
            Predicate::Computed(op)
                if !matches!(
                    op,
                    Operand::Lit(Value::Int(_) | Value::List(_)) | Operand::List(_)
                ) =>
            {
                Ok(vec![Command::Func(FnCall {
                    headless: false,
                    name: "[]".into(),
                    args: vec![Arg::Expr(op)],
                })])
            }
            _ => Err(QuarbError::parse(format!(
                "the predicate fragment '&{name}' is an ordinal predicate ('{written}'), and after \
                 '|' a bracket is a condition on the thread; the threads are selected after \
                 the aggregation pipe: '@| &{name}'"
            ))),
        };
    }
    let mut conj: Option<PredExpr> = None;
    for p in preds {
        let Predicate::Expr(e) = p else {
            unreachable!("positions counted");
        };
        conj = Some(match conj {
            Some(prev) => PredExpr::And(Box::new(prev), Box::new(e)),
            None => e,
        });
    }
    let cond = conj.expect("a predicate body holds at least one predicate");
    Ok(vec![if pipe == "|" {
        Command::Filter(cond)
    } else {
        Command::Select(Predicate::Expr(cond))
    }])
}

fn resolve_range_form(p: &mut Predicate, name: &str, map: &HashMap<String, Operand>) -> Result<()> {
    let Predicate::RangeForm(a, b) = p else {
        return Ok(());
    };
    let bound = |b: &Bound| -> Result<Option<i64>> {
        match b {
            Bound::Open => Ok(None),
            Bound::Int(n) => Ok(Some(*n)),
            Bound::Param(param) => match map.get(param) {
                Some(Operand::Lit(Value::Int(n))) => Ok(Some(*n)),
                Some(other) => Err(QuarbError::parse(format!(
                    "parameter '${param}' of '&{name}' stands where a slice bound \
                     stands; it takes an integer, not '{}'",
                    crate::syntax::unparse::operand_text(other)
                ))),
                None => Err(QuarbError::parse(format!(
                    "parameter '${param}' of '&{name}' is not bound"
                ))),
            },
        }
    };
    let (from, to) = (bound(a)?, bound(b)?);
    *p = Predicate::Range(from, to, None);
    Ok(())
}

/// The record convention, checked again on a fragment's body once its
/// parameters are bound (`%(::title; $extra)`, `.k($key)`): the
/// bound form names its field as the written form would, or is
/// refused at the invocation. A visitor, since the record call may
/// sit inside an operand (`| %(:a; :b)` is the projector applied to
/// the topic, its call under the piped shape).
struct Revalidate(Option<QuarbError>);

impl visit::Visitor for Revalidate {
    fn call(&mut self, c: &FnCall) {
        if self.0.is_none() {
            let checked = validate_record(c);
            if let Err(e) = checked {
                self.0 = Some(e);
            }
        }
        visit::walk_call(self, c);
    }
}

fn revalidate_records_query(q: &Query) -> Result<()> {
    let mut v = Revalidate(None);
    v.query(q);
    v.0.map_or(Ok(()), Err)
}

fn revalidate_records_commands(cmds: &[Command]) -> Result<()> {
    let mut v = Revalidate(None);
    for c in cmds {
        v.command(c);
    }
    v.0.map_or(Ok(()), Err)
}

/// Whether a condition holds a fragment's parameter.
fn holds_param(c: &PredExpr) -> bool {
    struct Has(bool);
    impl visit::Visitor for Has {
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Param(_) => self.0 = true,
                _ => visit::walk_operand(self, o),
            }
        }
    }
    let mut v = Has(false);
    visit::Visitor::pred(&mut v, c);
    v.0
}

/// The expressions a value index holds: a position expression, a
/// condition, and the specs of a list of ordinals.
fn subst_index(spec: &mut IndexSpec, map: &Subst<'_>) {
    match spec {
        IndexSpec::Expr(e) => subst_operand(e, map),
        IndexSpec::Cond(c) => {
            // A parameter in the brackets made them a condition, a
            // parameter being no literal yet. What they hold once it
            // is bound is read as it would be written there: an
            // ordinal, an ordinal list, a regula or arithmetic over
            // them and the thread's counts (`[2]`, `[@(2; 3)]`,
            // `[$.pos]`, `[$.k + 1]`), and a condition otherwise. (A
            // parameter standing alone was settled, one inside an
            // expression was not: `v[$n + 1]` bound to 1 kept every
            // item where `v[1 + 1]` is the second.)
            let held = holds_param(c);
            subst_pred_expr(c, map);
            if held
                && let PredExpr::Truthy(op) = &**c
                && position_expr(op)
            {
                *spec = IndexSpec::Expr(Box::new(op.clone()));
            }
        }
        IndexSpec::List(items) | IndexSpec::Coords(items) => {
            for i in items {
                subst_index(i, map);
            }
        }
        IndexSpec::At(_) | IndexSpec::Range(..) | IndexSpec::Name(_) | IndexSpec::Unit(_) => {}
    }
}

fn subst_operand(o: &mut Operand, map: &Subst<'_>) {
    match o {
        // A pattern literal holds no operands: nothing to splice.
        Operand::Pattern(_) => {}
        // A quarq's body is source: a def's parameters are spliced
        // into it as into any body, and the literal is rebuilt.
        Operand::Lit(Value::Quarq(q)) => {
            *o = Operand::Lit(subst_quarq(q, map));
        }
        // an expansion's expression takes the parameters as any
        // operand does
        Operand::Apply { base, .. } => subst_operand(base, map),
        Operand::Hole(h) => subst_operand(&mut h.expr, map),
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => {
            subst_operand(scrutinee, map);
            for (test, _, result) in arms {
                subst_operand(test, map);
                subst_operand(result, map);
            }
            subst_operand(other, map);
        }
        Operand::Param(name) => {
            if let Some(arg) = map.outer.get(name) {
                *o = arg.clone();
            }
        }
        Operand::Rel { steps, anchor, .. } => {
            if let Anchor::Id(op) = anchor {
                subst_operand(op, map);
            }
            for elem in steps {
                subst_elem(elem, map);
            }
        }
        Operand::Ctx { steps, .. } => {
            for elem in steps {
                subst_elem(elem, map);
            }
        }
        Operand::Arith { left, right, .. } | Operand::Concat { left, right, .. } => {
            subst_operand(left, map);
            subst_operand(right, map);
        }
        Operand::Row(items) => {
            for (_, i) in items {
                subst_operand(i, map);
            }
        }
        Operand::Neg(inner)
        | Operand::Not(inner, _)
        | Operand::Doubled { inner, .. }
        | Operand::Desc(inner)
        | Operand::Gathered(inner)
        | Operand::Deref(inner)
        | Operand::Spread(inner) => subst_operand(inner, map),
        Operand::Through { base, .. } => subst_operand(base, map),
        Operand::Projected { base, shape } => {
            subst_operand(base, map);
            match shape {
                ProjShape::Value(v) | ProjShape::Key { key: v, .. } => subst_operand(v, map),
                ProjShape::Columns { items, index, .. } => {
                    for (_, item) in items {
                        subst_operand(item, map);
                    }
                    if let Some(i) = index {
                        subst_operand(i, map);
                    }
                }
            }
        }
        Operand::Typed { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. }
        | Operand::InType { inner, .. } => subst_operand(inner, map),
        Operand::LabelIndex { base, labels } => {
            subst_operand(base, map);
            for l in labels {
                subst_operand(l, map);
            }
        }
        Operand::Field { base, .. } | Operand::ValueMeta { base, .. } => subst_operand(base, map),
        // the index's own expressions too: `@(10; 20; 30)[$n]` kept
        // its parameter, which then reached the evaluator and
        // answered `@()`
        Operand::Index { base, rows, cols } => {
            subst_operand(base, map);
            subst_index(rows, map);
            if let Some(c) = cols {
                subst_index(c, map);
            }
        }
        Operand::Coalesce { left, right } => {
            subst_operand(left, map);
            subst_operand(right, map);
        }
        Operand::PeerReg { at, .. } => {
            if let Some(at) = at {
                subst_operand(at, map)
            }
        }
        Operand::List(items) => {
            for item in items {
                subst_operand(item, map);
            }
        }
        Operand::RecordArray { rows, .. } => {
            for row in rows {
                for (_, i) in row {
                    subst_operand(i, map);
                }
            }
        }
        Operand::Range { from, to, step } => {
            for bound in [from, to, step].into_iter().flatten() {
                subst_operand(bound, map);
            }
        }
        Operand::Table { rows, .. } => {
            for row in rows {
                match row {
                    TableRow::List(items) => {
                        for i in items {
                            subst_operand(i, map);
                        }
                    }
                    TableRow::Record(items) => {
                        for (_, i) in items {
                            subst_operand(i, map);
                        }
                    }
                }
            }
        }
        Operand::NamedCaptures | Operand::MinusItem { .. } | Operand::WindowedRead { .. } => {}
        Operand::Group(e) => subst_pred_expr(e, map),
        Operand::Invoking(inner) | Operand::Position(inner) | Operand::Driver(inner) => {
            subst_operand(inner, map)
        }
        Operand::Interp(segs) => {
            let inside = Subst {
                outer: map.hole,
                hole: map.hole,
            };
            // (the sides of a bash operator hold a parameter as the
            // plain hole does: `"${col:-none}"` kept its parameter
            // unfilled, so the default always answered and `:?`
            // refused a value that was there)
            for seg in segs {
                match seg {
                    InterpSeg::Text(_) => {}
                    InterpSeg::Expr(e) | InterpSeg::Strict(e, _) => subst_operand(e, &inside),
                    InterpSeg::Default(e, d) => {
                        subst_operand(e, &inside);
                        subst_operand(d, &inside);
                    }
                }
            }
        }
        Operand::Piped { expr, commands }
        | Operand::RelRead {
            rel: expr,
            reads: commands,
        } => {
            subst_operand(expr, map);
            subst_commands(commands, map);
        }
        Operand::Cond { cond, then, other } => {
            subst_pred_expr(cond, map);
            subst_operand(then, map);
            subst_operand(other, map);
        }
        Operand::Lit(_)
        | Operand::Recall(_)
        | Operand::Topic
        | Operand::Cursor
        | Operand::Seed
        | Operand::ThreadOrdinal
        | Operand::GroupOrdinal
        | Operand::ThreadCount
        | Operand::GroupCount
        | Operand::LocalOrdinal
        | Operand::WalkFact { .. }
        | Operand::StepsTaken
        | Operand::Edge { .. }
        | Operand::Edges { .. }
        | Operand::Topics
        | Operand::Positions { .. }
        | Operand::Matrix { .. }
        | Operand::CtxTable
        | Operand::Capture(_)
        | Operand::Now => {}
    }
}

/// Enforce the driver-first placement of correlated references:
/// the first expression drives and cannot mention `$*k`; each
/// joined expression's ON clause (its final step's brackets) may
/// reference strictly earlier entries (and the driver as `$$…`);
/// the driver's pipeline reads any witness back.
/// The highest correlation context (`$*k`) a predicate expression
/// references, anywhere in it — nested bodies included.
pub(crate) fn max_ctx_pred_expr(e: &PredExpr) -> usize {
    let mut v = MaxCtx(0);
    v.pred(e);
    v.0
}

/// [`max_ctx_pred_expr`] over a path element.
fn max_ctx_elem(e: &PathElem) -> usize {
    let mut v = MaxCtx(0);
    v.elem(e);
    v.0
}

/// [`max_ctx_pred_expr`] over a pipeline command.
fn max_ctx_command(s: &Command) -> usize {
    let mut v = MaxCtx(0);
    v.command(s);
    v.0
}

/// The push names a query makes and the names it recalls (spec: The
/// Capsa, the recall of a name no push made — ruling 2026-11-04): a
/// name recalled anywhere in the expanded query that no push, mark or
/// attaching push in the query makes is a parse-time refusal, naming
/// the regulae that exist. Order-blind, since a recall may stand
/// before its push (a quarq applied late, an attached regula read
/// far from its push); a body sees the enclosing query's names; a
/// quarq literal's body is not walked (its names resolve where it is
/// applied); a record push or the fields push makes names the parser
/// cannot know, and turns the check off.
///
/// The ordinals are counted per side (ruling 2026-11-11: `$$.2`
/// with one mark is refused exactly as `$.2` with one value is).
/// Each count is an upper bound: a dot after a pipe pushes whichever
/// face the topic has, which the parser cannot know, so it counts
/// toward both. A side stands unchecked where its count is not the
/// parser's to know: a push that may run more than once (a repeated
/// group, a quantified push, `map`), and on the node side a query
/// that moves references as values, since a reference pushed again
/// is a mark no push form shows (see [`makes_reference`]).
#[derive(Default)]
struct PushNames {
    pushed: Vec<String>,
    /// Every push that pushes on the value side, named or not (a
    /// mark marks a node and takes no value position).
    values: usize,
    /// A value push stands where it may run more than once.
    values_unknown: bool,
    recalled: Vec<String>,
    /// The ordinals recalled (`$.N`, `$.-N`, `$.`, the fold's
    /// `{.N}`): each must stand within the value regulae the query
    /// pushes (ruling 2026-11-04: an ordinal past the thread refuses).
    positions: Vec<RegRef>,
    /// Every push that may file a node: a path mark, a dot after a
    /// pipe, a push whose whole body is one reference (`.t($$_)`).
    marks: usize,
    /// The node side's count is not the parser's to know.
    marks_unknown: bool,
    /// The mark ordinals read (`$$.N`, `$$.-N`, `$$.`), spelled as
    /// the value side's are.
    mark_positions: Vec<RegRef>,
    /// The names a reference may stand under (the marks, and the
    /// pushes of one reference): a recall of one reads a reference.
    mark_names: Vec<String>,
    /// The names read as marks (`$$.name`, `((@name))`).
    mark_reads: Vec<String>,
    /// The names a push pushes a value under, as far as the parser
    /// can tell (a body with no reference in it), and the names a
    /// push may file a node under (a mark, a dot after a pipe, a
    /// body the parser cannot see through): a name of the first
    /// kind alone, read as a mark, holds no node (ruling
    /// 2026-11-11).
    value_names: Vec<String>,
    node_names: Vec<String>,
    /// How many references have stood as values so far.
    makers: usize,
    /// A reference has stood as a value by this point of the walk:
    /// a push after it may file that reference, or a list of them.
    reference_moved: bool,
    /// ... anywhere in the query, and a push stands in a quarq's
    /// body, which runs where it is applied: no order to go by.
    any_reference: bool,
    quarq_files: bool,
    /// Inside a push's body; inside a construct that may repeat.
    in_push: usize,
    in_repeat: usize,
    /// The body of the push being walked when it is one reference:
    /// counted as that push's mark, not as a reference moved.
    whole: Option<*const Operand>,
    dynamic: bool,
    /// Inside a quarq literal's body: its pushes count (they land in
    /// the applying thread), its recalls do not (they resolve where
    /// it is applied).
    in_quarq: bool,
}

impl PushNames {
    fn quarq_body(&mut self, q: &crate::value::Quarq) {
        let saved = self.in_quarq;
        self.in_quarq = true;
        for c in q.body.iter() {
            self.command(c);
        }
        self.in_quarq = saved;
    }
    fn push(&mut self, name: &Option<String>) {
        if let Some(n) = name {
            self.pushed.push(n.clone());
        }
        self.value();
    }
    /// One more value regula.
    fn value(&mut self) {
        self.values += 1;
        if self.in_repeat > 0 {
            self.values_unknown = true;
        }
    }
    fn mark(&mut self, name: &Option<String>) {
        if let Some(n) = name {
            self.pushed.push(n.clone());
        }
        self.node();
    }
    /// One more regula that may hold a node.
    fn node(&mut self) {
        self.marks += 1;
        if self.in_repeat > 0 {
            self.marks_unknown = true;
        }
    }
    /// A push pushes a value the parser cannot see through: where a
    /// reference has stood as a value before it, it may be pushing
    /// that reference, or a list of them.
    fn pushes_value(&mut self) {
        if self.reference_moved {
            self.marks_unknown = true;
        }
        if self.in_quarq {
            self.quarq_files = true;
        }
    }
    /// A reference stands as a value here.
    fn reference(&mut self) {
        self.makers += 1;
        self.any_reference = true;
        self.reference_moved = true;
        if self.in_push > 0 {
            self.marks_unknown = true;
        }
    }
    /// The names a push with a body pushed, now that its body is
    /// walked: values, unless the body is one reference (`one`), a
    /// reference stands in it or stood as a value before it (the
    /// topic or a recall may carry it in), or the push is a quarq's,
    /// run who knows where.
    fn kind_of(&mut self, names: Vec<String>, one: bool, makers: usize, moved: bool) {
        if one || moved || self.makers != makers || self.in_quarq {
            self.node_names.extend(names);
        } else {
            self.value_names.extend(names);
        }
    }
    /// A push with a body: one reference is that push's mark, and
    /// anything else is a value the walk reads for references.
    fn body(&mut self, expr: &Operand) {
        if one_reference(expr, &self.mark_names) {
            self.node();
            self.whole = Some(expr as *const Operand);
        } else {
            self.pushes_value();
        }
    }
    fn recall(&mut self, r: &RegRef) {
        if self.in_quarq {
            return;
        }
        match r {
            RegRef::Named(n) => self.recalled.push(n.clone()),
            RegRef::Top | RegRef::Index(_) | RegRef::Back(_) => self.positions.push(r.clone()),
            _ => {}
        }
    }
}

/// Whether the operand is a bare node read off the cursor (`$$_`
/// with no path and no projection).
fn bare_position(inner: &Operand) -> bool {
    matches!(
        inner,
        Operand::Rel {
            steps,
            projection: None,
            anchor: Anchor::Current,
        } if steps.is_empty()
    )
}

/// Whether the operand reads as exactly one reference: a node read
/// bare (`$$_`, `$$.name`, `$$.N`, `$$0`, a bound node, an edge's
/// end), or the recall of a name a reference stands under.
fn one_reference(o: &Operand, marks: &[String]) -> bool {
    match o {
        Operand::Rel {
            steps,
            projection: None,
            anchor,
        } if steps.is_empty() => matches!(
            anchor,
            Anchor::Mark(_)
                | Anchor::MarkIndex(_)
                | Anchor::MarkTop
                | Anchor::MarkBack(_)
                | Anchor::EdgeEnd(_)
        ),
        Operand::Position(i) | Operand::Invoking(i) | Operand::Driver(i) => bare_position(i),
        Operand::Ctx {
            index: Some(_),
            steps,
            projection: None,
        } => steps.is_empty(),
        Operand::Recall(RegRef::Named(n)) => marks.contains(n),
        _ => false,
    }
}

/// Whether the operand makes a reference a value, or may: the forms
/// of [`one_reference`]; the plural node reads (`((@))`, `((@name))`,
/// `@@_`, a peer's regulae); the cursor record, the context table and
/// the reference face of the context matrix; and what comes from
/// outside the query (the session memory, a parameter, a hole).
/// With the graph commands that answer in references (see
/// [`answers_references`]) these are every place a reference is
/// made besides a mark: a query with none of them holds exactly
/// the references its marks file.
fn makes_reference(o: &Operand, marks: &[String]) -> bool {
    one_reference(o, marks)
        || match o {
            Operand::Rel {
                steps,
                projection: None,
                anchor,
            } if steps.is_empty() => {
                matches!(anchor, Anchor::MarksAll | Anchor::MarksNamed(_))
            }
            Operand::Positions { projection: None }
            | Operand::Cursor
            | Operand::CtxTable
            | Operand::Matrix { node: true, .. }
            | Operand::PeerReg { .. }
            | Operand::Recall(RegRef::Session(_) | RegRef::SessionRecord)
            | Operand::Param(_)
            | Operand::Hole(_) => true,
            _ => false,
        }
}

/// Whether a command may answer in references: the edge and node
/// tables and the graph library's routes; every namespaced command
/// is taken for one, since a library is not the parser's to know.
fn answers_references(name: &str) -> bool {
    name.contains(':') || matches!(name, "nodes" | "edges" | "route")
}

/// The names a reference may stand under (see [`PushNames`]): the
/// named marks, the named dots after a pipe, and the named pushes of
/// one reference, a recall of such a name being one itself.
#[derive(Default)]
struct MarkNames {
    names: Vec<String>,
    /// (the push's name, the name its body recalls)
    by_recall: Vec<(String, String)>,
}

impl MarkNames {
    fn of(q: &Query) -> Vec<String> {
        let mut v = MarkNames::default();
        visit::Visitor::query(&mut v, q);
        loop {
            let more: Vec<String> = v
                .by_recall
                .iter()
                .filter(|(n, r)| v.names.contains(r) && !v.names.contains(n))
                .map(|(n, _)| n.clone())
                .collect();
            if more.is_empty() {
                return v.names;
            }
            v.names.extend(more);
        }
    }
    fn body(&mut self, name: &Option<String>, expr: &Operand) {
        let Some(n) = name else { return };
        match expr {
            Operand::Recall(RegRef::Named(r)) => self.by_recall.push((n.clone(), r.clone())),
            e if one_reference(e, &[]) => self.names.push(n.clone()),
            _ => {}
        }
    }
    fn quarq_body(&mut self, q: &crate::value::Quarq) {
        for c in q.body.iter() {
            visit::Visitor::command(self, c);
        }
    }
}

impl visit::Visitor for MarkNames {
    fn command(&mut self, c: &Command) {
        match c {
            Command::Push(Some(n)) => self.names.push(n.clone()),
            Command::ExprPush { name, expr } => self.body(name, expr),
            _ => {}
        }
        visit::walk_command(self, c);
    }
    fn elem(&mut self, e: &PathElem) {
        match e {
            PathElem::Mark(Some(n)) => self.names.push(n.clone()),
            PathElem::Push {
                name,
                body: PushBody::Expr(expr),
            } => self.body(name, expr),
            _ => {}
        }
        visit::walk_elem(self, e);
    }
    fn operand(&mut self, o: &Operand) {
        if let Operand::Lit(Value::Quarq(q)) = o {
            self.quarq_body(q);
        }
        visit::walk_operand(self, o);
    }
    fn call(&mut self, c: &FnCall) {
        for a in &c.args {
            if let Arg::Lit(Value::Quarq(q)) = a {
                self.quarq_body(q);
            }
        }
        visit::walk_call(self, c);
    }
}

impl visit::Visitor for PushNames {
    fn command(&mut self, c: &Command) {
        // a push's body is walked as one; a quantified push and
        // `map` run their command more than once
        let body = matches!(
            c,
            Command::ExprPush { .. }
                | Command::Subcontext { .. }
                | Command::Attach { .. }
                | Command::AggPush { .. }
                | Command::RecordPush { .. }
        );
        let repeats = matches!(c, Command::Repeat { .. } | Command::MapPipe(_));
        let whole = self.whole;
        // what this push pushes, and what stood before its body
        let (named, makers, moved) = (self.pushed.len(), self.makers, self.reference_moved);
        match c {
            // a dot after a pipe pushes whichever face the topic has
            Command::Push(name) => {
                self.push(name);
                self.node();
                self.pushes_value();
                self.node_names.extend(name.clone());
            }
            Command::ExprPush { name, expr } => {
                self.push(name);
                self.body(expr);
            }
            Command::Subcontext { name, .. } | Command::Attach { name, .. } => {
                self.push(name);
                self.pushes_value();
            }
            // the aggregate push recalls its partition's regulae first
            Command::AggPush { name, regs, .. } => {
                regs.iter().for_each(|r| self.recall(r));
                self.push(name);
                self.pushes_value();
            }
            // `collapse` gathers the folded threads' marks into lists:
            // more references than marks
            Command::Agg(call) if call.name == "collapse" => self.marks_unknown = true,
            Command::Func(call) | Command::Agg(call) if answers_references(&call.name) => {
                self.reference()
            }
            // what the session or a caller hands in may be a reference
            Command::Param { .. } | Command::Hole { .. } => self.reference(),
            // a record push pushes its fields under their names, known
            // where the key is written or the value names itself; a
            // spread or an expansion pushes names the parser cannot know
            Command::RecordPush {
                name: Some(name), ..
            } => {
                self.push(&Some(name.clone()));
                self.pushes_value();
            }
            Command::RecordPush { call, .. } => {
                self.pushes_value();
                let mut i = 0;
                while i < call.args.len() {
                    match &call.args[i] {
                        Arg::Lit(Value::Str(name)) | Arg::Key(Value::Str(name)) => {
                            self.pushed.push(name.clone());
                            self.value();
                            i += 2;
                        }
                        Arg::Key(_) => {
                            self.value();
                            i += 2;
                        }
                        Arg::Expr(e) => {
                            match crate::syntax::ast::auto_field_name(e) {
                                Some(n) => self.pushed.push(n.to_string()),
                                None => self.dynamic = true,
                            }
                            self.value();
                            i += 1;
                        }
                        Arg::Opt { .. } => i += 1,
                        _ => {
                            self.dynamic = true;
                            i += 1;
                        }
                    }
                }
            }
            // the fields push pushes the topic's fields: names the parser
            // cannot know, so both checks stand down
            Command::FieldsPush => self.dynamic = true,
            Command::Recall(r) | Command::AggRecall(r) => {
                self.recall(r);
                if matches!(r, RegRef::Named(n) if self.mark_names.contains(n))
                    || matches!(r, RegRef::Session(_) | RegRef::SessionRecord)
                {
                    self.reference();
                }
            }
            // a spliced quarq pushes what its body pushes
            Command::Splice(r) | Command::SpliceAs { reg: r, .. } => {
                self.recall(r);
                self.pushes_value();
            }
            Command::Fold { regs, .. } => regs.iter().for_each(|r| self.recall(r)),
            _ => {}
        }
        let own: Vec<String> = if body {
            self.pushed[named..].to_vec()
        } else {
            Vec::new()
        };
        let one = self.whole != whole;
        self.in_push += usize::from(body);
        self.in_repeat += usize::from(repeats);
        visit::walk_command(self, c);
        self.in_push -= usize::from(body);
        self.in_repeat -= usize::from(repeats);
        self.whole = whole;
        self.kind_of(own, one, makers, moved);
    }
    fn elem(&mut self, e: &PathElem) {
        let whole = self.whole;
        // a group that may be walked more than once pushes its pushes
        // and marks once per round
        let repeats = matches!(
            e,
            PathElem::Group(g) if g.quant.budget.is_some() || g.quant.max.is_none_or(|m| m > 1)
        );
        let body = matches!(e, PathElem::Push { .. });
        let (named, makers, moved) = (self.pushed.len(), self.makers, self.reference_moved);
        match e {
            PathElem::Push { name, body } => {
                self.push(name);
                match body {
                    PushBody::Expr(expr) => self.body(expr),
                    PushBody::Query(_) => self.pushes_value(),
                }
            }
            PathElem::Mark(name) => {
                self.mark(name);
                self.node_names.extend(name.clone());
            }
            // what a caller hands in may be a reference
            PathElem::Param(_) | PathElem::Hole(_) => self.reference(),
            _ => {}
        }
        let own: Vec<String> = if body {
            self.pushed[named..].to_vec()
        } else {
            Vec::new()
        };
        let one = self.whole != whole;
        self.in_push += usize::from(body);
        self.in_repeat += usize::from(repeats);
        visit::walk_elem(self, e);
        self.in_push -= usize::from(body);
        self.in_repeat -= usize::from(repeats);
        self.whole = whole;
        self.kind_of(own, one, makers, moved);
    }
    fn operand(&mut self, o: &Operand) {
        match o {
            // (an attached read `X:.name` reads what another thread
            // attached at the node, in this query or before it: not
            // a recall of the capsa, so not checked)
            Operand::Recall(r) => self.recall(r),
            // an applied quarq pushes what its body pushes
            Operand::Apply { reg: r, .. } => {
                self.recall(r);
                self.pushes_value();
            }
            Operand::Lit(Value::Quarq(q)) => self.quarq_body(q),
            _ => {}
        }
        if !self.whole.is_some_and(|w| std::ptr::eq(w, o)) && makes_reference(o, &self.mark_names) {
            self.reference();
        }
        visit::walk_operand(self, o);
    }
    fn anchor(&mut self, a: &Anchor) {
        // the mark ordinals read, as `recall` takes the value side's
        // (a quarq's body reads them where it is applied)
        if !self.in_quarq {
            match a {
                Anchor::MarkTop => self.mark_positions.push(RegRef::Top),
                Anchor::MarkIndex(n) => self.mark_positions.push(RegRef::Index(*n)),
                Anchor::MarkBack(n) => self.mark_positions.push(RegRef::Back(*n)),
                // a name read as a mark is a name recalled: a push
                // of the query must make it, as for `$.name` (spec:
                // The Capsa, the recall of a name no push made, which
                // never said the value side alone). A mark set on
                // other threads and missing on this one is still a
                // miss that answers nothing: that is the run's.
                Anchor::Mark(n) | Anchor::MarksNamed(n) => {
                    self.recalled.push(n.clone());
                    self.mark_reads.push(n.clone());
                }
                _ => {}
            }
        }
        visit::walk_anchor(self, a);
    }
    fn call(&mut self, c: &FnCall) {
        for a in &c.args {
            if let Arg::Lit(Value::Quarq(q)) = a {
                self.quarq_body(q);
            }
        }
        visit::walk_call(self, c);
    }
}

/// Whether a token holds a private binder's name: the lexer alone
/// writes the private mark, into a name or into a node read.
fn private_token(t: &Token) -> bool {
    match t {
        Token::Name { text, .. } | Token::Capsa(text) => text.contains(crate::syntax::ast::PRIVATE),
        _ => false,
    }
}

/// The refusal of a private binder that never took its fresh name
/// (ruling 2026-11-25): one written in the bare text of a query, or
/// in a macro's own body outside its template. A quarq's and a
/// definition's have theirs by now: what still carries the bare mark
/// stands where a private binder means nothing.
fn refuse_private_outside(q: &Query) -> Result<()> {
    let mut left: Option<String> = None;
    let mut probe = q.clone();
    rename_in_query(&mut probe, &mut |name: &str| {
        if left.is_none()
            && let Some(bare) = name.strip_prefix(crate::syntax::ast::PRIVATE)
        {
            left = Some(bare.to_string());
        }
        name.to_string()
    });
    match left {
        Some(name) => Err(QuarbError::parse(format!(
            "'.&{name}' is a private binder and means nothing outside a quarq or a \
             definition's body: write it in a 'q(…)', where it is the quarq's local, or in \
             a 'def' or a macro's template, or push the plain '.{name}'"
        ))),
        None => Ok(()),
    }
}

/// The refusal for a recalled name no push made, if any.
fn refuse_unmade_names(q: &Query) -> Result<()> {
    let mut v = PushNames {
        mark_names: MarkNames::of(q),
        ..PushNames::default()
    };
    v.query(q);
    if v.dynamic {
        return Ok(());
    }
    let past = |r: &RegRef, pushed: usize| match r {
        RegRef::Top => pushed == 0,
        RegRef::Index(n) | RegRef::Back(n) => *n > pushed,
        _ => false,
    };
    if !v.values_unknown {
        if let Some(r) = v.positions.iter().find(|r| past(r, v.values)) {
            return Err(QuarbError::parse(format!(
                "no regula has the ordinal '{}'; the query pushes {} value{}",
                crate::syntax::unparse::fold_selector(std::slice::from_ref(r)),
                v.values,
                if v.values == 1 { "" } else { "s" }
            ))
            .with_code(crate::diagnostic::UNBOUND_REGULA));
        }
    }
    // the node side, the same way (ruling 2026-11-11), where the
    // marks are the parser's to count
    if !v.marks_unknown && !(v.quarq_files && v.any_reference) {
        if let Some(r) = v.mark_positions.iter().find(|r| past(r, v.marks)) {
            return Err(QuarbError::parse(format!(
                "no mark has the ordinal '{}'; the query marks {} node{}",
                crate::syntax::unparse::fold_selector(std::slice::from_ref(r)),
                v.marks,
                if v.marks == 1 { "" } else { "s" }
            )));
        }
    }
    for name in &v.recalled {
        if !v.pushed.iter().any(|p| p == name) {
            let mut seen: Vec<String> = Vec::new();
            for p in &v.pushed {
                let shown = crate::syntax::ast::display_name(p);
                if !seen.contains(&shown) {
                    seen.push(shown);
                }
            }
            let exist = if seen.is_empty() {
                "nothing is pushed".to_string()
            } else {
                format!("the regulae are .{}", seen.join(", ."))
            };
            // `/books/*.c | … $$.c`: the mark glued to the wildcard
            // is the name pattern `*.c`, which marks nothing
            let shown = crate::syntax::ast::display_name(name);
            let glued = format!("*.{shown}");
            let pattern = if crate::syntax::unparse::unparse(q).contains(&glued) {
                format!(
                    "; '{glued}' on a step is a name pattern: a mark stands apart from its \
                     step, '* .{shown}'"
                )
            } else {
                String::new()
            };
            // (the check has no point to be before: it is the
            // whole query's, and the message said "before this
            // point" of a name pushed nowhere)
            return Err(QuarbError::parse(format!(
                "no push '.{shown}' in the query; {exist}{pattern}"
            ))
            .with_code(crate::diagnostic::UNBOUND_REGULA));
        }
    }
    // a name every push of which pushes a value holds no node: read
    // as a mark it answered nothing (ruling 2026-11-11: an error)
    for name in &v.mark_reads {
        if v.value_names.contains(name) && !v.node_names.contains(name) {
            return Err(QuarbError::parse(crate::syntax::ast::value_read_as_mark(
                name,
            )));
        }
    }
    Ok(())
}

struct MaxCtx(usize);

impl visit::Visitor for MaxCtx {
    fn operand(&mut self, o: &Operand) {
        if let Operand::Ctx { index, .. } = o {
            self.0 = self.0.max(index.unwrap_or(0));
        }
        visit::walk_operand(self, o);
    }
}

/// At the expression head (`= expr`) every bare projection — `:k`,
/// `::k`, `:::k` — becomes the projector it spells (spec: The
/// Projection Operator, draft 166: the head has no cursor), through
/// the constructors and operators that hold it; a projection
/// operator's shape is left to be read on its base, and a path with
/// steps stays a path.
/// The quarq literal from its body (spec: Quarqs): the quarq, holding
/// the projector or structured projector the body spells when it is
/// nothing but projectors and literals in a list or a record —
/// `q(::x)` answers the projector `::x`, `q(%(::Name; ::Fare))` the
/// structured projector the `=` head gives. A read, a register, a
/// command or a pipe in the body leaves it a quarq, applied later;
/// the body is kept as written.
pub(crate) fn quarq_literal(commands: Vec<Command>) -> Value {
    use crate::syntax::ast::{Anchor, Projection};
    let projector = match commands.as_slice() {
        // `q(%(::Name; ::Fare))` as the pipe reads it now: the record
        // projector on the topic (ruling 2026-11-01)
        [Command::Expr(Operand::Projected { base, shape })]
            if matches!(**base, Operand::Topic)
                && let ProjShape::Value(v) = shape
                && let Operand::Piped { expr, commands } = &**v
                && matches!(**expr, Operand::Topic)
                && let [Command::Func(call)] = commands.as_slice()
                && matches!(call.name.as_str(), "rec" | "record") =>
        {
            fold_projector_record(call)
        }
        // `q(#(::title; p = ::pages))` as the pipe reads it: the table
        // shape on the topic, its columns the one row of a table of
        // projectors (spec: a structured projector is a quarq shaped
        // as a list, a record or a table; the table was left a quarq,
        // lang's finding of 2026-11-28). A shape that carries an
        // index, the ordinals or a cast is a command's, not a value.
        [Command::Expr(Operand::Projected { base, shape })]
            if matches!(**base, Operand::Topic)
                && let ProjShape::Columns {
                    items,
                    index: None,
                    autoindex: false,
                    casts,
                } = shape
                && casts.is_empty() =>
        {
            fold_projector_columns(items)
        }
        [Command::Expr(op)] => {
            let mut folded = op.clone();
            head_projections(&mut folded);
            fold_closed(&folded)
        }
        // `q(::x)` read as the pipeline reads `| ::x`: the projection
        // alone on the cursor
        [Command::Nav(b)] if b.steps.is_empty() && matches!(b.anchor, Anchor::Current) => {
            match &b.projection {
                Some(Projection::CoreMeta(k)) => Some(Value::projection(1, k.clone())),
                Some(Projection::Property(Some(k))) => Some(Value::projection(2, k.clone())),
                Some(Projection::AdapterMeta(k)) => Some(Value::projection(3, k.clone())),
                _ => None,
            }
        }
        // `q(%(::Name; ::Fare))` read as the pipeline reads `| %(…)`:
        // the record command, or the projector on the topic it is
        // when its items are projections (ruling 2026-11-01)
        [Command::Func(call)] if matches!(call.name.as_str(), "rec" | "record") => {
            fold_projector_record(call)
        }
        _ => None,
    }
    .filter(Value::holds_projector);
    Value::quarq(commands, projector)
}

/// The structured projector a record of projections folds to
/// (`%(::Name; ::Fare)`), each item read as the head reads it.
fn fold_projector_record(call: &FnCall) -> Option<Value> {
    let mut args = call.args.clone();
    for a in &mut args {
        if let Arg::Expr(e) = a {
            head_projections(e);
        }
    }
    fold_record(&args)
}

/// The structured projector a table shape folds to (`#(::title; p =
/// ::pages)`): the table of one row its columns spell, each item
/// read as the head reads it, as a shape nested in a record or a
/// list is read. `None` where a column has no name of its own.
fn fold_projector_columns(items: &[(Option<String>, Operand)]) -> Option<Value> {
    let mut header = Vec::with_capacity(items.len());
    let mut row = Vec::with_capacity(items.len());
    for (name, op) in items {
        header.push(
            name.clone()
                .or_else(|| crate::syntax::ast::auto_field_name(op).map(str::to_string))?,
        );
        let mut op = op.clone();
        head_projections(&mut op);
        row.push((name.clone().map(RowKey::bare), op));
    }
    fold_closed(&Operand::Table {
        header: Some(header),
        declared: Vec::new(),
        rows: vec![TableRow::Record(row)],
        levels: false,
        lists: Vec::new(),
    })
}

/// A constant operand's value: a literal, a list of constants, a
/// record constructor of constants, a table literal of constants;
/// anything read at run time is `None`.
fn fold_closed(op: &Operand) -> Option<Value> {
    match op {
        Operand::Lit(v) => Some(v.clone()),
        // A table literal whose cells are constants, built by the
        // evaluator's own builder so that the literal's laws are the
        // same ones (the header from the named items, the widths). A
        // literal the builder refuses folds to nothing: the quarq
        // keeps its body, and is told when it runs.
        Operand::Table {
            header,
            declared,
            rows,
            levels,
            lists,
        } => {
            let closed = rows.iter().all(|row| match row {
                TableRow::List(items) => items.iter().all(|o| fold_closed(o).is_some()),
                TableRow::Record(items) => items.iter().all(|(_, o)| fold_closed(o).is_some()),
            });
            if !closed {
                return None;
            }
            crate::pipeline::table_literal(header.clone(), declared, rows, |e| {
                fold_closed(e).unwrap_or(Value::Null)
            })
            .and_then(|t| {
                crate::pipeline::operand::sigiled_columns_hold(
                    t,
                    header.as_deref(),
                    declared,
                    lists,
                )
            })
            .ok()
            .map(|t| Value::table(t.with_levels(*levels)))
        }
        Operand::List(items) => Some(Value::list(
            items.iter().map(fold_closed).collect::<Option<Vec<_>>>()?,
        )),
        Operand::Piped { expr, commands }
            if matches!(**expr, Operand::Topic | Operand::Seed)
                && let [Command::Func(call)] = commands.as_slice()
                && matches!(call.name.as_str(), "rec" | "record") =>
        {
            fold_record(&call.args)
        }
        _ => None,
    }
}

/// A record constructor's constant value from its arguments (the
/// record convention: `name = value` pairs, bare projections keyed
/// by their own name); `None` where a field is read at run time.
pub(crate) fn fold_record(args: &[Arg]) -> Option<Value> {
    let mut fields = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg {
            Arg::Lit(Value::Str(name)) => {
                let value = match args.next()? {
                    Arg::Expr(e) => fold_closed(e)?,
                    Arg::Lit(v) => v.clone(),
                    _ => return None,
                };
                fields.push((name.clone(), value));
            }
            Arg::Expr(e) => {
                let name = crate::syntax::ast::auto_field_name(e)?.to_string();
                fields.push((name, fold_closed(e)?));
            }
            _ => return None,
        }
    }
    Some(Value::Record(fields.into()))
}

/// The bare read, as written, that an expression head would itself
/// read: `::k`, `:::k`, `:k`, `::` with no path before it, and `$_`
/// where no topic was given the head (`no_topic`). Found alone; under an
/// operator (arithmetic, a sign, a concatenation, a null default, a
/// conditional and its test, a comparison, a negation); as the input
/// of a command, the call form's first operand; and as an item of a
/// list, a row of a table, a field of a record. NOT walked, being
/// no read of the head: a quarq literal; a path with a step or an
/// anchor and whatever its predicates read; a command's other
/// operands and its options, which the command applies to the
/// members of its input.
fn bare_read_in_head(op: &Operand, no_topic: bool) -> Option<String> {
    use crate::syntax::ast::{Anchor, TableRow};
    let it = |o: &Operand| bare_read_in_head(o, no_topic);
    let written = || Some(crate::syntax::unparse::operand(op));
    fn in_condition(e: &PredExpr, no_topic: bool) -> Option<String> {
        let it = |o: &Operand| bare_read_in_head(o, no_topic);
        match e {
            PredExpr::Compare(l, _, r) => it(l).or_else(|| it(r)),
            PredExpr::Chain(operands, _) => operands.iter().find_map(it),
            PredExpr::And(a, b) | PredExpr::Or(a, b) => {
                in_condition(a, no_topic).or_else(|| in_condition(b, no_topic))
            }
            PredExpr::Not(a) => in_condition(a, no_topic),
            PredExpr::Truthy(o) => it(o),
        }
    }
    match op {
        // (`::` alone among them, the position's own value: the head
        // has no position, and it answered null in silence)
        Operand::Rel {
            steps,
            projection: Some(_),
            anchor: Anchor::Current,
        } if steps.is_empty() => written(),
        Operand::Field { base, .. } if matches!(**base, Operand::Topic) => written(),
        Operand::Topic if no_topic => written(),
        Operand::Typed { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. }
        | Operand::InType { inner, .. }
        | Operand::Neg(inner)
        | Operand::Not(inner, _)
        | Operand::Doubled { inner, .. }
        | Operand::Desc(inner)
        | Operand::Spread(inner)
        | Operand::Gathered(inner) => it(inner),
        Operand::Arith { left, right, .. }
        | Operand::Concat { left, right, .. }
        | Operand::Coalesce { left, right } => it(left).or_else(|| it(right)),
        Operand::Cond { cond, then, other } => in_condition(cond, no_topic)
            .or_else(|| it(then))
            .or_else(|| it(other)),
        Operand::Group(e) => in_condition(e, no_topic),
        Operand::List(items) => items.iter().find_map(it),
        Operand::Table { rows, .. } => rows.iter().find_map(|row| match row {
            TableRow::List(items) => items.iter().find_map(it),
            TableRow::Record(items) => items.iter().find_map(|(_, o)| it(o)),
        }),
        // a value read through its own base: `%(a = 1):a`
        Operand::Field { base, .. }
        | Operand::Projected { base, .. }
        | Operand::Index { base, .. }
        | Operand::LabelIndex { base, .. }
        | Operand::ValueMeta { base, .. }
        | Operand::Through { base, .. } => it(base),
        // A constructor at the head, `%(…)`, is `($_ | %(…))` with
        // the pipe unwritten: its fields are the head's reads. (The
        // implied `$_` is not: the tree does not tell it from a
        // written one, which therefore stays as it was.)
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Topic | Operand::Seed) => {
            commands.iter().find_map(|command| match command {
                Command::Func(call) if matches!(call.name.as_str(), "rec" | "record") => {
                    call.args.iter().find_map(|a| match a {
                        // (a named field's value follows its key
                        // as an argument of its own)
                        Arg::Expr(e) => it(e),
                        Arg::Pairs { values, .. } => it(values),
                        _ => None,
                    })
                }
                Command::Expr(e) => it(e),
                _ => None,
            })
        }
        // the input of a command, the call form's first operand:
        // `upper(::store)`. The command's own operands and options
        // are left to it.
        Operand::Piped { expr, .. } => it(expr),
        _ => None,
    }
}

fn bare_read_at_head(op: &Operand) -> bool {
    match op {
        Operand::Lit(Value::Projection { .. }) | Operand::Topic => true,
        Operand::Typed { inner, .. } => bare_read_at_head(inner),
        _ => false,
    }
}

/// A reach selector on a brace before the last breaks the ties the
/// last brace's leaves (ruling 2026-11-10: "last brace first, first
/// brace tie-breaker"), so a stack that selects on an earlier brace
/// and ends in none is refused: there is nothing for it to break.
fn selected_stack(selectors: &[Reach], reach: Reach) -> Result<()> {
    if !selectors.is_empty() && reach == Reach::All {
        return Err(QuarbError::parse(
            "a reach selector on a brace before the last ('{…}?{…}') breaks the ties the \
             last brace's reach selector leaves, and the stack ends in none: write the last \
             brace's after the predicates, '{…}?{…}[P]?' (or '!')",
        ));
    }
    Ok(())
}

/// One item of a header written in `#(--header=@(…))`: a name, bare
/// or quoted, a projector typed or not, or a projector holding the
/// level below it, `:bar:@(:A<int>; :B<int>)` (ruling 2026-11-10:
/// the option takes back what `header` answers), its items read the
/// same way. `None` where the item is a value computed.
fn header_item(mut item: Operand) -> Option<Value> {
    use crate::syntax::ast::ProjShape;
    // `:bar:A<int>`, a column named by its path: the levels it
    // writes, `:bar:@(:A<int>)`
    let (path, typing) = match &item {
        Operand::Typed { inner, typing } => (field_levels(inner), Some(typing.clone())),
        other => (field_levels(other), None),
    };
    let path = path.filter(|levels| levels.len() >= 2);
    if let Some(mut levels) = path {
        let leaf = levels.pop()?;
        let mut v = Value::typed_projection(1, leaf, typing);
        for outer in levels.into_iter().rev() {
            v = Value::typed_projection(1, outer, Some(crate::value::Typing::Levels(vec![v])));
        }
        return Some(v);
    }
    head_projections(&mut item);
    match item {
        Operand::Lit(Value::Str(s)) => Some(Value::Str(s)),
        Operand::Lit(v @ (Value::Int(_) | Value::Float(_))) => Some(Value::Str(v.to_string())),
        Operand::Lit(p @ Value::Projection { .. }) => Some(p),
        Operand::Projected {
            base,
            shape: ProjShape::Value(below),
        } => {
            let mut base = *base;
            head_projections(&mut base);
            let Operand::Lit(Value::Projection {
                ladder: 1,
                key,
                typing: None,
            }) = base
            else {
                return None;
            };
            let items: Vec<Operand> = match *below {
                Operand::List(items) => items,
                Operand::Lit(Value::List(l)) => l.iter().cloned().map(Operand::Lit).collect(),
                _ => return None,
            };
            if items.is_empty() {
                return None;
            }
            let below: Vec<Value> = items.into_iter().map(header_item).collect::<Option<_>>()?;
            Some(Value::typed_projection(
                1,
                key,
                Some(crate::value::Typing::Levels(below)),
            ))
        }
        _ => None,
    }
}

/// The levels a chain of field reads on the topic writes, `:bar:A`
/// as bar then A; `None` for any other operand. One read is one
/// name, whatever it holds (`:'x:y'`); a path is two or more.
fn field_levels(op: &Operand) -> Option<Vec<String>> {
    match op {
        Operand::Field { base, name, .. } => match base.as_ref() {
            Operand::Topic => Some(vec![name.clone()]),
            inner => field_levels(inner).map(|mut p| {
                p.push(name.clone());
                p
            }),
        },
        _ => None,
    }
}

/// The path of levels an operand writes, `:bar:A` as "bar:A": two
/// field reads or more.
fn field_path(op: &Operand) -> Option<String> {
    field_levels(op)
        .filter(|levels| levels.len() >= 2)
        .map(|levels| levels.join(":"))
}

/// In the table constructor's options a column with levels is named
/// by its path, `-i=:bar:A`, `-c=:bar:A<int>` (spec: The Table,
/// "Levels of the header": a levelled column is named by its path
/// wherever a column is named): the path becomes the projector of
/// that column, typed where a trait stands on it. It read as a field
/// of a field, a value, and named no column.
fn path_projections(op: &mut Operand) {
    let (path, typing) = match &*op {
        Operand::Typed { inner, typing } => (field_path(inner), Some(typing.clone())),
        other => (field_path(other), None),
    };
    if let Some(path) = path {
        *op = Operand::Lit(Value::typed_projection(1, path, typing));
        return;
    }
    if let Operand::List(items) = op {
        items.iter_mut().for_each(path_projections);
    }
}

fn head_projections(op: &mut Operand) {
    use crate::syntax::ast::{Anchor, Projection, TableRow};
    if let Operand::Typed { inner, typing } = op {
        let typing = typing.clone();
        head_projections(inner);
        if let Operand::Lit(Value::Projection { ladder, key, .. }) = inner.as_ref() {
            *op = Operand::Lit(Value::typed_projection(*ladder, key.clone(), Some(typing)));
        }
        return;
    }
    let spelled = match op {
        Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
            Some(Value::projection(1, name.clone()))
        }
        // `:@marks`, a list column's projector: the plain name under
        // the list's typing, which the brackets after it fill
        Operand::ValueMeta { base, key } if matches!(**base, Operand::Topic) => {
            crate::syntax::ast::list_read_key(key).map(|name| {
                Value::typed_projection(
                    1,
                    name.to_string(),
                    Some(crate::value::Typing::of_list(None)),
                )
            })
        }
        Operand::Rel {
            steps,
            projection: Some(p),
            anchor: Anchor::Current,
        } if steps.is_empty() => match p {
            Projection::CoreMeta(k) => Some(Value::projection(1, k.clone())),
            Projection::Property(Some(k)) => Some(Value::projection(2, k.clone())),
            Projection::AdapterMeta(k) => Some(Value::projection(3, k.clone())),
            Projection::Property(None) => None,
        },
        _ => None,
    };
    if let Some(v) = spelled {
        *op = Operand::Lit(v);
        return;
    }
    match op {
        Operand::List(items) => items.iter_mut().for_each(head_projections),
        Operand::Table { rows, .. } => {
            for row in rows {
                match row {
                    TableRow::List(items) => items.iter_mut().for_each(head_projections),
                    TableRow::Record(items) => {
                        items.iter_mut().for_each(|(_, o)| head_projections(o))
                    }
                }
            }
        }
        // a constructor at the head (`%(…)` is the pipe form
        // `($_ | %(…))` without the pipe): its fields
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Topic | Operand::Seed) => {
            for command in commands {
                match command {
                    Command::Func(call) => {
                        for a in &mut call.args {
                            if let Arg::Expr(e) = a {
                                head_projections(e);
                            }
                        }
                    }
                    Command::Expr(e) => head_projections(e),
                    _ => {}
                }
            }
        }
        Operand::Projected { base, .. } => head_projections(base),
        Operand::Index { base, .. } => head_projections(base),
        Operand::Spread(inner)
        | Operand::Neg(inner)
        | Operand::Not(inner, _)
        | Operand::Doubled { inner, .. }
        | Operand::Desc(inner) => head_projections(inner),
        Operand::Arith { left, right, .. }
        | Operand::Concat { left, right, .. }
        | Operand::Coalesce { left, right } => {
            head_projections(left);
            head_projections(right);
        }
        _ => {}
    }
}

/// Whether an operand looks at no node: literals and registers
/// alone, lists and arithmetic of them (spec: Ordinal Predicates —
/// such brackets are positional).
pub(crate) fn node_free(op: &Operand) -> bool {
    match op {
        Operand::Lit(_) | Operand::Recall(_) => true,
        // a count of the context is a number of what stands around
        // the brackets, as a register is: `@| [$NTHREADS]` is the
        // last thread, `@_[$NTHREADS]` the last topic
        Operand::ThreadCount | Operand::GroupCount => true,
        Operand::List(items) => items.iter().all(node_free),
        Operand::Arith { left, right, .. } => node_free(left) && node_free(right),
        Operand::Neg(inner) | Operand::Desc(inner) => node_free(inner),
        // a range of them is the list of its integers (`1..($.n)`):
        // in brackets it was taken for a value and judged by its
        // truth, so `[1..($.n)]` kept everything where the same
        // range held in a register, `[$.r]`, picks
        Operand::Range { from, to, step } => [from, to, step]
            .into_iter()
            .flatten()
            .all(|bound| node_free(bound)),
        _ => false,
    }
}

/// A definition's parameter is not written in capitals (ruling
/// 2026-11-21: "I would disallow def params in ALLCAPS"): after `$` a
/// name in capitals is the language's, `$THREAD`, `$STEPS` and whatever
/// comes, so a new global breaks no definition. In capitals: a
/// letter in the name and no lower-case one, digits and underscores
/// aside (`$N`, `$X2`, `$MAX_N`; `$maxN` and `$Total` are open).
fn refuse_capitals(param: &str) -> Result<()> {
    if in_capitals(param) {
        return Err(QuarbError::parse(format!(
            "parameter name '${param}' is in capitals: after '$' a name in capitals is the \
             language's ('$THREAD', '$STEPS'); write a parameter with a lower-case letter"
        )));
    }
    Ok(())
}

fn in_capitals(name: &str) -> bool {
    name.chars().any(char::is_alphabetic) && !name.chars().any(char::is_lowercase)
}

/// Whether one expression alone in the brackets of a step, or of a
/// command after a pipe, names an ordinal computed at the run: the
/// one answer to "ordinal or condition" for those brackets, asked
/// where they are parsed and again where a fragment's parameter is
/// bound in them.
///
/// It looks at no node ([`node_free`]: `[$.n]`, `[$.k + 1]`), or, at
/// a step, it is a number made of an ordinal word other than the
/// bracket's own (ruling 2026-11-23). At a step the own ordinal is
/// `$ord`: `[$THREAD]` picks as `[$ord = $THREAD]` would, and is a
/// computed ordinal as `[$.n]` is, a negative one counted from the
/// end. A bracket after a pipe has `$THREAD` or `$thread` for its
/// own, by what stands around it: its number is read where it is
/// asked (`filter_command`, with the same
/// [`picks_by`](crate::syntax::local_ordinal::picks_by)). A value's
/// brackets have a wider rule, [`position_expr`].
fn computed_ordinal(op: &Operand, at_step: bool) -> bool {
    node_free(op) || (at_step && crate::syntax::local_ordinal::picks_by(op, &Operand::LocalOrdinal))
}

/// Whether an expression in a value's brackets is one that names an
/// ordinal: what [`node_free`] admits, and the thread's own counts
/// beside the literals and the registers (`$THREAD`, `$STEPS`, a
/// quantifier's `$iter`). In a step's brackets the rule stays
/// [`node_free`]'s.
fn position_expr(op: &Operand) -> bool {
    match op {
        Operand::ThreadOrdinal
        | Operand::GroupOrdinal
        | Operand::ThreadCount
        | Operand::GroupCount
        | Operand::LocalOrdinal
        | Operand::StepsTaken
        | Operand::WalkFact { .. } => true,
        // a template's expansion, filled before the index is read
        Operand::Hole(_) => true,
        // read once on the thread that holds the value
        Operand::Deref(_) => true,
        Operand::List(items) => items.iter().all(position_expr),
        Operand::Arith { left, right, .. } => position_expr(left) && position_expr(right),
        Operand::Neg(inner) | Operand::Desc(inner) => position_expr(inner),
        Operand::Range { from, to, step } => [from, to, step]
            .into_iter()
            .flatten()
            .all(|bound| position_expr(bound)),
        other => node_free(other),
    }
}

fn validate_correlation_refs(q: &Query) -> Result<()> {
    let n = q.correlations.len();
    for b in &q.branches {
        for elem in &b.steps {
            if max_ctx_elem(elem) > 0 {
                return Err(QuarbError::parse(
                    "the first expression drives the join and cannot \
                     reference a joined node ('$$k'); join conditions belong on the \
                     joined expression: 'A <=> B[::x = $$0::x]'",
                ));
            }
        }
    }
    for st in &q.pipeline {
        let m = max_ctx_command(st);
        if m > n {
            let joined = match n {
                0 => "no expression is joined ('A <=> B[::x = $$0::x]' joins one)".to_string(),
                1 => "one expression is joined: '$$0' is the driver, '$$1' its witness".to_string(),
                n => format!(
                    "{n} expressions are joined: '$$0' is the driver, '$$1' to '$${n}' their \
                     witnesses"
                ),
            };
            return Err(QuarbError::parse(format!(
                "the pipeline reads '$${m}', and {joined}"
            )));
        }
    }
    for (i, entry) in q.correlations.iter().enumerate() {
        let k = i + 1;
        for b in &entry.branches {
            // the final step: the marks after it aside (a joined
            // expression's mark stands after its brackets, ruling
            // 2026-11-14)
            let last = b.final_elem();
            for (j, elem) in b.steps.iter().enumerate() {
                let m = max_ctx_elem(elem);
                if m == 0 && !elem_mentions_outer(elem) {
                    continue;
                }
                if Some(j) != last || !matches!(elem, PathElem::Step(_)) {
                    return Err(QuarbError::parse(
                        "join conditions belong in the joined \
                         expression's final step's brackets",
                    ));
                }
                if m >= k {
                    return Err(QuarbError::parse(format!(
                        "joined expression #{k} references '$${m}'; it may \
                         only reference expressions joined before it \
                         ('$$1'..'$${}'); the driver is '$$0'",
                        k - 1
                    )));
                }
            }
            // An ordinal predicate after a correlated one would
            // select before the join takes effect — ambiguous.
            if let Some(PathElem::Step(s)) = last.map(|j| &b.steps[j]) {
                let mut seen_corr = false;
                for p in &s.predicates {
                    match p {
                        // a condition that reads its own ordinal
                        // (`$ord`) selects as an ordinal predicate does; and
                        // a join condition is judged per driving
                        // thread, where no list is counted
                        Predicate::Expr(e)
                            if crate::syntax::local_ordinal::reads(e)
                                && (seen_corr
                                    || max_ctx_pred_expr(e) > 0
                                    || pred_mentions_outer(e)) =>
                        {
                            return Err(QuarbError::parse(
                                "an ordinal predicate after a join condition \
                                 is ambiguous — select before the join \
                                 condition, or in the pipeline",
                            ));
                        }
                        Predicate::Expr(e)
                            if max_ctx_pred_expr(e) > 0 || pred_mentions_outer(e) =>
                        {
                            seen_corr = true;
                        }
                        // a number made of an ordinal word picks by
                        // the node's ordinal (ruling 2026-11-23), and
                        // in a join condition the word is the driving
                        // thread's: an ordinal predicate and a join condition
                        // at once, as `[$ord = $THREAD]` is
                        Predicate::Computed(op)
                            if crate::syntax::local_ordinal::number(op).is_some() =>
                        {
                            return Err(QuarbError::parse(
                                "an ordinal predicate after a join condition \
                                 is ambiguous — select before the join \
                                 condition, or in the pipeline",
                            ));
                        }
                        Predicate::Index(_)
                        | Predicate::Range(..)
                        | Predicate::Positions(_)
                        | Predicate::Computed(_)
                            if seen_corr =>
                        {
                            return Err(QuarbError::parse(
                                "an ordinal predicate after a join condition \
                                 is ambiguous — select before the join \
                                 condition, or in the pipeline",
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        for st in &entry.pipeline {
            if max_ctx_command(st) > 0 {
                return Err(QuarbError::parse(
                    "a joined expression's own pipeline shapes its context \
                     before the join and cannot reference a joined node ('$$k'); join \
                     conditions belong in its final step's brackets",
                ));
            }
        }
        // A condition is lifted out of its step and tested on the
        // node the join binds. Where the expression's own pipeline
        // navigates, that node is what the pipeline leaves: the
        // condition written on `/albums/*` was tested on the artist
        // the pipeline went to (2026-11-14: refused; a pipeline that
        // only filters, sorts or marks stays).
        let conditioned = entry.branches.iter().any(|b| {
            matches!(
                b.final_elem().map(|j| &b.steps[j]),
                Some(PathElem::Step(s)) if s.predicates.iter().any(|p| matches!(
                    p,
                    Predicate::Expr(e) if max_ctx_pred_expr(e) > 0 || pred_mentions_outer(e)
                ))
            )
        });
        if conditioned && entry.pipeline.iter().any(navigates) {
            return Err(QuarbError::parse(format!(
                "joined expression #{k} carries a condition and navigates in its own \
                 pipeline: the condition would be tested on the node the pipeline leaves, \
                 not on the step it is written on; join the node the pipeline goes to as \
                 an expression of its own ('<=> /a/*[…] .a <=> /b/*[::id = $$.a::b_id]'), \
                 or navigate after the join"
            )));
        }
    }
    validate_join_marks(q)
}

/// The read of a field of the topic, as a command: what a field
/// written after a projection in path position stands for
/// (`/x::head:year` is `/x::head | :year`). `:%provenance` and
/// `:@origin` are the value's provenance, as after any value; a
/// quoted name is a field so named.
pub(crate) fn field_of_topic((name, quoted): (String, bool)) -> Command {
    let base = Box::new(Operand::Topic);
    Command::Expr(if !quoted && name.starts_with(['%', '@']) {
        Operand::ValueMeta { base, key: name }
    } else {
        Operand::Field {
            base,
            name,
            bare: false,
        }
    })
}

/// Whether a pipeline command moves the thread to other nodes.
fn navigates(c: &Command) -> bool {
    match c {
        Command::Nav(_) => true,
        Command::MapPipe(inner) => navigates(inner),
        Command::Repeat { command, .. } => navigates(command),
        _ => false,
    }
}

/// The names of a joined expression's marks (ruling 2026-11-14: `D
/// <=> J[cond] .al` marks the node the join binds as `.al`, read
/// back as `$$.al`), held to three rules the run could only answer
/// with a null:
///
/// - the name is new: one the driver pushed before the join, or an
///   earlier joined expression's mark, is refused. Under `<=>?` a
///   thread with no witness makes no mark, and an older regula of
///   the name would show through on those threads alone;
/// - a condition reads the driver and the expressions joined before
///   it: its own expression's mark (the candidate is the bare path
///   there, or `$$_`) and a later one's are refused, as `$$k` is;
/// - a mark inside a joined expression that is not its mark (one
///   mid-path) is that expression's own, read by its own pipeline:
///   a read of the name from the driver's pipeline, a condition or
///   another joined expression is refused, where it answered null.
fn validate_join_marks(q: &Query) -> Result<()> {
    use visit::Visitor;
    if q.correlations.is_empty() {
        return Ok(());
    }
    let names_of = |walk: &dyn Fn(&mut PushNames)| {
        let mut v = PushNames {
            mark_names: MarkNames::of(q),
            ..PushNames::default()
        };
        walk(&mut v);
        v
    };
    let shown = |n: &str| crate::syntax::ast::display_name(n);
    let marks: Vec<Vec<String>> = q
        .correlations
        .iter()
        .map(|e| e.join_marks().into_iter().flatten().collect())
        .collect();
    let at = q.join_at.min(q.pipeline.len());
    let before = names_of(&|v| {
        q.branches.iter().for_each(|b| v.branch(b));
        q.pipeline[..at].iter().for_each(|c| v.command(c));
    });
    let mut pushed = before.pushed;
    for (i, names) in marks.iter().enumerate() {
        for n in names {
            if pushed.contains(n) {
                return Err(QuarbError::parse(format!(
                    "the mark '.{0}' of joined expression #{1} is already pushed before it: \
                     a joined node's mark takes a name of its own",
                    shown(n),
                    i + 1
                )));
            }
            pushed.push(n.clone());
        }
    }
    // what each condition reads: the final step of each branch
    let conditions: Vec<PushNames> = q
        .correlations
        .iter()
        .map(|entry| {
            names_of(&|v| {
                for b in &entry.branches {
                    if let Some(j) = b.final_elem() {
                        v.elem(&b.steps[j]);
                    }
                }
            })
        })
        .collect();
    let reads = |v: &PushNames| -> Vec<String> {
        v.recalled.iter().chain(&v.mark_reads).cloned().collect()
    };
    for (i, cond) in conditions.iter().enumerate() {
        for n in reads(cond) {
            if marks[i].contains(&n) {
                return Err(QuarbError::parse(format!(
                    "the condition of joined expression #{0} reads its own mark '.{1}': the \
                     candidate is the bare path there, or '$$_'; '$$.{1}' reads the bound \
                     node after the join",
                    i + 1,
                    shown(&n)
                )));
            }
            if let Some(later) = marks[i + 1..].iter().position(|m| m.contains(&n)) {
                return Err(QuarbError::parse(format!(
                    "the condition of joined expression #{0} reads '.{1}', the mark of \
                     joined expression #{2}; a condition reads the driver and the \
                     expressions joined before it",
                    i + 1,
                    shown(&n),
                    i + 2 + later
                )));
            }
        }
    }
    // a joined expression's inner marks and pushes are its own
    let whole = names_of(&|v| {
        q.branches.iter().for_each(|b| v.branch(b));
        q.pipeline.iter().for_each(|c| v.command(c));
    });
    let inner: Vec<PushNames> = q
        .correlations
        .iter()
        .map(|entry| {
            names_of(&|v| {
                entry.branches.iter().for_each(|b| v.branch(b));
                entry.pipeline.iter().for_each(|c| v.command(c));
            })
        })
        .collect();
    if whole.dynamic || inner.iter().any(|v| v.dynamic) {
        return Ok(());
    }
    let visible = |n: &String| whole.pushed.contains(n) || marks.iter().any(|m| m.contains(n));
    let own_to = |n: &String, except: Option<usize>| {
        inner
            .iter()
            .enumerate()
            .position(|(j, v)| Some(j) != except && v.pushed.contains(n))
    };
    let refuse = |n: &String, j: usize| {
        QuarbError::parse(format!(
            "'.{0}' is pushed inside joined expression #{1} and is that expression's own: \
             nothing outside it reads it; the mark of the joined node is the one that ends \
             the expression ('<=> /path/*[…] .{0}')",
            shown(n),
            j + 1
        ))
    };
    // the driver's pipeline and the conditions run on the driver's
    // thread
    for n in reads(&whole)
        .iter()
        .chain(conditions.iter().flat_map(reads).collect::<Vec<_>>().iter())
    {
        if !visible(n)
            && let Some(j) = own_to(n, None)
        {
            return Err(refuse(n, j));
        }
    }
    // a joined expression's own pipeline reads its own
    for (i, entry) in q.correlations.iter().enumerate() {
        let own = names_of(&|v| entry.pipeline.iter().for_each(|c| v.command(c)));
        for n in reads(&own) {
            if !visible(&n)
                && !inner[i].pushed.contains(&n)
                && let Some(j) = own_to(&n, Some(i))
            {
                return Err(refuse(&n, j));
            }
        }
    }
    Ok(())
}

/// Whether a predicate expression reads the invoking thread — an
/// outer reference (`$$…`), the register, the topic, the ordinal,
/// the captures, or a mark-anchored path. The capsa is shared: a
/// joined expression's predicate that reads it reads the DRIVER's,
/// so it is an ON condition, evaluated per driving thread — not once
/// at materialization.
pub(crate) fn pred_mentions_outer(e: &PredExpr) -> bool {
    let mut v = Outer(false);
    v.pred(e);
    v.0
}

/// Whether an operand reads the other side of a join: an earlier
/// joined node (`$*k`) or the driving thread (`$$…`, its regulae, its
/// topic). A comparison that holds such an operand is a key
/// comparison of the join condition (ruling 2026-11-10: a null on
/// either side of it does not hold).
pub(crate) fn operand_is_correlated(o: &Operand) -> bool {
    use visit::Visitor;
    let mut ctx = MaxCtx(0);
    ctx.operand(o);
    let mut outer = Outer(false);
    outer.operand(o);
    ctx.0 > 0 || outer.0
}

/// [`pred_mentions_outer`] over a path element.
pub(crate) fn elem_mentions_outer(e: &PathElem) -> bool {
    let mut v = Outer(false);
    v.elem(e);
    v.0
}

struct Outer(bool);

impl visit::Visitor for Outer {
    fn operand(&mut self, o: &Operand) {
        match o {
            // A leading `:name` (the topic's field on a value, the
            // candidate's core property on a node, draft 157) reads
            // the thread under test, never the outer context: a
            // step predicate `[:name != "refs"]` in a joined
            // expression stays on its step.
            Operand::Field { base, .. } if matches!(**base, Operand::Topic) => {}
            Operand::Invoking(_)
            | Operand::Driver(_)
            | Operand::Recall(_)
            | Operand::Topic
            | Operand::ThreadOrdinal
            | Operand::GroupOrdinal
            | Operand::ThreadCount
            | Operand::GroupCount
            | Operand::WalkFact { .. }
            | Operand::StepsTaken
            | Operand::Capture(_)
            | Operand::NamedCaptures => self.0 = true,
            Operand::Rel {
                anchor:
                    Anchor::Mark(_)
                    | Anchor::MarkIndex(_)
                    | Anchor::MarkTop
                    | Anchor::MarkBack(_)
                    | Anchor::MarksAll
                    | Anchor::MarksNamed(_)
                    | Anchor::EdgeEnd(_),
                ..
            } => self.0 = true,
            _ => visit::walk_operand(self, o),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_opens_a_navigation_command() {
        // A command ending on a reference arrow is a step — the reached
        // nodes are the threads, as after `| ->x` — with or without a
        // projection after it; a trailing operator makes it the
        // structural-test expression, as parentheses always do.
        let first = |q: &str| {
            let p = parse(&lexer::lex(q).unwrap()).unwrap().pipeline;
            match &p[0] {
                Command::Nav(_) => "nav",
                Command::Expr(_) => "expr",
                _ => "other",
            }
        };
        assert_eq!(first("/a/* | ::artist_id-->"), "nav");
        assert_eq!(first("/a/* | ::artist_id-->::name"), "nav");
        assert_eq!(first("/a/* | ::artist_id=>(/b/*::id)"), "nav");
        assert_eq!(first("/a/* | ::artist_id=>(/b/*::id) | ::name"), "nav");
        assert_eq!(first("/a/* | -->"), "nav");
        assert_eq!(first("/a/* | <--(/b/*::artist_id)"), "nav");
        assert_eq!(first("/a/* | ::artist_id-->::n * 2"), "expr");
        assert_eq!(first("/a/* | (::artist_id--> @| count)"), "expr");
        assert_eq!(first("/a/* | ->artist_id"), "nav");
    }

    #[test]
    fn a_sign_written_for_arithmetic_names_the_word() {
        // `//` and `%` are no arithmetic in Quarb, and `/` glued to
        // what follows it is none: the refusal names the word
        // wherever the sign stops the parse (lang's finding on
        // 0.75.0: "unexpected trailing input at '/'", "expected ']'
        // to close a predicate" said nothing of `div`).
        let refuse = |q: &str| {
            parse(&lexer::lex(q).unwrap())
                .map(|_| ())
                .unwrap_err()
                .to_string()
        };
        // The slash between white space divides where a value stands
        // before it: `div`'s tree (ruling AS174, 2026-12-08: "a slash
        // followed by white space after a value is div"; and the
        // spec's Spacing: a binary operator of the value grammar
        // stands between white space on both sides).
        let tree = |q: &str| format!("{:?}", parse(&lexer::lex(q).unwrap()).unwrap());
        for (slash, word) in [
            ("= 3 / 4", "= 3 div 4"),
            ("= 6 / 2 / 3", "= 6 div 2 div 3"),
            ("= 1 + 6 / 2", "= 1 + 6 div 2"),
            ("= (//li @| count) / 4", "= (//li @| count) div 4"),
            ("/row | ::pages / 2", "/row | ::pages div 2"),
            ("/row | $_ / 2", "/row | $_ div 2"),
            (
                "/row | .n(::a) | .m(::b) | $.n / $.m",
                "/row | .n(::a) | .m(::b) | $.n div $.m",
            ),
            ("/row @| count / 2", "/row @| count div 2"),
            ("/row @| sum / count", "/row @| sum div count"),
            ("/row[::pages / 2 > 100]", "/row[::pages div 2 > 100]"),
            (
                "/row | %(half = ::pages / 2)",
                "/row | %(half = ::pages div 2)",
            ),
            ("/row | @(::pages / 2)", "/row | @(::pages div 2)"),
            ("/row | (::pages / 2)", "/row | (::pages div 2)"),
            ("/row | round(::pages / 2)", "/row | round(::pages div 2)"),
            ("= /row::pages / 2", "= /row::pages div 2"),
            ("= 6 / /row::pages", "= 6 div /row::pages"),
            ("/row | ::pages /\n  2", "/row | ::pages div 2"),
        ] {
            assert_eq!(tree(slash), tree(word), "{slash}");
        }
        // a unit's slash may have white space after it, as it could
        assert_eq!(
            tree("/row | ::km | convert(km / h)"),
            tree("/row | ::km | convert(km/h)")
        );
        // Glued on either side, after a value: refused, and the
        // refusal names the spaced form beside the word.
        for q in [
            "= 3/4",
            "= 3 /4",
            "= 3/ 4",
            "/row | ::pages/ 2",
            "/row[::pages/ 2 > 100]",
            "= (//li @| count)/4",
            "/row | ::pages/2",
            "/row | $_ /2",
            "/row @| count/2",
            "/row[::pages/2 > 100]",
            "/row | %(half = ::pages/2)",
            "/row | round(::pages /2)",
        ] {
            let e = refuse(q);
            assert!(
                e.contains("'/' divides with a space on both sides")
                    && e.contains("'3 / 4'")
                    && e.contains("'div'"),
                "{q}: {e}"
            );
        }
        // Where a glued slash is a step, the slash before white space
        // is refused, naming the glued form ("a path's slash before
        // white space refused naming the glued form"): a spaced path
        // was read as the path, and would divide a node in silence.
        for q in [
            "/a / b",
            "/ a/b",
            "/a/ b",
            "/a/*[::n > 1] / b",
            "= /a/b / 2",
            "/a[/b / c]",
            "def &p: /a; &p / b",
        ] {
            let e = refuse(q);
            assert!(
                e.contains("'/' before a space is no step") && e.contains("'/name'"),
                "{q}: {e}"
            );
        }
        // It opens a stage as its word does, the topic its left side
        // (the user's ruling of 2026-12-09, IM24: "I would allow
        // | / 2 but make | div 2 canonical"), glued to the pipe or
        // to a body's parenthesis as the other operators may be.
        // Until 0.79 it read a step there.
        for (slash, word) in [
            ("= 6 | / 2", "= 6 | div 2"),
            ("= 6 |/ 2", "= 6 | div 2"),
            ("= 6 | / 2 + 1", "= 6 | div 2 + 1"),
            ("/a | ::n | / 2 | round", "/a | ::n | div 2 | round"),
            ("= @(6; 8) $| / 2", "= @(6; 8) $| div 2"),
            ("= @(6; 8) | map(/ 2)", "= @(6; 8) | map(div 2)"),
            ("= 6 | / count", "= 6 | div count"),
        ] {
            assert_eq!(tree(slash), tree(word), "{slash}");
        }
        // what follows it is an operand, no step's name: refused as
        // after the word, and not by the step's rule
        let after = |q: &str| {
            let e = refuse(q);
            e.split(" (at character").next().unwrap_or(&e).to_string()
        };
        assert_eq!(after("= 6 | / nosuchword"), after("= 6 | div nosuchword"));
        assert!(!after("= 6 | / nosuchword").contains("is no step"));
        // Where the thread is a node with nothing projected there is
        // no value to divide and the step was meant: the step's
        // refusal, naming the glued form.
        for q in ["/a | / b", "/a | / 2", "/a | .n(::x) | / 2"] {
            let e = refuse(q);
            assert!(
                e.contains("'/' before a space is no step") && e.contains("'/name'"),
                "{q}: {e}"
            );
        }
        // glued to its name the slash is the step it was
        parse(&lexer::lex("/a | /b").unwrap()).unwrap();
        // a definition's body is no expression, with either spelling
        for q in ["def &k: ::pages / 1000; /a", "def &k: ::pages div 1000; /a"] {
            let e = refuse(q);
            assert!(
                e.contains("goes on from the path as an expression would"),
                "{q}: {e}"
            );
        }
        for q in ["= 7 // 2", "/row | ::pages // 2", "/row[::pages // 2 = 3]"] {
            let e = refuse(q);
            assert!(
                e.contains("'//' is no division") && e.contains("'idiv'"),
                "{q}: {e}"
            );
        }
        for q in ["= 7 % 2", "/row | ::pages % 2", "/row[::pages % 2 = 1]"] {
            let e = refuse(q);
            assert!(
                e.contains("'%' is no remainder") && e.contains("'mod'"),
                "{q}: {e}"
            );
        }
        // a `%` before a parenthesis or at the end keeps the refusal
        // it had: a record that lost its separator, a sign alone
        for q in ["= 50 %", "/row | %(a = 1 %(b = 2))"] {
            let e = refuse(q);
            assert!(!e.contains("is no remainder"), "{q}: {e}");
        }
        // the words themselves, and the signs where they are steps
        for q in [
            "= 3 div 4",
            "= 7 idiv 2",
            "= 7 mod 2",
            "/a/b//c",
            "/row | %",
        ] {
            parse(&lexer::lex(q).unwrap()).unwrap_or_else(|e| panic!("{q}: {e}"));
        }
    }

    #[test]
    fn a_bare_sibling_step_leads_an_operand() {
        // At the start of an operand `>name` / `<name` is the step
        // (no comparison can stand there); the rounded spellings
        // parse to the same tree.
        let tree = |q: &str| format!("{:?}", parse(&lexer::lex(q).unwrap()).unwrap());
        assert_eq!(
            tree("//p[substr(::; 1..3) = substr(>p::; 1..3)]"),
            tree("//p[substr(::; 1..3) = substr(;-p::; 1..3)]")
        );
        assert_eq!(
            tree("/x | %(prev = <y::; next = >y::)"),
            tree("/x | %(prev = -;y::; next = ;-y::)")
        );
        assert_eq!(tree("//p[>p::n = 3]"), tree("//p[;-p::n = 3]"));
        // Spaced, `>` is the comparison; glued after an operand it is
        // refused with the pointer, as is a spaced step.
        assert!(parse(&lexer::lex("//p[::n > 3]").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//p[substr(::; 1..3) > 3]").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//p[::n > 3 && ::m < 2]").unwrap()).is_ok());
        let e = parse(&lexer::lex("//p[::n>3]").unwrap())
            .unwrap_err()
            .to_string();
        assert!(e.contains("spaced"), "{e}");
        let e = parse(&lexer::lex("//h2 > p::").unwrap())
            .unwrap_err()
            .to_string();
        assert!(e.contains("glued"), "{e}");
        assert!(parse(&lexer::lex("//h2>p::").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//*<function>[::n > 1]").unwrap()).is_ok());
    }

    #[test]
    fn adversarial_nesting_is_an_error_not_an_abort() {
        // A long run of `(` must be refused by the depth bound —
        // unbounded recursion is a stack overflow (an abort).
        let deep = "(".repeat(5_000);
        let toks = lexer::lex(&deep).unwrap();
        assert!(parse(&toks).is_err());
        // `!` chains recurse through pred_not the same way.
        let bangs = format!("//a[{}::x]", "!".repeat(5_000));
        let toks = lexer::lex(&bangs).unwrap();
        assert!(parse(&toks).is_err());
        // Real nesting well under the bound still parses.
        let ok = format!("{}::x{}", "(".repeat(20), ")".repeat(20));
        let toks = lexer::lex(&format!("//a[{ok}]")).unwrap();
        assert!(parse(&toks).is_ok());
    }

    #[test]
    fn trait_cnf_blowup_is_an_error_not_a_hang() {
        // Distributing OR over AND is exponential: two dozen OR'd
        // conjunct pairs must refuse fast, not hang the parse.
        let pairs: Vec<String> = (0..24).map(|i| format!("(a{i} && b{i})")).collect();
        let toks = lexer::lex(&format!("//*<{}>", pairs.join(" || "))).unwrap();
        assert!(parse(&toks).is_err());
        // A modest algebra still normalizes.
        let toks = lexer::lex("//*<(a && b) || (c && d)>").unwrap();
        assert!(parse(&toks).is_ok());
    }

    #[test]
    fn record_field_names_must_be_unique() {
        for q in [
            "/r/* | %(::name; ::name)",
            "/r/* | %(a = ::x; a = ::y)",
            "/r/* | %(name = ::x; ::name)",
        ] {
            let toks = lexer::lex(q).unwrap();
            let err = parse(&toks).expect_err(q).to_string();
            assert!(err.contains("twice"), "{q}: {err}");
        }
        // Distinct names stay fine, literal or auto-named.
        let toks = lexer::lex("/r/* | %(::name; other = ::name)").unwrap();
        assert!(parse(&toks).is_ok());
    }

    /// `defs_only` tells a definitions cell from a query cell with
    /// a definitions preamble, and reports a malformed definition.
    #[test]
    fn defs_only_classifies_cells() {
        let only = "# it's a note\ndef &a: /x ;\nmacro &m: ^ | \"/y\" ;";
        assert_eq!(crate::defs_only(only).unwrap(), true);
        let preamble = "macro &pivot($c): /x | $c @| unique ;\n^ | &pivot(::k) | %.";
        assert_eq!(crate::defs_only(preamble).unwrap(), false);
        let bad = "def &a: /x[ ;";
        assert!(crate::defs_only(bad).is_err());
        assert_eq!(crate::defs_only("# only").unwrap(), true);
    }

    #[test]
    fn fragment_bodies_cover_chains_and_inline_pipes() {
        // A def may name a whole correlation; invoking it stands
        // alone, takes a pipe tail, and extends with further
        // entries.
        for q in [
            "def &j: /a/* <=> /b/*[::x = $$0::x]; &j @| count",
            "def &j: /a/* <=> /b/*[::x = $$0::x]; &j | [!$$1::x]",
            "def &j: /a/* <=> /b/*[::x = $$0::x]; &j <=> /c/*[::y = $$1::y]",
            // pipeline fragments splice inside inline pipes
            "def &g: | trim | upper; /r/* | .u((::name | &g))",
            "def &g2: | tp(\"%Y-%m-%d\") | ($_ + 12d); /r/* | .d((::when | &g2))",
        ] {
            let toks = lexer::lex(q).unwrap();
            assert!(parse(&toks).is_ok(), "should parse: {q}");
        }
        for (q, needle) in [
            // an entry cannot itself carry a correlation
            (
                "def &j: /a/* <=> /b/*[::x = $$0::x]; /d/* <=> &j",
                "chains are flat",
            ),
            // a chain fragment cannot join a union
            (
                "def &j: /a/* <=> /b/*[::x = $$0::x]; /d/* || &j",
                "stand alone",
            ),
            // a command-shaped def body points at the leading pipe
            ("def &p: .x(::a); /r/*", "starts with its pipe"),
            // spliced pushes stay out of inline pipes
            (
                "def &p: | .x(::a); /r/* | .u((::name | &p))",
                "may not push or navigate",
            ),
        ] {
            let toks = lexer::lex(q).unwrap();
            let err = parse(&toks).expect_err(q).to_string();
            assert!(err.contains(needle), "{q}: {err}");
        }
    }

    #[test]
    fn full_register_view_and_numeric_push_names() {
        // `%%.` parses as its own recall; `%.` stays itself. A push
        // name is an identifier or a quoted string glued to the dot
        // (the pivot macro writes data-valued column names,
        // `."1"(...)`); `%%.` keys anonymous slots `.N`, which no
        // push name can spell.
        for q in [
            "/r/* | .(::a) | %%.",
            "/r/* | .x(::a) | %. | %%.",
            "/r/* | .\"1\"(::a) | %.",
            "/r/* | %(a = 1; b = 2) | .%",
        ] {
            let toks = lexer::lex(q).unwrap();
            assert!(parse(&toks).is_ok(), "should parse: {q}");
        }
        let e = parse(&lexer::lex("/r/* | .1(::a) | %.").unwrap())
            .unwrap_err()
            .to_string();
        assert!(e.contains("starts with a letter"), "{e}");
        let e = parse(&lexer::lex("/r/* | ._id(::a)").unwrap())
            .unwrap_err()
            .to_string();
        assert!(e.contains("starts with a letter"), "{e}");
    }

    #[test]
    fn driver_first_placement_rules() {
        // Legal: ON on the joined expression ($$ = driver, $*k =
        // earlier entries), witnesses read back in the pipeline.
        for q in [
            "/a/* <=> /b/*[::x = $$0::x]",
            "/a/* <=>? /b/*[::x = $$0::x] | [!$$1::x]",
            "/a/* <=> /b/*[::x = $$0::x] <=> /c/*[::y = $$1::y] | %($$1::n; $$2::m)",
            "/a/* <=> /b/*[$$0/kid::x = ::x]",
        ] {
            let toks = lexer::lex(q).unwrap();
            assert!(parse(&toks).is_ok(), "should parse: {q}");
        }
        // The driver cannot reference the join from its own steps.
        for (q, needle) in [
            ("/a/*[::x = $$1::x] <=> /b/*", "first expression drives"),
            // A joined expression cannot reference itself or later
            // entries.
            ("/a/* <=> /b/*[::x = $$1::x]", "joined expression #1"),
            (
                "/a/* <=> /b/*[::x = $$2::x] <=> /c/*",
                "joined expression #1",
            ),
            // The pipeline cannot outrun the join count.
            ("/a/* <=> /b/* | %($$2::n)", "one expression is joined"),
            // Join conditions sit on the final step.
            ("/a/* <=> /b[$$0::x]/c/*", "final step"),
            // Selection by ordinal after an ON clause is ambiguous.
            (
                "/a/* <=> /b/*[::x = $$0::x][1]",
                "an ordinal predicate after a join condition",
            ),
        ] {
            let toks = lexer::lex(q).unwrap();
            let err = parse(&toks).expect_err(q).to_string();
            assert!(err.contains(needle), "{q}: {err}");
        }
    }

    #[test]
    fn bare_conditionals_in_delimited_positions() {
        // A push body, a command operand, and a fragment parameter
        // are already parenthesized — a conditional inside them
        // needs no second pair.
        for q in [
            // push body: plain conditional, chained ladder, switch
            "/r/* | .born(::quarter ? 1890 : 0)",
            "/r/* | .born(::a ? 1 : ::b ? 2 : 3)",
            "/r/* | .port(::e ?= \"C\" ? 1 : \"Q\" ? 2 : 0)",
            // a path-existence condition
            "/r/* | .kind(/em ? \"has\" : \"none\")",
            // a pipe-tail branch inside the bare conditional
            "/r/* | .y(::quarter ? (::quarter | s/ Q.*$//) * 1 : 0)",
            // command operands: rec named field, group key
            "/r/* | %(age = ::Age ? ::Age * 1 : 0)",
            "/r/* | .src(::Age ? \"manifest\" : \"records\") @|{.src} count",
            // fragment argument
            "def &f($x): /r/*[::a = $x]; &f(::b ? 1 : 2)",
            // the old double-parens spelling must keep parsing
            "/r/* | .born((::quarter ? 1890 : 0))",
            "/r/* | %(age = (( ::Age ? 1 : 0 )))",
        ] {
            let toks = lexer::lex(q).unwrap();
            assert!(parse(&toks).is_ok(), "should parse: {q}");
        }
    }

    #[test]
    fn overflowing_positional_index_is_an_error() {
        // Not a float operand whose truthiness keeps every node.
        let toks = lexer::lex("/a[9999999999999999999]").unwrap();
        assert!(parse(&toks).is_err());
    }

    #[test]
    fn options_close_a_simple_commands_parentheses() {
        let refuse = |q: &str| parse(&lexer::lex(q).unwrap()).unwrap_err().to_string();
        // An option outside the row is refused by name, which also
        // shows the segment parsed (draft 203: the row is the source).
        let e = refuse("/x | upper(-i)");
        assert!(e.contains("'upper' has no option '-i'"), "{e}");
        let e = refuse("/x | ::n @| sort(::name; --locale=ru)");
        assert!(e.contains("has no option '--locale'"), "{e}");
        let e = refuse("/x | upper(--casefold -i)");
        assert!(e.contains("has no option '--casefold'"), "{e}");
        // Once in the segment every dash token is an option; `;;`
        // opens a segment for a numeric option, and the void option
        // `-=` that did is retired.
        let e = refuse("/x | upper(-T=4 -9)");
        assert!(e.contains("no option '-T'"), "{e}");
        let e = refuse("/x | upper(;; -9)");
        assert!(e.contains("no option '-9'"), "{e}");
        let e = refuse("/x | upper(-= -9)");
        assert!(e.contains("'-=' is retired"), "{e}");
        // `;;` with nothing after it ends the operands
        parse(&lexer::lex("/x | ::n | round(2;;)").unwrap()).unwrap();
        // The options stand last.
        let e = refuse("/x | upper(a; -n=10; b)");
        assert!(e.contains("stand last"), "{e}");
        // A dash before a digit, `$` or a sigil is minus.
        parse(&lexer::lex("/x | ::n | round(-2)").unwrap()).unwrap();
        parse(&lexer::lex("/x | ::n | substr(-3..)").unwrap()).unwrap();
        // The canonical spelling: operands, then the segment; the
        // segment opened with `;;` where its first option would not.
        let call = |args: Vec<Arg>| FnCall {
            headless: false,
            name: "f".into(),
            args,
        };
        let opt = |n: &str, v: Option<Operand>| Arg::Opt {
            name: n.into(),
            value: v,
        };
        assert_eq!(
            crate::syntax::unparse::fn_call_text(&call(vec![
                Arg::Lit(Value::Str("a".into())),
                opt("-n", Some(Operand::Lit(Value::Int(10)))),
                opt("--locale", Some(Operand::Lit(Value::Str("ru".into())))),
                opt("-i", None),
            ])),
            "f(\"a\"; -n=10 --locale=ru -i)"
        );
        assert_eq!(
            crate::syntax::unparse::fn_call_text(&call(vec![opt("-9", None)])),
            "f(;; -9)"
        );
    }

    #[test]
    fn a_prefixed_command_stands_headless_in_a_body() {
        // `%(lemma = morph:lemma)`: a library's or an environment's
        // command applied to the body's seed, like a built-in.
        let toks = lexer::lex("/w | %(lemma = morph:lemma; pos = morph:pos(--lang=ru))").unwrap();
        let q = parse(&toks).unwrap();
        let dbg = format!("{q:?}");
        assert!(
            dbg.contains("name: \"morph:lemma\"") && dbg.contains("name: \"morph:pos\""),
            "{dbg}"
        );
        assert!(dbg.contains("Seed"), "{dbg}");
    }

    #[test]
    fn bare_inf_and_nan_are_float_literals() {
        // `nan`, `inf` and `-inf` are the float literals a printed
        // value reads back as (spec: Numbers, draft 166); quoted,
        // the words are text.
        let toks = lexer::lex("/x[::status = inf]").unwrap();
        let q = parse(&toks).unwrap();
        let dbg = format!("{q:?}");
        assert!(dbg.contains("Lit(Float(inf))"), "got {dbg}");
        let toks = lexer::lex("/x[::status = nan]").unwrap();
        let dbg = format!("{:?}", parse(&toks).unwrap());
        assert!(dbg.contains("Lit(Float(NaN))"), "got {dbg}");
        let toks = lexer::lex("/x[::status = \"inf\"]").unwrap();
        let q = parse(&toks).unwrap();
        let dbg = format!("{q:?}");
        assert!(dbg.contains("Str(\"inf\")"), "got {dbg}");
    }

    #[test]
    fn a_dollar_glued_to_a_pipe_is_the_iteration_pipe() {
        // `$|` after a navigation step is the map pipe, a command.
        let toks = lexer::lex("/data/tags $| upper").unwrap();
        let q = parse(&toks).unwrap();
        assert!(
            q.pipeline.iter().any(|s| matches!(s, Command::MapPipe(_))),
            "expected a map command, got {:?}",
            q.pipeline
        );
    }

    #[test]
    fn the_leaf_anchor_is_retired() {
        // A `$` after a step, glued to no pipe, was the leaf anchor
        // (ruling 2026-11-24: "retire it"); the refusal names the
        // test that says the same.
        for (q, step) in [
            ("/data/tags$", "/tags"),
            ("//*$ @| count", "//*"),
            ("/a(/b$ | /c)", "/b"),
            ("/a/b<x>[::n > 1]$", "/b<x>[::n > 1]"),
        ] {
            let e = parse(&lexer::lex(q).unwrap()).unwrap_err().to_string();
            assert!(
                e.contains(&format!(
                    "'{step}$' is retired: a node with no children is '[:is-leaf]', \
                     '{step}[:is-leaf]'"
                )),
                "{q}: {e}"
            );
        }
        assert!(parse(&lexer::lex("//*[:is-leaf] @| count").unwrap()).is_ok());
    }

    #[test]
    fn macro_body_shell_literal_is_retired() {
        // A macro body's backtick command was evaluated at expansion
        // time under the shell gate; the literal is retired (ruling
        // 2026-11-02) and refuses at the lexer, naming the mount.
        let err = lexer::lex("macro &m: ^ | `echo hi`; &m").unwrap_err();
        assert!(
            err.to_string().contains("sh=shell:"),
            "expected the retirement pointer, got: {err}"
        );
    }

    #[test]
    fn trait_block_after_axis_is_wildcard_sugar() {
        // `/<block>` is sugar for `/*<block>`: a trait block right
        // after an axis matches any node. Both must parse identically.
        let sugar = parse(&lexer::lex("/<leaf>").unwrap()).unwrap();
        let full = parse(&lexer::lex("/*<leaf>").unwrap()).unwrap();
        assert_eq!(
            format!("{sugar:?}"),
            format!("{full:?}"),
            "'/<leaf>' must parse identically to '/*<leaf>'"
        );
    }

    #[test]
    fn reverse_resolution_refused_inside_predicate() {
        // `<--` walks the whole arbor per node, so it is refused inside a
        // predicate — but stays legal in top-level navigation, and the
        // bounded incoming edge `<-` is allowed in predicates.
        assert!(parse(&lexer::lex("//a[::r<--]").unwrap()).is_err());
        // The retired spelling: a property before the arrow is refused.
        assert!(parse(&lexer::lex("//a::r<--").unwrap()).is_err());
        assert!(parse(&lexer::lex("//a<--(::r)").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//a[<--(::r)]").unwrap()).is_err());
        assert!(parse(&lexer::lex("//a[<--(/x/*::r)]").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//a[<-b]").unwrap()).is_ok());
        // In an operand path the arrow continues a step chain:
        // `(<-book<--(::book) @| count)` counts the loans of a
        // genre's books.
        assert!(parse(&lexer::lex("//g | %(n = (<-b<--(::r) @| count))").unwrap()).is_ok());
        assert!(parse(&lexer::lex("//g | %(n = (<--(::r)::x-->::y))").unwrap()).is_ok());
    }
}

/// The name part of a hole's body: up to a glued bash operator.
fn hole_head(src: &str) -> &str {
    match top_level_bash_op(src) {
        Some((at, _)) => src[..at].trim(),
        None => src.trim(),
    }
}

/// A hole's segment with its name marked where the body wrote it with
/// a dollar inside the braces, the deprecated doubled form: a regula
/// by name or by ordinal, a parameter, an accessor's word, alone or
/// before a bash operator. The topic, a capture, a session value and
/// any expression keep their dollars and are not told. `in_string`
/// says whose braces they are, for the line.
fn told_doubled(seg: InterpSeg, src: &str, in_string: bool) -> InterpSeg {
    let head = hole_head(src);
    if !head.starts_with('$') {
        return seg;
    }
    let wrap = |e: Operand| match doubled_remedy(&e, head, src, in_string) {
        Some(remedy) => Operand::Doubled {
            written: format!("${{{src}}}"),
            remedy,
            inner: Box::new(e),
        },
        None => e,
    };
    match seg {
        InterpSeg::Expr(e) => InterpSeg::Expr(wrap(e)),
        InterpSeg::Strict(e, m) => InterpSeg::Strict(wrap(e), m),
        InterpSeg::Default(e, d) => InterpSeg::Default(wrap(e), d),
        text => text,
    }
}

/// What replaces a doubled form, as its line says it; `None` for an
/// operand that is no lone name of the kinds that drop their dollar.
fn doubled_remedy(e: &Operand, head: &str, src: &str, in_string: bool) -> Option<String> {
    let (kind, how, ordinal) = match e {
        Operand::Recall(RegRef::Named(_)) => ("a regula", "with the dot alone", false),
        Operand::Recall(RegRef::Index(_)) => {
            ("a regula by its ordinal", "with the dot alone", true)
        }
        // (no form without braces: `"$."` is a sign and a full stop)
        Operand::Recall(RegRef::Top) => ("the top regula", "with the dot alone", true),
        Operand::Param(_) => ("a parameter", "without its dollar", false),
        Operand::ThreadOrdinal
        | Operand::GroupOrdinal
        | Operand::ThreadCount
        | Operand::GroupCount
        | Operand::LocalOrdinal
        | Operand::StepsTaken
        | Operand::WalkFact { .. } => ("an accessor", "without its dollar", false),
        _ => return None,
    };
    // the whole expansion with the dollar gone
    let replaced = format!("${{{}}}", &src.trim_start()[1..]);
    if !in_string {
        return Some(format!(
            "in an expansion's braces {kind} stands {how}, '{replaced}'"
        ));
    }
    if head.len() < src.trim().len() {
        return Some(format!(
            "before an operator {kind} stands {how} inside the braces, '{replaced}'"
        ));
    }
    // a name the string reads without braces is told in both forms
    let chars: Vec<char> = head.chars().collect();
    let bare = !ordinal
        && (matches!(e, Operand::Param(_))
            || matches!(lexer::bare_expansion(&chars, 0), Some((_, end)) if end == chars.len()));
    Some(if bare {
        format!(
            "{kind} is spliced without the braces, '{head}', or {how} inside them, \
             '{replaced}', where a letter, a digit or an operator follows"
        )
    } else {
        format!("{kind} is spliced {how} inside the braces, '{replaced}'")
    })
}

/// Find a top-level bash hole operator: a `:` followed
/// by `?` or `-`, outside quotes, parens, brackets, and braces, and
/// not part of a `::` projection run (an ISO instant's time colon
/// is followed by a digit and never matches). Returns the byte
/// index of the `:` and the operator's spelling.
fn top_level_bash_op(src: &str) -> Option<(usize, &'static str)> {
    let chars: Vec<char> = src.chars().collect();
    let mut depth = 0i32;
    let mut i = 0usize;
    let mut byte = 0usize;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' | '"' | '`' => {
                let q = c;
                byte += c.len_utf8();
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    if d == '\\' && q != '\'' && i + 1 < chars.len() {
                        byte += d.len_utf8() + chars[i + 1].len_utf8();
                        i += 2;
                        continue;
                    }
                    byte += d.len_utf8();
                    i += 1;
                    if d == q {
                        break;
                    }
                }
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ':' if depth == 0 => {
                if chars.get(i + 1) == Some(&':') {
                    while chars.get(i) == Some(&':') {
                        byte += 1;
                        i += 1;
                    }
                    continue;
                }
                match chars.get(i + 1) {
                    Some('?') => return Some((byte, ":?")),
                    Some('-') => return Some((byte, ":-")),
                    _ => {}
                }
            }
            _ => {}
        }
        byte += c.len_utf8();
        i += 1;
    }
    None
}

/// The spelled ordering comparisons — the rounded aliases of `<`,
/// `<=`, `>`, `>=` for keyboards where the angle brackets are
/// costly, and for typing in the user's own language. Latin takes
/// the comparatives (`minor quam`, `maior quam`) and their
/// negations for the bounds (`non maior` = at most); French the
/// `inférieur` / `supérieur` reading; Russian the quantity idioms
/// (`не более`, `не менее`); Greek the comparatives and the
/// `το πολύ` / `τουλάχιστον` idioms, with or without the tonos.
/// Each is a bare word spaced on both sides; the symbol is
/// canonical.
fn cmp_word(word: &str) -> Option<CmpOp> {
    Some(match word {
        // English (the Fortran heritage), French, Greek (tonos
        // optional), Latin, Russian, Spanish.
        ".lt." | ".inf." | ".μικρότερο." | ".μικροτερο." | ".minor." | ".менее." | ".menor." => {
            CmpOp::Lt
        }
        ".le." | ".nonsup." | ".τοπολύ." | ".τοπολυ." | ".nonmaior." | ".неболее."
        | ".nomayor." => CmpOp::Le,
        ".gt." | ".sup." | ".μεγαλύτερο." | ".μεγαλυτερο." | ".maior." | ".более." | ".mayor." => {
            CmpOp::Gt
        }
        ".ge."
        | ".noninf."
        | ".τουλάχιστον."
        | ".τουλαχιστον."
        | ".nonminor."
        | ".неменее."
        | ".nomenor." => CmpOp::Ge,
        _ => return None,
    })
}

/// The bare English words `and` / `or` / `not` were the last undotted
/// keywords; they are retired, and a bare one in operator position
/// is refused with the pointer.
const BARE_BOOL_WORDS: &[(&str, &str)] = &[("and", "&&"), ("or", "||"), ("not", "!")];

/// Turn the `//` step written after the `*` of a `*//` head into the
/// universal search: the step itself, or each alternative of a
/// name-alternation group (`*//(h1|h2|h3)`, the axis distributed).
/// A reach (`*//?`) and anything else are refused.
fn universalize(elem: &mut PathElem) -> Result<()> {
    fn step(s: &mut Step) -> Result<()> {
        match s.axis {
            Axis::Descendant(Reach::All) => {
                s.axis = Axis::Universal;
                Ok(())
            }
            _ => Err(QuarbError::parse(
                "'*//' searches the whole arbor and takes no reach ('*//?', '*//!')",
            )),
        }
    }
    match elem {
        PathElem::Step(s) => step(s),
        PathElem::Group(g) => {
            for alt in &mut g.alts {
                match alt.as_mut_slice() {
                    [PathElem::Step(s)] => step(s)?,
                    _ => {
                        return Err(QuarbError::parse(
                            "'*//(…)' takes name alternatives: each a single name or pattern",
                        ));
                    }
                }
            }
            Ok(())
        }
        _ => Err(QuarbError::parse(
            "'*//' is the universal search: follow it with a name, a pattern, or '*'",
        )),
    }
}

/// `a = :x<int>` — a typed projector right of `=` is refused (spec:
/// Projectors, draft 166): a trait describes a field, never a value;
/// the pointer names the declared key. (It went on to "or cast the
/// value, 'a = int(:x)'": the type's word written as a command, and
/// none stands under a type's name. A text reads as a number through
/// `| number`, which the numeric types are told of.)
fn typed_value_refusal(key: &str, inner: &Operand, typing: crate::value::Typing) -> QuarbError {
    let value = crate::syntax::unparse::operand(inner);
    let cast = match typing.declared() {
        Some(crate::ColumnType::Integer | crate::ColumnType::Float) => {
            " (a text reads as a number through '| number')"
        }
        _ => "",
    };
    QuarbError::parse(format!(
        "'{value}{}' right of '=' declares nothing: a read has no column to declare; write it on the key, '{key}{} = {value}'{cast}",
        typing.spelling(),
        typing.spelling()
    ))
}

/// A label written bare in the double bracket read as the literal it
/// spells: an ISO date or instant (`2013-01-02`, one word to the
/// lexer, text as an operand) is the instant, and a range of two
/// such literals (`2013-01-02..2013-01-04`) the range operand of its
/// bounds; a quoted label and any other label stay as written.
fn label_range(label: Operand, scale: &dyn Fn(&str) -> Option<(f64, String)>) -> Operand {
    let Operand::Lit(Value::Str(text)) = &label else {
        return label;
    };
    let instant = |t: &str| {
        crate::temporal::parse_iso(t).map(|(secs, nanos, offset_min)| Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        })
    };
    let Some((a, b)) = text.split_once("..") else {
        return match instant(text) {
            Some(v) => Operand::Lit(v),
            None => label,
        };
    };
    if a.is_empty() || b.is_empty() || b.contains("..") {
        return label;
    }
    let bound = |t: &str| match literal_value(t, false, scale) {
        Value::Str(s) => instant(&s).unwrap_or(Value::Str(s)),
        v => v,
    };
    Operand::Range {
        from: Some(Box::new(Operand::Lit(bound(a)))),
        to: Some(Box::new(Operand::Lit(bound(b)))),
        step: None,
    }
}

/// Whether an operand is a bare projection — `:name` on the topic,
/// `::k` / `:::k` with no steps on the current node — the spelling a
/// typed projector's brackets glue to.
fn is_bare_projection(o: &Operand) -> bool {
    use crate::syntax::ast::{Anchor, Projection};
    match o {
        Operand::Field { base, .. } => matches!(**base, Operand::Topic),
        // the list read of the topic's field, `:@marks`
        Operand::ValueMeta { .. } => is_list_read(o),
        Operand::Rel {
            steps,
            projection: Some(p),
            anchor: Anchor::Current,
        } => steps.is_empty() && !matches!(p, Projection::Property(None)),
        _ => false,
    }
}

/// The refusal of a regex literal written where a value stands (the
/// user's ruling AS235 of 2026-12-10: a regex literal is a pattern
/// and no value). It names the places that take the literal and the
/// two spellings that take its place: a test named as a quarq, and a
/// pattern kept as data, a text read back as a dynamic pattern. In a
/// bracket alone it names the comparison that was meant.
fn regex_as_value(pat: &str, alone_in_bracket: bool) -> String {
    // (the literal with its flags as they were written, `(/x/i)`)
    let lit = crate::syntax::unparse::regex_literal(pat, true);
    let places = "a regex literal is a pattern and no value: it stands after '==' and '!==', as \
                  a step's name, as an arm of the switch and as the operand of captures";
    match alone_in_bracket {
        true => format!("'[{lit}]': {places}; the comparison that was meant is '[== {lit}]'"),
        false => format!(
            "'{lit}': {places}; a test is named as a quarq, '.t(q(== {lit}))' applied as \
             '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is \
             read back"
        ),
    }
}

/// The refusal of a regex literal written as a command's operand
/// (rulings AS228 and AS235): it names what the command takes there,
/// the operand by its name in the command's synopsis.
fn regex_as_operand(command: &str, ordinal: usize, pat: &str) -> String {
    let lit = crate::syntax::unparse::regex_literal(pat, true);
    let takes = crate::syntax::man::signatures(command)
        .and_then(|forms| forms.first())
        .and_then(|form| {
            form.operands
                .get(ordinal)
                .or_else(|| form.operands.last().filter(|p| p.variadic))
        })
        .map(|p| format!("{command} takes '{}' there, a value", p.name))
        .unwrap_or_else(|| format!("{command} takes a value there"));
    // (the call as far as it shows where the literal stands)
    let before = match ordinal {
        0 => "",
        _ => "…; ",
    };
    format!(
        "'{command}({before}{lit})': a regex literal is a pattern and no value, and {takes}: \
         write the text it is to take, in quotes; the literal stands after '==' and '!==', as \
         a step's name, as an arm of the switch and as the operand of captures"
    )
}

/// The refusal of a list column named as one of a value's own
/// layers (spec: The Table, "List columns": "a header that declares
/// a list column under either is refused"). `key` is the key as
/// written, sigil and all.
fn layer_named_list_column(key: &str) -> String {
    let name = key.trim_start_matches('@');
    format!(
        "':{key}' reads a value's own {name}, the list of its entries, so no list column is \
         named '{name}': give the column another name"
    )
}

/// The key of a value's layer written where a list column is named,
/// `:@provenance` or `:@origin`, with or without brackets.
fn layer_key_as_column(o: &Operand) -> Option<&str> {
    match o {
        Operand::Typed { inner, .. } => layer_key_as_column(inner),
        Operand::ValueMeta { base, key }
            if matches!(**base, Operand::Topic)
                && matches!(key.as_str(), "@provenance" | "@origin") =>
        {
            Some(key)
        }
        _ => None,
    }
}

/// Whether `o` is the list read of the topic's field, `:@marks`
/// (spec: The Table, "List columns"): the key under the list sigil
/// that is none of a value's own layers.
fn is_list_read(o: &Operand) -> bool {
    matches!(
        o,
        Operand::ValueMeta { base, key }
            if matches!(**base, Operand::Topic)
                && crate::syntax::ast::list_read_key(key).is_some()
    )
}

/// Every typed projector written in a structured projector's shape
/// becomes the typed projector value (spec: Projectors, draft 166),
/// through the lists, records and tables that hold it; the bare
/// projections beside it are read on the base as before.
fn fold_typed(op: &mut Operand) {
    use crate::syntax::ast::TableRow;
    match op {
        Operand::Typed { .. } => head_projections(op),
        Operand::List(items) => items.iter_mut().for_each(fold_typed),
        Operand::Table { rows, .. } => {
            for row in rows {
                match row {
                    TableRow::List(items) => items.iter_mut().for_each(fold_typed),
                    TableRow::Record(items) => items.iter_mut().for_each(|(_, o)| fold_typed(o)),
                }
            }
        }
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Topic | Operand::Seed) => {
            for command in commands {
                if let Command::Func(call) = command {
                    for a in &mut call.args {
                        if let Arg::Expr(e) = a {
                            fold_typed(e);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}
