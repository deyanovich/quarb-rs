//! The reverse direction: Quarb → XPath 1.0.
//!
//! Walks the query's *reflection arbor* — the locked vocabulary is
//! the stable surface for query-rewriting tooling — and emits an
//! equivalent XPath 1.0 expression, refusing what XPath cannot
//! express. Fragments and pure macros expand before reflection, so
//! they translate for free.
//!
//! The translatable subset: downward navigation (`/`, `//`),
//! parents and ancestors (`\` → `parent::`, `\\` → `ancestor::`),
//! the sibling reach family (`>>` → `following-sibling::`, `<<` →
//! `preceding-sibling::`), predicates (comparisons over attributes
//! and child text, `and`/`or`/`not`, existence, indexes → `[n]` /
//! `[last()]`, ranges → `position()`), the leaf test `[:is-leaf]` →
//! `[not(*)]`, unions (`|`), terminal projections (`::a` → `/@a`,
//! `:::texts` → `/text()`, the bare `::` → `/text()` with a note),
//! and the `count` / `sum` aggregates as function wrappers.
//!
//! Notes carry the standing divergences (Quarb's `//` is proper
//! descendants where XPath's is descendant-or-self; the bare `::`
//! concatenates the descendant text where `text()` selects the
//! immediate text nodes, which `:::texts` lists).

use crate::{Translation, XPathError};
use quarb::diagnostic as d;
use quarb::reflect::QueryArbor;
use quarb::{ArborAdapter, NodeId, Value};

/// Translate a Quarb query to an XPath 1.0 expression. A construct
/// whose XPath form answers otherwise is refused, the refusal naming
/// `--lenient`.
pub fn export(quarb: &str) -> Result<Translation, XPathError> {
    export_with(quarb, false)
}

/// The same under `--lenient`: such a construct is written in its
/// nearest XPath form, with a warning that names what differs.
pub fn export_lenient(quarb: &str) -> Result<Translation, XPathError> {
    export_with(quarb, true)
}

fn export_with(quarb: &str, lenient: bool) -> Result<Translation, XPathError> {
    let arbor = QueryArbor::parse(quarb).map_err(|e| XPathError::Query(e.to_string()))?;
    if has_group(&arbor) {
        return Err(XPathError::Syntax(
            0,
            "path patterns (groups and quantifiers) have no XPath 1.0 translation".into(),
        ));
    }
    let mut ex = Exporter {
        arbor,
        notes: Vec::new(),
        texts: false,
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
fn has_group(arbor: &QueryArbor) -> bool {
    let mut stack = vec![arbor.root()];
    while let Some(n) = stack.pop() {
        if arbor.name(n).as_deref() == Some("group") {
            return true;
        }
        stack.extend(arbor.children(n));
    }
    false
}

struct Exporter {
    arbor: QueryArbor,
    notes: Vec<String>,
    /// A branch ends in `:::texts`: a spread after it is `text()`'s
    /// own shape.
    texts: bool,
    /// `--lenient`: write the nearest form and warn.
    lenient: bool,
    warnings: Vec<String>,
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

    fn query(&mut self) -> Result<String, XPathError> {
        let root = self.arbor.root();
        let q = self
            .kid(root, "query")
            .ok_or_else(|| XPathError::Unsupported("empty query".into()))?;
        if self.kid(q, "query").is_some() {
            return Err(XPathError::Unsupported(
                "correlation (<=>) has no XPath equivalent".into(),
            ));
        }
        let branches = self.kids(q, "branch");
        let paths: Vec<String> = branches
            .iter()
            .map(|&b| self.branch(b))
            .collect::<Result<_, _>>()?;
        let mut out = paths.join(" | ");

        if let Some(pipe) = self.kid(q, "pipeline") {
            let mut commands = self.arbor.children(pipe);
            // the spread after `:::texts` is what `text()` already
            // answers: one node per text run
            if self.texts
                && commands
                    .first()
                    .is_some_and(|&c| self.kind(c) == "spread" && self.prop(c, "outer").is_none())
            {
                commands.remove(0);
            }
            if commands.is_empty() {
                return Ok(out);
            }
            if commands.len() != 1 {
                return Err(XPathError::Unsupported(
                    "a multi-step pipeline (XPath 1.0 has no pipeline)".into(),
                ));
            }
            let s = commands[0];
            if self.kind(s) != "agg" {
                // the command by the name it was written with: the
                // message named the kind of its node, "the 'cmd'
                // command" for `| upper` (lang's finding of
                // 2026-12-21)
                let kind = self.kind(s);
                let name = self.prop_s(s, "name");
                let what = if kind == "cmd" && !name.is_empty() {
                    format!("the '{name}' command")
                } else {
                    format!("a command of the kind '{kind}'")
                };
                return Err(XPathError::Unsupported(format!(
                    "{what} after a pipe (XPath 1.0 has no pipeline)"
                )));
            }
            out = match self.prop_s(s, "name").as_str() {
                "count" => format!("count({out})"),
                "sum" => format!("sum({out})"),
                other => {
                    return Err(XPathError::Unsupported(format!(
                        "the '{other}' command after '@|' (XPath 1.0 has count() and sum())"
                    )));
                }
            };
        }
        Ok(out)
    }

    fn branch(&mut self, b: NodeId) -> Result<String, XPathError> {
        let mut out = String::new();
        for step in self.kids(b, "step") {
            out.push_str(&self.step(step)?);
        }
        if let Some(p) = self.kid(b, "projection") {
            out.push_str(&self.projection(p)?);
        }
        // a branch's own chain of fields after its projection
        // (`/a::head:year || /b::title`): an attribute's value has no
        // fields in XPath, and dropping the chain would answer the
        // attribute for the field
        if self.kid(b, "field").is_some() || self.kid(b, "value-meta").is_some() {
            return Err(XPathError::Unsupported(
                "a field read after a projection ('::head:year': XPath 1.0 reads no field of a value)"
                    .into(),
            ));
        }
        if out.is_empty() {
            out.push('.');
        }
        Ok(out)
    }

    fn projection(&mut self, p: NodeId) -> Result<String, XPathError> {
        match self.prop_s(p, "kind").as_str() {
            "property" => match self.prop(p, "key") {
                Some(k) => Ok(format!("/@{k}")),
                None => {
                    self.notes.push(
                        "text(): Quarb's bare :: is the concatenated descendant text; \
                         XPath text() selects immediate text nodes (equal on leaf elements)"
                            .to_string(),
                    );
                    Ok("/text()".to_string())
                }
            },
            // `:::texts`, the element's immediate text runs, is
            // `text()` (ruling 2026-11-11)
            "adapter" if self.prop_s(p, "key") == "texts" => {
                self.texts = true;
                let differs = "text(): ':::texts' lists the element's immediate text runs, \
                               each trimmed and the empty ones left out, where XPath's text() \
                               keeps its text nodes as written, those of white space alone \
                               among them";
                if !self.lenient {
                    return Err(XPathError::Lenient(
                        d::TEXTS_NOT_TRANSLATED,
                        differs.to_string(),
                    ));
                }
                if !self.warnings.iter().any(|w| w == differs) {
                    self.warnings.push(differs.to_string());
                }
                Ok("/text()".to_string())
            }
            other => Err(XPathError::Unsupported(format!(
                "the {other} metadata projection"
            ))),
        }
    }

    fn step(&mut self, s: NodeId) -> Result<String, XPathError> {
        let name = match self.prop_s(s, "matcher-kind").as_str() {
            "name" => self.prop_s(s, "matcher"),
            "any" => "*".to_string(),
            other => {
                return Err(XPathError::Unsupported(format!(
                    "{other} name matching (XPath names are literal)"
                )));
            }
        };
        let mut out = match self.prop_s(s, "axis").as_str() {
            "/" => format!("/{name}"),
            // XPath's `//name` is `/descendant-or-self::node()/name`:
            // the name's among the children of the context or of its
            // descendants, which are its proper descendants, as
            // Quarb's are. (A note said otherwise and named no
            // difference in the answers.) A POSITION on it differs:
            // XPath counts `//name[1]` within each parent, Quarb
            // among all the descendants one origin reached, which is
            // the explicit axis, `/descendant::name[1]`.
            "//" => {
                let positioned = self
                    .kids(s, "predicate")
                    .into_iter()
                    .any(|p| matches!(self.prop_s(p, "kind").as_str(), "index" | "range"));
                match positioned {
                    true => format!("/descendant::{name}"),
                    false => format!("//{name}"),
                }
            }
            "\\" => format!("/parent::{name}"),
            "\\\\" => format!("/ancestor::{name}"),
            ">>" => format!("/following-sibling::{name}"),
            "<<" => format!("/preceding-sibling::{name}"),
            other => {
                return Err(XPathError::Unsupported(format!(
                    "the '{other}' axis (XPath 1.0 lacks it, or the reach variant)"
                )));
            }
        };
        if self.kid(s, "trait").is_some() {
            return Err(XPathError::Unsupported("trait filters (<...>)".into()));
        }
        for p in self.kids(s, "predicate") {
            out.push_str(&self.predicate(p)?);
        }
        Ok(out)
    }

    fn predicate(&mut self, p: NodeId) -> Result<String, XPathError> {
        match self.prop_s(p, "kind").as_str() {
            "index" => match self.prop(p, "value") {
                Some(Value::Int(n)) if n > 0 => Ok(format!("[{n}]")),
                Some(Value::Int(-1)) => Ok("[last()]".to_string()),
                Some(Value::Int(n)) => Ok(format!("[last() - {}]", -n - 1)),
                _ => Err(XPathError::Unsupported("a non-integer index".into())),
            },
            "range" => {
                let from = match self.prop(p, "from") {
                    Some(Value::Int(n)) => Some(n),
                    _ => None,
                };
                let to = match self.prop(p, "to") {
                    Some(Value::Int(n)) => Some(n),
                    _ => None,
                };
                if from.is_some_and(|n| n < 0) || to.is_some_and(|n| n < 0) {
                    return Err(XPathError::Unsupported("negative range ends".into()));
                }
                // a closed range is the ordinals it lists, in their
                // order (ruling 2026-11-24): a node set keeps the
                // document's order and has no stride
                if self.prop(p, "stride").is_some() {
                    return Err(XPathError::Unsupported("a range with a stride".into()));
                }
                if let (Some(a), Some(b)) = (from, to)
                    && (a > b || a == 0)
                {
                    return Err(XPathError::Unsupported(
                        "a range that runs backwards (a node set keeps the document's order)"
                            .into(),
                    ));
                }
                Ok(match (from, to) {
                    (Some(a), Some(b)) => {
                        format!("[position() >= {a} and position() <= {b}]")
                    }
                    (Some(a), None) => format!("[position() >= {a}]"),
                    (None, Some(b)) => format!("[position() <= {b}]"),
                    (None, None) => String::new(),
                })
            }
            _ => {
                let parts: Vec<String> = self
                    .arbor
                    .children(p)
                    .into_iter()
                    .map(|c| self.pred_expr(c))
                    .collect::<Result<_, _>>()?;
                Ok(format!("[{}]", parts.join(" and ")))
            }
        }
    }

    fn pred_expr(&mut self, e: NodeId) -> Result<String, XPathError> {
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
                let inner: Vec<String> = self
                    .arbor
                    .children(e)
                    .into_iter()
                    .map(|c| self.pred_expr(c))
                    .collect::<Result<_, _>>()?;
                Ok(format!("not({})", inner.join(" and ")))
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
                let op = self.prop_s(e, "op");
                let kids = self.arbor.children(e);
                let l = self.operand(kids[0])?;
                let r = self.operand(kids[1])?;
                Ok(match op.as_str() {
                    "=" | "<" | "<=" | ">" | ">=" => format!("{l} {op} {r}"),
                    "!=" => format!("{l} != {r}"),
                    // a negated ordering is its ordering negated
                    // whole (the user's ruling of 2026-11-29,
                    // `(a !op b) === !(a op b)`); a path that
                    // reaches several nodes holds where none of them
                    // does, in XPath as here
                    "!<" | "!<=" | "!>" | "!>=" => format!("not({l} {} {r})", &op[1..]),
                    "*=" => format!("contains({l}, {r})"),
                    "==" | "!==" => {
                        return Err(XPathError::Unsupported(
                            "regex matching (XPath 1.0 has contains/starts-with)".into(),
                        ));
                    }
                    other => {
                        return Err(XPathError::Unsupported(format!("the '{other}' comparison")));
                    }
                })
            }
            _ => self.operand(e),
        }
    }

    fn operand(&mut self, o: NodeId) -> Result<String, XPathError> {
        match self.kind(o).as_str() {
            // A text as XPath 1.0 reads it: the language has no
            // escape, so the literal takes the quote the text does
            // not hold, and `concat()` where it holds both. It was
            // written between double quotes as it stood, and a
            // double quote in it ended the literal.
            "literal" => {
                let v = self.prop(o, "value").unwrap_or(Value::Null);
                Ok(match self.prop_s(o, "type").as_str() {
                    "text" => xpath_string(&v.to_string()),
                    _ => v.to_string(),
                })
            }
            "path" => {
                let steps = self.kids(o, "step");
                let mut out = String::new();
                for s in &steps {
                    out.push_str(&self.step(*s)?);
                }
                // A path in a predicate is relative to the
                // candidate: a child path loses its slash, and one
                // that opens with `//` searches below the candidate,
                // `.//name`. Both slashes were taken, and a
                // descendant search became a child test.
                let out = match out.strip_prefix("//") {
                    Some(below) => format!(".//{below}"),
                    None => out.trim_start_matches('/').to_string(),
                };
                match self.kid(o, "projection") {
                    Some(p) => {
                        let proj = self.projection(p)?;
                        Ok(if out.is_empty() {
                            proj.trim_start_matches('/').to_string()
                        } else {
                            format!("{out}{proj}")
                        })
                    }
                    None => Ok(if out.is_empty() { ".".into() } else { out }),
                }
            }
            // `[:is-leaf]`: a node with no children, XPath's
            // `not(*)`. (The leaf anchor `name$` was written so
            // until 0.74, where it is retired for this test.) Every
            // other core field is Quarb's.
            "field"
                if self.prop_s(o, "name") == "is-leaf"
                    && self
                        .arbor
                        .children(o)
                        .iter()
                        .all(|c| self.kind(*c) == "topic") =>
            {
                Ok("not(*)".to_string())
            }
            // a negation that stands as an operand, `!::a > 5`: it
            // takes what stands right after it (engine 0.75), so the
            // side is a truth value, which nothing here writes. It
            // was refused as "the 'not' operand", with the reason of
            // a pushed value.
            "not" => Err(XPathError::Unsupported(
                "a negation as an operand: '!' takes what stands right after it, and the \
                 comparison negated is written '!(a > b)' or 'a !> b'"
                    .into(),
            )),
            other => Err(XPathError::Unsupported(format!(
                "the '{other}' operand (pushed values and topics are Quarb-side state)"
            ))),
        }
    }
}

/// A text as an XPath 1.0 string literal.
fn xpath_string(text: &str) -> String {
    if !text.contains('"') {
        return format!("\"{text}\"");
    }
    if !text.contains('\'') {
        return format!("'{text}'");
    }
    // both quotes: the pieces between the double quotes, each in
    // double quotes, joined by a double quote in single quotes
    let pieces: Vec<String> = text.split('"').map(|p| format!("\"{p}\"")).collect();
    format!("concat({})", pieces.join(", '\"', "))
}
