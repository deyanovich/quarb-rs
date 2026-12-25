//! The Quarb query engine.
//!
//! Quarb is a query language for *arbors* — tree-spanned graphs. This
//! crate is the engine: it lexes and parses a query, then evaluates
//! it against an [`ArborAdapter`] that maps some data source onto the
//! arbor model.
//!
//! It currently implements tree navigation in full (child, descendant,
//! parent, ancestor, and sibling steps; proximal/distal reach; the root
//! anchor; literal, glob, and `~(...)` regex name matching;
//! `<trait>` filters), scalar projection (`::` properties, `:` core
//! metadata, `:::` adapter metadata), `[...]` predicates (comparisons,
//! `&&`/`||`/`!`, structural conditions, index selection),
//! `||` union, `->` / `<-` crosslink navigation, `~` / `~~` the navop
//! star over every edge touching a node, path patterns
//! (`(...)` groups with subpath alternation and `+`/`*`/`{m;n}`
//! quantifiers — expansion under the adapter's
//! [quantifier bound](ArborAdapter::quantifier_bound) and
//! [frontier bound](ArborAdapter::frontier_bound)), and the register
//! system: per-thread `| f` transforms, `@| f` whole-context
//! aggregation, `| .` push and `| $.` recall of breadcrumbs, and
//! `| .(expr)` subcontexts for grouped aggregation. It also does
//! correlation: `E1 <=> E2[…$$0…]` joins two contexts, a predicate
//! referencing the driver as `$$0` and a prior expression's bound
//! node as `$$N`. It also
//! resolves cross-references: `::prop-->` maps a reference to its
//! target node (a JSON adapter follows a `$ref` JSON Pointer), the
//! reverse resolution `<--` (who refers here) and the value match
//! `=>`. See `doc/impl.tex`.
//!
//! ```
//! # use quarb::{ArborAdapter, NodeId, QueryResult, run};
//! # struct Empty;
//! # impl ArborAdapter for Empty {
//! #     fn root(&self) -> NodeId { NodeId(0) }
//! #     fn children(&self, _: NodeId) -> Vec<NodeId> { vec![] }
//! #     fn name(&self, _: NodeId) -> Option<String> { None }
//! # }
//! let hits = run("//*.rs", &Empty).unwrap();
//! assert!(matches!(hits, QueryResult::Nodes(ns) if ns.is_empty()));
//! ```

pub mod diagnostic;
pub mod error;
mod graph;
mod pipeline;
pub mod rich;
mod stdlib;
mod syntax;
pub use graph::reflect::QueryArbor;
pub use syntax::dotquai::{QuaiBlock, quai_blocks};
pub use syntax::expand::Form;
pub use value::QUARQ_TEXT_FIELD;
mod thread;
mod value;
// The public module paths, as they were before the layering.
pub use graph::complete;
pub use graph::digest::file_digest;
pub use graph::edges::GraphDeclaration;
pub use graph::host::{
    QueryResult, Traced, origin_provenance, origins_combined, resolved_provenance,
};
pub use graph::identity::{
    SiblingOrdinals, canonical_identity, canonical_identity_at_open, common_ancestor, is_url,
    locator_path, locator_path_held, name_path, source_modified,
};
pub use graph::layer::{
    Layer, ancestry_digests, digests_written, origins_bound, provenance_layer, provenance_layers,
    source_subtree_digests,
};
pub use graph::mount_string::{
    MountString, format_word, read_mount_string, read_mount_string_with, requoted_target,
    split_mount_strings, target_and_options, target_source, unquoted_target,
};
pub use graph::mounting;
pub use graph::run::{Run, inherited};
pub use graph::tabula::{Scientific, table_node_records, table_rows_of};
pub use graph::{
    adapter, autounits, conformance, koine, names, plan, reflect, rooted, source, target, trace,
};
#[cfg(feature = "kaiv")]
pub use pipeline::kaiv_out;
pub use pipeline::{
    EntryDigests, HostNames, PrettyMode, SessionMemory, SessionStore, next_arbor, session_memory,
};
pub use pipeline::{env, library};
pub use quarb_time::{calendar, calnames, datenames, durnames, regional};
/// The temporal fragment (the `quarb-time` crate, at its old paths).
pub use quarb_time::{period, temporal, timex};
pub use stdlib::pretty_value;
pub use stdlib::{
    pretty_precision, table_keys, tabulate, tabulate_in, tabulate_pretty, tabulate_pretty_in,
    tabulate_pretty_under, tabulate_with,
};
use syntax::{ast, lexer, parser, unparse};
pub use syntax::{highlight, man, registry};
pub use thread::prov::{Field, ORIGIN_CAP, Origin, Origins, Parts, Prov, Span, origin_bound};
pub use value::encoding::{base64, base64_decode, sha256, sha256_hex};
pub use value::pretty_float;
pub use value::split_seconds_pub;
pub use value::table::{
    TABLE_CSS, table_cells, table_columns, table_html, table_html_plain, table_html_under,
};
#[cfg(feature = "decode-formats")]
pub use value::yaml;
pub use value::{bibref, encoding, locale, number, quantity, table, translit};
// (`quarb_string`: a text as a Quarb string literal that reads back
// as the text, what a translator writes a literal with)
pub use value::{quarb_string, quote_name, quote_text};

pub use diagnostic::{Diagnostic, Severity};
pub use error::{Kind as ErrorKind, QuarbError, Result};
pub use graph::adapter::{
    ArborAdapter, Ask, Cap, Catalog, CatalogLookup, Cmp, Confidence, Conjunct, Estimate,
    ExternalRef, GraftRefusal, InstantFrom, Latency, LinkBy, LinkDir, NodeId, PlanAxis, Provenance,
    ProvenanceList, Selection, StepPlan, Surface, Unopened, item_index, item_name,
};

/// [`ArborAdapter`] under the name it had until 0.80, kept for one
/// release: an adapter written against the old name compiles as it
/// is. (The compiler tells nothing of a re-export that is marked
/// deprecated; the macro's old name, `forward_ast_adapter!`, is told
/// where it is used.)
#[deprecated(since = "0.80.0", note = "renamed `ArborAdapter`")]
pub use graph::adapter::ArborAdapter as AstAdapter;

pub use pipeline::env::{EnvKind, Environment};
pub use pipeline::library::CommandLibrary;

/// Run `f` with the units `units` declares as the run's own (a model
/// laid over a bare root: `qc --model rack.model '3U + 2in'`). A run
/// over an arbor installs its adapter's units itself; the
/// calculator's run has no adapter, knows the built-in units, and is
/// given a model's by this. Nothing else of the adapter reaches it:
/// the run and its refusals stay the calculator's own.
pub fn with_units_of<R>(units: &impl ArborAdapter, f: impl FnOnce() -> R) -> R {
    value::ambient::with_unit_scale(&|e| units.unit_scale(e), f)
}

/// The graph library's commands, by name (`pagerank`, `betweenness`,
/// …): what a model's `graph` statement may declare as a measure.
pub fn graph_measures() -> Vec<&'static str> {
    graph::library::GRAPH
        .commands()
        .iter()
        .map(|s| s.name)
        .collect()
}
pub use syntax::parser::{Defs, parse_scope_path, parse_value_expr};
/// The invocation instant, pinned once by the tool layer (`qua
/// --now`, or the clock read once at startup) and read by
/// adapters that would otherwise consult the wall clock when
/// resolving a relative window (`since=30m`). A pinned run
/// replays: evaluation never reads a clock, and neither does a
/// mount. `None` before the tool sets it — a library embedder
/// that never pins gets the old wall-clock behavior.
pub use value::ambient::{
    SentenceBonds, fetched, fetched_opt, invocation_instant, now_secs, raise_at_mount, record_info,
    record_refusal, record_uncast, record_warning, retract_diagnostics, sentence_bonds,
    set_invocation_instant, set_sentence_bonds, take_at_mount, take_refusal_diagnostic,
    warn_once_from_source,
};
pub use value::{
    ColumnType, Foreign, ForeignValue, NodeRef, Table, TableBuilder, Typing, Value,
    offset_spelling, offset_word,
};

/// The universal search over a step body: `*//BODY`, with the
/// wildcard supplied when the body opens with a trait expression or
/// a predicate (`trait <long-text>: [:: | cc > 300];` means every
/// node that passes).
pub fn step_body_query(body: &str) -> String {
    let body = body.trim();
    if body.starts_with(['<', '[']) {
        format!("*//*{body}")
    } else {
        format!("*//{body}")
    }
}

/// One path step's body, parsed — a name, a pattern, an
/// alternation, a trait expression, predicates, in any combination,
/// without the navigation operator — as a model's `trait <name>:
/// BODY;` declaration takes it. Test a node against it with
/// [`node_matches_step_body`]: decided at the node, no walk.
pub struct StepBody(ast::PathElem);

/// Parse `body` as one step's body; refuses anything beyond that
/// single step, and ordinal predicates (`[1]`, `[2..3]`), which
/// have no meaning at a single node.
pub fn parse_step_body(body: &str) -> Result<StepBody> {
    let q = parser::parse(&lexer::lex(&step_body_query(body))?)?;
    let refuse = |what: &str| {
        Err(QuarbError::parse(format!(
            "a trait declaration takes one step's body (a name, a pattern, \
             a trait expression, predicates), not {what}: '{body}'"
        )))
    };
    if !q.correlations.is_empty() || !q.pipeline.is_empty() {
        return refuse("a pipeline");
    }
    if q.branches.len() != 1 || q.branches[0].projection.is_some() {
        return refuse("a projection or a union");
    }
    if q.branches[0].steps.len() != 1 {
        return refuse("a path");
    }
    let elem = q
        .branches
        .into_iter()
        .next()
        .unwrap()
        .steps
        .into_iter()
        .next()
        .unwrap();
    let preds = match &elem {
        ast::PathElem::Step(s) => &s.predicates,
        ast::PathElem::Group(g) => &g.predicates,
        _ => return refuse("that"),
    };
    if preds.iter().any(|p| {
        matches!(
            p,
            ast::Predicate::Index(_)
                | ast::Predicate::Range(..)
                | ast::Predicate::Positions(_)
                | ast::Predicate::Computed(_)
        )
    }) {
        return refuse("an ordinal predicate");
    }
    // a condition that reads its own ordinal (`$ord`) selects as a
    // position does, and one node stands in no list
    if preds
        .iter()
        .any(|p| matches!(p, ast::Predicate::Expr(e) if crate::syntax::local_ordinal::reads(e)))
    {
        return refuse("a condition on the node's own ordinal ('$ord')");
    }
    Ok(StepBody(elem))
}

/// Check that `body` parses as one step's body (see
/// [`parse_step_body`]).
pub fn validate_step_body(body: &str) -> Result<()> {
    parse_step_body(body).map(|_| ())
}

/// Whether `node` would match the step body as a step of a path:
/// decided at the node, the predicates evaluated there, nothing walked.
pub fn node_matches_step_body(adapter: &impl ArborAdapter, node: NodeId, body: &StepBody) -> bool {
    graph::steps::node_matches_elem(adapter, node, &body.0)
}

/// A value expression parsed once, evaluated at nodes
/// ([`node_value`]): what a model's `property` statement holds.
#[derive(Debug, Clone)]
pub struct ValueExpr(ast::Operand);

impl ValueExpr {
    /// Parse the text right of `=` (see [`parse_value_expr`]).
    pub fn parse(text: &str) -> Result<ValueExpr> {
        parse_value_expr(text).map(ValueExpr)
    }
}

/// The values of `expr` at `node` — the thread standing on the node,
/// `::prop` its properties, no register, no topic — as a predicate's
/// operands are evaluated at a candidate (ruling 2026-11-08, the
/// property statement; the sibling of [`node_matches_step_body`]).
/// Several values for an operand that yields several; none for a
/// null one.
pub fn node_value(adapter: &impl ArborAdapter, node: NodeId, expr: &ValueExpr) -> Vec<Value> {
    let ext = graph::navigate::GraphExt::continuing(node);
    let trace = graph::correlate::Correlation::default();
    let scope = pipeline::Scope::at(&ext);
    pipeline::operand::eval_operand(adapter, &ext, &expr.0, &trace, scope)
}

/// A scope of child steps, as a model's `property` statement names
/// the nodes a declaration covers: `/legs/*`, `/flights/*[::carrier
/// = "JP"]`. Each step is matched against the node's ancestor chain
/// ([`node_in_scope`]); a descendant axis, a group or any other
/// element is refused, since membership is read per node, never by
/// a walk.
#[derive(Debug, Clone)]
pub struct ScopeSteps(Vec<ast::PathElem>);

impl ScopeSteps {
    pub fn parse(text: &str) -> Result<ScopeSteps> {
        let path = parse_scope_path(text)?;
        for elem in &path.0 {
            match elem {
                ast::PathElem::Step(s) if matches!(s.axis, ast::Axis::Child) => {}
                ast::PathElem::Step(_) => {
                    return Err(QuarbError::parse(format!(
                        "a property's scope is a path of child steps ('/legs/*', \
                         '/flights/*[::carrier = \"JP\"]'); a descendant axis walks, and \
                         membership is read at the node: '{text}'"
                    )));
                }
                _ => {
                    return Err(QuarbError::parse(format!(
                        "a property's scope is a path of child steps, not a group or a \
                         pattern: '{text}'"
                    )));
                }
            }
        }
        Ok(ScopeSteps(path.0))
    }

    /// How deep the scope's nodes stand under the root.
    pub fn depth(&self) -> usize {
        self.0.len()
    }

    /// Whether every step is a bare name or a star — membership then
    /// costs a name test per ancestor and needs no memo.
    pub fn plain(&self) -> bool {
        self.0.iter().all(|e| match e {
            ast::PathElem::Step(s) => {
                s.predicates.is_empty() && s.traits.is_empty() && s.labels.is_empty()
            }
            _ => false,
        })
    }

    /// The scope as query text.
    pub fn text(&self) -> String {
        unparse::elems(&self.0)
    }
}

/// Whether `node` stands in the scope: its ancestors from the root
/// down match the scope's steps one for one, the node the last.
pub fn node_in_scope(adapter: &impl ArborAdapter, node: NodeId, scope: &ScopeSteps) -> bool {
    let root = adapter.root();
    let mut chain = Vec::with_capacity(scope.0.len() + 1);
    let mut cur = Some(node);
    while let Some(n) = cur {
        if n == root {
            break;
        }
        chain.push(n);
        if chain.len() > scope.0.len() {
            return false;
        }
        cur = adapter.parent(n);
    }
    if cur.is_none() || chain.len() != scope.0.len() {
        return false;
    }
    chain.reverse();
    chain
        .iter()
        .zip(scope.0.iter())
        .all(|(n, elem)| graph::steps::node_matches_elem(adapter, *n, elem))
}

/// A value cast to a column type as a declared column casts its
/// cells (`<int>`, `<_km>`, `<instant>`): `None` where it does not
/// cast.
pub fn cast_value(v: &Value, t: &ColumnType) -> Option<Value> {
    value::cast_cell(v, t)
}

/// Convert a refusal recorded during evaluation into an error. The
/// eval layer below the entry points has no error channel; a walk
/// that would return a silently incomplete answer (e.g. a
/// quantifier cut off at the bound) records a refusal instead, and
/// the entry points surface it here.
fn checked<T>(result: T) -> Result<T> {
    match value::ambient::take_refusal_diagnostic() {
        Some(d) => Err(QuarbError::refused(d.message)
            .with_code(d.code)
            .with_site(d.site)),
        None => Ok(result),
    }
}

/// A query's closing serialization for people — `@| csv` or
/// `@| pretty` as the last command — taken off for the tool to render.
#[derive(Debug, Clone)]
pub struct ClosingTable {
    pub csv: bool,
    /// The named columns, in order; empty for every field.
    pub columns: Vec<String>,
    /// The delimiter `csv(";")` names, when it names one.
    pub delimiter: Option<u8>,
    /// `@| pretty`: the digits after the point a float is drawn with
    /// (spec: Output Commands, draft 166), `-p=n`; `None` under
    /// `table` and `csv`, which keep every digit.
    pub pretty: Option<usize>,
    /// `@| pretty(--locale=tag)`: the tag of the grid's own locale,
    /// as the query writes it (the user's ruling of 2026-12-23,
    /// L117); `None` where the command names none. The grid's
    /// numbers are then written under the run's locale, if it has
    /// one, and no text of it is taken for a number.
    pub locale: Option<String>,
    /// `@| pretty(--locale=tag --grouping)`: the digits grouped
    /// under the grid's own locale.
    pub grouping: bool,
}

impl ClosingTable {
    /// The grid's own locale, the one the command names
    /// (`--locale=tag`, its digits grouped where `--grouping`
    /// stands beside it): under it, and under it alone, a text
    /// that writes a number in the locale's form stands as a
    /// number does ([`tabulate_pretty_under`],
    /// [`table_html_under`]). `None` where the command names no
    /// locale, and where it names the canonical form
    /// (`--locale=C`), which is none. (A tag no table covers is
    /// refused where the command runs, and at the run's door where
    /// a host took the command off before it.)
    pub fn own_locale(&self) -> Option<locale::OutputLocale> {
        self.locale.as_deref().and_then(|tag| {
            locale::for_tag(tag).map(|mut l| {
                l.grouping = self.grouping;
                l
            })
        })
    }

    /// The locale the closing grid's numbers are written under:
    /// its own where the command names one ([`Self::own_locale`]),
    /// else `run`, the locale the host prints under; `None` is no
    /// locale. The canonical form named (`--locale=C`) is no
    /// locale, whatever the host prints under.
    pub fn locale_under(&self, run: Option<locale::OutputLocale>) -> Option<locale::OutputLocale> {
        match &self.locale {
            None => run,
            Some(_) => self.own_locale(),
        }
    }

    /// The two drawings of a closing `@| pretty` whose host draws
    /// the table itself, of `rows` as [`table_rows_of`] reads them:
    /// the text grid and the HTML grid, under the command's options
    /// as the reference tool reads them (the backlog's WI139: the
    /// session's host, the Python host and the playground drew the
    /// plain grid and read none of them). A float is drawn with the
    /// command's digits ([`Self::pretty`]: `-p=n`, else the
    /// session's, else six); a number is written under the grid's
    /// own locale, else under `host`, the locale the host prints
    /// under where it has one ([`Self::locale_under`]); under the
    /// grid's own locale alone a text that writes a number in its
    /// form stands as a number does ([`Self::own_locale`]). In the
    /// text grid a numeric column is right-aligned on its mark, as
    /// `pretty` draws it everywhere; the HTML grid marks one
    /// `class="num"`.
    pub fn drawn(&self, rows: &[Value], host: Option<locale::OutputLocale>) -> (String, String) {
        let columns = (!self.columns.is_empty()).then_some(self.columns.as_slice());
        let precision = self.pretty.unwrap_or(6);
        let own = self.own_locale();
        let locale = self.locale_under(host);
        let text = match (&own, &locale) {
            (Some(l), _) => stdlib::tabulate_pretty_under(rows, columns, l, precision),
            (None, Some(l)) => stdlib::tabulate_pretty_in(rows, columns, l, precision),
            (None, None) => {
                stdlib::tabulate_pretty(rows, columns, b',', &stdlib::plain_cell, precision)
            }
        };
        let html = value::table::table_html_drawn(
            rows,
            columns,
            precision,
            locale.as_ref(),
            own.is_some(),
        );
        (text, html)
    }
}

/// What a run leaves for its caller.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// A node set, or scalar values if the query ends in a
    /// projection.
    pub result: QueryResult,
    /// The closing `@| csv` / `@| pretty` taken off for rendering
    /// ([`Query::for_rendering`]), with the rows standing in
    /// `result` as they were before it.
    pub closing: Option<ClosingTable>,
    /// The unresolved external references: the identifiers of
    /// documents the query referenced but could not reach (not
    /// mounted, no tree declared for them).
    pub refs: Vec<String>,
    /// The static plan the run was made under, when the run asked
    /// for it (`Run::plan`) or held it to a budget.
    pub plan: Option<plan::Plan>,
    /// The HTML form of the drawing the query closed in (`@| tree`,
    /// `@| histogram`), beside the text in `result`: a browser host
    /// renders it where the terminal prints the text
    /// ([`closes_with_drawing`]); dressed with [`TABLE_CSS`].
    pub html: Option<String>,
    /// The warnings and infos the run raised, in raising order
    /// (spec: Diagnostics): they accompany the answer, where an
    /// error withholds it ([`QuarbError::diagnostic`]). A host shows
    /// them down to its level and never merges them with another
    /// query's.
    pub diagnostics: Vec<Diagnostic>,
}

/// A parsed query, ready to run against an adapter under a
/// [`Run`]: parse once, run many.
#[derive(Debug, Clone)]
pub struct Query {
    ast: ast::Query,
    closing: Option<ClosingTable>,
    /// The closing `@| pretty` a host took off before the run
    /// ([`Query::without_closing`]): the command never runs, so what
    /// it refuses and what it reads where it runs are answered for
    /// it at the run's door.
    taken: Option<ast::FnCall>,
    /// What the parse has to tell beside the answer: a macro's
    /// expansion runs there, and a deprecated spelling in its
    /// template is told by every run of the query.
    told: Vec<Diagnostic>,
}

/// Whether `text` is a query whose closing command is `@| pretty` —
/// the browser hosts' rule: such a result renders as the HTML grid
/// ([`table_html`]), everything else stays text. A query that does
/// not parse closes with nothing.
pub fn closes_with_table(text: &str) -> bool {
    lexer::lex(text)
        .and_then(|tokens| parser::parse(&tokens))
        .ok()
        .and_then(|q| match q.pipeline.last() {
            Some(ast::Command::Agg(call)) => Some(call.name == "pretty"),
            _ => None,
        })
        .unwrap_or(false)
}

/// What the session statement that heads a query says of the
/// provenance layer: `session(--prov) | …` asks for it, `--prov=off`
/// stops asking, and a query with no such statement says nothing.
fn heading_layer(query: &ast::Query) -> Option<bool> {
    let Some(ast::Command::Func(call)) = query.pipeline.first() else {
        return None;
    };
    if call.name != "session" {
        return None;
    }
    call.args.iter().rev().find_map(|a| match a {
        ast::Arg::Opt { name, value: None } if name == "--prov" => Some(true),
        ast::Arg::Opt {
            name,
            value: Some(ast::Operand::Lit(Value::Str(word))),
        } if name == "--prov" && word == "off" => Some(false),
        _ => None,
    })
}

/// What the session statement that heads a query says of the digests
/// of an entry: `session(--node-digest) | …` asks for that digest
/// and `--node-digest=off` stops asking, over `standing`, what the
/// session asks as the run starts.
fn heading_digests(query: &ast::Query, standing: EntryDigests) -> EntryDigests {
    let mut asked = standing;
    let Some(ast::Command::Func(call)) = query.pipeline.first() else {
        return asked;
    };
    if call.name != "session" {
        return asked;
    }
    for a in &call.args {
        let ast::Arg::Opt { name, value } = a else {
            continue;
        };
        let on = match value {
            None => true,
            Some(ast::Operand::Lit(Value::Str(word))) if word == "off" => false,
            _ => continue,
        };
        if let Some(setting) = asked.named(name) {
            *setting = on;
        }
    }
    asked
}

/// The digests a run of `text` is asked for with its layer
/// ([`Query::asks_digests`]), for a host that holds the text alone. A
/// query that does not parse asks what stands.
pub fn digests_asked(text: &str, standing: EntryDigests) -> EntryDigests {
    lexer::lex(text)
        .and_then(|tokens| parser::parse(&tokens))
        .ok()
        .map_or(standing, |q| heading_digests(&q, standing))
}

/// Whether a run of `text` is asked for the provenance layer (spec:
/// The Provenance Layer): `standing`, what the session asks as the
/// run starts, unless the query is headed by the session statement
/// that says otherwise. A host asks before the run, since the layer
/// is made for the run that asks; a query that does not parse asks
/// what stands.
pub fn layer_asked(text: &str, standing: bool) -> bool {
    lexer::lex(text)
        .and_then(|tokens| parser::parse(&tokens))
        .ok()
        .and_then(|q| heading_layer(&q))
        .unwrap_or(standing)
}

/// Whether `text` is a query whose closing command is a session
/// push, `| ,name`: the hosts that print no line for one ask the
/// parsed query (a host asked the text for a `|` followed by a
/// comma, and a string that held the two printed nothing). A query
/// that does not parse closes with nothing.
pub fn closes_with_session_push(text: &str) -> bool {
    lexer::lex(text)
        .and_then(|tokens| parser::parse(&tokens))
        .is_ok_and(|q| matches!(q.pipeline.last(), Some(ast::Command::SessionPush(_))))
}

/// Whether `text` is a query whose closing command is a drawing —
/// `@| tree` or `@| histogram` — whose run leaves an HTML form in
/// [`Outcome::html`] beside the text: the browser hosts render
/// that form, as they render the grid of a query closing in
/// `@| pretty`. A query that does not parse closes with nothing.
pub fn closes_with_drawing(text: &str) -> bool {
    lexer::lex(text)
        .and_then(|tokens| parser::parse(&tokens))
        .ok()
        .and_then(|q| match q.pipeline.last() {
            Some(ast::Command::Agg(call)) => {
                Some(matches!(call.name.as_str(), "tree" | "histogram"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

/// One previous-line form found in a line: where its designator
/// stands (the `_` or the `-N` after the sigil, the part a label
/// replaces), how many labelled lines back it names, and the form
/// as written, for a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousLine {
    /// Character offset of the designator.
    pub start: usize,
    /// Character offset past the designator.
    pub end: usize,
    /// 1 for `&_` and `&-1`, N for `&-N`.
    pub back: usize,
    /// The form as written: `&_`, `&-2`, `(=_)`, `(=-2)`.
    pub written: String,
}

/// The stored-result suffix at the head of a session's line (rulings
/// 2026-11-25: `&N=`, with `&_=` and `&-N=`; rounded `(=N=)`, with
/// `(=_=)` and `(=-N=)`, the suffix inside the parentheses): the
/// character offset of the `=` that touches the reference the line
/// opens with and is followed by the line's end or by its pipe tail
/// (after the closing parenthesis, in the rounded spelling), and
/// whether the spelling is the rounded one. `&1 = 3` is a comparison
/// and `&1=3` no reference: neither has one.
pub fn stored_suffix_at(line: &str) -> Option<(usize, bool)> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = chars.iter().position(|c| !c.is_whitespace())?;
    let rounded = match (chars.get(i), chars.get(i + 1)) {
        (Some('&'), _) => {
            i += 1;
            false
        }
        (Some('('), Some('=')) => {
            i += 2;
            true
        }
        _ => return None,
    };
    match chars.get(i)? {
        '_' => i += 1,
        c => {
            if *c == '-' {
                i += 1;
            }
            let digits = chars[i..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 {
                return None;
            }
            i += digits;
        }
    }
    if chars.get(i) != Some(&'=') {
        return None;
    }
    let after = if rounded {
        if chars.get(i + 1) != Some(&')') {
            return None;
        }
        i + 2
    } else {
        i + 1
    };
    match chars.get(after) {
        None => Some((i, rounded)),
        Some(c) if c.is_whitespace() || matches!(c, '|' | '@' | '*') => Some((i, rounded)),
        Some(_) => None,
    }
}

/// The previous-line forms of a line, in order (ruling 2026-11-11):
/// `&_`, the line before this one, and `&-N`, the line N back, with
/// their rounded twins `(=_)` and `(=-N)`. They are the interactive
/// hosts' forms, as `&N` is: a host resolves them to a label before
/// the engine parses anything ([`resolve_previous_line`]), and a
/// `.quai` file does not carry them. Only `&_` and `&-N` followed
/// by something that cannot continue a name are the forms (`&_x`,
/// `&-2x` stay what they were), and only where the sigil is the
/// query's own token, never inside a text or a comment. A line
/// that does not lex holds none: the engine says why.
pub fn previous_line_forms(line: &str) -> Vec<PreviousLine> {
    // A session's stored-result suffix (`&_=`, `&-2= | upper`) is the
    // host's and no token of the language: a glued `=` does not lex,
    // and a line that does not lex holds no form. The line is lexed
    // without it; the offsets stay what they are.
    // (in the rounded spelling the suffix stands inside the
    // parentheses, where the live marker `!` lexes: the line is lexed
    // with that in its place)
    let masked = stored_suffix_at(line).map(|(at, rounded)| {
        let stand_in = if rounded { '!' } else { ' ' };
        line.chars()
            .enumerate()
            .map(|(i, c)| if i == at { stand_in } else { c })
            .collect::<String>()
    });
    let Ok((tokens, spans)) = lexer::lex_spanned(masked.as_deref().unwrap_or(line)) else {
        return Vec::new();
    };
    let chars: Vec<char> = line.chars().collect();
    let at = |j: usize| chars.get(j).copied();
    // the designator at `from`: its end and how far back it names
    let designator = |from: usize| -> Option<(usize, usize)> {
        match at(from)? {
            '_' => Some((from + 1, 1)),
            '-' => {
                let mut end = from + 1;
                while at(end).is_some_and(|c| c.is_ascii_digit()) {
                    end += 1;
                }
                let digits: String = chars[from + 1..end].iter().collect();
                digits.parse::<usize>().ok().map(|back| (end, back))
            }
            _ => None,
        }
    };
    let mut out = Vec::new();
    for (token, &(start, _)) in tokens.iter().zip(&spans) {
        if !matches!(token, lexer::Token::Amp) {
            continue;
        }
        // the sigil, or the rounded spelling `(=…)` it lexes from
        let (from, rounded) = match (at(start), at(start + 1)) {
            (Some('&'), _) => (start + 1, false),
            (Some('('), Some('=')) => (start + 2, true),
            _ => continue,
        };
        let Some((end, back)) = designator(from) else {
            continue;
        };
        let (closes, last) = if rounded {
            // `(=_)`, and `(=_!)`, `(=_=)` with the live marker or
            // the stored result's suffix
            let close = if matches!(at(end), Some('!' | '=')) {
                end + 1
            } else {
                end
            };
            (at(close) == Some(')'), close + 1)
        } else {
            (
                !at(end).is_some_and(|c| lexer::is_name_char(c) || c == '('),
                end,
            )
        };
        if closes {
            out.push(PreviousLine {
                start: from,
                end,
                back,
                written: chars[start..last.min(chars.len())].iter().collect(),
            });
        }
    }
    out
}

/// `line` with its previous-line forms rewritten to the labels they
/// name. `label` answers the label of the line `back` lines back
/// among the session's labelled lines (1 the latest), `None` where
/// there is none; `count` is how many labelled lines there are. A
/// suffix (`&_=`, `&_!`) and a pipe tail stay as written, so the
/// resolved line is read as the `&N` line it now is. `Ok(None)`
/// when the line holds no such form; `Err` when one reaches before
/// the first line.
pub fn resolve_previous_line_with(
    line: &str,
    count: usize,
    label: impl Fn(usize) -> Option<usize>,
) -> std::result::Result<Option<String>, String> {
    let forms = previous_line_forms(line);
    if forms.is_empty() {
        return Ok(None);
    }
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    for form in &forms {
        let written = &form.written;
        if form.back == 0 {
            return Err(format!(
                "'{written}' names this line itself: the line before this one is '&_' (or '&-1')"
            ));
        }
        if count == 0 {
            return Err(format!("'{written}': no line before this one"));
        }
        let Some(label) = label(form.back) else {
            return Err(format!(
                "'{written}': no line {} back ({count} ran before this one)",
                form.back
            ));
        };
        out.extend(&chars[at..form.start]);
        out.push_str(&label.to_string());
        at = form.end;
    }
    out.extend(&chars[at..]);
    Ok(Some(out))
}

/// [`resolve_previous_line_with`] for a session whose labels are
/// the numbers 1 to `last` (quai, the wasm session): `&_` is
/// `&{last}`, `&-2` the one before it.
pub fn resolve_previous_line(
    line: &str,
    last: usize,
) -> std::result::Result<Option<String>, String> {
    resolve_previous_line_with(line, last, |back| (back <= last).then(|| last + 1 - back))
}

/// What a notebook file or cell answers a previous-line form with:
/// "the previous cell" breaks in silence when cells are reordered,
/// so a file names its cell.
pub fn previous_line_in_a_file(line: &str) -> Option<String> {
    let form = previous_line_forms(line).into_iter().next()?;
    Some(format!(
        "'{}' is the interactive form of a session: a notebook names its cell ('&N')",
        form.written
    ))
}

impl Query {
    /// Lex and parse `text` with the dataset at hand (data-aware
    /// macros read it at expansion time), under the ambient options.
    pub fn parse(text: &str, adapter: &impl ArborAdapter) -> Result<Query> {
        Query::parse_with(text, &Defs::default(), adapter, &inherited())
    }

    /// [`Query::parse`] with a pre-seeded fragment table and the
    /// options a macro body expands under (its shell gate, its
    /// instant).
    pub fn parse_with(
        text: &str,
        defs: &Defs,
        adapter: &impl ArborAdapter,
        run: &Run,
    ) -> Result<Query> {
        let _scope = graph::run::enter(Some(run.clone()));
        let (tokens, spans) = lexer::lex_spanned(text)?;
        let expander = graph::reflect::Reflector::new(Some(adapter));
        let ast = parser::with_head_topic(run.topic.is_some(), || {
            parser::parse_with_data_spanned(&tokens, Some(&spans), defs.clone(), &expander)
        })?;
        Ok(Query {
            ast,
            closing: None,
            taken: None,
            told: expander.take_told(),
        })
    }

    /// For a tool that renders under an output locale: when the
    /// query closes with `@| csv` or `@| pretty`, the run returns the
    /// rows as they stand before that command, with its shape in
    /// [`Outcome::closing`], and the tool tabulates them itself
    /// (`tabulate_in` with its locale's cells and delimiter). The
    /// command anywhere else, and every other command, yields the same
    /// values as under a plain run — a value never depends on a
    /// locale.
    pub fn for_rendering(mut self) -> Query {
        if let Some(ast::Command::Agg(call)) = self.ast.pipeline.last_mut()
            && matches!(call.name.as_str(), "csv" | "pretty")
        {
            let (delimiter, columns) = stdlib::split_csv_delimiter(call);
            self.closing = Some(ClosingTable {
                csv: call.name == "csv",
                columns: columns
                    .iter()
                    .filter_map(|a| match a {
                        ast::Arg::Lit(Value::Str(s)) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                delimiter,
                pretty: (call.name == "pretty").then(|| stdlib::pretty_precision(call)),
                locale: stdlib::closing_locale(call),
                grouping: stdlib::closing_grouping(call),
            });
            // The command stays the command it is, marked: it reads
            // its rows and its options as ever (a node as the record
            // of the columns asked of it, a precision written as an
            // expression read where the command runs) and hands the
            // rows back in place of the table. (It was replaced by a
            // stand-in under a name of its own, which no rule of
            // `pretty` knew: `@| pretty(--precision=0 + 1)` was drawn
            // with six digits wherever a tool drew it.)
            call.args.push(ast::Arg::Named {
                name: stdlib::ROWS_FOR_RENDERING.to_string(),
                value: Value::Null,
            });
        }
        self
    }

    /// For a host that draws the table itself (the HTML grid of the
    /// browser hosts): when the query closes with `@| pretty`, the
    /// closing command is taken off entirely, its shape kept in
    /// [`Outcome::closing`], and the run yields what stands before
    /// it — a node set when the query selected nodes (a document's
    /// own table, say), values when it projected them. Unlike
    /// [`for_rendering`](Self::for_rendering), no stand-in command
    /// turns the nodes into their names; [`table_rows_of`] reads
    /// them into rows. A query closing with `@| csv`, or with any
    /// other command, runs as it stands.
    pub fn without_closing(mut self) -> Query {
        if let Some(ast::Command::Agg(call)) = self.ast.pipeline.last()
            && call.name == "pretty"
        {
            let (delimiter, columns) = stdlib::split_csv_delimiter(call);
            self.closing = Some(ClosingTable {
                csv: false,
                columns: columns
                    .iter()
                    .filter_map(|a| match a {
                        ast::Arg::Lit(Value::Str(s)) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                delimiter,
                pretty: (call.name == "pretty").then(|| stdlib::pretty_precision(call)),
                locale: stdlib::closing_locale(call),
                grouping: stdlib::closing_grouping(call),
            });
            // (the command never runs: what it refuses where it
            // runs, a tag no table covers and a `--grouping` with no
            // locale beside it, is refused at the run's door, and
            // its digits are read there)
            if let Some(ast::Command::Agg(call)) = self.ast.pipeline.pop() {
                self.taken = Some(call);
            }
        }
        self
    }

    /// Evaluate against `adapter` under `run`.
    ///
    /// Errors: a refusal (a feature the engine does not implement, a
    /// shell command with the gate closed, an argument of the wrong
    /// kind); a malformed query is refused at [`Query::parse`].
    pub fn run(&self, adapter: &impl ArborAdapter, run: &Run) -> Result<Outcome> {
        let (result, plan) = self.over(adapter, run, || {
            graph::host::eval_with(&self.ast, adapter, Some(run.clone()))
        })?;
        let mut outcome = self.outcome(result, plan);
        // A closing `@| pretty` taken off before the run: its digits
        // as the command reads them where it runs, what it writes,
        // else the session's, else six. (They were read where the
        // command was taken off, outside the run, where no session
        // is: `session(--precision=2)` drew a host's grid with six.)
        if let (Some(call), Some(closing)) = (&self.taken, outcome.closing.as_mut()) {
            closing.pretty = Some(
                stdlib::written_precision(call)
                    .or_else(|| run.session.as_ref().map(|s| s.borrow().precision))
                    .unwrap_or(6),
            );
        }
        Ok(outcome)
    }

    /// What a closing `@| pretty` taken off before the run
    /// ([`Query::without_closing`]) refuses where it runs: a locale
    /// no table covers, a tag that is not written in the query, a
    /// `--grouping` with no locale beside it. The command never
    /// runs under a host that draws the table itself, and such a
    /// host drew the grid with no word (the backlog's WI139); the
    /// refusal is the command's own, code and site and sentence, as
    /// the tool tells it.
    fn taken_refusal(&self) -> Result<()> {
        match self.taken.as_ref().map(stdlib::pretty_locale) {
            Some(Err(why)) => Err(QuarbError::refused(why)
                .with_code(diagnostic::REFUSED)
                .with_site("query")),
            _ => Ok(()),
        }
    }

    /// What every door onto an arbor does around its evaluation: the
    /// gate, the plan held to the run's budget before anything runs,
    /// the refusal a walk recorded made the error, and the omission
    /// warning, once, where the source dropped whole nodes for the
    /// caller (spec: omitted data). One place: the traced door once
    /// skipped the plan, so a budget did not guard a run that asked
    /// for provenance.
    fn over<T>(
        &self,
        adapter: &impl ArborAdapter,
        run: &Run,
        evaluate: impl FnOnce() -> T,
    ) -> Result<(T, Option<plan::Plan>)> {
        pipeline::gate(&self.ast, &run.options())?;
        self.taken_refusal()?;
        let plan = self.planned(adapter, run)?;
        let result = checked(evaluate())?;
        if adapter.nodes_withheld() {
            value::ambient::record_omitted_nodes();
        }
        graph::reflect::kinds_renamed(&self.ast, adapter, run);
        Ok((result, plan))
    }

    /// A run's result with what the run hands beside it.
    fn outcome(&self, result: QueryResult, plan: Option<plan::Plan>) -> Outcome {
        let closing = self.closing_as_read();
        Outcome {
            result,
            closing,
            refs: pipeline::take_refs(),
            plan,
            html: pipeline::take_drawing_html(),
            diagnostics: self.take_told(),
        }
    }

    /// The lines of the run just ended, after those the parse left
    /// for it (a macro's expansion), each told once.
    fn take_told(&self) -> Vec<Diagnostic> {
        let mut lines = self.told.clone();
        for line in value::ambient::take_diagnostics() {
            if !lines
                .iter()
                .any(|d| d.code == line.code && d.message == line.message)
            {
                lines.push(line);
            }
        }
        lines
    }

    /// Run at the calculator: no arbor, the run's topic on the head,
    /// every thread standing nowhere. The result is always values.
    pub fn run_calc(&self, run: &Run) -> Result<Outcome> {
        pipeline::gate(&self.ast, &run.options())?;
        let values = checked(graph::host::eval_calc(&self.ast, Some(run.clone())))?;
        Ok(self.outcome(QueryResult::Values(values), None))
    }

    /// The calculator's traced run: every value with its provenance.
    pub fn run_traced_prov_calc(&self, run: &Run) -> Result<Vec<Traced>> {
        pipeline::gate(&self.ast, &run.options())?;
        checked(graph::host::eval_calc_traced(&self.ast, Some(run.clone())))
    }

    /// The static plan when the run asks for it, held to the run's
    /// budget: a query the estimate puts beyond the budget is
    /// refused here, before anything runs.
    fn planned(&self, adapter: &impl ArborAdapter, run: &Run) -> Result<Option<plan::Plan>> {
        if !run.plan && run.budget.is_none() {
            return Ok(None);
        }
        let plan = match &run.budget {
            Some(budget) => plan::of_within(&self.ast, adapter, budget.cap()),
            None => plan::of(&self.ast, adapter),
        };
        if let Some(budget) = &run.budget
            && let Some(why) = budget.exceeded_by(&plan)
        {
            return Err(QuarbError::refused(why));
        }
        Ok(Some(plan))
    }

    /// Like [`Query::run`], returning the final threads as `(node,
    /// topic)` pairs, so each result value still knows which node
    /// produced it — the provenance-bearing form used by typed
    /// emission (`qua --daiv`). A `None` topic is a node result.
    pub fn run_traced(
        &self,
        adapter: &impl ArborAdapter,
        run: &Run,
    ) -> Result<Vec<(NodeId, Option<Value>)>> {
        Ok(self
            .run_traced_prov(adapter, run)?
            .into_iter()
            .map(|t| (t.node, t.topic))
            .collect())
    }

    /// Like [`Query::run_traced`], with each value's provenance: the
    /// origins of its topic, per field for a record
    /// ([`graph::host::Traced`]).
    ///
    /// Held to the run's budget before anything runs, as
    /// [`Query::run`] is: this door skipped the plan, so a budget
    /// did not guard a run that asked for provenance.
    pub fn run_traced_prov(&self, adapter: &impl ArborAdapter, run: &Run) -> Result<Vec<Traced>> {
        let (rows, _) = self.over(adapter, run, || {
            graph::host::eval_traced_prov_with(&self.ast, adapter, Some(run.clone()))
        })?;
        Ok(rows)
    }

    /// The traced run with what [`Query::run`] hands beside its
    /// result: the unresolved references and the diagnostics. A host
    /// that prints provenance tells them as it tells a plain run's
    /// (they were left behind, and `qua --kaiv` lost every warning).
    pub fn run_traced_told(
        &self,
        adapter: &impl ArborAdapter,
        run: &Run,
    ) -> Result<(Vec<Traced>, Vec<String>, Vec<Diagnostic>)> {
        let rows = self.run_traced_prov(adapter, run)?;
        Ok((rows, pipeline::take_refs(), self.take_told()))
    }

    /// The calculator's traced run, with its diagnostics.
    pub fn run_traced_told_calc(&self, run: &Run) -> Result<(Vec<Traced>, Vec<Diagnostic>)> {
        let rows = self.run_traced_prov_calc(run)?;
        Ok((rows, self.take_told()))
    }

    /// The closing table command that [`for_rendering`](Self::for_rendering)
    /// or [`without_closing`](Self::without_closing) took for the host
    /// to draw, where the query closes with one: what a run's
    /// [`Outcome::closing`] holds, for a door that hands no outcome
    /// (the traced one).
    pub fn closing(&self) -> Option<ClosingTable> {
        self.closing_as_read()
    }

    /// The closing table with what the run that has just ended read
    /// for it: the digits of `@| pretty` where the option is an
    /// expression, and the columns of the one table the command
    /// read where it names none (a table with no rows has its header
    /// nowhere else). Before a run it is the closing table as the
    /// query writes it.
    fn closing_as_read(&self) -> Option<ClosingTable> {
        let mut closing = self.closing.clone();
        let digits = value::ambient::take_closing_precision();
        let columns = value::ambient::take_closing_columns();
        if let Some(c) = closing.as_mut() {
            if c.pretty.is_some()
                && let Some(read) = digits
            {
                c.pretty = Some(read);
            }
            if c.columns.is_empty()
                && let Some(read) = columns
            {
                c.columns = read;
            }
        }
        closing
    }

    /// Whether a run of this query is asked for the provenance
    /// layer ([`layer_asked`]): `standing`, what the session asks as
    /// the run starts, unless the query is headed by the session
    /// statement that says otherwise.
    pub fn asks_layer(&self, standing: bool) -> bool {
        heading_layer(&self.ast).unwrap_or(standing)
    }

    /// The digests a run of this query is asked for, each entry of
    /// its layer bearing them (spec: The Provenance Layer, "it is
    /// one layer whatever was asked"): `standing`, what the session
    /// asks as the run starts, with what the session statement that
    /// heads the query says of each. A host hands them to the run
    /// ([`Run::entry_digests`]), and a run that asks for a digest
    /// and for no provenance has a layer of digests
    /// ([`Layer::digests_alone`]).
    pub fn asks_digests(&self, standing: EntryDigests) -> EntryDigests {
        heading_digests(&self.ast, standing)
    }

    /// The static plan: what the query will touch, step by step,
    /// with what `adapter` says it would apply from its catalog —
    /// no node is read ([`plan::of`]).
    pub fn plan(&self, adapter: &dyn ArborAdapter) -> plan::Plan {
        plan::of(&self.ast, adapter)
    }

    /// The static plan priced under `budget`: every estimator may
    /// stop at the first entry past it ([`Cap`]), so a listing of
    /// a hundred thousand files costs a thousand reads under
    /// `rows=1000`.
    pub fn plan_within(&self, adapter: &dyn ArborAdapter, budget: &plan::Budget) -> plan::Plan {
        plan::of_within(&self.ast, adapter, budget.cap())
    }

    /// The query rendered back to canonical text (defs expanded).
    pub fn canonical(&self) -> String {
        unparse::unparse(&self.ast)
    }

    /// The syntax tree.
    pub fn ast(&self) -> &ast::Query {
        &self.ast
    }
}

/// Lex, parse, and evaluate `query` against `adapter` under the
/// ambient options ([`Run::ambient`]; inside a run, that run's).
///
/// Returns the [`QueryResult`] — a node set, or scalar values if the
/// query ends in a projection — or an error if the query is malformed
/// or uses a feature the engine does not implement yet. A tool
/// choosing its options runs a [`Query`] under a [`Run`].
pub fn run(query: &str, adapter: &impl ArborAdapter) -> Result<QueryResult> {
    run_with_defs(query, &Defs::default(), adapter)
}

/// Like [`run`], for a tool that renders under an output locale
/// ([`Query::for_rendering`]).
pub fn run_for_rendering(
    query: &str,
    adapter: &impl ArborAdapter,
) -> Result<(QueryResult, Option<ClosingTable>)> {
    let r = inherited();
    let out = Query::parse_with(query, &Defs::default(), adapter, &r)?
        .for_rendering()
        .run(adapter, &r)?;
    Ok((out.result, out.closing))
}

/// Like [`run`], returning `(node, topic)` pairs
/// ([`Query::run_traced`]).
pub fn run_traced(
    query: &str,
    adapter: &impl ArborAdapter,
) -> Result<Vec<(NodeId, Option<Value>)>> {
    run_traced_with_defs(query, &Defs::default(), adapter)
}

/// Like [`run_traced`], with each value's provenance
/// ([`Query::run_traced_prov`]).
pub fn run_traced_prov(
    query: &str,
    adapter: &impl ArborAdapter,
) -> Result<Vec<graph::host::Traced>> {
    run_traced_prov_with_defs(query, &Defs::default(), adapter)
}

/// Parse a definitions file — `def &name(params): body;` statements
/// only — into a fragment table for [`run_with_defs`]. Lines whose
/// first non-blank character is `#` are comments: a defs file is a
/// library, and a library wants a header. The block comment
/// `(!! … )` stands anywhere in it as in query text (ruling
/// 2026-11-06); the lexer reads it as whitespace.
pub fn parse_defs(text: &str) -> Result<Defs> {
    let tokens = lexer::lex(&strip_defs_comments(text))?;
    parser::parse_defs(&tokens).map_err(|e| sigil_advised(e, text))
}

/// Whether `text` is definitions and nothing else (`#` comments
/// allowed): `Ok(false)` when a query follows the definitions, an
/// error when a definition itself is malformed.
pub fn defs_only(text: &str) -> Result<bool> {
    let tokens = lexer::lex(&strip_defs_comments(text))?;
    parser::defs_only(&tokens).map_err(|e| sigil_advised(e, text))
}

/// The number of the first comment line of a definitions text that
/// follows a line ending in a pipe, where there is one. Such a line
/// is a comment, and a legitimate one between a pipe and its
/// command; it is also what the table's `#` written alone on the
/// next line becomes, and the definition is then refused in the
/// parser's words for a pipe with no command.
pub fn hash_line_after_a_pipe(text: &str) -> Option<usize> {
    let mut after_a_pipe = false;
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') && !t.starts_with("#(") && !t.starts_with("#_") {
            if after_a_pipe {
                return Some(n + 1);
            }
            continue;
        }
        after_a_pipe = t.ends_with('|');
    }
    None
}

/// The refusal of a definitions text with the advice for a `#` that
/// opens a line after a pipe ([`hash_line_after_a_pipe`]), where
/// `text`, the definitions as their author wrote them, holds one and
/// the refusal names no way out of its own. A text that parses is
/// told nothing: the line is a comment.
pub fn sigil_advised(e: QuarbError, text: &str) -> QuarbError {
    match hash_line_after_a_pipe(text) {
        Some(line) if e.hint().is_none() => e.with_hint(format!(
            "; line {line} opens with '#', which starts a comment there: the '#' that makes \
             a table of a stream is written on its pipe's line ('… @| #')"
        )),
        _ => e,
    }
}

/// Blank out the `#` comment lines of a defs file, preserving line
/// structure. Session layers that *prepend defs text to query text*
/// (quai, the notebook kernels) must store the stripped form — the
/// query lexer itself has no comment syntax.
///
/// A line that opens with `#(` or `#_` is no comment: the table
/// constructor and the context's table open a continuation line
/// (spec: Fragments, "`#(` on a continuation line opens a table
/// constructor"). Every line that began with `#` was blanked, so
/// `def &u: /people/* @|` with `#(--locale="hr") | :::nrows;` on the
/// next line lost that line, and the statement after it was read
/// into the body (lang's use case of 2026-12-22).
pub fn strip_defs_comments(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.trim_start();
            if t.starts_with('#') && !t.starts_with("#(") && !t.starts_with("#_") {
                ""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Like [`run`], with a pre-seeded fragment table (a `--defs` file);
/// inline `def` statements extend it.
pub fn run_with_defs(query: &str, defs: &Defs, adapter: &impl ArborAdapter) -> Result<QueryResult> {
    let r = inherited();
    Ok(Query::parse_with(query, defs, adapter, &r)?
        .run(adapter, &r)?
        .result)
}

/// [`run_with_defs`], with what the run was told beside its answer:
/// the warnings and infos [`run_with_defs`] drops. A model's
/// statement runs its query so and tells them under its own head
/// (the user's ruling of 2026-11-29, relayed by lang: "yes, the
/// model should warn too").
pub fn run_told_with_defs(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
) -> Result<(QueryResult, Vec<Diagnostic>)> {
    let r = inherited();
    let outcome = Query::parse_with(query, defs, adapter, &r)?.run(adapter, &r)?;
    Ok((outcome.result, outcome.diagnostics))
}

/// Like [`run_traced`], with a pre-seeded fragment table.
pub fn run_traced_with_defs(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
) -> Result<Vec<(NodeId, Option<Value>)>> {
    let r = inherited();
    Query::parse_with(query, defs, adapter, &r)?.run_traced(adapter, &r)
}

/// Like [`run_traced_prov`], with a pre-seeded fragment table.
pub fn run_traced_prov_with_defs(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
) -> Result<Vec<graph::host::Traced>> {
    let r = inherited();
    Query::parse_with(query, defs, adapter, &r)?.run_traced_prov(adapter, &r)
}

/// [`run_traced_prov_with_defs`] for an adapter that answers through
/// the engine where a provenance is read: a model runs a
/// constructor's query again for the origins of the values it
/// elevated, when the provenance of one of its nodes is first asked
/// (the owner's rule: provenance is on demand, and a run that asks
/// for none pays nothing).
///
/// The query runs under the options of the run in progress, or
/// between two runs under those of the run that ended last, whose
/// results a host is then reading, and that run's record is left as
/// it was: its options, by which the rest of its provenance is
/// resolved, and its lines. What this run tells is dropped: the
/// model told it when it made the nodes.
pub fn run_traced_prov_beside(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
) -> Result<Vec<graph::host::Traced>> {
    graph::run::beside(|run| {
        Query::parse_with(query, defs, adapter, run)?.run_traced_prov(adapter, run)
    })
}

/// The first operand of a calculator query that reads a document —
/// a path from the root or a mark (`= (/rows/*::x)`), which a bare
/// root answers with nothing — in its written form, or `None` when
/// the query computes from its literals alone. The calculator
/// command `qc` refuses such a query by name, pointing at `qua`.
pub fn calculator_reads(query: &str) -> Option<String> {
    let tokens = lexer::lex(query).ok()?;
    let ast = parser::parse_with_defs(&tokens, Defs::default()).ok()?;
    struct Reads(Option<String>);
    impl ast::visit::Visitor for Reads {
        fn operand(&mut self, o: &ast::Operand) {
            if self.0.is_none()
                && let ast::Operand::Rel { steps, .. } = o
                && !steps.is_empty()
            {
                self.0 = Some(unparse::operand(o));
            }
            ast::visit::walk_operand(self, o);
        }
    }
    let mut v = Reads(None);
    ast::visit::walk_query(&mut v, &ast);
    v.0
}

/// Whether `query` (inline defs allowed) opens with an expression
/// head, written with its sign, `= expr`, or with a value that can
/// only open one (spec: Expression Head). Such a query reads no
/// source and navigates nowhere (the user's ruling of 2026-12-22),
/// so a tool that was handed a source beside it tells that the
/// source is not read (SOURCE_UNREAD). A text that does not parse
/// answers `false`: the run owns its error.
pub fn opens_with_head(query: &str) -> bool {
    let Ok(tokens) = lexer::lex(query) else {
        return false;
    };
    parser::parse_with_defs(&tokens, Defs::default()).is_ok_and(|ast| ast.head)
}

/// True if `query` (inline defs allowed) opens with an expression
/// head or a lone root anchor and never navigates a document: every
/// branch is a step-less, projection-less root anchor, there are
/// no correlations, and a query that opens at the root named, `^ |
/// ...`, reads nothing of it ([`reads_the_root`]). Such a query can
/// run against a bare root with no mounted target — the calculator
/// invocation (spec: The Expression Head). Unparseable text answers
/// `false`; the caller's normal run path owns the error message.
pub fn is_calculator(query: &str) -> bool {
    let Ok(tokens) = lexer::lex(query) else {
        return false;
    };
    let Ok(ast) = parser::parse_with_defs(&tokens, Defs::default()) else {
        return false;
    };
    ast.correlations.is_empty()
        && !ast.branches.is_empty()
        && ast.branches.iter().all(|b| {
            matches!(b.anchor, ast::Anchor::Root) && b.steps.is_empty() && b.projection.is_none()
        })
        && (ast.head || !reads_the_root(&ast))
}

/// Whether a query that opens at the root named, with no step and no
/// projection after it, reads the root or steps from it: the root
/// alone with no command, which prints it; a path in command
/// position; and a read of the thread's node or a path from the
/// root anywhere in a command, `^ | ::title`, `^ | %(t = ::title)`,
/// `^ | [::x = 1]`, `^ | (/a @| count)`. Such a query needs a source
/// as `/a` does, and a tool that was handed none refuses it in the
/// same words. It ran on an empty root: `^ | /a` printed nothing and
/// `^ | ::title` a null under a warning that named "the one node
/// read". The test of a source read the query's first path alone.
///
/// Read up to the command that grafts: what follows walks the
/// document that the query itself grafted, `^ | "..." | graft(json)
/// | /a/*::`, and reads nothing of the root. A value computed at
/// the root, `^ | 1 + 1`, and a count of its one thread, `^ |
/// count`, read nothing of it either.
fn reads_the_root(query: &ast::Query) -> bool {
    use ast::visit::Visitor;
    struct Reads(bool);
    impl Visitor for Reads {
        fn command(&mut self, c: &ast::Command) {
            if matches!(c, ast::Command::Nav(_)) {
                self.0 = true;
            } else {
                ast::visit::walk_command(self, c);
            }
        }
        // (a path of a body's own, `(/a @| count)`: the placeholder
        // a body opens with has no step and no projection)
        fn branch(&mut self, b: &ast::Branch) {
            if !b.steps.is_empty() || b.projection.is_some() {
                self.0 = true;
            } else {
                ast::visit::walk_branch(self, b);
            }
        }
        fn operand(&mut self, o: &ast::Operand) {
            if matches!(
                o,
                ast::Operand::Rel {
                    anchor: ast::Anchor::Current | ast::Anchor::Root,
                    ..
                }
            ) {
                self.0 = true;
            } else {
                ast::visit::walk_operand(self, o);
            }
        }
    }
    if query.pipeline.is_empty() {
        return true;
    }
    let mut reads = Reads(false);
    for command in &query.pipeline {
        if matches!(command, ast::Command::Func(call) if call.name == "graft") {
            break;
        }
        reads.command(command);
        if reads.0 {
            return true;
        }
    }
    false
}

/// The number of nodes a query keeps right after its one branch's
/// last step, where its pipeline opens with a head of the context
/// (`@| [..n]`, `@| [n]`, `@| [1..n]`, `@| first`, `@| first(n)`)
/// over a branch of plain steps whose last carries no test: the
/// prefix the engine hands to the source with that step (ruling
/// 2026-11-05), so that a source which lists as it is asked reads no
/// more. `None` for any other query, and for a text that does not
/// parse on its own (one that calls a definition). A planner that
/// hands no statement over tells by it what the run will ask for.
pub fn kept_prefix(query: &str) -> Option<usize> {
    let tokens = lexer::lex(query).ok()?;
    let parsed = parser::parse(&tokens).ok()?;
    graph::correlate::prefix_limit(&parsed)
}

/// A node's name as a path step writes it, so that the step reads
/// back as that name: bare where a bare step spells it
/// ([`bare_step_spells`]), in quotes otherwise, `"shelf name"`,
/// `"[Content_Types].xml"`. The engine writes a node's path with it
/// ([`locator_path`]), and an adapter's printed locator writes its
/// names with it, so that the locator a node prints is the path its
/// provenance answers and reads as a query (the user's ruling of
/// 2026-12-05, AS110). Until 0.78 a printed locator held a name as
/// the source has it, and `/shelf name/a b` read as no query.
pub fn step_name(name: &str) -> String {
    syntax::unparse::written_name(name)
}

/// Whether a bare path step spells `name`: whether `/NAME` reads
/// as one child step by that literal name, and still does with a
/// step after it. Asked of the lexer and the parser themselves, so
/// the answer cannot drift from the language: `data`, `a.b`, `x-y`,
/// `v1.2.3`, `2026-12-01` and `日本` are spelled bare; a name with a
/// space, a slash, a bracket or a colon is not, nor one a step
/// reads as something else (`a*b` a glob, `a--b` an edge, `5_km` a
/// quantity, `..` the parent, `_` and `-` alone). What a bare step
/// cannot spell a quoted one can (`/"my data"/…`).
///
/// A mount's name is held to it (the user's ruling of 2026-12-01:
/// a mount point is a name, and one a bare step spells).
pub fn bare_step_spells(name: &str) -> bool {
    use syntax::ast::{Axis, Matcher, PathElem};
    // the characters no bare name holds, before the parser is asked:
    // white space would let a second word through as trailing input
    // of another reading, and an empty name is no step
    if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c == '/') {
        return false;
    }
    let reads_as_the_name = |text: &str, steps: usize| -> bool {
        let Ok(tokens) = lexer::lex(text) else {
            return false;
        };
        let Ok(query) = parser::parse(&tokens) else {
            return false;
        };
        if !query.correlations.is_empty() || !query.pipeline.is_empty() {
            return false;
        }
        let [branch] = query.branches.as_slice() else {
            return false;
        };
        if branch.projection.is_some() || branch.steps.len() != steps {
            return false;
        }
        match &branch.steps[0] {
            PathElem::Step(step) => {
                matches!(step.axis, Axis::Child)
                    && matches!(&step.matcher, Matcher::Name(n) if n == name)
                    && step.labels.is_empty()
                    && step.traits.is_empty()
                    && step.predicates.is_empty()
            }
            _ => false,
        }
    };
    reads_as_the_name(&format!("/{name}"), 1) && reads_as_the_name(&format!("/{name}/x"), 2)
}

/// The refusal of a source mounted under a name the root holds
/// already (NAME_TAKEN): two sources of one command line, or one of
/// them and a model's mount (`from_model`). `written` is the mount
/// string refused, `earlier` the one that holds the name. One
/// sentence for every host that mounts a list at once, in the words
/// of a model's own refusal of a container so named. (It read "input
/// … mounts as …, colliding with an earlier input of the same name;
/// give one an explicit alias", under no code: an input and an alias
/// are no words of a mount.) A session's line is another matter: a
/// mount under a name that stands there takes that mount's place.
pub fn mount_name_taken(written: &str, name: &str, earlier: &str, from_model: bool) -> QuarbError {
    let whose = if from_model {
        "the model's mount"
    } else {
        "the source"
    };
    // (a target is quoted as an error may quote one)
    let (written, earlier) = (target::redact(written), target::redact(earlier));
    QuarbError::told(
        diagnostic::NAME_TAKEN,
        "mount",
        format!(
            "mount '{written}': the root holds '{name}' already, {whose} '{earlier}'; two \
             sources do not share a name: mount one under another, 'NAME=TARGET'"
        ),
    )
}

/// The refusal of a command line's `NAME=TARGET` whose NAME is
/// written in a plain name's characters (letters, digits, `_`, `-`)
/// and is yet one no bare path step spells: `a--b=f.csv` (a step
/// reads `a--b` as an edge), `5_km=f.csv` (a quantity), `_=f.csv`.
/// A mount's name is held to what a bare step spells wherever it is
/// written (the user's ruling of 2026-12-01, on a model's `mount`
/// statement; the command line's form by the same rule): the source
/// mounted, and `/a--b/…` never reached it. `None` for any other
/// argument: a path, a target under a name that is spelled. A host
/// asks for an argument that names no file that exists (a real file
/// called `a--b=x.json` is a path).
pub fn refused_mount_name(arg: &str) -> Option<QuarbError> {
    let (name, target) = arg.split_once('=')?;
    if name.is_empty()
        || target.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        || bare_step_spells(name)
    {
        return None;
    }
    Some(QuarbError::told(
        diagnostic::MOUNT_NAME,
        "mount",
        format!(
            "mount '{name}': no bare path step spells '{name}' (a step reads that text as \
             something else); name the source in letters, digits and '-', '_' \
             ('data={target}', read as '/data/…'): '{arg}'"
        ),
    ))
}

/// Parse `query` (expanding defs) and render it back to canonical
/// query text — the expansion lens (`qua --expand`). Pure fragments
/// only: a data-aware macro (`&name!`) needs [`expand_with`].
pub fn expand(query: &str, defs: &Defs) -> Result<String> {
    let tokens = lexer::lex(query)?;
    let ast = parser::parse_with_defs(&tokens, defs.clone())?;
    Ok(unparse::unparse(&ast))
}

/// The `macroexpand-1` lens (`qua --expand-1`): parse fully, but
/// return each directly-invoked macro's generated text before its
/// re-expansion — one entry per direct invocation, in source
/// order. Run the printed text again to take the next step;
/// [`expand`] is the fixed point.
pub fn expand_first(query: &str, defs: &Defs) -> Result<Vec<String>> {
    let tokens = lexer::lex(query)?;
    parser::parse_first_steps(&tokens, defs.clone(), &graph::reflect::Reflector::new(None))
}

/// Like [`expand_first`], with the dataset at hand, so data-aware
/// macros (`&name!`) can read it at expansion time, under `run`
/// (their shell gate, their instant).
pub fn expand_first_with(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
    run: &Run,
) -> Result<Vec<String>> {
    let _scope = graph::run::enter(Some(run.clone()));
    let tokens = lexer::lex(query)?;
    parser::parse_first_steps(
        &tokens,
        defs.clone(),
        &graph::reflect::Reflector::new(Some(adapter)),
    )
}

/// Like [`expand`], with the dataset at hand, so data-aware macros
/// (`&name!`) can read it at expansion time, under `run`.
pub fn expand_with(
    query: &str,
    defs: &Defs,
    adapter: &impl ArborAdapter,
    run: &Run,
) -> Result<String> {
    Ok(Query::parse_with(query, defs, adapter, run)?.canonical())
}

/// Take `| copy` or `@| copy` off the end of a query text (spec:
/// Output Commands, "The clipboard"): the output boundary is the
/// tool's, so the host that prints applies it; the pipe carries no
/// information for it, the output being one thing however many
/// threads stand before it. Answers the query without it and the
/// name of the rendering the copied text is in — the closing
/// renderer's (`JSON`, `CSV`, `kaiv`, …) or `text` for the default
/// rendering — or `None` when the query does not end in `copy`
/// (a `copy` anywhere else reaches the executor and refuses).
pub fn take_copy(query: &str) -> Option<(String, &'static str)> {
    let trimmed = query.trim_end();
    let head = trimmed.strip_suffix("copy")?;
    let head = head.trim_end();
    let rest = head.strip_suffix('|')?;
    if rest.ends_with('$') {
        return None;
    }
    let rest = rest.strip_suffix('@').unwrap_or(rest);
    let rest = rest.trim_end();
    if rest.is_empty() {
        return None;
    }
    let last = rest.rsplit(['|']).next().unwrap_or("").trim();
    let name: String = last
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let rendering = match name.as_str() {
        "json" => "JSON",
        "jsonl" => "JSON Lines",
        "xml" => "XML",
        "csv" => "CSV",
        "pretty" => "a table",
        "kaiv" => "kaiv",
        "markdown" => "Markdown",
        "html" => "HTML",
        "atrep" => "atrep",
        _ => "text",
    };
    Some((rest.to_string(), rendering))
}
