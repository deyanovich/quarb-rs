//! The reverse direction: Quarb → jq.
//!
//! Walks the query's *reflection arbor* — the locked vocabulary is
//! the stable surface for query-rewriting tooling, and this is
//! tooling — and emits an equivalent jq filter, refusing what jq
//! cannot express. Fragments and pure macros expand before
//! reflection, so they translate for free.
//!
//! The translatable subset: child steps (`/name` → `.name`, `/*` →
//! `.[]`), terminal value projections (bare `::`), predicates
//! (comparisons, `and`/`or`/`not`, truthiness, `==` → `test()`,
//! `*=` → `contains()`, indexes and ranges), unions (`,`),
//! `%(…)` → object construction, and the reducers after `@|` via
//! the array-collect idiom (`count` → `length`, `sum` → `add`, …).
//!
//! Notes report the standing divergences (1-based vs 0-based
//! indexing is converted; Quarb positions within the whole step
//! result; `0`/`""` truthiness).

use crate::{JqError, Translation};
use quarb::diagnostic as d;
use quarb::reflect::QueryArbor;
use quarb::{ArborAdapter, NodeId, Value};

/// Translate a Quarb query to a jq filter. A construct whose jq
/// form answers otherwise is refused, the refusal naming `--lenient`
/// (the user, 2026-11-24: "other exporters: yes, use jq as a model
/// for assumed --lenient").
pub fn export(quarb: &str) -> Result<Translation, JqError> {
    export_with(quarb, false)
}

/// The same under `--lenient`: such a construct is written in its
/// nearest jq form, with a warning that names what differs.
pub fn export_lenient(quarb: &str) -> Result<Translation, JqError> {
    export_with(quarb, true)
}

fn export_with(quarb: &str, lenient: bool) -> Result<Translation, JqError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| JqError::Query(e.to_string()))?;
    if has_group(&arbor) {
        return Err(JqError::Syntax(
            0,
            "path patterns (groups and quantifiers) have no jq translation".into(),
        ));
    }
    let mut ex = Exporter {
        arbor,
        notes: Vec::new(),
        lenient,
        warnings: Vec::new(),
    };
    let query = ex.query()?;
    Ok(Translation {
        query,
        notes: ex.notes,
        warnings: ex.warnings,
    })
}

/// Whether the reflected query carries any path-pattern group; the
/// walkers below count only `step` children, so an unguarded group
/// would silently vanish from the translation.
///
/// Not counted: parentheses alone round a condition's path, one
/// alternative taken once, the whole of the path (`[!(/price)]`, the
/// form the translator writes for `has("price") | not`): that is the
/// path it holds ([`Exporter::path_steps`]).
fn has_group(arbor: &QueryArbor) -> bool {
    let mut stack = vec![(arbor.root(), None::<NodeId>)];
    while let Some((n, parent)) = stack.pop() {
        if arbor.name(n).as_deref() == Some("group") && !parentheses_alone(arbor, n, parent) {
            return true;
        }
        stack.extend(arbor.children(n).into_iter().map(|c| (c, Some(n))));
    }
    false
}

/// Whether a group is parentheses alone round a condition's path: the
/// only child of a `path`, one alternative, taken once.
fn parentheses_alone(arbor: &QueryArbor, group: NodeId, parent: Option<NodeId>) -> bool {
    let once = |key: &str| matches!(arbor.property(group, key), Some(Value::Int(1)));
    let alts = arbor.children(group);
    parent.is_some_and(|p| arbor.name(p).as_deref() == Some("path") && arbor.children(p).len() == 1)
        && alts.len() == 1
        && arbor.name(alts[0]).as_deref() == Some("alt")
        && once("min")
        && once("max")
}

/// A form the translator writes for one of jq's own tests of a key,
/// with the key's jq path ([`Exporter::kind_twin`]).
enum Twin {
    /// `[/p[:kind != "null"]]`: jq's `.p != null`.
    NotNull(Vec<String>),
    /// `[/p[:kind != "null" && :: != false]]`: jq's truth of `.p`.
    Truth(Vec<String>),
}

/// What differs where a path flag has no exact filter
/// (`FLAG_NOT_TRANSLATED`, as the SQL exporter tells its flag).
const PATH_FLAG: &str = "a path as a condition holds where the path reaches a node, whatever \
     the node holds, and this path (an ordinal or a predicate on one of its steps) has no \
     short jq filter for that: the nearest tests the value's truth, which a node holding \
     null, false, 0 or \"\" fails";

/// What differs where a test of null has no exact filter
/// (`NULL_TEST_NOT_TRANSLATED`).
const NULL_TEST: &str = "a test that a key's value is null: jq's '== null' holds for a key \
     that is missing, where here the path reaches no node and nothing holds, and it does not \
     hold for an array or an object, whose value is null here; this path (an ordinal or a \
     predicate on one of its steps, or a wildcard before the last) has no short jq filter \
     that says so";

/// The note of the first tolerated difference, read in the export
/// direction (spec: Bridges, "a plain read of a key, where jq answers
/// null for a key that is missing and the container for a key that
/// holds one", and of the exporters "its constructs meet the same
/// fates in the other direction"). The filter written for a read of
/// a key is jq's own read, which is no exact form: over a shelf with
/// one book that lacks the key, `/books/*/read::` answers four
/// values and `.books[].read` five. It was written with nothing
/// said, where `jq2quarb` tells the same difference of the same pair
/// (the review of 2026-12-17, bridges-sql W-2; lang's reading of
/// 2026-12-21: on every plain read of a key, once a query).
pub const KEY_READ_NOTE: &str = "key read: the filter and the query agree where a key holds a scalar; for a key that is missing jq answers null and the query nothing, and for a key that holds an array or an object jq answers the container and the query null";

struct Exporter {
    arbor: QueryArbor,
    notes: Vec<String>,
    /// `--lenient`: write the nearest form and warn.
    lenient: bool,
    warnings: Vec<String>,
}

impl Exporter {
    /// A construct whose jq form answers otherwise: refused by its
    /// code, or under `--lenient` written with the warning, told once.
    fn differs(&mut self, code: &'static str, what: &str) -> Result<(), JqError> {
        if !self.lenient {
            return Err(JqError::Lenient(code, what.to_string()));
        }
        if !self.warnings.iter().any(|w| w == what) {
            self.warnings.push(what.to_string());
        }
        Ok(())
    }
}

impl Exporter {
    fn kids(&self, n: NodeId, kind: &str) -> Vec<NodeId> {
        self.arbor
            .children(n)
            .into_iter()
            .filter(|&c| self.arbor.name(c).as_deref() == Some(kind))
            .collect()
    }

    fn kid(&self, n: NodeId, kind: &str) -> Option<NodeId> {
        self.kids(n, kind).into_iter().next()
    }

    fn prop(&self, n: NodeId, key: &str) -> Option<Value> {
        self.arbor.property(n, key)
    }

    fn prop_s(&self, n: NodeId, key: &str) -> String {
        self.prop(n, key).map(|v| v.to_string()).unwrap_or_default()
    }

    fn kind(&self, n: NodeId) -> String {
        self.arbor.name(n).unwrap_or_default()
    }

    /// The steps of a condition's path, through parentheses alone
    /// ([`parentheses_alone`]).
    fn path_steps(&self, path: NodeId) -> Vec<NodeId> {
        match self.kid(path, "group") {
            Some(g) => match self.kid(g, "alt") {
                Some(alt) => self.kids(alt, "step"),
                None => Vec::new(),
            },
            None => self.kids(path, "step"),
        }
    }

    /// A step that is a key alone on the child axis, no trait and no
    /// predicate, and no item of a list: its name.
    fn plain_key(&self, s: NodeId) -> Option<String> {
        let name = self.prop_s(s, "matcher");
        (self.prop_s(s, "axis") == "/"
            && self.prop_s(s, "matcher-kind") == "name"
            && self.kid(s, "trait").is_none()
            && self.kids(s, "predicate").is_empty()
            && quarb::item_index(&name).is_none())
        .then_some(name)
    }

    /// The jq path of a run of plain keys: `.a.b`.
    fn key_path(keys: &[String]) -> String {
        keys.iter()
            .map(|k| format!(".{}", quote_jq_field(k)))
            .collect()
    }

    /// The presence of each key in turn: `has("a")`, then `.a` an
    /// object that has `"b"` (jq's `has` refuses a null and a
    /// scalar, so a later key is asked of an object alone).
    fn has_tests(keys: &[String]) -> Vec<String> {
        keys.iter()
            .enumerate()
            .map(|(i, key)| {
                let has = format!("has({})", jq_string(key));
                match i {
                    0 => has,
                    _ => format!(
                        "({} | type == \"object\" and {has})",
                        Self::key_path(&keys[..i])
                    ),
                }
            })
            .collect()
    }

    /// `test`, which reads the value at `keys`, with every parent on
    /// the way asked to be an object first: jq refuses to index a
    /// text, a number, a boolean or an array by a key, where a path
    /// here reaches nothing and the condition is false. (For one key
    /// the candidate is taken for the object it is, as everywhere in
    /// an exported filter.)
    fn guarded(keys: &[String], test: String) -> String {
        if keys.len() < 2 {
            return test;
        }
        let mut tests: Vec<String> = (1..keys.len())
            .map(|i| format!("({} | type == \"object\")", Self::key_path(&keys[..i])))
            .collect();
        tests.push(test);
        format!("({})", tests.join(" and "))
    }

    /// The truth of a value as it is here, written out: everything
    /// but null, false, 0 and "" (ruling 2026-11-24), and no array
    /// and no object, whose value is null here (they passed for
    /// true: `[/price::]` kept a book whose price is a list).
    fn truth_of(read: &str) -> String {
        format!(
            "({read} | . != null and . != false and . != 0 and . != \"\" and type != \"array\" \
             and type != \"object\")"
        )
    }

    /// The keys of a read that is plain keys and the bare value
    /// projection, `/a/b::` (none for `::`, the candidate's own
    /// value); `None` for any other operand.
    fn plain_read(&self, o: NodeId) -> Option<Vec<String>> {
        if !self.reads_bare_value(o) {
            return None;
        }
        self.path_steps(o)
            .iter()
            .map(|&s| self.plain_key(s))
            .collect()
    }

    /// Whether an operand is a path that ends in the bare value
    /// projection, `/a/b::`.
    fn reads_bare_value(&self, o: NodeId) -> bool {
        self.kind(o) == "path"
            && self.kid(o, "projection").is_some_and(|p| {
                self.prop_s(p, "kind") == "property" && self.prop(p, "key").is_none()
            })
    }

    /// The keys before the last step of a read of every member's
    /// value, `/tags/*::` (none for `/*::`, the candidate's own
    /// members): plain keys and then one `*` on the child axis, no
    /// trait and no predicate. `None` for any other operand.
    fn members_read(&self, o: NodeId) -> Option<Vec<String>> {
        if !self.reads_bare_value(o) {
            return None;
        }
        let steps = self.path_steps(o);
        let (&last, keys) = steps.split_last()?;
        let every_member = self.prop_s(last, "axis") == "/"
            && self.prop_s(last, "matcher-kind") == "any"
            && self.kid(last, "trait").is_none()
            && self.kids(last, "predicate").is_empty();
        if !every_member {
            return None;
        }
        keys.iter().map(|&s| self.plain_key(s)).collect()
    }

    /// The forms the translator writes for jq's own tests of a key,
    /// read back (spec: Bridges; the user's ruling of 2026-11-26 on
    /// the null tests): a condition's path of plain keys whose last
    /// step carries `[:kind != "null"]` is jq's `.p != null`, and with
    /// `&& :: != false` beside it jq's truth of `.p`. The exporter
    /// refused both ("the 'field' operand"), so what `jq2quarb` wrote
    /// `quarb2jq` could not write back (lang's finding of 2026-11-29).
    fn kind_twin(&self, path: NodeId) -> Option<Twin> {
        if self.kid(path, "projection").is_some() {
            return None;
        }
        let steps = self.path_steps(path);
        let (&last, before) = steps.split_last()?;
        let mut keys: Vec<String> = before
            .iter()
            .map(|&s| self.plain_key(s))
            .collect::<Option<_>>()?;
        // the last step: a key, and the one predicate on it
        let name = self.prop_s(last, "matcher");
        let predicates = self.kids(last, "predicate");
        if self.prop_s(last, "axis") != "/"
            || self.prop_s(last, "matcher-kind") != "name"
            || self.kid(last, "trait").is_some()
            || quarb::item_index(&name).is_some()
            || predicates.len() != 1
        {
            return None;
        }
        keys.push(name);
        // `:kind != "null"`
        let kind_not_null = |c: NodeId| -> bool {
            let kids = self.arbor.children(c);
            self.kind(c) == "compare"
                && self.prop_s(c, "op") == "!="
                && kids.len() == 2
                && self.kind(kids[0]) == "field"
                && self.prop_s(kids[0], "name") == "kind"
                && self.kind(kids[1]) == "literal"
                && self.prop_s(kids[1], "type") == "text"
                && self.prop_s(kids[1], "value") == "null"
        };
        // `:: != false`
        let value_not_false = |c: NodeId| -> bool {
            let kids = self.arbor.children(c);
            self.kind(c) == "compare"
                && self.prop_s(c, "op") == "!="
                && kids.len() == 2
                && self.kind(kids[0]) == "path"
                && self.kids(kids[0], "step").is_empty()
                && self.kid(kids[0], "projection").is_some_and(|p| {
                    self.prop_s(p, "kind") == "property" && self.prop(p, "key").is_none()
                })
                && self.kind(kids[1]) == "literal"
                && self.prop_s(kids[1], "type") == "bool"
                && self.prop_s(kids[1], "value") == "false"
        };
        match self.arbor.children(predicates[0]).as_slice() {
            [c] if kind_not_null(*c) => Some(Twin::NotNull(keys)),
            [and] if self.kind(*and) == "and" => match self.arbor.children(*and).as_slice() {
                [a, b] if kind_not_null(*a) && value_not_false(*b) => Some(Twin::Truth(keys)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A bare path as a condition: it holds where the path reaches a
    /// node, whatever the node holds (spec: Predicates, the path as a
    /// flag). The exporter wrote the value's truth for it, which jq
    /// answers otherwise: `[/price]` keeps a book whose price is
    /// null, 0 or "", and the filter dropped them (lang's finding of
    /// 2026-11-29). For a path of plain keys the exact filter is the
    /// presence of each key in turn, `has("price")`, a later key
    /// asked of an object alone since jq's `has` refuses a null; a
    /// path that ends in `*` is "has any member". Any other path (an
    /// ordinal, a predicate on a step) has no short exact filter: it
    /// is refused naming `--lenient`, which writes the truth test.
    fn presence(&mut self, path: NodeId) -> Result<String, JqError> {
        match self.kind_twin(path) {
            Some(Twin::NotNull(keys)) => {
                let read = Self::key_path(&keys);
                return Ok(Self::guarded(&keys, format!("{read} != null")));
            }
            Some(Twin::Truth(keys)) => {
                let read = Self::key_path(&keys);
                return Ok(Self::guarded(&keys, read));
            }
            None => {}
        }
        let steps = self.path_steps(path);
        let mut keys: Vec<String> = Vec::new();
        let mut any_member = false;
        let mut exact = !steps.is_empty();
        for (i, &s) in steps.iter().enumerate() {
            if let Some(key) = self.plain_key(s) {
                keys.push(key);
            } else if i + 1 == steps.len()
                && self.prop_s(s, "axis") == "/"
                && self.prop_s(s, "matcher-kind") == "any"
                && self.kid(s, "trait").is_none()
                && self.kids(s, "predicate").is_empty()
            {
                any_member = true;
            } else {
                exact = false;
                break;
            }
        }
        if !exact {
            // (a step the exporter has no jq for at all keeps its
            // own refusal: the read is written first)
            let read = self.operand(path)?;
            self.differs(d::FLAG_NOT_TRANSLATED, PATH_FLAG)?;
            return Ok(Self::truth_of(&read));
        }
        let mut tests = Self::has_tests(&keys);
        if any_member {
            let members = "(type == \"array\" or type == \"object\") and length > 0";
            tests.push(match keys.is_empty() {
                true => format!("({members})"),
                false => format!("({} | {members})", Self::key_path(&keys)),
            });
        }
        Ok(match tests.len() {
            1 => tests.remove(0),
            _ => format!("({})", tests.join(" and ")),
        })
    }

    fn query(&mut self) -> Result<String, JqError> {
        let root = self.arbor.root();
        let q = self
            .kid(root, "query")
            .ok_or_else(|| JqError::Unsupported("empty query".into()))?;
        if self.kid(q, "query").is_some() {
            return Err(JqError::Unsupported(
                "correlation (<=>) has no jq equivalent".into(),
            ));
        }
        let branches = self.kids(q, "branch");
        let paths: Vec<String> = branches
            .iter()
            .map(|&b| self.branch(b))
            .collect::<Result<_, _>>()?;
        let mut out = paths.join(", ");

        if let Some(pipe) = self.kid(q, "pipeline") {
            for command in self.arbor.children(pipe) {
                out = self.command(command, out)?;
            }
        }
        Ok(out)
    }

    fn branch(&mut self, b: NodeId) -> Result<String, JqError> {
        let mut out = String::new();
        let mut reads_a_key = false;
        for step in self.kids(b, "step") {
            // (a step by a name that is no list's place: a key)
            reads_a_key |= self.prop_s(step, "matcher-kind") == "name"
                && quarb::item_index(&self.prop_s(step, "matcher")).is_none();
            out.push_str(&self.step(step)?);
        }
        if reads_a_key && !self.notes.iter().any(|n| n == KEY_READ_NOTE) {
            self.notes.push(KEY_READ_NOTE.into());
        }
        // a branch's own chain of fields after its projection
        // (`/a::head:year || /b::title`) has no translation here
        if self.kid(b, "field").is_some() || self.kid(b, "value-meta").is_some() {
            return Err(JqError::Unsupported(
                "a field read after a projection ('::head:year'; JSON fields are child steps: '/head/year::')"
                    .into(),
            ));
        }
        if let Some(p) = self.kid(b, "projection") {
            match self.prop_s(p, "kind").as_str() {
                // The bare value projection: jq values are already
                // the node's value.
                "property" if self.prop(p, "key").is_none() => {}
                other => {
                    return Err(JqError::Unsupported(format!(
                        "the {other} projection '::{}' (JSON fields are child steps: '/name::')",
                        self.prop_s(p, "key")
                    )));
                }
            }
        }
        // a path that opens on an array (`/*`, `/1`): jq's `.[]`,
        // `.[0]`; a bare `[]` is jq's empty array literal
        if out.is_empty() || out.starts_with('[') {
            out.insert(0, '.');
        }
        Ok(out)
    }

    fn step(&mut self, s: NodeId) -> Result<String, JqError> {
        let axis = self.prop_s(s, "axis");
        if axis != "/" {
            return Err(JqError::Unsupported(format!(
                "the '{axis}' axis (jq navigates down one level at a time)"
            )));
        }
        if self.kid(s, "trait").is_some() {
            return Err(JqError::Unsupported("trait filters (<...>)".into()));
        }
        // Ordinal predicates fold into the step's own indexing;
        // conditional predicates become select() after iteration.
        let mut positional = String::new();
        let mut selects = Vec::new();
        for p in self.kids(s, "predicate") {
            match self.prop_s(p, "kind").as_str() {
                "index" | "range" => {
                    if !positional.is_empty() {
                        return Err(JqError::Unsupported("stacked ordinal predicates".into()));
                    }
                    // An ordinal after a condition counts among the
                    // nodes the condition kept, and the index is
                    // written into the step's own brackets, before
                    // any `select`: `[cond][1]` came out as the text
                    // of `[1][cond]`, the first item if it passes,
                    // where the query asks the first that passes.
                    // jq's form collects first, `[.books[] |
                    // select(c)][0]`, around the path so far, which a
                    // step does not write. (The review of 2026-12-17,
                    // bridges-sql B-EJ1.)
                    if !selects.is_empty() {
                        return Err(JqError::Unsupported(
                            "an ordinal after a condition on one step ('[cond][n]': jq \
                             indexes the array before it selects; in jq the selection is \
                             collected first, '[.items[] | select(...)][0]')"
                                .into(),
                        ));
                    }
                    positional = self.positional(p)?;
                }
                _ => selects.push(self.pred_expr_children(p)?),
            }
        }
        let mut out = match self.prop_s(s, "matcher-kind").as_str() {
            "name" => {
                let name = self.prop_s(s, "matcher");
                if !positional.is_empty() {
                    return Err(JqError::Unsupported(
                        "an ordinal predicate on a named step".into(),
                    ));
                }
                match quarb::item_index(&name) {
                    // The items of a list are named from one (ruling
                    // 2026-11-14): `/items/1` is the first item,
                    // jq's `.items[0]`. The same step under an
                    // object is its key "1"; the path alone does not
                    // say which, so the commoner reading is written
                    // and the other one told.
                    Some(index) => {
                        self.notes.push(format!(
                            "numeric step: '/{name}' is read as a list's item (Quarb names \
                             them from one; jq's [{index}]); an object's key \"{name}\" is \
                             .\"{name}\" in jq"
                        ));
                        format!("[{index}]")
                    }
                    None => format!(".{}", quote_jq_field(&name)),
                }
            }
            "any" => {
                if positional.is_empty() {
                    "[]".to_string()
                } else {
                    positional
                }
            }
            other => {
                return Err(JqError::Unsupported(format!(
                    "{other} name matching (jq fields are literal)"
                )));
            }
        };
        for cond in selects {
            out.push_str(&format!(" | select({cond})"));
        }
        Ok(out)
    }

    /// An ordinal predicate as jq indexing/slicing on the array
    /// itself (replacing the `[]` iteration).
    /// (A note stood here, "Quarb is 1-based and positions within
    /// the whole step result; jq is 0-based per array". It named no
    /// difference in the answers: a position at a child step is
    /// counted among the nodes one origin reached, which is per
    /// array, and the shift from one to zero is the translation.)
    fn positional(&mut self, p: NodeId) -> Result<String, JqError> {
        match self.prop_s(p, "kind").as_str() {
            "index" => {
                let n = match self.prop(p, "value") {
                    Some(Value::Int(n)) => n,
                    _ => return Err(JqError::Unsupported("a non-integer index".into())),
                };
                Ok(if n > 0 {
                    format!("[{}]", n - 1)
                } else {
                    format!("[{n}]")
                })
            }
            _ => {
                let from = match self.prop(p, "from") {
                    Some(Value::Int(n)) => Some(n),
                    _ => None,
                };
                let to = match self.prop(p, "to") {
                    Some(Value::Int(n)) => Some(n),
                    _ => None,
                };
                if from.is_some_and(|n| n < 0) || to.is_some_and(|n| n < 0) {
                    return Err(JqError::Unsupported("negative range ends".into()));
                }
                // a closed range is the ordinals it lists, in their
                // order (ruling 2026-11-24): a slice keeps the
                // array's order and has no stride
                if self.prop(p, "stride").is_some() {
                    return Err(JqError::Unsupported("a range with a stride".into()));
                }
                if let (Some(a), Some(b)) = (from, to)
                    && (a > b || a == 0)
                {
                    return Err(JqError::Unsupported(
                        "a range that runs backwards (a slice keeps the array's order)".into(),
                    ));
                }
                let lo = from.map(|n| (n - 1).to_string()).unwrap_or_default();
                let hi = to.map(|n| n.to_string()).unwrap_or_default();
                Ok(format!("[{lo}:{hi}][]"))
            }
        }
    }

    /// The conjunction of a predicate node's expression children.
    fn pred_expr_children(&mut self, p: NodeId) -> Result<String, JqError> {
        let parts: Vec<String> = self
            .arbor
            .children(p)
            .into_iter()
            .map(|c| self.pred_expr(c))
            .collect::<Result<_, _>>()?;
        Ok(parts.join(" and "))
    }

    fn pred_expr(&mut self, e: NodeId) -> Result<String, JqError> {
        match self.kind(e).as_str() {
            "and" | "or" => {
                let op = self.kind(e);
                let kids: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c))
                    .collect::<Result<_, _>>()?;
                Ok(format!("({})", kids.join(&format!(" {op} "))))
            }
            "not" => {
                // `[!/price[:kind != "null"]]`, the translator's
                // form of jq's `.price == null`, written back as it
                let children = self.arbor.children(e);
                if let [only] = children.as_slice()
                    && self.kind(*only) == "path"
                    && let Some(Twin::NotNull(keys)) = self.kind_twin(*only)
                    && keys.len() == 1
                {
                    return Ok(format!("{} == null", Self::key_path(&keys)));
                }
                let inner = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("({} | not)", inner.join(" and ")))
            }
            "parens" => {
                let kids: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c))
                    .collect::<Result<_, _>>()?;
                Ok(format!("({})", kids.join(" and ")))
            }
            "compare" => {
                // A negated ordering is its ordering negated whole
                // (the user's ruling of 2026-11-29, `(a !op b) ===
                // !(a op b)`): over every member too, where none may
                // hold. It was refused as a comparison with no
                // translation.
                let op = self.prop_s(e, "op");
                match op.as_str() {
                    "!<" | "!<=" | "!>" | "!>=" => {
                        let positive = self.compare(e, &op[1..])?;
                        Ok(format!("({positive} | not)"))
                    }
                    _ => self.compare(e, &op),
                }
            }
            // A bare path: the path reaches a node.
            "path" if self.kid(e, "projection").is_none() => self.presence(e),
            // A bare truthy operand: Quarb's truthiness written out,
            // everything but null, false, 0 and "" (ruling
            // 2026-11-24: an exact form is the translation; it was
            // jq's own truthiness with a note, which keeps 0 and "").
            _ => {
                let read = self.operand(e)?;
                let truth = Self::truth_of(&read);
                Ok(match self.plain_read(e) {
                    Some(keys) => Self::guarded(&keys, truth),
                    None => truth,
                })
            }
        }
    }

    /// The filter of one comparison under the operator `op`, the
    /// one written or, for a negated ordering, the ordering it
    /// negates.
    fn compare(&mut self, e: NodeId, op: &str) -> Result<String, JqError> {
        let kids = self.arbor.children(e);
        if kids.len() != 2 {
            return Err(JqError::Unsupported("a malformed comparison".into()));
        }
        let l = self.operand(kids[0])?;
        let r = self.operand(kids[1])?;
        // The fifth tolerated difference, read in this
        // direction (spec: Bridges; the user's ruling of
        // 2026-11-26): jq's own operator is written for a
        // comparison that reads the document, and what the
        // two tell apart is told, once a query, in the words
        // the translator tells it in. It was written in
        // silence: `select(.price < 12)` keeps a book with no
        // price, which jq ranks below every number and the
        // query does not answer (lang's finding of
        // 2026-11-29).
        // `!= null` beside a read, EXACTLY, by the node's kind
        // (spec: Bridges, the first fate: "a comparison with
        // `null` is written by the node's kind, a container
        // being no null"): the value of an array and of an
        // object is null here and no null to jq, and one line
        // of jq says so. `= null` is not written so: a path
        // that reaches no node compares with nothing here,
        // where jq reads a missing key as null, so its exact
        // form must ask for the key too, the path taken
        // apart; it is told in the note below.
        let null_at =
            |i: usize| self.kind(kids[i]) == "literal" && self.prop_s(kids[i], "type") == "null";
        // A comparison over every member, `[/tags/*:: = "x"]`,
        // holds once for a candidate where some member's
        // value does (spec: the existential comparison). It
        // was written `select(.tags[] == "x")`, which answers
        // the candidate once a member that holds and stops jq
        // at a candidate with no such key ("Cannot iterate
        // over null"); the exact filter is `any`, the
        // members of what is there (`[]?`: none of a null or
        // a scalar), a parent asked to be an object first.
        // Against null it is the member's kind, as beside a
        // lone read, so `[/tags/*:: = null]` is written
        // exactly too (the user's rule of 2026-11-29: exact
        // where a short filter says it). A pattern or a
        // containment takes the members on its left.
        let members = match (self.members_read(kids[0]), self.members_read(kids[1])) {
            (Some(keys), None) if self.kind(kids[1]) == "literal" => Some((keys, 0)),
            (None, Some(keys))
                if self.kind(kids[0]) == "literal" && !matches!(op, "==" | "!==" | "*=") =>
            {
                Some((keys, 1))
            }
            _ => None,
        };
        if let Some((keys, at)) = members {
            let other = if at == 0 { r.as_str() } else { l.as_str() };
            let (a, b) = if at == 0 { (".", other) } else { (other, ".") };
            let against_null = null_at(1 - at);
            let test = match op {
                "=" if against_null => {
                    "type | . == \"null\" or . == \"array\" or . == \"object\"".to_string()
                }
                "!=" if against_null => {
                    "type | . != \"null\" and . != \"array\" and . != \"object\"".to_string()
                }
                "=" => format!("{a} == {b}"),
                "!=" => format!("{a} != {b}"),
                "<" | "<=" | ">" | ">=" => format!("{a} {op} {b}"),
                "==" => format!("test({b})"),
                "!==" => format!("test({b}) | not"),
                "*=" => format!("contains({b})"),
                other => {
                    return Err(JqError::Unsupported(format!("the '{other}' comparison")));
                }
            };
            let told = !(against_null && matches!(op, "=" | "!="))
                && matches!(op, "=" | "!=" | "<" | "<=" | ">" | ">=");
            if told && !self.notes.iter().any(|n| n == crate::KINDS_NOTE) {
                self.notes.push(crate::KINDS_NOTE.into());
            }
            // (`/*::`, the candidate's own members: `.[]?`)
            let of = match keys.is_empty() {
                true => ".".to_string(),
                false => Self::key_path(&keys),
            };
            let any = format!("any({of}[]?; {test})");
            return Ok(Self::guarded(&keys, any));
        }
        // `= null` beside a read (the user's ruling of
        // 2026-11-29, relayed by lang: "ok, take your
        // recommendation for the exporter"): exact where a
        // short filter says it, refused naming `--lenient`
        // where none does. The read answers null for a null,
        // an array and an object, and nothing holds for a
        // key that is missing; jq's `== null` holds for the
        // missing key and not for the containers. For a read
        // of plain keys the exact filter is the keys'
        // presence and the kind of what is there.
        if op == "=" {
            let read_at = match (null_at(0), null_at(1)) {
                (false, true) => Some(0),
                (true, false) => Some(1),
                _ => None,
            };
            if let Some(i) = read_at
                && self.kind(kids[i]) != "literal"
            {
                let read = if i == 0 { &l } else { &r };
                let kind = "type | . == \"null\" or . == \"array\" or . == \"object\"";
                match self.plain_read(kids[i]) {
                    Some(keys) if keys.is_empty() => return Ok(format!("({kind})")),
                    Some(keys) => {
                        let mut tests = Self::has_tests(&keys);
                        tests.push(format!("({read} | {kind})"));
                        return Ok(format!("({})", tests.join(" and ")));
                    }
                    None => {
                        self.differs(d::NULL_TEST_NOT_TRANSLATED, NULL_TEST)?;
                        return Ok(format!("{l} == {r}"));
                    }
                }
            }
        }
        if op == "!=" {
            let read = match (null_at(0), null_at(1)) {
                (false, true) if self.kind(kids[0]) != "literal" => Some((&l, 0)),
                (true, false) if self.kind(kids[1]) != "literal" => Some((&r, 1)),
                _ => None,
            };
            if let Some((read, at)) = read {
                let test = format!(
                    "({read} | type | . != \"null\" and . != \"array\" and . != \"object\")"
                );
                return Ok(match self.plain_read(kids[at]) {
                    Some(keys) => Self::guarded(&keys, test),
                    None => test,
                });
            }
        }
        let reads = kids.iter().any(|&k| self.kind(k) != "literal");
        if reads
            && matches!(op, "=" | "!=" | "<" | "<=" | ">" | ">=")
            && !self.notes.iter().any(|n| n == crate::KINDS_NOTE)
        {
            self.notes.push(crate::KINDS_NOTE.into());
        }
        Ok(match op {
            "=" => format!("{l} == {r}"),
            "!=" => format!("{l} != {r}"),
            "<" | "<=" | ">" | ">=" => format!("{l} {op} {r}"),
            "==" => format!("({l} | test({r}))"),
            "!==" => format!("({l} | test({r}) | not)"),
            "*=" => format!("({l} | contains({r}))"),
            other => {
                return Err(JqError::Unsupported(format!("the '{other}' comparison")));
            }
        })
    }

    fn operand(&mut self, o: NodeId) -> Result<String, JqError> {
        match self.kind(o).as_str() {
            // A literal as jq reads it: a string through the JSON
            // string encoder, the null as the word. A text was
            // written between quotes as it stood, so a quote ended
            // it, a backslash escaped what followed (`"a\b"` read a
            // backspace, a regex's `\\b` a word boundary), and the
            // null literal was written as nothing.
            "literal" => {
                let v = self.prop(o, "value").unwrap_or(Value::Null);
                Ok(match self.prop_s(o, "type").as_str() {
                    "text" => jq_string(&v.to_string()),
                    "null" => "null".to_string(),
                    _ => v.to_string(),
                })
            }
            "path" => {
                let steps = self.path_steps(o);
                let mut out = String::new();
                for s in steps {
                    out.push_str(&self.step(s)?);
                }
                if let Some(p) = self.kid(o, "projection")
                    && !(self.prop_s(p, "kind") == "property" && self.prop(p, "key").is_none())
                {
                    // (the message said "in a predicate" wherever
                    // the read stood, after a pipe too: `/books/* |
                    // ::price`. Lang's finding of 2026-12-21.)
                    let what = match (self.prop_s(p, "kind").as_str(), self.prop(p, "key")) {
                        ("property", Some(key)) => format!(
                            "the named projection '::{key}' (a JSON field is a child step: \
                             write it as one, '/{key}::')"
                        ),
                        _ => "a projection other than the node's value, '::' (jq reads a \
                              JSON value and nothing beside it)"
                            .to_string(),
                    };
                    return Err(JqError::Unsupported(what));
                }
                Ok(if out.is_empty() { ".".into() } else { out })
            }
            "arith" => {
                let op = self.prop_s(o, "op");
                let kids = self.arbor.children(o);
                let l = self.operand(kids[0])?;
                let r = self.operand(kids[1])?;
                Ok(match op.as_str() {
                    "+" | "-" | "*" => format!("({l} {op} {r})"),
                    "div" => format!("({l} / {r})"),
                    "mod" => format!("({l} % {r})"),
                    other => return Err(JqError::Unsupported(format!("'{other}' arithmetic"))),
                })
            }
            // a negation that stands as an operand, `!::a > 5`: it
            // takes what stands right after it (engine 0.75), so the
            // side is a truth value, which nothing here writes. It
            // was refused as "the 'not' operand", with the reason of
            // a pushed value.
            "not" => Err(JqError::Unsupported(
                "a negation as an operand: '!' takes what stands right after it, and the \
                 comparison negated is written '!(a > b)' or 'a !> b'"
                    .into(),
            )),
            other => Err(JqError::Unsupported(format!(
                "the '{other}' operand (pushed values, topics and captures are Quarb-side state)"
            ))),
        }
    }

    fn command(&mut self, s: NodeId, input: String) -> Result<String, JqError> {
        match self.kind(s).as_str() {
            "filter" => {
                let cond = self.pred_expr_children(s)?;
                Ok(format!("{input} | select({cond})"))
            }
            "expr" => {
                let kids = self.arbor.children(s);
                let e = self.operand(kids[0])?;
                Ok(format!("{input} | {e}"))
            }
            "cmd" => {
                let name = self.prop_s(s, "name");
                match name.as_str() {
                    "upper" => Ok(format!("{input} | ascii_upcase")),
                    "lower" => Ok(format!("{input} | ascii_downcase")),
                    "rec" => {
                        let fields = self.record_fields(s)?;
                        Ok(format!("{input} | {{{fields}}}"))
                    }
                    other => Err(JqError::Unsupported(format!(
                        "the '{other}' pipeline command"
                    ))),
                }
            }
            "agg" => {
                let name = self.prop_s(s, "name");
                // (jq boxes the stream into one array for the command
                // after `@|`, and the two answer alike: nothing is
                // said of it, ruling 2026-11-24)
                Ok(match name.as_str() {
                    // `@| @`, the one list of the stream, is jq's
                    // array constructor: what the bridge that reads
                    // jq writes for `[…]`
                    "@" => format!("[{input}]"),
                    "count" => format!("[{input}] | length"),
                    // jq's `add` joins texts, where `@| sum` adds a
                    // text that writes a number and passes over one
                    // that writes none: `/t/*:: @| sum` over
                    // ["3","4"] is 7 here and "34" in jq. No readable
                    // jq says the sum, so it is refused naming
                    // `--lenient`, as the extremes are. (It was
                    // written with nothing said. Lang's finding J4
                    // of 2026-12-18.)
                    "sum" => {
                        self.differs(
                            d::SUM_NOT_TRANSLATED,
                            "sum: jq's add joins texts, where Quarb's sum adds a text that \
                             writes a number and passes over one that writes none",
                        )?;
                        format!("[{input}] | add")
                    }
                    extreme @ ("min" | "max") => {
                        self.differs(
                            d::EXTREME_NOT_TRANSLATED,
                            &format!(
                                "{extreme}: jq ranks a null below every value and a text above \
                                 every number, where Quarb's {extreme} passes over both among \
                                 numbers"
                            ),
                        )?;
                        format!("[{input}] | {extreme}")
                    }
                    "unique" => {
                        self.differs(
                            d::UNIQUE_NOT_TRANSLATED,
                            "unique: jq's unique sorts the values, where Quarb keeps them in \
                             the order of their first appearance",
                        )?;
                        format!("[{input}] | unique[]")
                    }
                    "sort" => format!("[{input}] | sort[]"),
                    "reverse" => format!("[{input}] | reverse[]"),
                    "first" => format!("[{input}] | first"),
                    "last" => format!("[{input}] | last"),
                    "join" => {
                        let sep = self
                            .kid(s, "literal")
                            .map(|l| self.prop_s(l, "value"))
                            .unwrap_or_default();
                        format!("[{input}] | join({})", jq_string(&sep))
                    }
                    other => {
                        return Err(JqError::Unsupported(format!(
                            "the '{other}' command after '@|'"
                        )));
                    }
                })
            }
            "select" => {
                let p = self.arbor.children(s)[0];
                let pos = self.positional(p)?;
                // Selection by ordinal over the whole stream: collect.
                Ok(format!("[{input}] | .{pos}"))
            }
            other => Err(JqError::Unsupported(format!(
                "the '{other}' command (pushes and grouping are Quarb-side state)"
            ))),
        }
    }

    /// A record's fields (`%(…)`): auto-named path projections and
    /// literal-name/value pairs.
    fn record_fields(&mut self, s: NodeId) -> Result<String, JqError> {
        let kids = self.arbor.children(s);
        let mut fields = Vec::new();
        let mut i = 0;
        while i < kids.len() {
            let k = kids[i];
            if self.kind(k) == "literal" {
                let name = self.prop_s(k, "value");
                let value = self.operand(kids[i + 1])?;
                fields.push(format!("{}: {value}", quote_jq_field(&name)));
                i += 2;
            } else {
                // Auto-named: the path's last field name.
                let expr = self.operand(k)?;
                let name = expr
                    .rsplit('.')
                    .next()
                    .unwrap_or("value")
                    .trim_end_matches(['[', ']'])
                    .to_string();
                fields.push(format!("{}: {expr}", quote_jq_field(&name)));
                i += 1;
            }
        }
        Ok(fields.join(", "))
    }
}

/// jq field spelling: bare where legal, quoted otherwise.
fn quote_jq_field(name: &str) -> String {
    let bare = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.chars().next().unwrap().is_ascii_digit();
    if bare {
        name.to_string()
    } else {
        format!("\"{name}\"")
    }
}

/// A text as a jq string literal: the JSON string encoding, which
/// jq reads back as the same text.
fn jq_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
