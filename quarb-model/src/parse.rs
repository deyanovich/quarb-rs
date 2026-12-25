//! The model-file grammar: a definitions file
//! (Section~\ref{sec:fragments}) extended with `node`, `ref`,
//! `rel`, `edge`, and `mount` statements. Statements terminate with `;`;
//! `#` line comments and `def`/`macro` statements are collected as
//! defs text (prepended to every constructor query so a model's own
//! fragments are visible to its `node` queries).

use crate::{Refusal, refuse};
use quarb::diagnostic::{
    APEX_NOT_ALONE, DECLARED_TWICE, EDGE_WITHOUT_REF, MODEL_SYNTAX, MOUNT_NAME, NAME_TAKEN,
    UNKNOWN_MEASURE, USE_CYCLE,
};

/// One parsed model file.
#[derive(Debug, Default, Clone)]
pub struct Model {
    /// `mount NAME=target;` — sources the model opens itself (mount
    /// strings, several a statement; a name left out for the one
    /// source at the root).
    pub mounts: Vec<Mount>,
    /// `node /container/role: query;` — derived containers.
    pub nodes: Vec<NodeDecl>,
    /// `ref PATH::field --> container;` — scoped references.
    pub refs: Vec<RefDecl>,
    /// `rel SOURCE -> TARGET[cond];` — node-to-node relations.
    pub rels: Vec<RelDecl>,
    /// `edge PATH: ::a -- ::b;` — pair edges between containers.
    pub edges: Vec<EdgeDecl>,
    /// `def`/`macro` statements, verbatim, joined with `;` — seeded
    /// into every constructor query's fragment table.
    pub defs_text: String,
    /// `alias` statements: other spellings a node's name or trait
    /// answers to (an alias is a way in, never a way
    /// out; locators and reflection keep the canonical spelling).
    pub aliases: Vec<AliasDecl>,
    /// `trait <name>: STEP;` — declared traits: a node carries
    /// `name` exactly when it would match STEP as a step of a path,
    /// decided at the node. In declaration order; a declaration may
    /// use the traits declared before it.
    pub traits: Vec<TraitDecl>,
    /// `index SCOPE::prop;` — properties the model keeps an index
    /// of over the scoped nodes, for the searches by value (`=>`,
    /// `<--(SCOPE::prop)`) whose scope is the declared one. Cost
    /// only: the answer is the walk's, with or without it.
    pub indexes: Vec<IndexDecl>,
    /// `graph SCOPE(step) { measure; … };` — the measures of the
    /// graph library the source maintains over the whole graph of
    /// the step on the scope (spec: Graph Declarations). Cost only:
    /// a library command is answered from it when its step, options
    /// and context are the declared ones.
    pub graphs: Vec<GraphDecl>,
    /// `weight-potential SCOPE-PATH::prop;` — the properties that are
    /// potentials: an edge within the scope weighs their difference
    /// (spec: Weight Potentials).
    pub potentials: Vec<PotentialDecl>,
    /// `property SCOPE::name<TRAIT> = EXPR;` — a property declared on
    /// every node of the scope, its value the expression at the node,
    /// typed by the trait (ruling 2026-11-08).
    pub properties: Vec<PropertyDecl>,
    /// `tree IDENTITY: PATH;` — the string other trees refer to this
    /// one by, and the path (a mount root or a node inside one) the
    /// tree stands at. An identity ending in a separator is a base.
    pub trees: Vec<TreeDecl>,
    /// `unit NAME[, ALIAS...] = FACTOR EXPRESSION;` — a unit added
    /// to the unit table the quantity coercion consults, for every
    /// source the model mounts (spec: Unit Libraries): one of the
    /// unit is FACTOR of EXPRESSION, the expression naming built-in
    /// units, units declared earlier, or opaque units. The first
    /// name is the primary spelling, the rest aliases. Also what
    /// `units PATH;` imports: a file of unit declarations only.
    pub units: Vec<UnitDecl>,
    /// The unit files imported (`units PATH;`), each once.
    pub unit_files: Vec<std::path::PathBuf>,
}

impl Model {
    /// Take `other`'s statements after this model's own: what a later
    /// model cell of a notebook adds to the cells before it. Every
    /// field is named, by a destructuring a new field breaks until it
    /// is listed here: the notebook merged eleven fields by hand, and
    /// the three statements added since (`property`, `graph`,
    /// `weight-potential`) were lost from every cell after the first.
    pub fn absorb(&mut self, other: &Model) {
        let Model {
            mounts,
            nodes,
            refs,
            rels,
            edges,
            defs_text,
            aliases,
            traits,
            indexes,
            graphs,
            potentials,
            properties,
            trees,
            units,
            unit_files,
        } = other;
        // a later cell's constructors see the traits declared before
        // them in their own cell, after this model's so far
        let traits_so_far = self.traits.len();
        self.mounts.extend(mounts.iter().cloned());
        self.nodes.extend(nodes.iter().cloned().map(|mut n| {
            n.traits_before += traits_so_far;
            n
        }));
        self.refs.extend(refs.iter().cloned());
        self.rels.extend(rels.iter().cloned());
        self.edges.extend(edges.iter().cloned());
        self.aliases.extend(aliases.iter().cloned());
        self.traits.extend(traits.iter().cloned());
        self.indexes.extend(indexes.iter().cloned());
        self.graphs.extend(graphs.iter().cloned());
        self.potentials.extend(potentials.iter().cloned());
        self.properties.extend(properties.iter().cloned());
        self.trees.extend(trees.iter().cloned());
        self.units.extend(units.iter().cloned());
        self.unit_files.extend(unit_files.iter().cloned());
        if !defs_text.trim().is_empty() {
            self.defs_text.push('\n');
            self.defs_text.push_str(defs_text);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnitDecl {
    /// The spellings, the first primary.
    pub names: Vec<String>,
    /// The factor, exact where a decimal would round (`1/40`).
    pub factor: f64,
    /// The unit expression the factor scales.
    pub expr: String,
    /// The declaration as written, for messages.
    pub stmt: String,
}

/// One item of a `weights(…)` clause: the property, and under the
/// typed form `::km<_km>` the unit a bare number in it is read in
/// and a quantity cell is checked against and shown in (spec:
/// Weights, the typed clause; the unit spelled with its underscore
/// as a quantity writes it, ruling 2026-11-07; the type on a quantity
/// column a dimension check and the edge's display unit, ruling
/// 2026-11-08).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightSpec {
    /// The property name, `::` stripped.
    pub prop: String,
    /// The unit a bare number is read in and a quantity cell is shown
    /// in, as written between `<_` and `>`.
    pub unit: Option<String>,
}

/// A declared trait: `trait <heading>: (h1|h2|h3);`.
#[derive(Debug, Clone)]
pub struct TreeDecl {
    pub identity: String,
    pub path: String,
}

/// A declared graph: `graph SCOPE(step) { measure; measure(options); };`
/// (spec: Graph Declarations) — the source maintains the named
/// measures of the graph library over the whole graph of the step on
/// the scope, each as a query writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphDecl {
    /// The node-selecting path.
    pub scope: String,
    /// The step as written (`->link`, `--*`).
    pub step: String,
    /// Each measure as written (`pagerank`, `betweenness(--normalized)`).
    pub measures: Vec<String>,
    /// The declaration as written, for messages.
    pub stmt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexDecl {
    /// The node-selecting path (the `::prop` suffix stripped).
    pub scope: String,
    pub property: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraitDecl {
    pub name: String,
    /// The step body, as written — a name, a pattern, an
    /// alternation, a trait expression, predicates, in any
    /// combination, without the navigation operator.
    pub step: String,
}

/// What an alias applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AliasKind {
    /// A node's name: `alias page document;`, `alias s/\.html$//;`.
    Name,
    /// A node's traits: `alias <chunk> <block>;`,
    /// `alias <s/^tag://i>;`.
    Trait,
}

/// How a written spelling is matched against the canonical one.
#[derive(Debug, Clone)]
pub enum AliasRule {
    /// The written `alias` stands for the canonical `original`.
    Exact { alias: String, original: String },
    /// A Perl-style substitution `s/pattern/replacement/flags` applied
    /// to each canonical spelling: the node also answers to what it
    /// produces. `i` compares case-insensitively; `g` replaces every
    /// match rather than the first.
    Subst {
        pattern: regex::Regex,
        replacement: String,
        ignore_case: bool,
        global: bool,
    },
}

#[derive(Debug, Clone)]
pub struct AliasDecl {
    pub kind: AliasKind,
    pub rule: AliasRule,
}

impl AliasDecl {
    /// Whether `written` reaches a node whose canonical spelling is
    /// `canonical` under this alias.
    pub fn admits(&self, written: &str, canonical: &str) -> bool {
        match &self.rule {
            AliasRule::Exact { alias, original } => written == alias && canonical == original,
            AliasRule::Subst {
                pattern,
                replacement,
                ignore_case,
                global,
            } => {
                // Perl's rule: a substitution that matched nothing
                // substituted nothing, and admits nothing.
                if !pattern.is_match(canonical) {
                    return false;
                }
                let produced = if *global {
                    pattern.replace_all(canonical, replacement.as_str())
                } else {
                    pattern.replace(canonical, replacement.as_str())
                };
                if *ignore_case {
                    produced.eq_ignore_ascii_case(written)
                        || produced.to_lowercase() == written.to_lowercase()
                } else {
                    produced == written
                }
            }
        }
    }
}

/// `trait <NAME>: STEP` — a plain name in angle brackets (no
/// period prefix: a declared trait is arbor structure, named like
/// the adapter's own), then the body of one path step.
fn parse_trait(body: &str, stmt: &str) -> Result<TraitDecl, Refusal> {
    let body = body.trim();
    let Some(rest) = body.strip_prefix('<') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "trait needs '<name>: STEP' (the name in angle brackets): '{stmt}'"
        ));
    };
    let Some((name, step)) = rest.split_once('>') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "trait <name> is not closed: '{stmt}'"
        ));
    };
    let name = name.trim();
    if let Some(bare) = name.strip_prefix('.') {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "a declared trait has a plain name — write 'trait <{bare}>', not '<.{bare}>': '{stmt}'"
        ));
    }
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'));
    if !plain {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "trait name '<{name}>' is not a plain name: '{stmt}'"
        ));
    }
    let Some(step) = step.trim().strip_prefix(':') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "trait <{name}> needs ': STEP' after the name: '{stmt}'"
        ));
    };
    let step = step.trim();
    if step.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "trait",
            "trait <{name}> needs a step body: '{stmt}'"
        ));
    }
    quarb::validate_step_body(step)
        .map_err(|e| Refusal::carrying(&e, "trait", format!("trait <{name}>: {e}")))?;
    Ok(TraitDecl {
        name: name.to_string(),
        step: step.to_string(),
    })
}

/// Parse one alias body: `NEW ORIGINAL`, `s/pat/rep/flags`, or the
/// same two forms inside angle brackets for traits.
fn parse_alias(body: &str, stmt: &str) -> Result<AliasDecl, Refusal> {
    let body = body.trim();
    let (kind, body) = match body.strip_prefix('<') {
        Some(inner) => {
            let inner = inner.trim_end();
            let inner = inner.strip_suffix('>').ok_or_else(|| {
                refuse!(
                    MODEL_SYNTAX,
                    "alias",
                    "a trait alias closes its angle bracket: '{stmt}'"
                )
            })?;
            // `<chunk> <block>` — two bracketed spellings.
            let inner = inner.trim();
            let inner = match inner.split_once("> <") {
                Some((a, b)) => format!("{} {}", a.trim(), b.trim()),
                None => inner.to_string(),
            };
            (AliasKind::Trait, inner)
        }
        None => (AliasKind::Name, body.to_string()),
    };
    let body = body.trim();
    if let Some(rest) = body.strip_prefix("s/") {
        // s/pattern/replacement/flags, `\/` escaping a slash.
        let mut parts: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek() == Some(&'/') {
                cur.push('/');
                chars.next();
            } else if c == '/' {
                parts.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        }
        parts.push(cur);
        if parts.len() != 3 {
            return Err(refuse!(
                MODEL_SYNTAX,
                "alias",
                "a substitution alias is 's/pattern/replacement/flags': '{stmt}'"
            ));
        }
        let flags = parts[2].trim();
        for f in flags.chars() {
            if !matches!(f, 'i' | 'g') {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "alias",
                    "unknown substitution flag '{f}' (i, g): '{stmt}'"
                ));
            }
        }
        let pattern = regex::Regex::new(&parts[0]).map_err(|e| {
            refuse!(
                MODEL_SYNTAX,
                "alias",
                "alias pattern does not parse: {e}: '{stmt}'"
            )
        })?;
        return Ok(AliasDecl {
            kind,
            rule: AliasRule::Subst {
                pattern,
                replacement: parts[1].clone(),
                ignore_case: flags.contains('i'),
                global: flags.contains('g'),
            },
        });
    }
    let (alias, original) = body.split_once(char::is_whitespace).ok_or_else(|| {
        refuse!(
            MODEL_SYNTAX,
            "alias",
            "alias needs 'NEW ORIGINAL' or 's/pattern/replacement/': '{stmt}'"
        )
    })?;
    let strip = |t: &str| {
        t.trim()
            .trim_start_matches('<')
            .trim_end_matches('>')
            .to_string()
    };
    Ok(AliasDecl {
        kind,
        rule: AliasRule::Exact {
            alias: strip(alias),
            original: strip(original),
        },
    })
}

#[derive(Debug, Clone)]
pub struct Mount {
    pub name: String,
    /// The target as an opener takes it. It prints masked; an opener
    /// asks for `target.raw()`.
    pub target: quarb::target::Target,
}

#[derive(Debug, Clone)]
pub struct NodeDecl {
    /// The container's name: `ips` from `/ips/ip`.
    pub name: String,
    /// The role each child plays in it: `ip` from `/ips/ip`. A step
    /// into this container is labelled by this role — a label names
    /// what it lands on, never the property it came from.
    pub role: String,
    /// An explicit trait, `<addr>` in `node /ips/ip<addr>: …`;
    /// defaults to the role.
    pub trait_name: String,
    pub query: String,
    /// How many `trait` declarations precede this constructor in
    /// the file: the traits its query sees (a constructor sees the
    /// traits declared before it; one declared later is refused at
    /// load — spec: Node Constructors, 2026-11-06).
    pub traits_before: usize,
}

#[derive(Debug, Clone)]
pub struct RefDecl {
    /// The node-selecting path (the `::field` suffix stripped).
    pub scope: String,
    /// `acyclic`: the promise that no walk over the link returns to
    /// a node (spec: Model Files, Acyclic links).
    pub acyclic: bool,
    /// `weights(::a; ::b)`: the quantity-valued properties of the
    /// scoped nodes that are the edge's weights (spec: the edge
    /// model, Weights) — pairwise distinct dimensions, none
    /// dimensionless, checked at load.
    pub weights: Vec<WeightSpec>,
    /// The property resolved into the container.
    pub field: String,
    pub container: String,
    /// The target path as written, condition stripped: when no
    /// derived container answers to the first segment, the target
    /// is this path over the base and derived view (`/кузнецова/*`).
    pub path: String,
    /// The role within the container the path form names
    /// (`/tables/class`), which restricts resolution to that role's
    /// members; `None` for the bare form (`tables`), which resolves
    /// anywhere in the container.
    pub role: Option<String>,
    /// The target property the value is matched against, from the
    /// explicit form `--> /cookies/cookie[::id = $]`. `None` is the
    /// short form, matching the target's default projection.
    pub key_field: Option<String>,
    /// `as NAME`: the edge's own label, both ways (`->NAME`,
    /// `<-NAME`); `as ::prop` each row's edge labelled by that
    /// property's value; without either the role the step arrives at.
    /// On a property the source already declares (a catalog's foreign
    /// key) it renames that one edge.
    pub label: Option<Label>,
}

impl RefDecl {
    /// The statement's head as a message writes it, the property in
    /// quotes where its name needs them: `ref /people/*::"full name"`.
    pub fn head(&self) -> String {
        format!("ref {}::{}", self.scope, quarb::step_name(&self.field))
    }
}

/// `rel SOURCE -> TARGET[cond];` — a relation between two node sets
/// that no property carries: the condition is evaluated per pair,
/// with `$$` standing for the source node.
#[derive(Debug, Clone)]
pub struct RelDecl {
    pub source: String,
    /// The target path, without its condition.
    pub target: String,
    /// The condition, brackets included: `[::at > $$::at]`.
    pub cond: String,
}

/// The label a ref or edge statement gives the edges it declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// `as NAME`: one label for every edge of the statement.
    Name(String),
    /// `as ::prop`: each edge labelled by its row's value of the
    /// property, a text (spec: Model Files, labels by property). A
    /// row whose value is null or missing declares no edge under the
    /// statement; a value that is no text refuses at load.
    Property(String),
}

/// A name as an `as` clause writes it (ruling 2026-11-10): quotes
/// are delimiters, so `as "e"` declares the label `e`, and a quote
/// or a backslash inside a quoted name is escaped with a backslash
/// (`as "say \"hi\""`). The quotes were kept in the label: the edges
/// showed `"e"`, and `->e` matched nothing.
fn unquoted_name(text: &str) -> String {
    let t = text.trim();
    let quote = match t.chars().next() {
        Some(q @ ('"' | '\'')) if t.len() >= 2 && t.ends_with(q) => q,
        _ => return t.to_string(),
    };
    let inner = &t[quote.len_utf8()..t.len() - quote.len_utf8()];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().unwrap_or('\\')),
            c => out.push(c),
        }
    }
    out
}

impl Label {
    fn parse(text: &str) -> Label {
        match text.strip_prefix("::") {
            Some(p) => Label::Property(p.trim().to_string()),
            None => Label::Name(unquoted_name(text)),
        }
    }

    /// The label as the statement wrote it.
    pub fn written(&self) -> String {
        match self {
            Label::Name(n) => n.clone(),
            Label::Property(p) => format!("::{p}"),
        }
    }
}

/// Split an edge statement's rest at the colon that ends its scope:
/// the first single colon at bracket depth zero outside quotes, so a
/// predicate's `::prop` and its string literals pass over.
fn split_scope_colon(rest: &str) -> Option<(&str, &str)> {
    let b = rest.as_bytes();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) => {
                if c == b'\\' {
                    i += 1;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                b'"' | b'\'' => quote = Some(c),
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                b':' if depth == 0 => {
                    if b.get(i + 1) == Some(&b':') {
                        i += 2;
                        continue;
                    }
                    return Some((&rest[..i], &rest[i + 1..]));
                }
                _ => {}
            },
        }
        i += 1;
    }
    None
}

#[derive(Debug, Clone)]
pub struct EdgeDecl {
    pub scope: String,
    pub field_a: String,
    pub field_b: String,
    /// `as NAME`: the edge's own label on both ends; without it the
    /// role each end lands in (spec: Model Files, edges).
    pub label: Option<Label>,
    /// `acyclic`: the promise that no walk over the edge returns to
    /// a node (spec: Model Files, Acyclic links).
    pub acyclic: bool,
    /// `weights(::a; ::b)`: the quantity-valued properties of the
    /// scoped rows that are the edge's weights (spec: the edge
    /// model, Weights).
    pub weights: Vec<WeightSpec>,
}

/// `weight-potential SCOPE-PATH::prop;` — the property of the
/// scoped nodes is a potential: every crosslink edge with both ends
/// in the scope gains the weight prop(target) − prop(source), in the
/// direction walked, under the property's dimension (spec: Weight
/// Potentials).
#[derive(Debug, Clone)]
pub struct PotentialDecl {
    pub scope: String,
    pub prop: String,
    /// `::elevation<_m>`: the unit a bare number in the property is
    /// read in, and a quantity cell checked against and shown in, as
    /// the weights clause's typed item (spec: Weight Potentials).
    pub unit: Option<String>,
    /// The statement as written, for messages.
    pub stmt: String,
}

/// `property SCOPE::name<TRAIT> = EXPR;` (ruling 2026-11-08, the 0.57
/// round): on every node of the scope, a property NAME whose value is
/// the value expression EXPR at that node (`::prop` reads the node's
/// own properties), typed by the trait on the declared name — a unit
/// trait as the typed weight clause types (a bare number or numeric
/// text minted in the unit, a quantity of the dimension kept and
/// written in the unit, another dimension or a non-number refused), a
/// type word as the declared column's cast. A name the node already
/// carries is retyped in place; the bare form `property
/// /legs::distance_km<_km>;` is `= ::distance_km`.
#[derive(Debug, Clone)]
pub struct PropertyDecl {
    pub scope: String,
    pub name: String,
    /// The trait between `<` and `>`: `_km` (a unit, the underscore
    /// stripped) or a type word (`int`), as written; none for a
    /// property declared untyped.
    pub typing: Option<PropertyTyping>,
    /// The expression right of `=`, as written.
    pub expr: String,
    /// Whether the statement wrote no `=`: the property typed in place.
    pub bare: bool,
    /// The statement as written, for messages.
    pub stmt: String,
}

/// The trait of a declared property.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyTyping {
    /// `<_km>`: quantities in the unit.
    Unit(String),
    /// `<int>`, `<instant>`, …: the declared column's cast.
    Type(quarb::ColumnType),
}

/// The trailing `acyclic` of a ref or edge declaration, split off.
fn split_acyclic(rest: &str) -> (&str, bool) {
    let t = rest.trim_end();
    match t.strip_suffix("acyclic") {
        Some(head) if head.ends_with(char::is_whitespace) => (head.trim_end(), true),
        _ => (rest, false),
    }
}

/// The trailing `weights(::a; ::b)` clause of a ref or edge
/// declaration, split off: the property names, `::` stripped, each
/// with the unit of the typed form `::km<_km>`. The clause may stand
/// before or after `acyclic`.
fn split_weights(rest: &str) -> Result<(&str, Vec<WeightSpec>), Refusal> {
    let t = rest.trim_end();
    let Some(head) = t.strip_suffix(')') else {
        return Ok((rest, Vec::new()));
    };
    let Some(open) = head.rfind("weights(") else {
        return Ok((rest, Vec::new()));
    };
    if open > 0 && !head[..open].ends_with(char::is_whitespace) {
        return Ok((rest, Vec::new()));
    }
    let inner = &head[open + "weights(".len()..];
    let mut names: Vec<WeightSpec> = Vec::new();
    for item in inner.split(';') {
        let item = item.trim();
        let Some(name) = item.strip_prefix("::") else {
            return Err(refuse!(
                MODEL_SYNTAX,
                "weights",
                "weights names the edge's weight properties as '::name', separated by ';': \
                 'weights(::duration; ::fare)' — found '{item}'"
            ));
        };
        let (name, unit) = match name.split_once('<') {
            Some((n, u)) => {
                let Some(u) = u.trim().strip_suffix('>') else {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "weights",
                        "weights: '{item}' opens a unit with '<' and never closes it: a typed \
                         weight is '::km<_km>'"
                    ));
                };
                let u = split_unit_type(u.trim())
                    .map_err(|e| refuse!(MODEL_SYNTAX, "weights", "weights: '{item}' {e}"))?;
                (n.trim(), Some(u))
            }
            None => (name.trim(), None),
        };
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(refuse!(
                MODEL_SYNTAX,
                "weights",
                "weights: '{item}' is no property name"
            ));
        }
        if names.iter().any(|n| n.prop == name) {
            return Err(refuse!(
                DECLARED_TWICE,
                "weights",
                "weights names '::{name}' twice"
            ));
        }
        names.push(WeightSpec {
            prop: name.to_string(),
            unit,
        });
    }
    if names.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "weights",
            "weights() names no property: 'weights(::km)'"
        ));
    }
    Ok((head[..open].trim_end(), names))
}

/// The unit between `<` and `>` of a typed weight or potential,
/// `_km` of `::km<_km>`: the underscore the quantity spelling writes
/// (`12_km`), then the unit's name (ruling 2026-11-07). The unit
/// without its underscore is refused with a pointer at the spelling.
fn split_unit_type(u: &str) -> Result<String, String> {
    let Some(unit) = u.strip_prefix('_') else {
        return Err(if u.is_empty() {
            "names no unit between '<' and '>': a typed weight is '::km<_km>'".to_string()
        } else {
            format!(
                "writes its unit without the underscore: a typed weight is '::km<_km>', the \
                 unit spelled as a quantity writes it ('<_{u}>')"
            )
        });
    };
    let unit = unit.trim();
    if unit.is_empty()
        || !unit
            .chars()
            .next()
            .is_some_and(quarb::quantity::is_name_char)
        || !unit.chars().all(|c| {
            quarb::quantity::is_name_char(c) || c.is_ascii_digit() || matches!(c, '*' | '/' | '^')
        })
    {
        return Err(
            "names no unit between '<_' and '>': a typed weight is '::km<_km>'".to_string(),
        );
    }
    Ok(unit.to_string())
}

/// The weights clause and the acyclic word in either order.
fn split_tail(rest: &str) -> Result<(&str, Vec<WeightSpec>, bool), Refusal> {
    let (rest, acyclic) = split_acyclic(rest);
    let (rest, weights) = split_weights(rest)?;
    let (rest, acyclic2) = split_acyclic(rest);
    Ok((rest, weights, acyclic || acyclic2))
}

/// Split model-file text into statements at a lone `;` outside any
/// bracket pair. A maximal run of two or more `;` is a projection
/// sigil in a body (`;;;` and its `::;` cousin), never a terminator;
/// a `;` inside `(…)`, `[…]` or `{…}` separates a call's arguments
/// or a record's fields (`%(a = ::a; b = ::b)`), never statements;
/// strings are opaque.
/// `graph SCOPE(step) { measure; measure(options); }`: the scope path
/// up to the step's parentheses, the step inside them, the measures
/// between the braces each ending in `;`.
fn parse_graph(rest: &str, stmt: &str) -> Result<GraphDecl, Refusal> {
    let rest = rest.trim();
    let Some(open) = rest.find('{') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph takes its measures in braces: 'graph SCOPE(step) {{ pagerank; }};' — '{stmt}'"
        ));
    };
    let Some(close) = rest.rfind('}') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph: the braces do not close — '{stmt}'"
        ));
    };
    if close < open {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph: the braces do not close — '{stmt}'"
        ));
    }
    let head = rest[..open].trim();
    let Some(step_open) = head.rfind('(') else {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph takes the step in parentheses after the scope: 'graph /pages/*(->link) {{ … }};' — '{stmt}'"
        ));
    };
    if !head.ends_with(')') {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph takes the step in parentheses after the scope: 'graph /pages/*(->link) {{ … }};' — '{stmt}'"
        ));
    }
    let scope = head[..step_open].trim();
    let step = head[step_open + 1..head.len() - 1].trim();
    if scope.is_empty() || step.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph takes a scope path and a step — '{stmt}'"
        ));
    }
    let mut measures = Vec::new();
    for m in rest[open + 1..close].split(';') {
        let m = m.trim();
        if m.is_empty() {
            continue;
        }
        let name = m.split('(').next().unwrap_or(m).trim();
        if name.is_empty()
            || !name.chars().all(|c| c.is_alphanumeric() || c == '_')
            || (m.contains('(') && !m.ends_with(')'))
        {
            return Err(refuse!(
                UNKNOWN_MEASURE,
                "graph",
                "graph: '{m}' is no measure; write the command's name with its options as a query does, 'betweenness(--normalized)' — '{stmt}'"
            ));
        }
        // a name the graph library does not have (the user's ruling
        // of 2026-12-01: refused when the model is read; it loaded,
        // matched no call, and the declaration did nothing)
        let library = quarb::graph_measures();
        if !library.contains(&name) {
            return Err(refuse!(
                UNKNOWN_MEASURE,
                "graph",
                "graph: '{name}' is no measure of the graph library; its measures: {}",
                library.join(", ")
            ));
        }
        if measures
            .iter()
            .any(|x: &String| x.split('(').next() == Some(name))
        {
            return Err(refuse!(
                DECLARED_TWICE,
                "graph",
                "graph: the measure '{name}' is declared twice — '{stmt}'"
            ));
        }
        measures.push(m.to_string());
    }
    if measures.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "graph",
            "graph declares no measure — '{stmt}'"
        ));
    }
    Ok(GraphDecl {
        scope: scope.to_string(),
        step: step.to_string(),
        measures,
        stmt: stmt.to_string(),
    })
}

/// A model text's statements as the parser takes them: comments
/// dropped, each statement without its closing `;`, trimmed, the
/// empty ones left out. For a host that applies some of a cell's
/// statements itself (a page that fetches what the mounts name): it
/// splits the cell where the parser does, a `;` inside quotes or
/// brackets being the statement's own. (The page split at every
/// `;`.)
pub fn model_statements(text: &str) -> Result<Vec<String>, Refusal> {
    Ok(statements(&strip_comments(text)?)
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect())
}

fn statements(text: &str) -> Vec<String> {
    let b: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            q @ ('\'' | '"') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            '(' | '[' | '{' => {
                depth += 1;
                i += 1;
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            ';' => {
                let mut run = 0;
                while i < b.len() && b[i] == ';' {
                    run += 1;
                    i += 1;
                }
                if run == 1 && depth == 0 {
                    out.push(b[start..i - 1].iter().collect());
                    start = i;
                }
            }
            _ => i += 1,
        }
    }
    if start < b.len() {
        // What is left was never closed: a bracket or a brace that
        // nothing balances kept every `;` after it inside. The
        // statement that opened it ends where its line does, at the
        // `;` that closes a line: the terminator is the statement's,
        // not the query's (the refusal quoted it inside the query,
        // and took the statements after it with it), and what
        // follows is read as statements again.
        if depth > 0 {
            let ends_line = |k: usize| {
                b[k] == ';'
                    && b[k + 1..]
                        .iter()
                        .take_while(|c| **c != '\n')
                        .all(|c| c.is_whitespace())
            };
            if let Some(k) = (start..b.len()).find(|&k| ends_line(k)) {
                out.push(b[start..k].iter().collect());
                let rest: String = b[k + 1..].iter().collect();
                out.extend(statements(&rest));
                return out;
            }
        }
        let tail: String = b[start..].iter().collect();
        if !tail.trim().is_empty() {
            out.push(tail);
        }
    }
    out
}

/// Whether the `#` at `i`, which stands at a line's start or after
/// whitespace, is the table sigil of a query and no comment: it
/// follows a pipe on its own line (`| #`, `@| #;`, `$| #`), or it
/// opens a table constructor or names the context's table (`#(`,
/// `#_`). `out` is the text kept so far.
///
/// A definition in a model lost its sigil to the comment rule:
/// `def &t: /people/* | # | :::nrows;` was cut at the `#` and
/// refused, "expected a command name after '|'"; where the sigil
/// ended a definition, `@| #;`, the semicolon went with it and the
/// next statement was read into the body; and `| #(--locale="hr")`
/// was cut as well (lang's use case of 2026-12-22). A comment after
/// a statement, `node /a: /row;  # the rows`, and a comment line
/// are comments as before, a line that opens with `# ` after a line
/// that ends in a pipe among them.
fn table_sigil(b: &[char], i: usize, out: &str) -> bool {
    if matches!(b.get(i + 1), Some('(' | '_')) {
        return true;
    }
    out.chars()
        .rev()
        .find(|c| !matches!(c, ' ' | '\t'))
        .is_some_and(|c| c == '|')
}

/// Strip the comments: a `#` at start of line or preceded by
/// whitespace runs to the end of its line, unless it is the table
/// sigil of a query ([`table_sigil`]); a `#` glued to text,
/// `s/\.#\d+//`, is body text, so substitutions survive; a `(!!`
/// opens the block comment (ruling 2026-11-06), closed by the `)`
/// that balances it, newlines inside kept so the lines keep their
/// numbers. Strings are opaque to both. A block comment no `)`
/// balances is refused at its opener.
fn strip_comments(text: &str) -> Result<String, Refusal> {
    let b: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            q @ ('\'' | '"') => {
                out.push(q);
                i += 1;
                while i < b.len() && b[i] != q && b[i] != '\n' {
                    if b[i] == '\\' && i + 1 < b.len() {
                        out.push(b[i]);
                        i += 1;
                    }
                    out.push(b[i]);
                    i += 1;
                }
                if i < b.len() && b[i] == q {
                    out.push(b[i]);
                    i += 1;
                }
            }
            // (the table sigil is no comment: after a pipe on its
            // line, `| #`, `@| #;`, and where it opens a constructor
            // or names the context's table, `#(`, `#_`)
            '#' if (i == 0 || b[i - 1].is_whitespace()) && !table_sigil(&b, i, &out) => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '(' if b.get(i + 1) == Some(&'!') && b.get(i + 2) == Some(&'!') => {
                let open = i;
                let mut depth = 0usize;
                loop {
                    let Some(&c) = b.get(i) else {
                        return Err(refuse!(
                            MODEL_SYNTAX,
                            "model",
                            "unterminated comment ((!!…) at character {}: no ')' balances its opener",
                            open + 1
                        ));
                    };
                    i += 1;
                    match c {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        '\n' => out.push('\n'),
                        _ => {}
                    }
                }
                out.push(' ');
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

/// Parse the left side of a `ref`/`edge` field into `(scope_path,
/// field)` — splitting at the last `::` (the property projection).
/// `property SCOPE::name<TRAIT> = EXPR;` after its keyword: the
/// scope and the typed name left of the first `=` outside brackets
/// and quotes (a scope's predicate may carry one), the expression
/// right of it; without `=` the bare form.
fn parse_property(rest: &str, stmt: &str) -> Result<PropertyDecl, Refusal> {
    let rest = rest.trim();
    // the first `=` at depth zero splits the head from the expression
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut split = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '(' | '<') => depth += 1,
            (None, ']' | ')' | '>') => depth -= 1,
            (None, '=') if depth == 0 => {
                split = Some(i);
                break;
            }
            _ => {}
        }
    }
    let (head, expr, bare) = match split {
        Some(i) => (rest[..i].trim(), rest[i + 1..].trim(), false),
        None => (rest, "", true),
    };
    let (scope, field) = split_field(head).map_err(|_| {
        refuse!(
            MODEL_SYNTAX,
            "property",
            "property needs 'SCOPE-PATH::name<TRAIT>' before '=' (the declared property of the \
             scoped nodes): 'property /legs::speed<_mph> = ::distance_mi div ::time_hours;': \
             '{stmt}'"
        )
    })?;
    // A name that needs quotes is written in them, as a path writes
    // it, with its trait after the closing quote:
    // `property /sheet/row::"Datum zaposlenja"<date>;`. The quotes
    // delimit the name, whatever it holds. (It was refused, "is no
    // property name", so a column whose header needs quotes could
    // not be typed in place: lang's use case of 2026-12-22.)
    let quoted: Option<String> = last_projection(head).and_then(|i| {
        let written = head[i + 2..].trim();
        quoted_prefix(written).map(|close| unquoted_name(&written[..close]))
    });
    let parts: (&str, Option<&str>) = match &quoted {
        Some(name) => {
            let after = &field[name.len()..];
            match after.strip_prefix('<') {
                Some(t) => (name.as_str(), Some(t)),
                None if after.is_empty() => (name.as_str(), None),
                None => {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "property",
                        "property: '{after}' follows the name in quotes, where a trait \
                         ('<int>') or nothing stands: '{stmt}'"
                    ));
                }
            }
        }
        None => match field.split_once('<') {
            Some((n, t)) => (n, Some(t)),
            None => (field.as_str(), None),
        },
    };
    let (name, typing) = match parts {
        (n, Some(t)) => {
            let Some(t) = t.trim().strip_suffix('>') else {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "property",
                    "property: '::{field}' opens a trait with '<' and never closes it: \
                     '::speed<_mph>', '::count<int>': '{stmt}'"
                ));
            };
            let t = t.trim();
            let typing = if t.starts_with('_') {
                PropertyTyping::Unit(split_unit_type(t).map_err(|e| {
                    refuse!(
                        MODEL_SYNTAX,
                        "property",
                        "property: '::{field}' {}: '{stmt}'",
                        e.replace(
                            "a typed weight is '::km<_km>'",
                            "a typed property is '::km<_km>'"
                        )
                    )
                })?)
            } else {
                match quarb::ColumnType::from_word(t) {
                    Some(ct) if !matches!(ct, quarb::ColumnType::Unit(_)) => {
                        PropertyTyping::Type(ct)
                    }
                    _ => {
                        // an offset's shape that names none (`<+19>`)
                        if let Some(Err(why)) = quarb::offset_word(t) {
                            return Err(refuse!(
                                MODEL_SYNTAX,
                                "property",
                                "property: '::{field}': {why}: '{stmt}'"
                            ));
                        }
                        return Err(refuse!(
                            MODEL_SYNTAX,
                            "property",
                            "property: '::{field}' names no type between '<' and '>': a unit \
                             with its underscore ('<_km>'), an offset from UTC ('<+02:00>', \
                             '<Z>') or a type word ({}): '{stmt}'",
                            quarb::ColumnType::words().join(", ")
                        ));
                    }
                }
            };
            (n.trim().to_string(), Some(typing))
        }
        (n, None) => (n.to_string(), None),
    };
    if name.is_empty()
        || quoted.is_none()
            && !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err(refuse!(
            MODEL_SYNTAX,
            "property",
            "property: '::{name}' is no property name: '{stmt}'"
        ));
    }
    let expr = if bare {
        match &quoted {
            Some(name) => format!("::{}", quarb::quarb_string(name)),
            None => format!("::{name}"),
        }
    } else if expr.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "property",
            "property: nothing stands right of '=': the value expression at each node \
             ('= ::distance_mi div ::time_hours'), or no '=' at all to type ::{name} in place: \
             '{stmt}'"
        ));
    } else {
        expr.to_string()
    };
    // the scope and the expression parse now, so a load never meets
    // a malformed statement
    quarb::ScopeSteps::parse(&scope)
        .map_err(|e| Refusal::carrying(&e, "property", format!("property: {e}: '{stmt}'")))?;
    quarb::ValueExpr::parse(&expr).map_err(|e| {
        Refusal::carrying(&e, "property", format!("property ::{name}: {e}: '{stmt}'"))
    })?;
    Ok(PropertyDecl {
        scope,
        name,
        typing,
        expr,
        bare,
        stmt: stmt.to_string(),
    })
}

fn split_field(s: &str) -> Result<(String, String), Refusal> {
    let s = s.trim();
    match last_projection(s) {
        Some(idx) => {
            let path = s[..idx].trim().to_string();
            let written = s[idx + 2..].trim();
            // A name that needs quotes is written in them, as a path
            // writes it: `ref /people/*::"full name" --> …`, and with
            // a trait after it in a property statement,
            // `::"full name"<str>`. The quotes are delimiters.
            let field = match quoted_prefix(written) {
                Some(close) => {
                    format!(
                        "{}{}",
                        unquoted_name(&written[..close]),
                        written[close..].trim()
                    )
                }
                None => written.to_string(),
            };
            let unquoted = match quoted_prefix(written) {
                Some(close) => written[close..].trim(),
                None => written,
            };
            if path.is_empty() {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "ref",
                    "ref needs a path scope before '::{written}' \
                     (bare fields are refused): '{s}'"
                ));
            }
            if field.is_empty() || unquoted.contains(|c: char| c.is_whitespace()) {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "ref",
                    "ref/edge field is not a bare property: '{s}' (a name with a space is \
                     written in quotes, '::\"full name\"')"
                ));
            }
            Ok((path, field))
        }
        None => Err(refuse!(
            MODEL_SYNTAX,
            "ref",
            "ref/edge needs a scoped '::field' (bare fields are refused): '{s}'"
        )),
    }
}

/// Where the last `::` outside quotes stands in `s`: the projection
/// that names a statement's property, a `::` inside a quoted name
/// (`::"a::b"`) being text.
fn last_projection(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut last = None;
    let mut i = 0;
    while i < b.len() {
        match (quote, b[i]) {
            (Some(_), b'\\') => i += 1,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, c @ (b'"' | b'\'')) => quote = Some(c),
            (None, b':') if b.get(i + 1) == Some(&b':') => {
                last = Some(i);
                i += 1;
            }
            (None, _) => {}
        }
        i += 1;
    }
    last
}

/// Where a quoted name that opens `s` ends, the index after its
/// closing quote; `None` where `s` opens with no quote or the quote
/// is never closed.
fn quoted_prefix(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let q = *b.first().filter(|c| matches!(c, b'"' | b'\''))?;
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            c if c == q => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

/// A property's name as a statement writes it after `::` or in a
/// target's condition: the quotes of a quoted name are delimiters
/// (`::"full name"` names the property `full name`). The quotes
/// were kept in the name on a reference's target side, so the key
/// matched no property and the reference resolved nowhere, in
/// silence (lang's use case of 2026-12-22).
fn property_name(written: &str) -> String {
    let t = written.trim().trim_start_matches("::").trim();
    match quoted_prefix(t) {
        Some(close) if close == t.len() => unquoted_name(t),
        _ => t.to_string(),
    }
}

/// The reading prefixes a target may wear over what it reaches: the
/// engine's one list ([`quarb::source::READINGS`]).
pub use quarb::source::READINGS;

/// Resolve a `mount` target against the model file's directory: a
/// scheme target (`neo4j://`, `git:…`) or an absolute path is left
/// as-is; a relative filesystem path is joined to `base_dir`, so a
/// shipped fixture directory is self-locating. A reading prefix is
/// looked behind: `corpus:tom-sawyer.tei.xml` is the file beside the
/// model, read as a corpus (every prefixed target was taken for a
/// scheme and left as written, so such a model opened from its own
/// directory only).
pub fn resolve_mount_target(target: &str, base_dir: Option<&std::path::Path>) -> String {
    // the readings worn, outermost first, and what stands behind them
    let behind = quarb::source::behind_readings(target);
    let worn = &target[..target.len() - behind.len()];
    let has_scheme = behind.split_once(':').is_some_and(|(s, _)| {
        s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    // (a path in its quotes, one that holds a `?`, is joined as the
    // path it is and put back in them, its options after it)
    let (quoted, options) = match quarb::target_and_options(behind) {
        (path, Some(options)) if path.starts_with('"') => (path, Some(options)),
        (path, None) if path.starts_with('"') => (path, None),
        _ => (behind, None),
    };
    let own = quarb::unquoted_target(quoted);
    let p = std::path::Path::new(own.as_ref());
    if behind.is_empty() || has_scheme || p.is_absolute() || behind.starts_with("//") {
        return target.to_string();
    }
    match base_dir {
        Some(dir) if !dir.as_os_str().is_empty() => {
            if quoted.starts_with('"') {
                let joined = quarb::requoted_target(&dir.join(p).display().to_string());
                match options {
                    Some(options) => format!("{worn}{joined}?{options}"),
                    None => format!("{worn}{joined}"),
                }
            } else {
                format!("{worn}{}", dir.join(behind).display())
            }
        }
        _ => target.to_string(),
    }
}

/// The mount options that name a file of their own.
const FILE_OPTIONS: [&str; 5] = ["conllu", "sentences", "desm", "cast", "places"];

/// A mount target with the files its options name resolved as the
/// target itself is: a relative one against the model's directory
/// (`base_dir`), a URL or an absolute path left alone
/// (`works.csv?cast=types.tsv`). The notebook host resolved them and
/// `qua` did not, so a model's `?cast=FILE` was read against the
/// working directory there.
pub fn resolve_option_files(target: &str, base_dir: Option<&std::path::Path>) -> String {
    // (the options open at the first `?` outside quotes, as every
    // reader of a target has it; it split at the last)
    let (path, Some(query)) = quarb::target_and_options(target) else {
        return target.to_string();
    };
    let pairs: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, file)) if FILE_OPTIONS.contains(&key) && !file.is_empty() => {
                format!("{key}={}", resolve_mount_target(file, base_dir))
            }
            _ => pair.to_string(),
        })
        .collect();
    format!("{path}?{}", pairs.join("&"))
}

/// Split a trailing `<trait>` off a node head.
fn split_trait(head: &str) -> (String, Option<String>) {
    match head.split_once('<') {
        Some((path, rest)) => (
            path.trim().to_string(),
            rest.strip_suffix('>').map(|t| t.trim().to_string()),
        ),
        None => (head.to_string(), None),
    }
}

/// `/ips/ip` -> (`ips`, `ip`). A bare name has no role and is
/// refused: the role is what a step into the container is called.
fn split_container_role(path: &str) -> Option<(String, String)> {
    let p = path.trim().trim_start_matches('/');
    let (container, role) = p.split_once('/')?;
    let (container, role) = (container.trim(), role.trim());
    if container.is_empty() || role.is_empty() || role.contains('/') {
        return None;
    }
    Some((container.to_string(), role.to_string()))
}

/// Whether `cond` holds a bare `$$` outside a string: one followed
/// by none of the things that make it an operand (`$$0`, `$$N`,
/// `$$_`, `$$__`, `$$.name`).
fn has_bare_position(cond: &str) -> bool {
    let b: Vec<char> = cond.chars().collect();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            q @ ('\'' | '"') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            '$' if b.get(i + 1) == Some(&'$') => {
                if !b
                    .get(i + 2)
                    .is_some_and(|c| c.is_ascii_digit() || *c == '_' || *c == '.')
                {
                    return true;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    false
}

/// Split a trailing bracket group off a path: `/d/deploy [::at > $$]`
/// -> (`/d/deploy`, `[::at > $$]`). Scans from the end so a bracket
/// inside an earlier predicate stays with the path.
fn split_trailing_group(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    if !s.ends_with(']') {
        return None;
    }
    let b: Vec<char> = s.chars().collect();
    let mut depth = 0usize;
    for i in (0..b.len()).rev() {
        match b[i] {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    let path = b[..i].iter().collect::<String>().trim().to_string();
                    let group = b[i..].iter().collect::<String>();
                    return (!path.is_empty()).then_some((path, group));
                }
            }
            _ => {}
        }
    }
    None
}

/// Parse a `ref` target: `ips`, `/ips/ip`, or `/ips/ip[::id = $]` —
/// the container, the role the path form names, and the key field.
fn parse_ref_target(s: &str) -> Result<(String, String, Option<String>, Option<String>), Refusal> {
    let (path, key_field) = match split_trailing_group(s) {
        Some((path, group)) => {
            let inner = group.trim_start_matches('[').trim_end_matches(']').trim();
            // (the `=` outside a quoted name: `::"a = b" = $`)
            let lhs_written = inner.trim_start().trim_start_matches("::").trim_start();
            let skip = inner.len() - lhs_written.len() + quoted_prefix(lhs_written).unwrap_or(0);
            let (lhs, rhs) = inner[skip..]
                .split_once('=')
                .map(|(l, r)| (&inner[..skip + l.len()], r))
                .ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "ref",
                        "ref target condition must be 'PROP = $': '{s}'"
                    )
                })?;
            if rhs.trim() != "$" {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "ref",
                    "ref resolves by value, so its condition is 'PROP = $': '{s}'"
                ));
            }
            let key = property_name(lhs);
            let quoted = quoted_prefix(lhs.trim().trim_start_matches("::").trim()).is_some();
            // The key is a property of the target node, read by name:
            // a navigation there would be looked up as a property
            // called `//creation/date::when` and match nothing. (A
            // name in quotes is a name, whatever it holds.)
            if !quoted && (key.contains('/') || key.contains("::")) {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "ref",
                    "ref target condition names a property of the target node, \
                     '[::PROP = $]', not a path: '{s}' (aim the ref at the node \
                     that carries the property and climb from there, \
                     '->ROLE | \\?NAME')"
                ));
            }
            (path, (!key.is_empty()).then_some(key))
        }
        None => (s.trim().to_string(), None),
    };
    // The target is one path (a bare container, `/container/role`,
    // a mount's path) with its condition, then `as NAME` and
    // `acyclic`, both optional and in that order: any other
    // trailing words are a refusal, as a misspelt keyword is.
    if path.contains(char::is_whitespace) {
        return Err(refuse!(
            MODEL_SYNTAX,
            "ref",
            "ref target carries trailing text: '{s}' (a ref is 'PATH::field --> \
             container[::PROP = $]', then an optional 'as NAME' and 'acyclic')"
        ));
    }
    // The container is the first segment of a path form, or the whole
    // word of the bare form; the path form's second segment is the role.
    let mut segs = path.trim_start_matches('/').split('/').map(str::trim);
    let container = segs.next().unwrap_or("").to_string();
    let role = segs.next().filter(|r| !r.is_empty()).map(str::to_string);
    if container.is_empty() {
        return Err(refuse!(
            MODEL_SYNTAX,
            "ref",
            "ref needs a target container: '{s}'"
        ));
    }
    Ok((container, path, role, key_field))
}

/// Split at the first `->` that is not part of a `-->`.
fn split_arrow(s: &str) -> Option<(String, String)> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == '-' && b[i + 1] == '>' && !(i > 0 && b[i - 1] == '-') {
            return Some((
                b[..i].iter().collect::<String>().trim().to_string(),
                b[i + 2..].iter().collect::<String>().trim().to_string(),
            ));
        }
        i += 1;
    }
    None
}

/// The keywords that open a model statement, every one the parser
/// below reads. The one list: the front ends that must tell a model
/// cell from a query (quai, the playground) read it from here, and
/// the refusal of an unknown statement names it.
pub const STATEMENTS: [&str; 17] = [
    "node",
    "ref",
    "rel",
    "edge",
    "mount",
    "alias",
    "trait",
    "index",
    "graph",
    "tree",
    "unit",
    "units",
    "use",
    "weight-potential",
    "property",
    "def",
    "macro",
];

/// Parse model-file text. A `use FILE;` statement needs a location
/// to resolve against, so it is refused here; [`parse_model_file`]
/// is the entry point for a model on disk.
/// Whether a word is a notation's name, under which no model
/// declares a trait: the notations a text is read in, by their own
/// names and by the extension synonyms the mount's `?format=` and
/// `graft` take (the composing layer's vocabulary), and the source
/// languages' words (the syntax adapter's `EXTENSIONS`). The source
/// languages are held on every build, with the source reading or
/// without it, so that a model loads on one build as on another.
fn is_notation_name(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "json"
            | "jsonl"
            | "ndjson"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "html"
            | "htm"
            | "markdown"
            | "md"
            | "text"
            | "txt"
            | "plain"
            | "csv"
            | "tsv"
            | "fb2"
            | "rs"
            | "py"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "c"
            | "h"
            // the languages' long names, their synonyms where a
            // notation is named (`graft(rust)`), and the traits a
            // source file bears: no model declares one either
            | "rust"
            | "python"
            | "javascript"
    )
}

pub fn parse_model(text: &str) -> Result<Model, Refusal> {
    parse_model_in(text, None, &mut Vec::new(), &mut Vec::new())
}

/// `mount lib = a.json;`, `mount lib= a.json;`, `mount lib =a.json;`:
/// a bare name, the sign and a target with white space between them.
/// The statement's mount strings with those joined, or `None` where
/// no bare name stands before a parted sign.
fn spaced_sign(strings: &[&str]) -> Option<String> {
    let bare = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
    };
    let mut out: Vec<String> = Vec::new();
    let mut found = false;
    let mut at = 0;
    while at < strings.len() {
        let s = strings[at];
        let next = strings.get(at + 1).copied();
        // the sign alone, or at the head of the target
        if bare(s)
            && let Some(rest) = next.and_then(|n| n.strip_prefix('='))
        {
            let (target, taken) = if rest.is_empty() {
                (strings.get(at + 2).copied(), 3)
            } else {
                (Some(rest), 2)
            };
            if let Some(target) = target {
                out.push(format!("{s}={target}"));
                at += taken;
                found = true;
                continue;
            }
        }
        // the sign at the end of the name
        if let Some(name) = s.strip_suffix('=')
            && bare(name)
            && let Some(target) = next
        {
            out.push(format!("{s}{target}"));
            at += 2;
            found = true;
            continue;
        }
        out.push(s.to_string());
        at += 1;
    }
    found.then(|| out.join(" "))
}

/// Parse a model file, resolving its `use FILE;` includes against
/// its own directory (recursively; a cycle is refused). An included
/// model's mounts are resolved against the included file's
/// directory, so each model stays self-locating; its `node`, `ref`,
/// `rel`, `edge`, `alias` and `def` statements join the includer's,
/// ahead of them; a mount name declared twice is refused.
pub fn parse_model_file(path: &std::path::Path) -> Result<Model, Refusal> {
    // A model that cannot be opened or read is a file the run names
    // and cannot open: SOURCE_NOT_OPENED at the model (the user's
    // ruling of 2026-12-23 on L114, "(a)"). It printed with no code,
    // "Error: parsing model nosuch.model: reading nosuch.model: No
    // such file or directory (os error 2)".
    let text = std::fs::read_to_string(path).map_err(|e| {
        Refusal::coded(
            quarb::diagnostic::SOURCE_NOT_OPENED,
            "model",
            format!("model '{}': {e}", path.display()),
        )
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    let mut visited = vec![path.canonicalize().unwrap_or_else(|_| path.to_path_buf())];
    let model = parse_model_in(&text, path.parent(), &mut visited, &mut Vec::new())?;
    // In a model a source has a name, or it is the apex mount and
    // stands alone (the user's ruling of 2026-12-01, "AD1 (a)"): a
    // mount string with no name beside any other, from the same
    // statement, another statement or a model this one uses, is
    // refused. The model's statements are written from the root its
    // sources give it, and a name the author never wrote (a file's
    // stem, as a command line gives) would hang every path of the
    // model on the file's name. (A session's line and a notebook's
    // cell are no model file: there a source with no name beside
    // others takes its file's name, as on a command line.)
    if model.mounts.len() > 1
        && let Some(at) = model
            .mounts
            .iter()
            .position(|m| m.name.is_empty() && !m.target.raw().starts_with('?'))
    {
        let apex = &model.mounts[at];
        let beside = &model.mounts[if at == 0 { 1 } else { 0 }];
        let beside = if beside.name.is_empty() {
            beside.target.to_string()
        } else {
            format!("{}={}", beside.name, beside.target)
        };
        return Err(refuse!(
            APEX_NOT_ALONE,
            "mount",
            "a model's mount with no name is its apex mount and stands alone: '{}' has \
             '{beside}' beside it; give each source a name ('mount NAME={} …;')",
            apex.target,
            apex.target
        ));
    }
    // `mount NAME: ?options` names no source: it is the line that
    // re-reads a mounted source under options, a session's (quai, a
    // notebook's cell). A file has nothing mounted to re-read; the
    // statement was taken for a target and failed on an empty path.
    if let Some(m) = model
        .mounts
        .iter()
        .find(|m| m.target.raw().trim_start().starts_with('?'))
    {
        let (written, named) = if m.name.is_empty() {
            (m.target.masked().trim().to_string(), "NAME".to_string())
        } else {
            (
                format!("{}={}", m.name, m.target.masked().trim()),
                m.name.clone(),
            )
        };
        return Err(refuse!(
            MODEL_SYNTAX,
            "mount",
            "'mount {written}' names no source, only options: that line re-reads a mounted \
             source in a session; a model file mounts a source by its target, 'mount \
             {named}=FILE{}'",
            m.target.masked().trim()
        ));
    }
    Ok(model)
}

fn parse_model_in(
    text: &str,
    base_dir: Option<&std::path::Path>,
    visited: &mut Vec<std::path::PathBuf>,
    done: &mut Vec<std::path::PathBuf>,
) -> Result<Model, Refusal> {
    let mut model = Model::default();
    let mut defs = Vec::new();
    for raw in statements(&strip_comments(text)?) {
        let stmt = raw.trim();
        if stmt.is_empty() {
            continue;
        }
        let (head, rest) = match stmt.split_once(char::is_whitespace) {
            Some((h, r)) => (h, r.trim()),
            None => (stmt, ""),
        };
        match head {
            "node" => {
                let (head, query) = rest.split_once(':').ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "node",
                        "node needs '/container/role: query': '{stmt}'"
                    )
                })?;
                let (path, trait_name) = split_trait(head.trim());
                let (name, role) = split_container_role(&path).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "node",
                        "node needs '/container/role', so a step can be \
                         labelled by the role it lands on: '{stmt}'"
                    )
                })?;
                let trait_name = trait_name.unwrap_or_else(|| role.clone());
                model.nodes.push(NodeDecl {
                    name,
                    role,
                    trait_name,
                    query: query.trim().to_string(),
                    traits_before: model.traits.len(),
                });
            }
            "mount" => {
                // The statement takes mount strings, as a command
                // line does (the user's rulings of 2026-12-01: "both
                // forms to use NAME=SOURCE"; several in one
                // statement, white space between them; the colon
                // statement of 0.75 retired at once): `mount
                // lib=shelf.json authors=authors.csv;`, `mount
                // shelf.json;` for the one source at the root, and
                // in a session `mount lib=?null=NA` / `mount
                // ?null=NA` to read a mounted source again.
                let strings = quarb::split_mount_strings(rest);
                // the statement of 0.75, `mount NAME: target`: a
                // word, a colon and white space, which no mount
                // string looks like (a mount string that ends in a
                // colon has its name in front, `sh=shell:`)
                if let Some(first) = strings.first()
                    && first.ends_with(':')
                    && !first.ends_with("::")
                    && !first.contains('=')
                {
                    // (a name written with the slash of the path it
                    // is read at, `mount /data: a.csv`, is advised
                    // without it: `mount /data=a.csv` reads as a file)
                    let name = first.trim_end_matches(':').trim_start_matches('/');
                    let target = rest.split_once(':').map_or("", |(_, t)| t.trim());
                    let now = match (name.is_empty(), target.is_empty()) {
                        (_, true) => "mount NAME=TARGET".to_string(),
                        (true, false) => format!("mount {target}"),
                        (false, false) => format!("mount {name}={target}"),
                    };
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "mount",
                        "the mount statement takes mount strings since 0.76, a name and its \
                         target joined by '=': write '{now};' (it was '{stmt};')"
                    ));
                }
                if strings.is_empty() {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "mount",
                        "mount names no source: write a mount string, 'mount lib=shelf.json;', \
                         or 'mount shelf.json;' for the one source at the root: '{stmt}'"
                    ));
                }
                // `mount lib = a.json;`: the name, the sign and the
                // target parted by white space are three mount
                // strings, and the statement was refused as an apex
                // mount that is not alone, in words for another
                // mistake: "'lib' has '=' beside it; give each
                // source a name ('mount NAME=lib …;')". (The review
                // of 2026-12-17, bridges-sql B-MD5.)
                if let Some(joined) = spaced_sign(&strings) {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "mount",
                        "a mount string joins a name and its target by '=' with no white space \
                         beside the sign: write 'mount {joined};' (it was '{stmt};')"
                    ));
                }
                for string in strings {
                    // (`mount /data=authors.csv;` is a path whole, as
                    // on a command line: text before the first `=`
                    // that is no name is no name (spec: Mount
                    // Strings). Where that file is not there the
                    // opener's line says what mounts the source under
                    // the name.)
                    // a name written in a name's characters that no
                    // bare path step spells (`a--b=…`): refused by
                    // name, as on a command line
                    if let Some(e) = quarb::refused_mount_name(string) {
                        return Err(Refusal::coded(
                            MOUNT_NAME,
                            "mount",
                            format!("{}: '{stmt}'", e.message()),
                        ));
                    }
                    // read for its shape here (its name, its quotes);
                    // whether a word before a colon is a source this
                    // build opens is the host's to say when it opens
                    // the mount
                    let read = quarb::read_mount_string(string, &|_| true).map_err(|e| {
                        Refusal::carrying(&e, "mount", format!("{}: '{stmt}'", e.message()))
                    })?;
                    let name = read.name.unwrap_or_default();
                    if !name.is_empty() && model.mounts.iter().any(|m| m.name == name) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "mount",
                            "mount '{name}' is already declared: '{stmt}'"
                        ));
                    }
                    model.mounts.push(Mount {
                        name,
                        target: read.target,
                    });
                }
            }
            "use" => {
                let file = rest.trim().trim_matches(|c| c == '"' || c == '\'');
                if file.is_empty() {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "use",
                        "use needs a model file: '{stmt}'"
                    ));
                }
                let Some(dir) = base_dir else {
                    return Err(Refusal::plain(
                        "use",
                        format!(
                            "use needs a location to resolve '{file}' against: pass the model as \
                             a file (--model FILE)"
                        ),
                    ));
                };
                let path = {
                    let p = std::path::Path::new(file);
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        dir.join(p)
                    }
                };
                let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
                // `visited` is the chain of files being read: meeting
                // one of them again is a cycle. A file already read
                // on another branch (two models over one base, used
                // by a third) is in `done`, and is not read twice.
                if visited.contains(&canon) {
                    return Err(refuse!(
                        USE_CYCLE,
                        "use",
                        "use {file}: the model includes itself"
                    ));
                }
                if done.contains(&canon) {
                    continue;
                }
                visited.push(canon.clone());
                // (a model that a model uses is a model too: the
                // same code and site, L114)
                let text = std::fs::read_to_string(&path).map_err(|e| {
                    Refusal::coded(
                        quarb::diagnostic::SOURCE_NOT_OPENED,
                        "model",
                        format!(
                            "model '{file}' of a 'use' statement: reading {}: {e}",
                            path.display()
                        ),
                    )
                })?;
                let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
                let sub = parse_model_in(&text, path.parent(), visited, done)
                    .map_err(|e| Refusal::within(&e, "use", format!("use {file}: {e}")))?;
                visited.pop();
                done.push(canon);
                for m in sub.mounts {
                    // (a mount with no name is the apex mount, and a
                    // second one beside it is refused as that, after
                    // the read: it was told as a name declared
                    // twice, "mount '' is already declared". The
                    // review of 2026-12-17, bridges-sql B-MD2.)
                    if !m.name.is_empty() && model.mounts.iter().any(|x| x.name == m.name) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "use",
                            "use {file}: mount '{}' is already declared",
                            m.name
                        ));
                    }
                    // A mount's target is kept relative to its model's
                    // own directory (the caller resolves it once,
                    // against the file it was given). A used model's
                    // targets are therefore carried over by the `use`
                    // path as written, not by the path already joined
                    // to this model's directory: that would name the
                    // directory twice from anywhere but inside it.
                    model.mounts.push(Mount {
                        name: m.name,
                        target: quarb::target::Target::new(resolve_mount_target(
                            m.target.raw(),
                            std::path::Path::new(file).parent(),
                        )),
                    });
                }
                // the used file's constructors see the traits declared
                // before them in their own file, after the user's so far
                let traits_so_far = model.traits.len();
                model.nodes.extend(sub.nodes.into_iter().map(|mut n| {
                    n.traits_before += traits_so_far;
                    n
                }));
                // A declaration the user has made already is refused
                // through `use` as it is in one file (spec: "a name
                // declared twice in one scope" is "refused at load",
                // "Declaring the same index twice is refused"). The
                // three lists were joined unasked, so one model
                // loaded or did not by where its `use` line stood:
                // the statement's own check refused the second
                // declaration when the `use` came first, and a
                // `use` after it brought the second in silence, as
                // two used models did. (The review of 2026-12-17,
                // bridges-sql B-MD1.)
                if let Some(p) = sub.properties.iter().find(|p| {
                    model
                        .properties
                        .iter()
                        .any(|x| x.scope == p.scope && x.name == p.name)
                }) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "use",
                        "use {file}: property ::{} is already declared on {}",
                        p.name,
                        p.scope
                    ));
                }
                if let Some(d) = sub.indexes.iter().find(|d| {
                    model
                        .indexes
                        .iter()
                        .any(|x| x.scope == d.scope && x.property == d.property)
                }) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "use",
                        "use {file}: index {}::{} is already declared",
                        d.scope,
                        d.property
                    ));
                }
                if let Some(p) = sub.potentials.iter().find(|p| {
                    model
                        .potentials
                        .iter()
                        .any(|x| x.scope == p.scope && x.prop == p.prop)
                }) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "use",
                        "use {file}: weight-potential {}::{} is already declared",
                        p.scope,
                        p.prop
                    ));
                }
                model.refs.extend(sub.refs);
                model.potentials.extend(sub.potentials);
                model.properties.extend(sub.properties);
                model.rels.extend(sub.rels);
                model.edges.extend(sub.edges);
                model.aliases.extend(sub.aliases);
                model.indexes.extend(sub.indexes);
                // The used file's `graph` declarations stay out
                // (spec: Model Files, Composition: its statements
                // join, "not its graph declarations"): a graph is
                // declared by the model that is opened.
                model.units.extend(sub.units);
                for f in sub.unit_files {
                    if model.unit_files.contains(&f) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "use",
                            "use {file}: a unit file is imported twice"
                        ));
                    }
                    model.unit_files.push(f);
                }
                for t in sub.trees {
                    if model.trees.iter().any(|x| x.identity == t.identity) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "use",
                            "use {file}: tree '{}' is already declared",
                            t.identity
                        ));
                    }
                    model.trees.push(t);
                }
                for t in sub.traits {
                    if model.traits.iter().any(|x| x.name == t.name) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "use",
                            "use {file}: trait <{}> is already declared",
                            t.name
                        ));
                    }
                    model.traits.push(t);
                }
                if !sub.defs_text.trim().is_empty() {
                    defs.push(sub.defs_text);
                }
            }
            "ref" => {
                let (rest, weights, acyclic) = split_tail(rest)?;
                let (left, container) = rest.split_once("-->").ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "ref",
                        "ref needs 'PATH::field --> container': '{stmt}'"
                    )
                })?;
                let (scope, field) = split_field(left)?;
                // `--> container as NAME` names the edge's label, as
                // on an edge statement; `acyclic` follows it
                let (container, label) = match container.trim_end().rsplit_once(" as ") {
                    // (one word, or one name in quotes, which an
                    // edge's `as "placed by"` took and a ref's did
                    // not)
                    Some((c, name))
                        if !name.trim().is_empty()
                            && (!name.trim().contains(char::is_whitespace)
                                || quoted_prefix(name.trim()) == Some(name.trim().len())) =>
                    {
                        (c, Some(Label::parse(name.trim())))
                    }
                    _ => (container, None),
                };
                let (container, path, role, key_field) = parse_ref_target(container)?;
                model.refs.push(RefDecl {
                    scope,
                    acyclic,
                    weights,
                    field,
                    container,
                    path,
                    role,
                    key_field,
                    label,
                });
            }
            "rel" => {
                let (source, target) = split_arrow(rest).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "rel",
                        "rel needs 'SOURCE -> TARGET[cond]': '{stmt}'"
                    )
                })?;
                let (target, cond) = split_trailing_group(&target).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "rel",
                        "rel needs a condition — two node sets joined by \
                         nothing are a cross product: '{stmt}'"
                    )
                })?;
                if source.is_empty() {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "rel",
                        "rel needs a source path: '{stmt}'"
                    ));
                }
                // The condition is evaluated per source with `$$0`
                // bound; one that does not lex answers no pair, so a
                // bare `$$` (the retired spelling of the position)
                // declared a relation that silently held nowhere.
                if has_bare_position(&cond) {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "rel",
                        "rel: a bare '$$' is no operand: the relation's source is '$$0' \
                         ('$$0::id'), the candidate the condition tests '$$_': '{stmt}'"
                    ));
                }
                model.rels.push(RelDecl {
                    source,
                    target,
                    cond,
                });
            }
            "edge" => {
                let (rest, weights, acyclic) = split_tail(rest)?;
                // the colon after the scope, outside any predicate
                // the scope carries (`/flights/*[::carrier = "x"]:`)
                let (scope_head, pair) = split_scope_colon(rest).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "edge",
                        "edge needs 'PATH: ::a -- ::b': '{stmt}'"
                    )
                })?;
                let (a, b) = pair.split_once("--").ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "edge",
                        "edge needs two fields 'a -- b': '{stmt}'"
                    )
                })?;
                let field_a = property_name(a);
                // `::b as NAME` names the edge's label
                let (b, label) = match b.rsplit_once(" as ") {
                    Some((b, name)) if !name.trim().is_empty() => {
                        (b.to_string(), Some(Label::parse(name.trim())))
                    }
                    _ => (b.to_string(), None),
                };
                let field_b = property_name(&b);
                model.edges.push(EdgeDecl {
                    scope: scope_head.trim().to_string(),
                    field_a,
                    field_b,
                    label,
                    acyclic,
                    weights,
                });
            }
            "def" | "macro" => {
                defs.push(format!("{stmt};"));
            }
            "alias" => {
                model.aliases.push(parse_alias(rest, stmt)?);
            }
            "tree" => {
                // The identity may hold colons (`https://…`,
                // `urn:isbn:`): the path is what follows the LAST
                // `:` that whitespace follows.
                let (identity, path) = rest
                    .rfind(": ")
                    .or_else(|| rest.rfind(":\t"))
                    .map(|i| (rest[..i].trim(), rest[i + 1..].trim()))
                    .ok_or_else(|| {
                        refuse!(
                            MODEL_SYNTAX,
                            "tree",
                            "tree needs 'IDENTITY: PATH': '{stmt}'"
                        )
                    })?;
                if identity.is_empty() || path.is_empty() {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "tree",
                        "tree needs 'IDENTITY: PATH': '{stmt}'"
                    ));
                }
                if !path.starts_with('/') {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "tree",
                        "a tree stands at a path from the root ('/mount' or '/mount/…'): '{stmt}'"
                    ));
                }
                if model.trees.iter().any(|t| t.identity == identity) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "tree",
                        "tree '{identity}' is declared twice: '{stmt}'"
                    ));
                }
                model.trees.push(TreeDecl {
                    identity: identity.to_string(),
                    path: path.to_string(),
                });
            }
            "unit" => {
                // `unit NAME[, ALIAS...];` declares a base unit of its
                // own dimension; an alias ending in `-` stands before
                // the magnitude (`$12`).
                let (names, right) = match rest.split_once('=') {
                    Some((n, r)) => (n, Some(r)),
                    None => (rest, None),
                };
                let names: Vec<String> = names.split(',').map(|n| n.trim().to_string()).collect();
                let good = |n: &str| {
                    let body = n.strip_suffix('-').unwrap_or(n);
                    !body.is_empty() && body.chars().all(quarb::quantity::is_name_char)
                };
                if names.iter().any(|n| !good(n)) || names[0].ends_with('-') {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "unit",
                        "unit names are letters or currency symbols, separated by commas, a prefix alias ending in '-': '{stmt}'"
                    ));
                }
                let Some(right) = right else {
                    model.units.push(UnitDecl {
                        expr: names[0].clone(),
                        names,
                        factor: 1.0,
                        stmt: stmt.to_string(),
                    });
                    continue;
                };
                let right = right.trim();
                let (factor, expr) = right.split_once(char::is_whitespace).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "unit",
                        "unit needs a factor and a unit expression after '=': '{stmt}'"
                    )
                })?;
                let factor = parse_factor(factor).ok_or_else(|| {
                    refuse!(
                        MODEL_SYNTAX,
                        "unit",
                        "unit: '{factor}' is not a positive decimal or ratio: '{stmt}'"
                    )
                })?;
                let expr = expr.trim().to_string();
                if quarb::quantity::scale_expr(&expr).is_none()
                    && !expr.chars().all(|c| {
                        quarb::quantity::is_name_char(c)
                            || c.is_ascii_digit()
                            || matches!(c, '*' | '/' | '^')
                    })
                {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "unit",
                        "unit: '{expr}' is not unit text: '{stmt}'"
                    ));
                }
                model.units.push(UnitDecl {
                    names,
                    factor,
                    expr,
                    stmt: stmt.to_string(),
                });
            }
            "units" => {
                let file = rest.trim().trim_matches(|c| c == '"' || c == '\'');
                if file.is_empty() {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "units",
                        "units needs a file of unit declarations: '{stmt}'"
                    ));
                }
                let path = std::path::Path::new(file);
                let path = match (path.is_absolute(), base_dir) {
                    (false, Some(dir)) => dir.join(path),
                    _ => path.to_path_buf(),
                };
                let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
                if model.unit_files.contains(&canon) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "units",
                        "units '{file}' is imported twice: '{stmt}'"
                    ));
                }
                // (a units file is a file the run names too: the
                // same code at its own site, L114)
                let text = std::fs::read_to_string(&path).map_err(|e| {
                    Refusal::coded(
                        quarb::diagnostic::SOURCE_NOT_OPENED,
                        "units",
                        format!("units file '{file}': reading {}: {e}", path.display()),
                    )
                })?;
                let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
                let sub = parse_model_in(&text, path.parent(), visited, done)
                    .map_err(|e| Refusal::within(&e, "units", format!("units {file}: {e}")))?;
                if !sub.mounts.is_empty()
                    || !sub.nodes.is_empty()
                    || !sub.refs.is_empty()
                    || !sub.rels.is_empty()
                    || !sub.edges.is_empty()
                    || !sub.aliases.is_empty()
                    || !sub.indexes.is_empty()
                    || !sub.trees.is_empty()
                    || !sub.traits.is_empty()
                    || !sub.defs_text.trim().is_empty()
                {
                    return Err(refuse!(
                        MODEL_SYNTAX,
                        "units",
                        "units {file}: a units file holds unit declarations only"
                    ));
                }
                model.unit_files.push(canon);
                for f in sub.unit_files {
                    if model.unit_files.contains(&f) {
                        return Err(refuse!(
                            DECLARED_TWICE,
                            "units",
                            "units {file}: a unit file is imported twice"
                        ));
                    }
                    model.unit_files.push(f);
                }
                model.units.extend(sub.units);
            }
            "graph" => {
                let decl = parse_graph(rest, stmt)?;
                if model
                    .graphs
                    .iter()
                    .any(|g| g.scope == decl.scope && g.step == decl.step)
                {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "graph",
                        "graph is declared twice: '{stmt}'"
                    ));
                }
                model.graphs.push(decl);
            }
            "index" => {
                let (scope, property) = split_field(rest)?;
                if model
                    .indexes
                    .iter()
                    .any(|d| d.scope == scope && d.property == property)
                {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "index",
                        "index is declared twice: '{stmt}'"
                    ));
                }
                model.indexes.push(IndexDecl { scope, property });
            }
            "trait" => {
                let decl = parse_trait(rest, stmt)?;
                if model.traits.iter().any(|t| t.name == decl.name) {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "trait",
                        "trait <{}> is declared twice: '{stmt}'",
                        decl.name
                    ));
                }
                // a notation's name is the notation's (spec: Notation
                // traits, "no model declares a trait under one of
                // them"): `<json>` at a step reads what the step
                // names as JSON and opens it. (A model's `trait
                // <xml>: …` was taken, and the step's trait then held
                // by the model's word, the leaf unread.)
                if is_notation_name(&decl.name) {
                    return Err(refuse!(
                        NAME_TAKEN,
                        "trait",
                        "trait <{0}>: '{0}' is a notation's name, and '<{0}>' at a step reads \
                         what the step names in that notation; a model's trait takes another \
                         name: '{stmt}'",
                        decl.name
                    ));
                }
                model.traits.push(decl);
            }
            "property" => {
                let decl = parse_property(rest, stmt)?;
                if model
                    .properties
                    .iter()
                    .any(|p| p.scope == decl.scope && p.name == decl.name)
                {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "property",
                        "property ::{} is declared twice on {}: '{stmt}'",
                        decl.name,
                        decl.scope
                    ));
                }
                model.properties.push(decl);
            }
            "weight-potential" => {
                let (scope, prop) = split_field(rest).map_err(|_| {
                    refuse!(
                        MODEL_SYNTAX,
                        "weight-potential",
                        "weight-potential needs 'SCOPE-PATH::prop' (the property of the scoped \
                         nodes that is the potential): '{stmt}'"
                    )
                })?;
                // the typed form `::elevation<_m>`, as the weights clause's
                let (prop, unit) = match prop.split_once('<') {
                    Some((n, u)) => {
                        let Some(u) = u.trim().strip_suffix('>') else {
                            return Err(refuse!(
                                MODEL_SYNTAX,
                                "weight-potential",
                                "weight-potential: '::{prop}' opens a unit with '<' and never \
                                 closes it: a typed potential is '::elevation<_m>': '{stmt}'"
                            ));
                        };
                        let u = split_unit_type(u.trim()).map_err(|e| {
                            refuse!(
                                MODEL_SYNTAX,
                                "weight-potential",
                                "weight-potential: '::{prop}' {}: '{stmt}'",
                                e.replace(
                                    "a typed weight is '::km<_km>'",
                                    "a typed potential is '::elevation<_m>'"
                                )
                            )
                        })?;
                        (n.trim().to_string(), Some(u))
                    }
                    None => (prop, None),
                };
                if model
                    .potentials
                    .iter()
                    .any(|p| p.scope == scope && p.prop == prop)
                {
                    return Err(refuse!(
                        DECLARED_TWICE,
                        "weight-potential",
                        "weight-potential is declared twice: '{stmt}'"
                    ));
                }
                model.potentials.push(PotentialDecl {
                    scope,
                    prop,
                    unit,
                    stmt: stmt.to_string(),
                });
            }
            // `mount: ?options`, the name left out: the line that
            // re-reads the one mounted source of a session. No
            // statement of a model; said so, not "unknown".
            // `mount: ?options` and `mount: target`, the nameless forms
            // of the statement of 0.75
            "mount:" => {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "mount",
                    "the mount statement takes mount strings since 0.76: write 'mount {};' \
                     (it was '{stmt};')",
                    rest.trim()
                ));
            }
            other => {
                return Err(refuse!(
                    MODEL_SYNTAX,
                    "model",
                    "unknown model statement '{other}' (expected {})",
                    STATEMENTS.join("/")
                ));
            }
        }
    }
    model.defs_text = defs.join("\n");
    // An edge's endpoints are the scoped nodes' *references*: each
    // field must be ref-declared, or the edge would have no
    // containers to connect. Refusing here keeps the failure loud —
    // a skipped edge at walk time reads as an empty graph.
    for edge in &model.edges {
        for field in [&edge.field_a, &edge.field_b] {
            if !model.refs.iter().any(|r| &r.field == field) {
                return Err(refuse!(
                    EDGE_WITHOUT_REF,
                    "edge",
                    "edge field '::{field}' has no ref declaration — \
                     an edge connects the containers its fields \
                     resolve into, so declare \
                     'ref {}::{field} --> ...;' first",
                    edge.scope
                ));
            }
        }
    }
    Ok(model)
}

#[cfg(test)]
mod tests {
    /// The mount statement takes mount strings (the user's rulings of
    /// 2026-12-01): a name and its target joined by `=`, the name
    /// left out for the one source at the root, several strings in
    /// one statement, a target with a space in quotes; a target that
    /// is options alone reads a mounted source again (a session's).
    #[test]
    fn a_mount_statement_takes_mount_strings() {
        let m = super::parse_model("mount lib=shelf.json;\n").unwrap();
        assert_eq!(
            (m.mounts[0].name.as_str(), m.mounts[0].target.raw()),
            ("lib", "shelf.json")
        );
        // no name: the one source at the root
        let m = super::parse_model("mount shelf.json;\n").unwrap();
        assert_eq!(
            (m.mounts[0].name.as_str(), m.mounts[0].target.raw()),
            ("", "shelf.json")
        );
        // a mount string that ends in a colon under its name is one
        // (it was taken for the colon statement of 0.75)
        let m = super::parse_model("mount topics=kafka:;\n").unwrap();
        assert_eq!(
            (m.mounts[0].name.as_str(), m.mounts[0].target.raw()),
            ("topics", "kafka:")
        );
        // several in one statement; a reading, options, quotes
        let m = super::parse_model(
            "mount lib=json2:shelf.json?root=/books docs=\"my docs/x.json\"\n  ga=bigquery://p/d?account=a@b.c;\n",
        )
        .unwrap();
        let got: Vec<(&str, &str)> = m
            .mounts
            .iter()
            .map(|m| (m.name.as_str(), m.target.raw()))
            .collect();
        assert_eq!(
            got,
            [
                ("lib", "json2:shelf.json?root=/books"),
                ("docs", "my docs/x.json"),
                ("ga", "bigquery://p/d?account=a@b.c"),
            ]
        );
        // a name is what a bare step spells
        for good in ["data", "library.json", "ports-2026", "a_b", "日本", "v1.2"] {
            let m = super::parse_model(&format!("mount {good}=f.csv;\n")).unwrap();
            assert_eq!(m.mounts[0].name, good);
        }
        // a session's line: a mounted source read again
        let m = super::parse_model("mount oncall=?null=NA;\n").unwrap();
        assert_eq!(
            (m.mounts[0].name.as_str(), m.mounts[0].target.raw()),
            ("oncall", "?null=NA")
        );
        let m = super::parse_model("mount ?null=NA&decimal=comma;\n").unwrap();
        assert_eq!(
            (m.mounts[0].name.as_str(), m.mounts[0].target.raw()),
            ("", "?null=NA&decimal=comma")
        );
        let m = super::parse_model("mount ?;\n").unwrap();
        assert_eq!(m.mounts[0].target.raw(), "?");
    }

    /// What the statement refuses: no source; the colon statement of
    /// 0.75, with the line that replaces it; a name written in a
    /// name's characters that no bare step spells; a name declared
    /// twice; a mount string that does not read.
    #[test]
    fn what_a_mount_statement_refuses() {
        let e = super::parse_model("mount ;\n").unwrap_err();
        assert!(e.contains("mount names no source"), "{e}");
        assert_eq!(e.code(), Some("MODEL_SYNTAX"));
        // the statement of 0.75
        let e = super::parse_model("mount lib: shelf.json;\n").unwrap_err();
        assert!(
            e.contains("write 'mount lib=shelf.json;' (it was 'mount lib: shelf.json;')"),
            "{e}"
        );
        assert_eq!(e.code(), Some("MODEL_SYNTAX"));
        let e = super::parse_model("mount : shelf.json;\n").unwrap_err();
        assert!(e.contains("write 'mount shelf.json;'"), "{e}");
        let e = super::parse_model("mount: ?null=NA;\n").unwrap_err();
        assert!(e.contains("write 'mount ?null=NA;'"), "{e}");
        let e = super::parse_model("mount grain: ?null=NA;\n").unwrap_err();
        assert!(e.contains("write 'mount grain=?null=NA;'"), "{e}");
        // the sign parted from the name or the target by white space
        for written in ["lib = shelf.json", "lib= shelf.json", "lib =shelf.json"] {
            let e = super::parse_model(&format!("mount {written};\n")).unwrap_err();
            assert!(
                e.contains(&format!(
                    "write 'mount lib=shelf.json;' (it was 'mount {written};')"
                )),
                "{e}"
            );
            assert_eq!(e.code(), Some("MODEL_SYNTAX"), "{written}");
        }
        let e = super::parse_model("mount a=x.csv lib = shelf.json;\n").unwrap_err();
        assert!(e.contains("write 'mount a=x.csv lib=shelf.json;'"), "{e}");
        // (an option whose value is empty ends in the sign, and is
        // one mount string)
        assert!(super::parse_model("mount a=x.csv?null= b=y.csv;\n").is_ok());
        // A string that opens with a slash is a path whole, in a
        // statement as on a command line, and the statement of 0.75
        // is advised the name without the slash.
        assert!(super::parse_model("mount /data=authors.csv;\n").is_ok());
        let e = super::parse_model("mount /data: authors.csv;\n").unwrap_err();
        assert!(
            e.contains("write 'mount data=authors.csv;' (it was 'mount /data: authors.csv;')"),
            "{e}"
        );
        // (a path with its own steps is a path: the one source at
        // the root)
        assert!(super::parse_model("mount /srv/data/shelf.json;\n").is_ok());
        // a name no bare step spells, written in a name's characters
        let e = super::parse_model("mount a--b=f.csv;\n").unwrap_err();
        assert!(
            e.contains("mount 'a--b': no bare path step spells 'a--b'"),
            "{e}"
        );
        assert_eq!(e.code(), Some("MOUNT_NAME"));
        // one name twice, in one statement or two
        let e = super::parse_model("mount a=x.csv a=y.csv;\n").unwrap_err();
        assert!(e.contains("mount 'a' is already declared"), "{e}");
        assert_eq!(e.code(), Some("DECLARED_TWICE"));
        // a mount string that does not read: the reader's own
        // sentence, under its code
        let e = super::parse_model("mount docs=\"open.json;\n").unwrap_err();
        assert!(e.contains("never closes"), "{e}");
        assert_eq!(e.code(), Some("SYNTAX"));
    }

    #[test]
    fn a_block_comment_is_whitespace_in_a_model() {
        // between statements, inside one, holding `;`, `#` and parens
        let plain = super::parse_model("node /a/b: /x/*;\nref /a/b::k --> /c/*;\n").unwrap();
        let commented = super::parse_model(
            "(!! the header; (a; b) )\nnode /a/b: (!! # inside\n two lines ) /x/*;\n\
             ref /a/b::k (!! --> is the arrow ) --> /c/*; (!! trailing )\n",
        )
        .unwrap();
        assert_eq!(format!("{commented:?}"), format!("{plain:?}"));
        // a `#` line comment still runs to its line's end, `(!!` and all
        let lined =
            super::parse_model("# see (!! no comment opens here\nnode /a/b: /x/*;\n").unwrap();
        assert_eq!(
            format!("{lined:?}"),
            format!("{:?}", super::parse_model("node /a/b: /x/*;\n").unwrap())
        );
        let e = super::parse_model("node /a/b: /x/*; (!! open (x )\n").unwrap_err();
        assert!(e.contains("unterminated comment"), "{e}");
        assert!(e.contains("at character 18"), "{e}");
    }

    use super::*;

    /// The one list of statement keywords is the parser's: no word
    /// of it is refused as an unknown statement (the front ends tell
    /// a model cell from a query by this list).
    #[test]
    fn every_statement_keyword_is_read() {
        for kw in STATEMENTS {
            let err = parse_model(&format!("{kw} x;"))
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default();
            assert!(
                !err.contains("unknown model statement"),
                "'{kw}' is listed and the parser does not know it: {err}"
            );
        }
        // a notation's name is no model's trait
        for word in ["json", "xml", "md", "csv", "rs", "h"] {
            let err = parse_model(&format!("trait <{word}>: meta;")).unwrap_err();
            assert!(
                err.starts_with(&format!("trait <{word}>: '{word}' is a notation's name")),
                "{err}"
            );
        }
        assert!(parse_model("trait <jsonish>: meta;").is_ok());
        let err = parse_model("frobnicate x;").unwrap_err();
        assert!(
            err.contains("unknown model statement") && err.contains("units"),
            "{err}"
        );
    }

    #[test]
    fn a_ref_takes_as_name_then_acyclic_and_nothing_else() {
        let m = parse_model(
            "ref /figures/*::mother_id --> /figures/*[::id = $] as mother acyclic;\n\
             ref /figures/*::father_id --> /figures/*[::id = $] as father;\n\
             ref /figures/*::spouse_id --> /figures/*[::id = $];",
        )
        .unwrap();
        assert_eq!(m.refs[0].label, Some(Label::Name("mother".into())));
        assert!(m.refs[0].acyclic);
        assert_eq!(m.refs[0].key_field.as_deref(), Some("id"));
        assert_eq!(m.refs[1].label, Some(Label::Name("father".into())));
        assert!(!m.refs[1].acyclic);
        assert_eq!(m.refs[2].label, None);
        // a ref's target is one path and its condition, then `as
        // NAME` and `acyclic`: other trailing words refuse by the line
        let err = parse_model("ref /figures/*::mother_id --> /figures/*[::id = $] mother;")
            .err()
            .expect("refuses");
        assert!(err.contains("trailing text"), "{err}");
        assert!(err.contains("$] mother"), "{err}");
        let err = parse_model("ref /figures/*::mother_id --> /figures/*[::id = $] as the mother;")
            .err()
            .expect("refuses");
        assert!(err.contains("trailing text"), "{err}");
    }

    #[test]
    fn a_label_by_property_parses_on_a_ref_and_on_an_edge() {
        let m = parse_model(
            "ref /flights/*::origin --> /airports/*[::code = $] as ::carrier;\n\
             ref /flights/*::dest --> /airports/*[::code = $];\n\
             edge /flights/*: ::origin -- ::dest as ::carrier;\n\
             edge /flights/*[::carrier = \"panam\"]: ::origin -- ::dest as panam;",
        )
        .unwrap();
        assert_eq!(m.refs[0].label, Some(Label::Property("carrier".into())));
        assert_eq!(m.edges[0].label, Some(Label::Property("carrier".into())));
        assert_eq!(m.edges[0].label.as_ref().unwrap().written(), "::carrier");
        assert_eq!(m.edges[1].scope, "/flights/*[::carrier = \"panam\"]");
        assert_eq!(m.edges[1].label, Some(Label::Name("panam".into())));
    }

    #[test]
    fn parses_the_forum_model() {
        let m = parse_model(
            r#"
            # the forum's implied graph
            mount forum=posts.csv;
            node /ips/ip:         /forum/posts/*::ip    @| unique;
            node /cookies/cookie: /forum/posts/*::cookie @| unique;
            ref /forum/posts/*::ip     --> ips;
            ref /forum/posts/*::cookie --> cookies;
            edge /forum/posts/*: ::cookie -- ::ip;
            "#,
        )
        .unwrap();
        assert_eq!(m.mounts.len(), 1);
        assert_eq!(m.mounts[0].name, "forum");
        assert_eq!(m.mounts[0].target.raw(), "posts.csv");
        assert_eq!(m.nodes.len(), 2);
        assert_eq!(m.nodes[0].name, "ips");
        assert_eq!(m.nodes[0].role, "ip");
        assert_eq!(m.nodes[0].trait_name, "ip");
        assert_eq!(m.nodes[0].query, "/forum/posts/*::ip    @| unique");
        assert_eq!(m.refs.len(), 2);
        assert_eq!(m.refs[1].scope, "/forum/posts/*");
        assert_eq!(m.refs[1].field, "cookie");
        assert_eq!(m.refs[1].container, "cookies");
        assert_eq!(m.edges.len(), 1);
        assert_eq!(m.edges[0].scope, "/forum/posts/*");
        assert_eq!(m.edges[0].field_a, "cookie");
        assert_eq!(m.edges[0].field_b, "ip");
    }

    #[test]
    fn trailing_comments_are_stripped_but_glued_hashes_survive() {
        let m = parse_model(
            "node /ips/ip: /row::ip @| unique;   # distinct ips\n\
             node /tags/tag: /row::tag | s/#(\\d+)/$1/ @| unique;\n\
             ref /row::ip --> ips;  # resolves there\n",
        )
        .unwrap();
        assert_eq!(m.nodes.len(), 2);
        assert_eq!(m.nodes[0].query, "/row::ip @| unique");
        // the glued '#' inside the substitution is body text
        assert!(m.nodes[1].query.contains("s/#("));
        assert_eq!(m.refs.len(), 1);
    }

    #[test]
    fn collects_defs_and_comments() {
        let m = parse_model("def &recent: [::ts > '2026-01-01'];\nnode /who/user: /log/*::user;")
            .unwrap();
        assert_eq!(m.nodes.len(), 1);
        assert!(m.defs_text.contains("def &recent"));
    }

    #[test]
    fn a_semicolon_projection_is_not_a_terminator() {
        // legacy ;;; in a body survives the statement splitter
        let m = parse_model("node /sizes/size: /files/*:::size;").unwrap();
        assert_eq!(m.nodes.len(), 1);
        assert_eq!(m.nodes[0].query, "/files/*:::size");
    }

    #[test]
    fn a_node_head_needs_a_role() {
        // `node ips: …` says nothing about what a step landing in
        // the container should be called.
        assert!(parse_model("node ips: /row::ip;").is_err());
    }

    #[test]
    fn declares_an_explicit_trait() {
        let m = parse_model("node /ips/ip<addr>: /row::ip @| unique;").unwrap();
        assert_eq!(m.nodes[0].role, "ip");
        assert_eq!(m.nodes[0].trait_name, "addr");
    }

    #[test]
    fn bare_field_ref_is_refused() {
        assert!(parse_model("ref ::ip --> ips;").is_err());
    }

    #[test]
    fn a_ref_target_may_be_a_path_with_its_condition_said_out_loud() {
        let m = parse_model("ref /row::cookie --> /cookies/cookie[::id = $];").unwrap();
        assert_eq!(m.refs[0].container, "cookies");
        assert_eq!(m.refs[0].key_field.as_deref(), Some("id"));
        // the short form is the same statement with the condition left
        // to resolution
        let m = parse_model("ref /row::cookie --> /cookies/cookie;").unwrap();
        assert_eq!(m.refs[0].container, "cookies");
        assert_eq!(m.refs[0].key_field, None);
    }

    #[test]
    fn parses_a_relation() {
        let m = parse_model("rel /errors/error -> /deploys/deploy [::at > $$0::at];").unwrap();
        assert_eq!(m.rels.len(), 1);
        assert_eq!(m.rels[0].source, "/errors/error");
        assert_eq!(m.rels[0].target, "/deploys/deploy");
        assert_eq!(m.rels[0].cond, "[::at > $$0::at]");
    }

    #[test]
    fn an_edge_over_unrefd_fields_is_refused() {
        // the edge's endpoints are references; without the refs
        // there is nothing to connect
        let err = parse_model(
            "node /ips/ip: /row::ip @| unique;\n\
             edge /row: ::cookie -- ::ip;",
        )
        .unwrap_err();
        assert!(err.contains("no ref declaration"), "{err}");
    }

    #[test]
    fn a_relation_without_a_condition_is_refused() {
        // two node sets joined by nothing are a cross product
        assert!(parse_model("rel /errors/error -> /deploys/deploy;").is_err());
    }

    #[test]
    fn graph_declarations_parse_and_refuse_twice() {
        let m = parse_model(
            "graph /pages/*(->link) { pagerank; conncomp; };\n\
             graph /mod/**(--*) { conncomp; betweenness(--normalized); bridges; };",
        )
        .unwrap();
        assert_eq!(m.graphs.len(), 2);
        assert_eq!(m.graphs[0].scope, "/pages/*");
        assert_eq!(m.graphs[0].step, "->link");
        assert_eq!(m.graphs[0].measures, ["pagerank", "conncomp"]);
        assert_eq!(m.graphs[1].step, "--*");
        assert_eq!(m.graphs[1].measures[1], "betweenness(--normalized)");
        let twice = parse_model(
            "graph /pages/*(->link) { pagerank; };\ngraph /pages/*(->link) { conncomp; };",
        );
        assert!(twice.unwrap_err().contains("graph is declared twice"));
        assert!(parse_model("graph /pages/* { pagerank; };").is_err());
        assert!(parse_model("graph /pages/*(->link) { };").is_err());
        assert!(
            parse_model("graph /pages/*(->link) { pagerank; pagerank(--damping=0.5); };")
                .unwrap_err()
                .contains("declared twice")
        );
    }
}

/// The first literal segment of a path (`/books/*` → `books`,
/// `books` → `books`); `None` for an unanchored search (`//x`) or
/// a wildcard.
fn first_segment(path: &str) -> Option<String> {
    let t = path.trim();
    if t.starts_with("//") {
        return None;
    }
    let t = t.trim_start_matches('/');
    let end = t
        .find(|c: char| matches!(c, '/' | '[' | ':' | '(' | '<' | '>' | '*' | ' ' | '-'))
        .unwrap_or(t.len());
    let seg = &t[..end];
    (!seg.is_empty()).then(|| seg.to_string())
}

impl Model {
    /// The mounts a query over `named` may reach through the
    /// model's declarations, named included: a `ref` from a scope
    /// in one mount to a container or path in another, a `rel`
    /// from a source to a target, and every mount a `tree`
    /// declaration stands in (a reference by identity may come from
    /// anywhere). Pure: a replay plan prefetches these before the
    /// cells run. Unanchored declarations (`//x`) add nothing they
    /// cannot name.
    pub fn reachable_roots(&self, named: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = named.iter().map(|s| s.to_string()).collect();
        let mut edges: Vec<(Option<String>, Option<String>)> = Vec::new();
        for r in &self.refs {
            let to = first_segment(&r.path).or_else(|| first_segment(&r.container));
            edges.push((first_segment(&r.scope), to));
        }
        for r in &self.rels {
            edges.push((first_segment(&r.source), first_segment(&r.target)));
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (from, to) in &edges {
                let reached = match from {
                    Some(f) => out.contains(f),
                    None => true,
                };
                if reached
                    && let Some(t) = to
                    && !out.contains(t)
                {
                    out.push(t.clone());
                    changed = true;
                }
            }
        }
        for t in &self.trees {
            if let Some(m) = first_segment(&t.path)
                && !out.contains(&m)
            {
                out.push(m);
            }
        }
        out
    }
}

#[cfg(test)]
mod ref_condition_tests {
    use super::parse_model;

    /// The condition of a ref target names a property of the target
    /// node, read by name; a navigation there is refused at parse
    /// time rather than looked up as a property and matching nothing.
    #[test]
    fn a_ref_target_condition_is_a_property_not_a_path() {
        assert!(parse_model("ref /a/*::when --> /b/c[::when = $];").is_ok());
        let e = parse_model("ref /a/*::when --> /b/c[//d/date::when = $];").unwrap_err();
        assert!(e.contains("not a path") && e.contains("climb"), "{e}");
        let e = parse_model("ref /a/*::when --> /b/c[/d::when = $];").unwrap_err();
        assert!(e.contains("not a path"), "{e}");
    }

    /// A property's name is written in quotes where it needs them,
    /// on either side of a reference, in an edge and in an index,
    /// the quotes being delimiters. On the target side they were
    /// kept in the key, which matched nothing, in silence; on the
    /// source side the statement was refused.
    #[test]
    fn a_reference_takes_a_quoted_name_on_either_side() {
        let m = parse_model(r#"ref /orders/*::who --> /people/*[::"full name" = $];"#).unwrap();
        assert_eq!(m.refs[0].key_field.as_deref(), Some("full name"));
        let m =
            parse_model(r#"ref /people/*::"full name" --> /orders/*[::who = $] as "placed by";"#)
                .unwrap();
        assert_eq!(m.refs[0].scope, "/people/*");
        assert_eq!(m.refs[0].field, "full name");
        assert_eq!(m.refs[0].head(), r#"ref /people/*::"full name""#);
        assert!(matches!(&m.refs[0].label, Some(super::Label::Name(n)) if n == "placed by"));
        // what stands inside the quotes is the name's own
        let m = parse_model(r#"ref /a/*::"x::y" --> /b/*[::"p = q/r" = $];"#).unwrap();
        assert_eq!(m.refs[0].field, "x::y");
        assert_eq!(m.refs[0].key_field.as_deref(), Some("p = q/r"));
        let m = parse_model(r#"index /people/*::"full name";"#).unwrap();
        assert_eq!(m.indexes[0].property, "full name");
        let m = parse_model(
            "ref /o/*::who --> /p/*;\nref /o/*::\"sent to\" --> /p/*;\n\
             edge /o/*: ::who -- ::\"sent to\";",
        )
        .unwrap();
        assert_eq!(m.edges[0].field_b, "sent to");
        // a plain name reads as it did
        let m = parse_model("ref /row::cookie --> /cookies/cookie[::id = $];").unwrap();
        assert_eq!(
            (m.refs[0].field.as_str(), m.refs[0].key_field.as_deref()),
            ("cookie", Some("id"))
        );
        assert_eq!(m.refs[0].head(), "ref /row::cookie");
        // a name with a space and no quotes is refused, with the
        // spelling that is taken
        let e = parse_model("ref /people/*::full name --> /orders/*[::who = $];").unwrap_err();
        assert!(e.contains(r#"'::"full name"'"#), "{e}");
    }
}

/// A unit declaration's factor: a positive decimal, or a ratio of
/// two (`1/40`), exact where a decimal would round.
fn parse_factor(text: &str) -> Option<f64> {
    let f = match text.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => text.parse::<f64>().ok()?,
    };
    (f.is_finite() && f > 0.0).then_some(f)
}
