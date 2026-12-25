//! The comparisons the operators run: ordering and equality over
//! values, the set tests, the pattern and glob matches, and the
//! equality index a list is probed through.

use crate::stdlib::UnitScale;
use crate::stdlib::text::regex_test;
use crate::syntax::ast::{CmpOp, PatSeg};
use crate::value::Value;
use std::cmp::Ordering;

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
    compare_noting(a, op, b, scale, None)
}

/// The pairs a comparison met that the rule of dimensions decided
/// whatever the magnitudes (`UNLIKE_DIMENSIONS`; the user's ruling
/// of 2026-11-28, relayed by lang, to keep the answer and end its
/// silence: "Agreed, proceed as recommended"): a quantity against a
/// quantity of another dimension, or against a bare number. One a
/// comparison as written; the site that holds the spelling tells the
/// run of them ([`Unlike::told`]).
#[derive(Default)]
pub(crate) struct Unlike {
    count: std::cell::Cell<usize>,
    /// The first pair: its two values as they print, and what each
    /// is of.
    first: std::cell::RefCell<Option<[String; 4]>>,
    /// The pairs of TEXTS the comparison judged as texts where both
    /// write a number, a quantity or a span (NUMBERS_AS_TEXT; the
    /// user's ruling of 2026-11-29): under an order, every such pair;
    /// under `=` and `!=`, two writings of one value.
    texts: std::cell::RefCell<Option<TextsMet>>,
    /// The comparison this listens for, by its place
    /// ([`crate::syntax::ast::Site`]): what the run keeps its count
    /// of fruitless looks under ([`Unlike::at`]). Zero where none
    /// was given.
    site: usize,
}

/// The pairs of texts a comparison may read to no purpose before it
/// stops looking: an order between two columns of identifiers, or of
/// a numeral beside a unit text, is no trap and will not become one.
const FRUITLESS: u32 = 1000;

/// What [`Unlike`] keeps of the pairs of texts.
struct TextsMet {
    count: usize,
    first: (String, String),
    wrote: crate::value::Wrote,
    ordered: bool,
}

thread_local! {
    /// Set while a join's condition is read a second time (a look
    /// for a second witness, the ordinary reading of a null key):
    /// the pairs were judged once, and are told once.
    static UNTOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f`, a second reading of what was judged already, with the
/// unlike pairs it meets left untold.
pub(crate) fn untold<T>(f: impl FnOnce() -> T) -> T {
    let was = UNTOLD.replace(true);
    let out = f();
    UNTOLD.set(was);
    out
}

impl Unlike {
    /// A listener for the comparison at `site`.
    pub(crate) fn at(site: crate::syntax::ast::Site) -> Unlike {
        Unlike {
            site: site.key(),
            ..Unlike::default()
        }
    }

    fn note(&self, a: &Value, b: &Value, of_a: String, of_b: String) {
        self.count.set(self.count.get() + 1);
        // the first pair is printed for the line alone: a comparison
        // that has its line counts the rest
        if crate::value::ambient::unlike_told_at(self.site) {
            return;
        }
        let mut first = self.first.borrow_mut();
        if first.is_none() {
            *first = Some([a.to_quarb(), b.to_quarb(), of_a, of_b]);
        }
    }

    /// Two texts were judged as texts: note the pair where both
    /// write a value of one kind, and, under equality, the same one.
    ///
    /// The look is cheap where there is nothing to find. A text's
    /// shape is judged from its bytes before any reader is called,
    /// so names, dates, times and versions cost one pass; the second
    /// text is read only as the kind the first one wrote; and a
    /// comparison that has read [`FRUITLESS`] pairs and met no trap
    /// stops reading for the rest of the run. (Every pair was read
    /// twice over, whatever it held: an order between a column of
    /// identifiers and another took four times as long, pin 52.)
    fn note_texts(&self, x: &str, y: &str, ordered: bool) {
        use crate::value::ambient::written_remembered as written_as;
        use crate::value::{Shape, Written, shape};
        let (sx, sy) = (shape(x), shape(y));
        // a number meets a number, and a unit or a span meets one
        let meet = match (sx, sy) {
            (Shape::No, _) | (_, Shape::No) => false,
            (Shape::Number, Shape::Number) => true,
            (Shape::Number, _) | (_, Shape::Number) => false,
            _ => true,
        };
        if !meet {
            return;
        }
        // (a comparison that has met its trap reads every pair and
        // keeps no count of the rest)
        let looks = match self.site {
            0 => None,
            site => crate::value::ambient::fruitless_looks(site),
        };
        if looks.is_some_and(|n| n >= FRUITLESS) {
            return;
        }
        let found = (|| {
            let (vx, kx) = written_as(x, sx)?;
            let (vy, ky) = written_as(y, sy)?;
            // two kinds, or two dimensions, are not one trap: a typed
            // read of them would find the pair unlike
            (kx == ky && (ordered || vx == vy)).then_some(kx)
        })();
        let Some(kind): Option<Written> = found else {
            if looks.is_some() {
                crate::value::ambient::looked_fruitlessly(self.site);
            }
            return;
        };
        if looks.is_some() {
            crate::value::ambient::looked_fruitfully(self.site);
        }
        let mut texts = self.texts.borrow_mut();
        match texts.as_mut() {
            Some(met) => {
                met.count += 1;
                met.wrote = met.wrote.with(&kind);
            }
            None => {
                *texts = Some(TextsMet {
                    count: 1,
                    first: (
                        Value::Str(x.to_string()).to_quarb(),
                        Value::Str(y.to_string()).to_quarb(),
                    ),
                    wrote: crate::value::Wrote::default().with(&kind),
                    ordered,
                })
            }
        }
    }

    /// Tell the run of the pairs met, under the comparison as it was
    /// written: one line for a spelling when the run ends, counting
    /// them and showing the first. `read` is the comparison's left
    /// side as written where it reads data, for the pointer of the
    /// texts' warning to show the type on.
    pub(crate) fn told(self, written: impl Fn() -> String, read: impl FnOnce() -> Option<String>) {
        if UNTOLD.get() {
            return;
        }
        let count = self.count.get();
        if count > 0 {
            crate::value::ambient::record_unlike_at(
                self.site,
                &written,
                count,
                self.first.into_inner(),
            );
        }
        if let Some(met) = self.texts.into_inner() {
            crate::value::ambient::record_texts_compared(
                self.site,
                written,
                met.ordered,
                met.count,
                met.first,
                met.wrote,
                read,
            );
        }
    }
}

thread_local! {
    /// The rule's own word on the pair in hand, for the comparison
    /// that is listening: `None` where none listens, `Some(None)`
    /// where one does and the rule has said nothing, the two sides'
    /// names where it met unlike dimensions.
    static UNLIKE_MET: std::cell::RefCell<Option<Option<(String, String)>>> =
        const { std::cell::RefCell::new(None) };
}

/// A bare number beside a quantity, as a line names it.
pub(crate) const BARE: &str = "a bare number";

/// The rule of dimensions found a pair it decides whatever the
/// magnitudes (spec: Relations: a quantity is equal, and ordered,
/// only to a quantity of its own dimension): the two bases where
/// they differ, a base and [`BARE`] where a number stands beside a
/// quantity that has a dimension, or beside a ratio under `=` and
/// `!=` (never equal; the two do order). Said by the rule itself,
/// where it pairs the two sides (`quantital_pair_with`) and where
/// equality meets a bare number (`value_eq`), so that the note and
/// the rule cannot disagree and nothing is read twice. (The note
/// classified the pair on its own, and parsed a side that is unit
/// text a second time on every comparison: `[::q > 30_km]` over a
/// column of unit text took half as long again.) The names are made
/// only for a comparison that listens: a sort, an index and a
/// search pay nothing.
pub(crate) fn unlike_met(of_a: impl FnOnce() -> String, of_b: impl FnOnce() -> String) {
    UNLIKE_MET.with(|slot| {
        if let Some(met @ None) = slot.borrow_mut().as_mut() {
            *met = Some((of_a(), of_b()));
        }
    });
}

/// [`compare`], noting in `unlike` the pairs the rule of dimensions
/// decided: what a comparison a reader wrote is told of.
pub(crate) fn compare_noting(
    a: &Value,
    op: CmpOp,
    b: &Value,
    scale: UnitScale,
    unlike: Option<&Unlike>,
) -> bool {
    // `!*=` is the negation of the whole substring test (ruling
    // 2026-11-23): true wherever `*=` is false, a null side among
    // those cases.
    if op == CmpOp::NotContains {
        return !compare(a, CmpOp::Contains, b, scale);
    }
    // A negated ordering is the negation of the whole ordering (the
    // user's ruling of 2026-11-29: `a !op b` is `!(a op b)`): true
    // wherever the ordering does not hold, a null side and a pair
    // with no order among those cases. The ordering is noted as it
    // is anywhere (texts compared as texts, unlike dimensions).
    if let Some(ordering) = op.negated_ordering() {
        return !compare_noting(a, ordering, b, scale, unlike);
    }
    // A projector compares as its bare key's text (spec:
    // Projection Value, draft 164).
    if let Value::Projection { key, .. } = a {
        return compare_noting(&Value::Str(key.clone()), op, b, scale, unlike);
    }
    if let Value::Projection { key, .. } = b {
        return compare_noting(a, op, &Value::Str(key.clone()), scale, unlike);
    }
    // A quarq compares as its source text (spec: Quarqs).
    if let Value::Quarq(q) = a {
        return compare_noting(&Value::Str(q.source.clone()), op, b, scale, unlike);
    }
    if let Value::Quarq(q) = b {
        return compare_noting(a, op, &Value::Str(q.source.clone()), scale, unlike);
    }
    match op {
        CmpOp::Within => return within(a, b, scale),
        CmpOp::Encloses => return within(b, a, scale),
        // the negations, each one operator (ruling 2026-11-21): true
        // wherever the containment is false, a null side among them
        CmpOp::NotWithin => return !within(a, b, scale),
        CmpOp::NotEncloses => return !within(b, a, scale),
        CmpOp::Meets => return meets(a, b, scale),
        CmpOp::NotMeets => return !meets(a, b, scale),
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
                .any(|x| !matches!(x, Value::Null) && compare_noting(x, op, b, scale, unlike));
        }
        (_, Value::List(ys)) => {
            return ys
                .iter()
                .any(|y| !matches!(y, Value::Null) && compare_noting(a, op, y, scale, unlike));
        }
        _ => {}
    }
    // Two texts under an order, or two different texts under `=`
    // and `!=`, are judged as the texts they are (spec: Relations).
    // Where both write a value the pair is noted for whoever wrote
    // the comparison (NUMBERS_AS_TEXT).
    if let (Some(unlike), Value::Str(x), Value::Str(y)) = (unlike, a, b) {
        // (one text against itself is judged alike either way)
        let ordered = matches!(op, CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge);
        if x != y && (ordered || matches!(op, CmpOp::Eq | CmpOp::Ne)) {
            unlike.note_texts(x, y, ordered);
        }
    }
    // Equality and order beside a quantity: where the dimensions
    // decide, the rule says so as it decides, and the pair is noted
    // for whoever wrote the comparison.
    let listening = unlike.filter(|_| {
        matches!(
            op,
            CmpOp::Eq | CmpOp::Ne | CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge
        ) && (matches!(a, Value::Quantity { .. }) || matches!(b, Value::Quantity { .. }))
    });
    if listening.is_some() {
        UNLIKE_MET.with(|slot| *slot.borrow_mut() = Some(None));
    }
    let held = scalar(a, op, b, scale);
    if let Some(unlike) = listening
        && let Some(Some((of_a, of_b))) = UNLIKE_MET.with(|slot| slot.borrow_mut().take())
    {
        unlike.note(a, b, of_a, of_b);
    }
    held
}

/// One operator over two values that are no list, projector or
/// quarq: the scalar rules.
fn scalar(a: &Value, op: CmpOp, b: &Value, scale: UnitScale) -> bool {
    // Bytes (spec: Bytes): two are equal when their octets are, and
    // they are not ordered. A regex, a pattern and a substring are
    // tests of a text, and a bytes value has none: it takes no part
    // in them, as a null takes none, so a walk that tests the text
    // of every file passes over an image as it passes over a directory.
    if matches!(a, Value::Bytes(_)) || matches!(b, Value::Bytes(_)) {
        let same = matches!((a, b), (Value::Bytes(x), Value::Bytes(y)) if x == y);
        return match op {
            CmpOp::Eq => same,
            CmpOp::Ne => !same,
            CmpOp::NotMatch => true,
            _ => false,
        };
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
        | CmpOp::Meets
        | CmpOp::NotMeets
        | CmpOp::NotContains
        | CmpOp::NotLt
        | CmpOp::NotLe
        | CmpOp::NotGt
        | CmpOp::NotGe => {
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
    unlike: Option<&Unlike>,
) -> Result<Value, String> {
    // A negated ordering distributes as its ordering does, each
    // answer negated: `@(22; null; 38) !> 35` is the list of
    // `!(item > 35)`, so the null item answers true where `<=`
    // answers false for it.
    if let Some(ordering) = op.negated_ordering() {
        return Ok(match compare_value(a, ordering, b, scale, unlike)? {
            Value::Bool(held) => Value::Bool(!held),
            Value::List(items) => Value::list(
                items
                    .iter()
                    .map(|item| match item {
                        Value::Bool(held) => Value::Bool(!held),
                        other => other.clone(),
                    })
                    .collect(),
            ),
            other => other,
        });
    }
    let each = |x: &Value, y: &Value| -> Value {
        match (x, y) {
            (Value::Null, _) | (_, Value::Null) => Value::Bool(false),
            _ => Value::Bool(compare_noting(x, op, y, scale, unlike)),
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
        _ => Value::Bool(compare_noting(a, op, b, scale, unlike)),
    })
}

/// `a ><= b`, the two overlap (the user's ruling of 2026-12-09,
/// AS222, by lang's relay: "intersection means overlap. if there is
/// a single value that is contained on both sides, that is true"). A
/// list is read by its items, one value standing as a list of one:
/// two lists overlap where they share an item. Two periods, or a
/// period and an instant, overlap where their spans share an
/// instant, each read through the calendar coercion as [`within`]
/// reads it (text as a period only beside a typed instant or
/// period). Any other two scalars overlap where one lies within the
/// other, which is equality. Null meets nothing, and so does the
/// empty list.
pub(crate) fn meets(a: &Value, b: &Value, scale: UnitScale) -> bool {
    match (a, b) {
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::List(xs), _) => xs.iter().any(|x| meets(x, b, scale)),
        (_, Value::List(ys)) => ys.iter().any(|y| meets(a, y, scale)),
        _ => {
            let typed = |v: &Value| matches!(v, Value::Period { .. } | Value::Instant { .. });
            if (typed(a) || typed(b))
                && let (Some(p), Some(q)) = (a.calendar_reading(), b.calendar_reading())
            {
                // the spans are half open: a month and the next
                // share no instant
                return p.start < q.end() && q.start < p.end();
            }
            within(a, b, scale) || within(b, a, scale)
        }
    }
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
///
/// Containment in the general sense (the user's ruling of
/// 2026-12-09, by lang's relay: "<<= is containment in a general
/// sense, "subset of" or "element of", depending on whether the left
/// side is a scalar or a list"; for 0.79, AS223): a LIST lies within
/// what every one of its items lies within, so two lists are subset
/// and superset, a list beside a period has each item inside it,
/// and the empty list lies within everything but null. A list with a
/// null among its items lies within nothing. Until then a list on
/// this side was looked for among the container's items as one
/// value, and a list as an ITEM of a list of lists has no spelling
/// of its own now.
pub(crate) fn within(a: &Value, b: &Value, scale: UnitScale) -> bool {
    if matches!(a, Value::Null) {
        return false;
    }
    if let Value::List(xs) = a {
        return !matches!(b, Value::Null) && xs.iter().all(|x| within(x, b, scale));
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
        // (two texts: a text holds itself alone, as any scalar,
        // and is read as a period only beside a typed instant or
        // period; spec: Containment)
        Value::Str(_) if matches!(a, Value::Str(_)) => value_eq(a, b, scale),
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
    // (a bytes value has no text to test: spec, Bytes)
    if matches!(v, Value::Null | Value::Bytes(_)) {
        return false;
    }
    let held = glob_match(segs, &v.to_string());
    // a star inside the quotes: the run's end tells of the pattern
    // where it held for no value (STAR_QUOTED)
    if segs
        .iter()
        .any(|s| matches!(s, PatSeg::Lit(l) if l.contains('*')))
    {
        crate::value::ambient::star_quoted(segs, held);
    }
    held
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
    // Two texts are equal when they are the same text, whatever
    // they write (spec: Relations; the user's ruling of 2026-11-29,
    // relayed by lang: "any interpretation of strings by default
    // will cause more harm than good ... compare as they are"). The
    // coercions below relate a text to a TYPED value and never one
    // text to another: `"5" = 5` and `"5.0" = 5` hold, `"5" = "5.0"`
    // does not. (Two texts met as the numbers, the quantities or
    // the spans they wrote: `"007" = "7"`, `"1.10" = "1.1"`,
    // `"5 km" = "5000 m"`.)
    if let (Value::Str(x), Value::Str(y)) = (a, b) {
        return x == y;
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
            // (said to a comparison that listens: UNLIKE_DIMENSIONS)
            match (a, b) {
                (Value::Quantity { base, .. }, _) => {
                    unlike_met(|| base.clone(), || BARE.to_string())
                }
                (_, Value::Quantity { base, .. }) => {
                    unlike_met(|| BARE.to_string(), || base.clone())
                }
                _ => {}
            }
            return false;
        }
        return match crate::value::quantital_pair_with(a, b, scale) {
            Some((x, y)) => x == y,
            None => false,
        };
    }
    // Two integer readings compare exactly (a 64-bit id is not a
    // double); any other numeric pair by magnitude. (A number
    // beside a text that writes one; two texts were decided above.)
    match (a.numeric_reading(), b.numeric_reading()) {
        (Some(Value::Int(x)), Some(Value::Int(y))) => return x == y,
        (Some(x), Some(y)) => return x.numeric() == y.numeric(),
        _ => {}
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        // two bytes values are equal when their octets are
        (Value::Bytes(x), Value::Bytes(y)) => x == y,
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

/// What an index's labels read as ([`EqIndex::kinds`]).
pub(crate) struct LabelKinds {
    pub(crate) numbers: bool,
    pub(crate) bases: Vec<String>,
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

    /// What the labels read as, asked once after they are gathered:
    /// whether numbers are among them, and the bases of those that
    /// are quantities. Each label is filed under keys that name its
    /// reading, so this is the keys' own word, numeric text among
    /// the numbers and unit text among the quantities, as `=` reads
    /// them.
    pub(crate) fn kinds(&self) -> LabelKinds {
        let mut kinds = LabelKinds {
            numbers: false,
            bases: Vec::new(),
        };
        for k in self.keyed.keys() {
            match k {
                EqKey::Number(_) => kinds.numbers = true,
                EqKey::Quantity(base, _) if !kinds.bases.contains(base) => {
                    kinds.bases.push(base.clone())
                }
                _ => {}
            }
        }
        // (a map's order is not the labels')
        kinds.bases.sort();
        kinds
    }

    /// What `key` and the labels are of, where a key that matched
    /// nothing could match none of them whatever its magnitude
    /// (`UNLIKE_DIMENSIONS`, the `correlate` command's keys; the
    /// user's ruling of 2026-11-28: "agreed"): a quantity where no
    /// label is of its base and the labels are of another or bare
    /// numbers; a bare number where the labels hold quantities and no
    /// number. `None` where a label of the key's own dimension stands
    /// there (the key is then unmatched by the data), and for a key
    /// that reads as neither.
    pub(crate) fn unlike_of(&self, kinds: &LabelKinds, key: &Value) -> Option<(String, String)> {
        // (no label reads as a number or a quantity, keys that are
        // names: no key is unlike them, and none is read again)
        if !kinds.numbers && kinds.bases.is_empty() {
            return None;
        }
        let keys = eq_keys(key, self.scale)?;
        let base = keys.iter().find_map(|k| match k {
            EqKey::Quantity(base, _) => Some(base.clone()),
            _ => None,
        });
        let number = keys.iter().any(|k| matches!(k, EqKey::Number(_)));
        match base {
            Some(base) if !kinds.bases.contains(&base) => match kinds.bases.first() {
                Some(other) => Some((base, other.clone())),
                None if kinds.numbers => Some((base, BARE.to_string())),
                None => None,
            },
            Some(_) => None,
            None if number && !kinds.numbers => kinds
                .bases
                .first()
                .map(|other| (BARE.to_string(), other.clone())),
            None => None,
        }
    }

    /// The first label that reads as `of`, a base or [`BARE`]: the
    /// one a warning shows beside the key.
    pub(crate) fn first_of(&self, of: &str) -> Option<&Value> {
        self.values.iter().find(|v| {
            eq_keys(v, self.scale).is_some_and(|keys| {
                keys.iter().any(|k| match k {
                    EqKey::Quantity(base, _) => base == of,
                    EqKey::Number(_) => of == BARE,
                    _ => false,
                })
            })
        })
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

pub(crate) fn value_cmp(a: &Value, b: &Value, scale: UnitScale) -> Option<Ordering> {
    if let Some(same) = foreign_in(a, b) {
        return same.then_some(Ordering::Equal);
    }
    // Two texts order as texts, whatever they write: `"10" < "9"`
    // (spec: Relations; [`value_eq`]).
    if let (Value::Str(x), Value::Str(y)) = (a, b) {
        return Some(x.cmp(y));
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
    match (a.numeric_reading(), b.numeric_reading()) {
        (Some(Value::Int(x)), Some(Value::Int(y))) => Some(x.cmp(&y)),
        (Some(x), Some(y)) => x.numeric()?.partial_cmp(&y.numeric()?),
        _ => None,
    }
}
