//! The comparisons the operators run: ordering and equality over
//! values, the set tests, the pattern and glob matches, and the
//! equality index a list is probed through.

use crate::stdlib::UnitScale;
use crate::stdlib::text::regex_test;
use crate::syntax::ast::{CmpOp, Operand, PatSeg};
use crate::value::Value;
use std::cmp::Ordering;

/// A shaped literal in arithmetic position types itself (ruling
/// #12): instant text becomes an Instant, span text a Duration
/// (builtin units first, then the mounted unit table), unit text a
/// Quantity. Only an `Operand::Lit` retypes — a data read (`Rel`)
/// keeps its text, and comparisons never call this, so criteria
/// keep coercing at the use site. A bare number stays a number:
/// the no-guess and scaling-factor rules in `arith` still apply.
pub(crate) fn retype_shaped_lit(op: &Operand, v: Value, scale: UnitScale) -> Value {
    if !matches!(op, Operand::Lit(_)) {
        return v;
    }
    let Value::Str(s) = &v else {
        return v;
    };
    if let Some((secs, nanos, offset_min)) = crate::temporal::parse_iso(s) {
        return Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        };
    }
    // unit text first, so a one-component span (`2h`) keeps its
    // written unit; then ISO-8601 and multi-component span text
    if let Some((value, base, wv, wu)) = crate::value::quantity::parse_unit_text_with(s, scale) {
        return Value::Quantity {
            value,
            base,
            written: Some((wv, wu)),
        };
    }
    if let Some((secs, nanos)) =
        crate::temporal::parse_span(s).or_else(|| crate::temporal::span_from_units(s, scale))
    {
        return Value::seconds(secs, nanos);
    }
    v
}

/// The set behind a large list of strings used as a membership
/// operand: built once per list and kept while the list lives
/// (`Arc` identity), so `[$_ = $.set]` over thousands of rows
/// probes rather than scans. None when the list is small or not all
/// strings (the scan handles it).
pub(crate) fn set_probe(ys: &std::sync::Arc<Vec<Value>>, needle: &str) -> Option<bool> {
    use std::cell::RefCell;
    use std::collections::HashSet;
    thread_local! {
        static SET: RefCell<Option<(std::sync::Weak<Vec<Value>>, HashSet<String>)>> =
            const { RefCell::new(None) };
    }
    if ys.len() < 64 {
        return None;
    }
    SET.with(|cell| {
        let mut slot = cell.borrow_mut();
        let fresh = match slot.as_ref() {
            // A dead weak may share the address of a newer list:
            // only a live one that is this list counts.
            Some((w, _)) => w.upgrade().is_none_or(|a| !std::sync::Arc::ptr_eq(&a, ys)),
            None => true,
        };
        if fresh {
            let mut set = HashSet::with_capacity(ys.len());
            for y in ys.iter() {
                match y {
                    Value::Str(s) => {
                        set.insert(s.clone());
                    }
                    _ => return None,
                }
            }
            *slot = Some((std::sync::Arc::downgrade(ys), set));
        }
        slot.as_ref().map(|(_, set)| set.contains(needle))
    })
}

/// Compare two values under `op`. A list operand reads as a set:
/// `=` asks whether any element equals the other side (membership),
/// `!=` whether none does (its complement), and the ordering,
/// pattern and substring operators whether any element satisfies
/// them; two lists are equal when they match element by element.
pub(crate) fn compare(a: &Value, op: CmpOp, b: &Value, scale: UnitScale) -> bool {
    // `!*=` is the negation of the whole substring test (ruling
    // 2026-11-23): true wherever `*=` is false, a null side among
    // those cases.
    if op == CmpOp::NotContains {
        return !compare(a, CmpOp::Contains, b, scale);
    }
    // A projector compares as its bare key's text (spec:
    // Projection Value, draft 164).
    if let Value::Projection { key, .. } = a {
        return compare(&Value::Str(key.clone()), op, b, scale);
    }
    if let Value::Projection { key, .. } = b {
        return compare(a, op, &Value::Str(key.clone()), scale);
    }
    // A quarq compares as its source text (spec: Quarqs).
    if let Value::Quarq(q) = a {
        return compare(&Value::Str(q.source.clone()), op, b, scale);
    }
    if let Value::Quarq(q) = b {
        return compare(a, op, &Value::Str(q.source.clone()), scale);
    }
    match op {
        CmpOp::Within => return within(a, b, scale),
        CmpOp::Encloses => return within(b, a, scale),
        // the negations, each one operator (ruling 2026-11-21): true
        // wherever the containment is false, a null side among them
        CmpOp::NotWithin => return !within(a, b, scale),
        CmpOp::NotEncloses => return !within(b, a, scale),
        _ => {}
    }
    match (a, b) {
        (Value::List(xs), Value::List(ys)) if matches!(op, CmpOp::Eq | CmpOp::Ne) => {
            let same = xs.len() == ys.len()
                && xs.iter().zip(ys.iter()).all(|(x, y)| value_eq(x, y, scale));
            return if op == CmpOp::Eq { same } else { !same };
        }
        // Null beside a list: unequal, as beside anything.
        (Value::List(_), Value::Null) | (Value::Null, Value::List(_))
            if matches!(op, CmpOp::Eq | CmpOp::Ne) =>
        {
            return op == CmpOp::Ne;
        }
        // In a predicate a comparison over a list operand holds when
        // it holds for any item (ruling 2026-11-05: the list of
        // booleans the comparison distributes to, read as ANY, the
        // rule multi-valued projections have); `=` and `!=` beside a
        // value distribute too, the idiomatic membership being the
        // containment comparison `VALUE <<= LIST`.
        // (A null item compares false, as it does where the
        // comparison is a value (spec, A list operand: "a null
        // element comparing false"): the predicate handed it to the
        // scalar rule, where a null is unequal to everything, so
        // `[@(null) != 1]` held and `(@(null) != 1) | any` did not.)
        (Value::List(xs), _) => {
            return xs
                .iter()
                .any(|x| !matches!(x, Value::Null) && compare(x, op, b, scale));
        }
        (_, Value::List(ys)) => {
            return ys
                .iter()
                .any(|y| !matches!(y, Value::Null) && compare(a, op, y, scale));
        }
        _ => {}
    }
    match op {
        CmpOp::Eq => value_eq(a, b, scale),
        CmpOp::Ne => !value_eq(a, b, scale),
        CmpOp::Lt => value_cmp(a, b, scale) == Some(Ordering::Less),
        CmpOp::Le => matches!(
            value_cmp(a, b, scale),
            Some(Ordering::Less | Ordering::Equal)
        ),
        CmpOp::Gt => value_cmp(a, b, scale) == Some(Ordering::Greater),
        CmpOp::Ge => matches!(
            value_cmp(a, b, scale),
            Some(Ordering::Greater | Ordering::Equal)
        ),
        CmpOp::Match => regex_test(a, b, true),
        CmpOp::NotMatch => regex_test(a, b, false),
        // A null operand doesn't participate: null-propagate like
        // every other comparison rather than stringifying to "" —
        // otherwise a null right-hand side ("" is a substring of
        // everything) would vacuously match every value. An actual
        // empty string still matches, as it should.
        CmpOp::Contains => match (a, b) {
            (Value::Null, _) | (_, Value::Null) => false,
            _ => a.to_string().contains(&b.to_string()),
        },
        CmpOp::Within
        | CmpOp::Encloses
        | CmpOp::NotWithin
        | CmpOp::NotEncloses
        | CmpOp::NotContains => {
            unreachable!("handled above")
        }
    }
}

/// A comparison in VALUE position (ruling 2026-11-05): between a list
/// and a scalar it distributes, a list of booleans in the list's
/// order, from either side (`@(22; 38) > 35` → `@(false; true)`,
/// `35 < @(22; 38)` alike), a null element comparing false; between
/// two lists the ordering comparisons zip item by item, shapes
/// agreeing, where `=` and `!=` stay whole-value equality (a list is
/// a value); the regex `==` / `!==` distributes with the list on the
/// left only, a list in the pattern slot refused. Two scalars are
/// the boolean the predicate would answer.
pub(crate) fn compare_value(
    a: &Value,
    op: CmpOp,
    b: &Value,
    scale: UnitScale,
) -> Result<Value, String> {
    let each = |x: &Value, y: &Value| -> Value {
        match (x, y) {
            (Value::Null, _) | (_, Value::Null) => Value::Bool(false),
            _ => Value::Bool(compare(x, op, y, scale)),
        }
    };
    // containment and the substring test take the list whole: the
    // container, the text searched
    if !matches!(
        op,
        CmpOp::Eq
            | CmpOp::Ne
            | CmpOp::Lt
            | CmpOp::Le
            | CmpOp::Gt
            | CmpOp::Ge
            | CmpOp::Match
            | CmpOp::NotMatch
    ) {
        return Ok(Value::Bool(compare(a, op, b, scale)));
    }
    Ok(match (a, b) {
        (Value::List(_), Value::List(_)) if matches!(op, CmpOp::Eq | CmpOp::Ne) => {
            Value::Bool(compare(a, op, b, scale))
        }
        (Value::List(xs), Value::List(ys)) => {
            if matches!(op, CmpOp::Match | CmpOp::NotMatch) {
                return Err("the pattern slot of '==' takes one pattern, not a list".into());
            }
            if xs.len() != ys.len() {
                return Err(format!(
                    "the lists differ in length, {} against {}; a comparison zips them item by item",
                    xs.len(),
                    ys.len()
                ));
            }
            Value::list(xs.iter().zip(ys.iter()).map(|(x, y)| each(x, y)).collect())
        }
        (Value::List(xs), _) => Value::list(xs.iter().map(|x| each(x, b)).collect()),
        (_, Value::List(ys)) => {
            if matches!(op, CmpOp::Match | CmpOp::NotMatch) {
                return Err("the pattern slot of '==' takes one pattern, not a list".into());
            }
            Value::list(ys.iter().map(|y| each(a, y)).collect())
        }
        _ => Value::Bool(compare(a, op, b, scale)),
    })
}

/// `a <<= b`, a within b (spec: Containment), by the container's
/// kind. A list holds a value equal to one of its items (a range is
/// the list it spreads to before it gets here; a large list of
/// strings probes a set built once per list, the list being shared,
/// so its address identifies it across reads). A period, or text at
/// reduced precision, holds an instant its span covers and a period
/// whose own span it covers, the element read through the calendar
/// coercion. A value that is no container contains itself: on any
/// other scalar the comparison is equality (`3 <<= 3`), so a
/// property that is a scalar for one value and a list for several
/// reads alike. Null holds nothing and lies in nothing.
pub(crate) fn within(a: &Value, b: &Value, scale: UnitScale) -> bool {
    if matches!(a, Value::Null) {
        return false;
    }
    match b {
        Value::Null => false,
        Value::List(ys) => {
            if let Value::Str(needle) = a
                && let Some(hit) = set_probe(ys, needle)
            {
                return hit;
            }
            ys.iter().any(|y| value_eq(a, y, scale))
        }
        Value::Period { .. } | Value::Instant { .. } | Value::Str(_) => {
            let container = b.calendar_reading();
            // On a scalar the containment is equality (spec:
            // Containment), and text is a scalar whatever it also
            // reads as: text of four to six digits reads as a year,
            // the number beside it has no calendar reading, and
            // `1999 <<= "1999"` was false where `123 <<= "123"` is
            // true (so `2024 !<<= "2024"` was true).
            let text = matches!(b, Value::Str(_));
            match container {
                Some(c) => match a.calendar_reading() {
                    Some(p) => {
                        (c.start <= p.start && p.end() <= c.end())
                            || (text && value_eq(a, b, scale))
                    }
                    None => text && value_eq(a, b, scale),
                },
                // text that is no period: itself alone
                None => value_eq(a, b, scale),
            }
        }
        _ => value_eq(a, b, scale),
    }
}

/// Test one value against a pattern literal. Null
/// never matches (mirroring `*=`); everything else tests its
/// string rendering, as the substring operator always has.
pub(crate) fn pattern_test(segs: &[PatSeg], v: &Value) -> bool {
    if matches!(v, Value::Null) {
        return false;
    }
    glob_match(segs, &v.to_string())
}

/// Match `text` against the alternating literal/star segments.
/// Anchored at both ends; a star spans any run (including empty).
/// The parser enforces strict alternation, so stars never touch
/// and the backtracking below stays linear in practice.
pub(crate) fn glob_match(segs: &[PatSeg], text: &str) -> bool {
    match segs.split_first() {
        None => text.is_empty(),
        Some((PatSeg::Lit(l), rest)) => text
            .strip_prefix(l.as_str())
            .is_some_and(|t| glob_match(rest, t)),
        Some((PatSeg::Star, rest)) => {
            let Some((PatSeg::Lit(l), after)) = rest.split_first() else {
                // A trailing star spans the remainder.
                return rest.is_empty();
            };
            // The star yields to each occurrence of the next
            // literal in turn.
            let mut from = 0;
            while let Some(hit) = text[from..].find(l.as_str()) {
                let at = from + hit;
                if glob_match(after, &text[at + l.len()..]) {
                    return true;
                }
                // Past this hit: the literal's length, or one
                // character when the literal is empty (a byte would
                // split a multi-byte character).
                from = at
                    + if l.is_empty() {
                        text[at..].chars().next().map_or(1, char::len_utf8)
                    } else {
                        l.len()
                    };
                if from > text.len() {
                    break;
                }
            }
            false
        }
    }
}

/// A library value in a comparison (spec: Command Libraries, "A
/// library value"): equal only to itself; against anything else it
/// has no reading, and the comparison is refused by kind.
fn foreign_in(a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Foreign(x), Value::Foreign(y)) => Some(x == y),
        (Value::Foreign(f), _) | (_, Value::Foreign(f)) => {
            crate::value::ambient::record_refusal(f.refusal("a comparison"));
            Some(false)
        }
        // A node reference equals a reference to the same node
        // (spec: The Capsa, "Node references") and nothing else:
        // its locator text is its print form, not its identity.
        (Value::Node(x), Value::Node(y)) => Some(x == y),
        (Value::Node(_), _) | (_, Value::Node(_)) => Some(false),
        _ => None,
    }
}

/// The instant a value stands at beside a period: its temporal
/// reading, else the first instant of its calendar reading (text at
/// reduced precision, `2025-11`).
fn first_instant(v: &Value) -> Option<(i64, u32)> {
    v.temporal_reading()
        .or_else(|| v.calendar_reading().map(|p| (p.start, 0)))
}

pub(crate) fn value_eq(a: &Value, b: &Value, scale: UnitScale) -> bool {
    if let Some(same) = foreign_in(a, b) {
        return same;
    }
    // A period beside anything reads through its temporal coercion,
    // its first instant (spec: Temporal Kinds): a month equals its
    // first day. Containment is the containment comparison.
    if matches!(a, Value::Period { .. }) || matches!(b, Value::Period { .. }) {
        return match (first_instant(a), first_instant(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        };
    }
    // Timeline equality when either side is an instant, the other
    // coercing via its temporal reading (epoch ints, ISO text).
    if matches!(a, Value::Instant { .. }) || matches!(b, Value::Instant { .. }) {
        return match (a.temporal_reading(), b.temporal_reading()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        };
    }
    // Span equality when either side is a duration, the other
    // coercing via its durational reading (numbers as seconds,
    // span text like `30d` or `P5DT3H`) — extended by the mounted
    // unit table, so criteria may speak the document's own time
    // units (`5rep`), exactly as quantity criteria do.
    // Dimension equality when either side is a quantity, the other
    // coercing via its unital reading (unit text like `5km`; a bare
    // number as the partner's base). Base mismatch: not equal.
    if matches!(a, Value::Quantity { .. }) || matches!(b, Value::Quantity { .. }) {
        // a quantity never equals a bare number, dimension one included
        // (`12_% = 0.12` is false, as `30_km = 30` is; ruling
        // 2026-11-09); they order in the base
        // … and never the text of one (`50_% = "0.5"` was true
        // where `50_% = 0.5` is false): numeric text is a bare
        // number here as everywhere
        let bare = |v: &Value| match v {
            Value::Int(_) | Value::Float(_) => true,
            Value::Str(_) => v.numeric_reading().is_some(),
            _ => false,
        };
        if bare(a) || bare(b) {
            return false;
        }
        return match crate::value::quantital_pair_with(a, b, scale) {
            Some((x, y)) => x == y,
            None => false,
        };
    }
    // Two texts that both coerce to quantities of one dimension
    // compare by magnitude (spec: Physical Quantities).
    if let Some((x, y)) = text_quantities(a, b, scale) {
        return x == y;
    }
    // Two integer readings compare exactly (a 64-bit id is not a
    // double); any other numeric pair by magnitude.
    match (a.numeric_reading(), b.numeric_reading()) {
        (Some(Value::Int(x)), Some(Value::Int(y))) => return x == y,
        (Some(x), Some(y)) => return x.numeric() == y.numeric(),
        _ => {}
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        // two records are equal item by item (spec: Record): the
        // keys as values and the values, in order
        (Value::Record(x), Value::Record(y)) => {
            x.len() == y.len()
                && (0..x.len()).all(|i| x.key(i) == y.key(i) && value_eq(&x[i].1, &y[i].1, scale))
        }
        // two tables are equal item by item (spec: Values, equality;
        // draft 166): the headers agree (the names in order, the
        // declared types alike, an undeclared column by its cells
        // alone), the rows agree in order cell by cell under the
        // coercions, the index declarations agree (labels compare as
        // cells); the header's name does not enter
        (Value::Table(x), Value::Table(y)) => {
            let declared = |t: &crate::Table| -> Vec<Option<crate::value::ColumnType>> {
                if t.declared.is_empty() {
                    vec![None; t.width()]
                } else {
                    t.declared.clone()
                }
            };
            x.header == y.header
                && x.index == y.index
                && declared(x) == declared(y)
                && x.n_rows() == y.n_rows()
                && x.rows().zip(y.rows()).all(|(r, s)| {
                    r.len() == s.len()
                        && r.iter().zip(s.iter()).all(|(a, b)| value_eq(&a, &b, scale))
                })
        }
        // structures are equal item by item, nested or not (the
        // review's row 2335, 2026-11-06)
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b, scale))
        }
        _ => false,
    }
}

/// What two values that `=` holds between must share: one key per
/// reading a value has. `value_eq` compares a pair under the first
/// reading both sides take (the timeline beside an instant, the
/// dimension beside a quantity, the number, the text), so two equal
/// values always share a key; two values sharing one need not be
/// equal, and every candidate is still tested.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum EqKey {
    Null,
    Bool(bool),
    /// The numeric reading as a double's bits: two integers a double
    /// cannot tell apart share the key and are told apart by the
    /// test.
    Number(u64),
    Text(String),
    /// The temporal reading, or the first instant of the calendar
    /// reading: what a value is beside an instant or a period.
    Instant(i64, u32),
    /// The unital reading: the dimension's base and the magnitude
    /// in it.
    Quantity(String, u64),
    Node(u64),
}

fn eq_bits(f: f64) -> u64 {
    if f == 0.0 {
        0.0f64.to_bits()
    } else {
        f.to_bits()
    }
}

/// The keys of `v`, or `None` for a value that has no complete set
/// (a structure, a foreign value, a projection, a quarq): such a
/// value is tested against every other.
fn eq_keys(v: &Value, scale: UnitScale) -> Option<Vec<EqKey>> {
    let mut keys = Vec::with_capacity(2);
    match v {
        Value::Null => keys.push(EqKey::Null),
        Value::Bool(b) => keys.push(EqKey::Bool(*b)),
        Value::Int(_) | Value::Float(_) => {
            if let Some(n) = v.numeric() {
                keys.push(EqKey::Number(eq_bits(n)));
            }
        }
        Value::Str(s) => {
            keys.push(EqKey::Text(s.clone()));
            if let Some(n) = v.numeric_reading().and_then(|n| n.numeric()) {
                keys.push(EqKey::Number(eq_bits(n)));
            }
            if let Some((bv, base, ..)) = crate::value::quantity::parse_unit_text_with(s, scale) {
                keys.push(EqKey::Quantity(base, eq_bits(bv)));
            } else if let Some((secs, nanos)) = crate::temporal::parse_span(s) {
                keys.push(EqKey::Quantity(
                    "s".to_string(),
                    eq_bits(secs as f64 + nanos as f64 / 1e9),
                ));
            }
        }
        Value::Instant { .. } | Value::Period { .. } => {}
        Value::Quantity { value, base, .. } => {
            keys.push(EqKey::Quantity(base.clone(), eq_bits(*value)));
        }
        Value::Node(n) => keys.push(EqKey::Node(n.id)),
        _ => return None,
    }
    if let Some((secs, nanos)) = first_instant(v) {
        keys.push(EqKey::Instant(secs, nanos));
    }
    Some(keys)
}

/// Values gathered so that the ones `=` holds with are found
/// without testing every pair (spec: Relations): the labels a join
/// key is matched against. A probe looks under each of its keys,
/// tests what it finds with the comparison itself, and tests the
/// values that have no keys; the answer is exactly the entries the
/// comparison would pick, in the order they were pushed.
pub(crate) struct EqIndex<'s> {
    scale: UnitScale<'s>,
    values: Vec<Value>,
    keyed: std::collections::HashMap<EqKey, Vec<usize>>,
    unkeyed: Vec<usize>,
}

impl<'s> EqIndex<'s> {
    pub(crate) fn new(scale: UnitScale<'s>) -> EqIndex<'s> {
        EqIndex {
            scale,
            values: Vec::new(),
            keyed: std::collections::HashMap::new(),
            unkeyed: Vec::new(),
        }
    }

    /// Add `v`; its position among the entries.
    pub(crate) fn push(&mut self, v: Value) -> usize {
        let at = self.values.len();
        match eq_keys(&v, self.scale) {
            Some(keys) => {
                for k in keys {
                    self.keyed.entry(k).or_default().push(at);
                }
            }
            None => self.unkeyed.push(at),
        }
        self.values.push(v);
        at
    }

    /// The entries `=` holds with, in order.
    pub(crate) fn matching(&self, v: &Value) -> Vec<usize> {
        let mut candidates: Vec<usize> = match eq_keys(v, self.scale) {
            Some(keys) => {
                let mut c: Vec<usize> = keys
                    .iter()
                    .filter_map(|k| self.keyed.get(k))
                    .flatten()
                    .copied()
                    .collect();
                c.extend(&self.unkeyed);
                c
            }
            None => (0..self.values.len()).collect(),
        };
        candidates.sort_unstable();
        candidates.dedup();
        candidates.retain(|&i| value_eq(&self.values[i], v, self.scale));
        candidates
    }
}

/// Two texts that both read as quantities of one dimension, as their
/// base magnitudes; `None` for any other pair (a bare number is not
/// unit text, so numeric texts keep the numeric coercion).
fn text_quantities(a: &Value, b: &Value, scale: UnitScale) -> Option<(f64, f64)> {
    let (Value::Str(x), Value::Str(y)) = (a, b) else {
        return None;
    };
    let (xv, xb, ..) = crate::value::quantity::parse_unit_text_with(x, scale)?;
    let (yv, yb, ..) = crate::value::quantity::parse_unit_text_with(y, scale)?;
    (xb == yb).then_some((xv, yv))
}

pub(crate) fn value_cmp(a: &Value, b: &Value, scale: UnitScale) -> Option<Ordering> {
    if let Some(same) = foreign_in(a, b) {
        return same.then_some(Ordering::Equal);
    }
    // A period sorts with its first instant (spec: Temporal Kinds).
    if matches!(a, Value::Period { .. }) || matches!(b, Value::Period { .. }) {
        return match (first_instant(a), first_instant(b)) {
            (Some(x), Some(y)) => Some(x.cmp(&y)),
            _ => None,
        };
    }
    if matches!(a, Value::Instant { .. }) || matches!(b, Value::Instant { .. }) {
        return match (a.temporal_reading(), b.temporal_reading()) {
            (Some(x), Some(y)) => Some(x.cmp(&y)),
            _ => None,
        };
    }
    if matches!(a, Value::Quantity { .. }) || matches!(b, Value::Quantity { .. }) {
        return crate::value::quantital_pair_with(a, b, scale).and_then(|(x, y)| x.partial_cmp(&y));
    }
    if let Some((x, y)) = text_quantities(a, b, scale) {
        return x.partial_cmp(&y);
    }
    match (a.numeric_reading(), b.numeric_reading()) {
        (Some(Value::Int(x)), Some(Value::Int(y))) => return Some(x.cmp(&y)),
        (Some(x), Some(y)) => return x.numeric()?.partial_cmp(&y.numeric()?),
        _ => {}
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Some(x.cmp(y)),
        _ => None,
    }
}
