//! The operand evaluator: a value expression at a thread, generic
//! over the host. Every arm that is a value computes here; the arms
//! that name a node (a relative path, a context reach, the arrived
//! edges, the peers as nodes) ask the host.
use crate::pipeline::*;
use crate::syntax::ast::{IndexSpec, RowItem, RowKey};

/// The most values one expression may fork: the members of a range,
/// or the direct product of two forking operands. Each is a thread,
/// and a count read from the query sized the allocation with no
/// bound (`= (1..300000) + (1..300000) @| count` aborted the
/// process). Reaching it is a refusal, as every bound's is.
pub const MAX_FORK: usize = 10_000_000;

/// The refusal of a direct product past [`MAX_FORK`], if it is.
fn product_past_bound(left: usize, right: usize) -> Option<String> {
    match left.checked_mul(right) {
        Some(n) if n <= MAX_FORK => None,
        _ => Some(format!(
            "the product of {left} and {right} values is past the {MAX_FORK} one expression may fork"
        )),
    }
}

/// Evaluate an operand against `node` to a list of values (a
/// projection may yield several; a structural path yields one marker
/// per selected node).
pub(crate) fn eval_operand<H: Host>(
    host: &H,
    ext: &H::Ext,
    operand: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Vec<Value> {
    // A chain written flat, `1 + 1 + …`, is a tree as deep as it is
    // long, and this function's frame is large: 2,200 terms overflowed
    // the stack of a release build and 150 that of a debug one (the
    // code review of 2026-11-10). The stack grows into a heap segment
    // where it runs short; where it cannot be measured (wasm) the
    // evaluation runs in place.
    stacker::maybe_grow(1024 * 1024, 16 * 1024 * 1024, || {
        eval_operand_in(host, ext, operand, trace, scope)
    })
}

thread_local! {
    /// The operand whose evaluation [`eval_held_part`] has just
    /// asked for, which goes on to the arms that evaluate it.
    static HELD_NOW: std::cell::Cell<*const Operand> =
        const { std::cell::Cell::new(std::ptr::null()) };
}

/// Whether the evaluation of `operand`, a field or an item read, is
/// to go by [`eval_held_part`]: in a run that tracks its values'
/// origins, and not in the evaluation that function itself makes.
fn asks_held_part(operand: &Operand) -> bool {
    crate::thread::prov::tracking()
        && HELD_NOW.with(|held| held.replace(std::ptr::null())) != std::ptr::from_ref(operand)
}

/// A field or an item read back from a value the thread holds, in a
/// run that tracks: the part's own origins (spec: Provenance of a
/// Value, "a record keeps one part per field and a list one per
/// item"). The read of the whole notes the whole, and is set aside
/// for the part's. Until 0.78 this held for a field of a pushed
/// record and nowhere else, so `@(a; b) | $_[1]` answered the origins
/// of both items (lang's finding S8).
///
/// It is asked from the evaluator's own arm for these two kinds of
/// operand, so that an operand of any other kind, and every operand
/// of a run that does not track, is evaluated as before 0.78 (the
/// user's word of 2026-12-07: a run that asks for no provenance pays
/// nothing). The question first stood in [`eval_operand`], the one
/// line every operand goes through, which then no longer fell into
/// its callers: a predicate that reads nothing cost 84 instructions
/// a row more than in 0.77.0.
///
/// In a run that does not track there are no origins to tell apart,
/// and the mark of a withheld property flows from the read of the
/// whole as it does here.
#[inline(never)]
fn eval_held_part<H: Host>(
    host: &H,
    ext: &H::Ext,
    operand: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Vec<Value> {
    let part = held_prov(operand, &scope);
    // (the evaluation below is this operand's own: it goes on to the
    // arms that evaluate it)
    HELD_NOW.with(|held| held.set(std::ptr::from_ref(operand)));
    let Some(part) = part else {
        return eval_operand_in(host, ext, operand, trace, scope);
    };
    let (values, read) = capture(|| eval_operand_in(host, ext, operand, trace, scope));
    note_all(&part.origins);
    if read.omitted {
        note_omitted();
    }
    values
}

/// One value of an operand ([`operand_value`]) with its provenance
/// TREE: the origins it read, and, where the value is a record or a
/// list whose fields or items are known apart, a part for each. A
/// read of a value the thread holds answers that value's own tree
/// ([`held_prov`]), a record or a list constructor the tree it
/// built, and anything else its origins with no parts. What the
/// operand read is the caller's to note where a frame above listens:
/// a push, a record's field and the value command ask here, and each
/// keeps the tree with the value. Until 0.78 they kept the origins
/// alone, so a record pushed, a list built at an expression's head
/// or a record inside a record answered the whole's origins for
/// every field and item (lang's findings S8 and S9).
pub(crate) fn operand_tree<H: Host>(
    host: &H,
    ext: &H::Ext,
    expr: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> (Value, Prov) {
    let before = with_run(|s| s.built.take());
    let (value, read) = capture(|| operand_value(host, ext, expr, trace, scope));
    let built = with_run(|s| std::mem::replace(&mut s.built, before));
    (value, tree_of(expr, &scope, built, read))
}

/// The tree of the one value `expr` answered: the value's own where
/// the operand read a value the thread holds, the constructor's
/// where it built one (`built`, what was handed over while the
/// operand was evaluated), else what it read, with no parts.
pub(crate) fn tree_of<X: Attachment>(
    expr: &Operand,
    scope: &Scope<'_, X>,
    built: Option<(usize, Prov)>,
    read: Origins,
) -> Prov {
    let omitted = read.omitted;
    let mut tree = match (held_prov(expr, scope), built) {
        (Some(held), _) => held,
        (None, Some((of, built))) if of == built_through(expr) => built,
        _ => Prov::leaf(read),
    };
    tree.origins.omitted |= omitted;
    tree
}

/// The mark of the operand whose tree `expr` keeps: its own, or
/// that of the operand under a reading that keeps the value's shape.
/// A type, a unit or an offset on a read answers a list item by
/// item and a value as one, so the parts of what was read are the
/// parts of the reading (`(::year<int> | max)` in a fold's record:
/// the list of the members' years keeps a part a member through the
/// cast).
fn built_through(expr: &Operand) -> usize {
    match expr {
        Operand::Typed { inner, .. }
        | Operand::InType { inner, .. }
        | Operand::InUnit { inner, .. }
        | Operand::InOffset { inner, .. } => built_through(inner),
        other => built_by(other),
    }
}

/// The mark of the operand that built a value, for
/// [`RunState::built`](crate::pipeline::run::RunState::built).
fn built_by(expr: &Operand) -> usize {
    std::ptr::from_ref(expr) as usize
}

/// A constructor hands over the tree of the value it built.
fn hand_tree(expr: &Operand, tree: Prov) {
    with_run(|s| s.built = Some((built_by(expr), tree)));
}

/// The provenance tree of an operand that only READS a value the
/// thread holds: the topic, a regula, a field of a record among
/// them, an item of a list among them by a written ordinal, to any
/// depth (`$.r:author:name`, `$_[2]`, `$.rows[1]:title`). The tree,
/// so that what is read keeps the parts of its own fields and items.
/// `None` for an operand that computes, and where the value's
/// provenance has no part for the field or the item (a value made
/// whole, whose origins are the whole's).
pub(crate) fn held_prov<X: Attachment>(operand: &Operand, scope: &Scope<'_, X>) -> Option<Prov> {
    match operand {
        Operand::Topic | Operand::Seed => scope.topic.and(scope.prov).cloned(),
        Operand::Recall(r) => Some(recall_prov(scope.register, r)),
        // The bare `:name` under a row in reach is that row's cell,
        // whatever the topic, as the evaluator's arm reads it.
        Operand::Field {
            base,
            name,
            bare: true,
        } if matches!(**base, Operand::Topic)
            && !matches!(scope.topic, Some(Value::Record(_) | Value::List(_)))
            && let Some(part) = crate::pipeline::run::cell_part(name) =>
        {
            Some(part)
        }
        Operand::Field { base, name, .. } => {
            let whole = held_prov(base, scope)?;
            // A field read on a table, or on a list of records, is
            // the column: a list with a part a row, the row's own
            // part for the field. (It answered every row of the
            // table, whole; the user's ruling of 2026-11-28, "a pick
            // keeps its own origins", lang's finding P2.) The topic
            // is asked where it is at hand: a record may name a
            // field as an item's index is written.
            if whole.parts.is_list()
                && !(matches!(**base, Operand::Topic)
                    && matches!(scope.topic, Some(Value::Record(_))))
                && let Some(column) = whole.column(name)
            {
                return Some(column);
            }
            if let Some(part) = whole.parts.get(name) {
                return Some(part);
            }
            // A row read whole is one value with one origin, every
            // property of its node: a field of it is the node's
            // property of that name.
            if let ([row], 0, true) = (
                whole.origins.known.as_slice(),
                whole.origins.more,
                whole.parts.is_empty(),
            ) && row.field.is_all()
            {
                return Some(Prov::read(row.position, row.command, Field::of(name)));
            }
            // A field of a part that keeps no parts of its own (an
            // item of a list, read for a field it does not tell
            // apart) answers that item's origins, and no more of the
            // list's.
            matches!(**base, Operand::Index { .. } | Operand::Field { .. }).then(|| whole.flat())
        }
        Operand::Index {
            base,
            rows: IndexSpec::At(n),
            cols: None,
        } => {
            let whole = held_prov(base, scope)?;
            // (a list's parts are keyed by the decimal index, from
            // zero, one an item: the count of them is the list's
            // length, which a negative ordinal counts back from)
            whole
                .parts
                .item(crate::pipeline::resolve_pos(*n, whole.parts.len())?)
        }
        _ => None,
    }
}

/// A position's read, `$$_…`, `$$__…` or `$$0…`, at the node `ext`:
/// the operand evaluated there. Its metadata read, `$$_:::key`, is
/// the NODE's whatever the topic (the user's ruling of 2026-11-26):
/// on a record or a table the bare `:::key` reads the value's
/// descriptors, and the position is the spelling that reaches the
/// node's own, as `$$_:name` reaches its name. (It went through the
/// bare read, and answered null once the topic was a record.)
fn read_at_position<H: Host>(
    host: &H,
    ext: &H::Ext,
    inner: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Vec<Value> {
    match inner {
        Operand::Rel {
            steps,
            projection: projection @ Some(Projection::AdapterMeta(_)),
            anchor: anchor @ Anchor::Current,
        } if steps.is_empty() => crate::pipeline::run::out_of_row_reach(|| {
            host.rel(ext, steps, anchor, projection.as_ref(), trace, scope)
        }),
        _ => eval_operand(host, ext, inner, trace, scope),
    }
}

fn eval_operand_in<H: Host>(
    host: &H,
    ext: &H::Ext,
    operand: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Vec<Value> {
    match operand {
        // a quarq that spells a projector answers the projector
        // (spec: Quarqs); any other literal is itself
        Operand::Lit(Value::Quarq(q)) if q.projector.is_some() => {
            vec![q.projector.as_deref().cloned().expect("checked")]
        }
        // a quarq template fills where it is evaluated: once per
        // thread, in this scope (design paper: the quasiquote)
        Operand::Lit(Value::Quarq(q)) if q.is_template() => {
            vec![crate::pipeline::template::fill_template(
                host, ext, q, trace, scope,
            )]
        }
        Operand::Lit(v) => vec![v.clone()],
        // an expansion outside a template never evaluates: the
        // parser refuses it, the fill replaces it
        Operand::Hole(h) => {
            record_refusal(format!(
                "expansion '${{{}}}' stands outside a quarq template",
                h.text
            ));
            vec![Value::Null]
        }
        // A pattern literal is not a value: the grammar admits it
        // only as a comparison's right operand, where the Compare
        // arm intercepts it before operand evaluation.
        Operand::Pattern(_) => Vec::new(),
        // The switch: scrutinee once, arms in order, first hit
        // wins, only the taken branch evaluates. A regex arm tests
        // like `==`; a value arm compares by the standard equality.
        Operand::Match {
            scrutinee,
            arms,
            other,
        } => {
            // (the subject's reads are no origins of the answer, and
            // are what a pattern arm's groups were cut from)
            let (subject, subject_read) =
                capture(|| operand_scalar(host, ext, scrutinee, trace, scope));
            if matches!(subject, Value::Bool(_)) {
                record_refusal(
                    "the switch compares a VALUE, and its scrutinee is a boolean: \
                     the plain conditional is '(cond ? a : b)'"
                        .to_string(),
                );
                return vec![Value::Null];
            }
            for (test, regex, result) in arms {
                // A pattern arm that matches binds its groups for its
                // own result (ruling 2026-11-10): in
                // `(x ?= (/re(\d+)/) ? $1 : else)` the `$1` reads this
                // arm's match. The scope is the result's alone: the
                // thread's captures stay as they were, and the next
                // arm and the else see none of these.
                let mut groups: Option<Captured> = None;
                let hit = discard(|| {
                    if *regex {
                        let pat = operand_scalar(host, ext, test, trace, scope);
                        let hit = regex_test(&subject, &pat, true);
                        if hit {
                            groups = compiled_regex(&pat.to_string())
                                .filter(|re| re.captures_len() > 1)
                                .and_then(|re| {
                                    let text = subject.to_string();
                                    re.captures(&text).map(|caps| {
                                        let numbered = caps
                                            .iter()
                                            .skip(1)
                                            .map(|g| {
                                                g.map_or(String::new(), |m| m.as_str().to_string())
                                            })
                                            .collect();
                                        let named = re
                                            .capture_names()
                                            .enumerate()
                                            .filter_map(|(i, n)| {
                                                n.map(|n| {
                                                    let text =
                                                        caps.get(i).map_or(String::new(), |m| {
                                                            m.as_str().to_string()
                                                        });
                                                    (n.to_string(), text)
                                                })
                                            })
                                            .collect();
                                        (numbered, named, captured_from(&subject_read))
                                    })
                                });
                        }
                        hit
                    } else {
                        let t = operand_scalar(host, ext, test, trace, scope);
                        value_eq(&subject, &t, &|e| host.scale_of(e))
                    }
                });
                if hit {
                    return match groups.map(std::sync::Arc::new) {
                        Some(held) => {
                            let arm = Scope {
                                captured: Some(&held),
                                ..scope
                            };
                            eval_operand(host, ext, result, trace, arm)
                        }
                        None => eval_operand(host, ext, result, trace, scope),
                    };
                }
            }
            eval_operand(host, ext, other, trace, scope)
        }
        // `now()` — the invocation instant, bound by the runner
        // before evaluation (never a clock read here); displayed
        // as UTC. Null when the runner bound none.
        Operand::Now => vec![
            run_option(|o| o.now)
                .map(|(secs, nanos)| Value::Instant {
                    secs,
                    nanos,
                    offset_min: Some(0),
                    calendar: Default::default(),
                })
                .unwrap_or(Value::Null),
        ],
        // Thread-scope operands: a register recall and the topic.
        Operand::Recall(r) => {
            note_all(&recall_origins(scope.register, r));
            vec![crate::pipeline::register::recall_in(
                scope.register,
                r,
                scope.in_whole_body(),
            )]
        }
        // The seed outside a pipe head reads as the topic.
        Operand::Topic | Operand::Seed => {
            if let Some(p) = scope.prov {
                note_all(&p.origins);
            }
            // Inside the predicate of a path evaluated from a value
            // context (`%(lemma = (^//entry[//inflection:: = $_]
            // ::lemma))`), the predicate's own scope has no topic:
            // `$_` is the enclosing thread's, carried across.
            // On a node of a reflected query (the expansion arbor,
            // a .quarb file) the topic of a node thread is the node
            // itself, as the quarq of its form (design paper: a
            // reflected node reads as the quarq of its subtree) —
            // `$_ ++! %(…)`, `syntax:node($_; …)`, `… ?? $_`.
            // (The topic carried across is the PREDICATE's: its scope
            // has no thread, which a scope with no provenance marks,
            // as [`Scope::context`] goes by. A thread that stands on a
            // node with nothing projected has no topic, and "a command
            // that reads the topic reads null there": it took the
            // carried one too, so in `[(^/rows/*[1] | $_) = 2]` the
            // inner thread read the topic of the thread outside the
            // predicate, where the same tail outside a predicate
            // reads null. The review of 2026-12-17, evaluation W6,
            // read by lang on 2026-12-18.)
            vec![
                scope
                    .topic
                    .cloned()
                    .or_else(|| {
                        scope
                            .prov
                            .is_none()
                            .then(|| with_run(|s| s.enclosing_topic.last().cloned()))
                            .flatten()
                    })
                    .or_else(|| host.node_form(ext).map(Value::quarq_form))
                    .unwrap_or(Value::Null),
            ]
        }
        // `base:name` — a record's field; null on a non-record. A
        // field of a recalled record keeps that field's origins.
        // A field or an item read back from a held value, in a run
        // that tracks: the part's own origins.
        Operand::Field { .. } | Operand::Index { .. } if asks_held_part(operand) => {
            eval_held_part(host, ext, operand, trace, scope)
        }
        // `%+:year` where no match has bound a group: null, and told
        // when the run ends under the capture as written
        // (UNBOUND_CAPTURE). The empty record lacks every field, and
        // the word of a field no record has is not said beside it.
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::NamedCaptures)
                && scope.captures().is_empty()
                && scope.named().is_empty()
                && crate::pipeline::run::enclosing_captures(|c| {
                    c.is_none_or(|(numbered, named, _)| numbered.is_empty() && named.is_empty())
                }) =>
        {
            crate::value::ambient::unbound_capture(&format!(
                "%+:{}",
                crate::syntax::unparse::name_text(name)
            ));
            vec![Value::Null]
        }
        Operand::Field { base, name, .. } if matches!(base.as_ref(), Operand::Recall(_)) => {
            let Operand::Recall(r) = base.as_ref() else {
                unreachable!()
            };
            note_all(&recall_field_origins(scope.register, r, name));
            vec![match recall(scope.register, r) {
                Value::Record(fields) => crate::value::ambient::read_field(&fields, name)
                    .cloned()
                    .unwrap_or(Value::Null),
                // a table's column as the table answers it (the
                // record keyed by the labels on an indexed table); a
                // quarq's own core field (`$.f:unq`)
                t @ (Value::Table(_) | Value::Quarq(_)) => {
                    crate::pipeline::commands::record_field(t, name)
                }
                // A core field read through the node the regula
                // holds, `$.m:path`, `$.m:name` (spec: Node
                // references, "a property or a core field read on a
                // reference reads the node it names"), as `$.m |
                // :path` and `$.m::title` read it. It answered null
                // without a word (the finding IM18 of 2026-12-08,
                // a defect by the spec's text). A key that is no
                // core field is refused as `$.m | :nokey` is (the
                // user's ruling AS175 of 2026-12-16; it answered null
                // without a word).
                v @ (Value::Node(_) | Value::List(_))
                    if !crate::graph::navigate::ref_nodes(&v).is_empty() =>
                {
                    through(host, &v, &Projection::CoreMeta(name.clone()))
                }
                // Any other value as the field read after a pipe
                // reads it (spec: Field reads by topic, "on a list it
                // reads the field of each item as a list"): a list
                // of records item by item, and a scalar has no
                // field, which is told. (A list fell here to the
                // scalar's arm and answered null with no word: `$.l:n`
                // was null where `$.l | :n` is `@(1; 2)`. The review
                // of 2026-12-17, evaluation W1.)
                other => crate::pipeline::commands::record_field(other, name),
            }]
        }
        // A shaped key on a thread that stands on a node with nothing
        // projected (`/x | :%provenance`, `| $_:%origin`, `| %(from =
        // :%provenance)`): the node is its own origin, at command 0
        // (spec: Provenance of a Value), so the key answers as it
        // does glued to the path. Until 0.77 the topic's origins,
        // which a node thread has none of, answered the all-null
        // record, null and the empty list, without a word (lang's
        // finding of 2026-12-04).
        Operand::ValueMeta { base, key }
            if matches!(**base, Operand::Topic | Operand::Seed)
                && scope.topic.is_none()
                && with_run(|s| s.enclosing_topic.last().is_none()) =>
        {
            note(host.origin_at(ext).position);
            vec![host.project(ext, &Projection::CoreMeta(key.clone()))]
        }
        // `:@name`, `base:@name` — the LIST read of a field (spec:
        // The Table, "List columns"): a list column's cell on a row
        // of a table, the column on the table, the list a record's
        // field holds. The key is written as a value's layers are
        // (`:@provenance`, `:@origin`), which keep their own reading:
        // no list column bears either name. On a row the cell is
        // the row's, under a row in reach or the row itself the
        // topic, and a column of single values is refused, naming
        // the read without the sigil.
        Operand::ValueMeta { base, key }
            if let Some(name) = crate::syntax::ast::list_read_key(key) =>
        {
            if matches!(**base, Operand::Topic | Operand::Seed) {
                let in_reach = match scope.topic {
                    Some(Value::Record(_) | Value::List(_)) => None,
                    _ => row_field(name),
                };
                let cell = match in_reach {
                    Some(Ok(v)) => {
                        crate::pipeline::run::note_cell(name);
                        Some(v)
                    }
                    Some(Err(columns)) => {
                        record_refusal(format!(
                            "no column '{name}' (the columns: {})",
                            columns.join(", ")
                        ));
                        return vec![Value::Null];
                    }
                    None => match scope.topic {
                        Some(Value::Record(r))
                            if crate::pipeline::run::row_column(scope.topic, name) =>
                        {
                            r.get(name).cloned()
                        }
                        Some(Value::Record(r))
                            if r.get(name).is_none()
                                && let Some(why) =
                                    crate::pipeline::run::missing_row_column(r, name) =>
                        {
                            record_refusal(why);
                            return vec![Value::Null];
                        }
                        _ => None,
                    },
                };
                if let Some(cell) = cell {
                    // (a table that holds no structure tells no
                    // kinds: there a cell that is not null is a
                    // single value)
                    let single = match crate::pipeline::run::row_kind(name) {
                        Some(kind) => kind == Some(false),
                        None => !matches!(cell, Value::List(_) | Value::Null),
                    };
                    return vec![match single {
                        true => {
                            record_refusal(crate::pipeline::run::single_column_read_as_list(name));
                            Value::Null
                        }
                        false => cell,
                    }];
                }
            }
            eval_operand(host, ext, base, trace, scope)
                .into_iter()
                .map(|v| crate::pipeline::commands::list_field(v, name))
                .collect()
        }
        // `value:key` — the value's provenance over the origins it
        // was read from; the answer's own origins are those.
        Operand::ValueMeta { base, key } => {
            let (_, o) = capture(|| eval_operand(host, ext, base, trace, scope));
            note_all(&o);
            vec![host.origins_meta(&o, key).unwrap_or(Value::Null)]
        }
        // A field read on a list of records reads each: a list of
        // records projects to the records' values, so `(@_:n) @| sum`
        // sums a field over the members.
        // A leading `:name` on a thread (spec: Field Projections,
        // draft 164), by the topic: a RECORD → its field, null when
        // absent; a LIST → the field of each item as a list (node
        // items their core field); the NODE (no value topic) → the
        // core field, an unknown key refused; any OTHER value (text,
        // number, null, …) → the POSITION's core field, since the
        // thread still stands at a node, a key that is no core
        // field answering null without a refusal (`| :name |
        // indent(:depth - 1)`, `bibref(cmos) | :genus`); a QUARQ
        // answers its own core field first (`:unq`, the canonical
        // text `--expand` prints).
        // Under a row in reach (ruling 2026-11-05: a table projector's
        // expression item, `map`'s body over a table) the bare `:name`
        // is the row's cell in that column, whatever the topic — the
        // table the item stands on, the cell being mapped; `$_:name`
        // written out keeps the topic's reading. A thread of its own
        // record or list (`($_ | sort_by(:Age))`) reads that, as
        // ever. A name no column carries is refused naming them.
        Operand::Field {
            base,
            name,
            bare: true,
        } if matches!(**base, Operand::Topic)
            && !matches!(scope.topic, Some(Value::Record(_) | Value::List(_)))
            && let Some(read) = row_field(name) =>
        {
            vec![match read {
                // a list column's cell is read with the list sigil
                Ok(_)
                    if crate::pipeline::run::lists_in_reach()
                        && crate::pipeline::run::row_kind(name) == Some(Some(true)) =>
                {
                    record_refusal(crate::pipeline::run::list_column_read_plain(name));
                    Value::Null
                }
                Ok(v) => v,
                Err(columns) => {
                    record_refusal(format!(
                        "no column '{name}' (the columns: {})",
                        columns.join(", ")
                    ));
                    Value::Null
                }
            }]
        }
        // The row itself as the topic (a table's row predicate, a
        // keyed command's key, `--of=` read on a table's rows: the row
        // stands as the cursor record): a name no column carries is
        // refused naming them, as under a row in reach (ruling
        // 2026-11-11). Any other record's missing field is null.
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::Topic)
                && let Some(Value::Record(r)) = scope.topic
                && r.get(name).is_none()
                && let Some(why) = crate::pipeline::run::missing_row_column(r, name) =>
        {
            record_refusal(why);
            vec![Value::Null]
        }
        // ... and a list column's cell is read with the list sigil
        // (spec: The Table, "List columns")
        Operand::Field { base, name, .. }
            if crate::pipeline::run::lists_in_reach()
                && matches!(**base, Operand::Topic)
                && matches!(scope.topic, Some(Value::Record(_)))
                && crate::pipeline::run::row_column(scope.topic, name)
                && crate::pipeline::run::row_kind(name) == Some(Some(true)) =>
        {
            record_refusal(crate::pipeline::run::list_column_read_plain(name));
            vec![Value::Null]
        }
        // `:name` with a node reference as the topic reads the node the
        // reference names (`map(:name)` over a route); an unknown
        // field is refused there as on a path (finding 2026-11-05:
        // `$$_:%(:Age)` answered null where `/row:%(:Age)` refused)
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::Topic)
                && scope.topic.is_some_and(|t| matches!(t, Value::Node(_))) =>
        {
            let topic = scope.topic.cloned().unwrap_or(Value::Null);
            vec![through(host, &topic, &Projection::CoreMeta(name.clone()))]
        }
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::Topic) && scope.topic.is_none() =>
        {
            note(host.origin_at(ext).position);
            vec![core_field_here(host, ext, name)]
        }
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::Topic)
                && !matches!(
                    scope.topic,
                    Some(Value::Record(_) | Value::List(_) | Value::Table(_))
                ) =>
        {
            let own = scope.topic.and_then(|t| match t {
                Value::Quarq(q) => q.core_field(name),
                _ => None,
            });
            if let Some(v) = own {
                vec![v]
            } else if crate::graph::navigate::CORE_FIELDS.contains(&name.as_str()) {
                // (a core field's name reads the node the thread
                // stands on, whatever its topic: no read of the
                // topic, and nothing to tell of it)
                note(host.origin_at(ext).position);
                vec![core_field_here(host, ext, name)]
            } else {
                // a scalar topic read for a field it cannot hold:
                // null, and told when the run ends (NOT_A_RECORD)
                if let Some(topic) = scope.topic {
                    crate::value::ambient::field_of_no_record(name, topic);
                }
                vec![Value::Null]
            }
        }
        // `#.:name` — a column of the context's table: the snapshot's,
        // copied out of the table once and kept beside it, so the
        // item `#.:x[$THREAD]` is one lookup. (Only a column that is
        // there is kept: a name the table lacks is told at each read.)
        Operand::Field { base, name, .. }
            if let Operand::Matrix { node, full } = **base
                && let Some(peers) = scope.context() =>
        {
            let slot = crate::pipeline::matrix_slot(node, full);
            if let Some(kept) = peers.column(slot, name) {
                return vec![kept];
            }
            let read: Vec<Value> = matrix(scope, node, full)
                .into_iter()
                .map(|v| record_field(v, name))
                .collect();
            if let [column @ Value::List(_)] = read.as_slice() {
                peers.keep_column(slot, name, column);
            }
            read
        }
        // A field of the topic, where the topic is a record that
        // keeps a part per field: the read notes that field's
        // origins and no other's (spec: Provenance of a Value, "a
        // record keeps one part per field"). Until 0.78 it noted
        // the whole record's, so a literal field answered the
        // sources of the fields beside it (lang's findings S6 and
        // S8).
        Operand::Field { base, name, .. }
            if matches!(**base, Operand::Topic)
                && matches!(scope.topic, Some(Value::Record(_)))
                && scope.prov.is_some_and(|p| !p.parts.is_empty()) =>
        {
            let p = scope.prov.expect("checked above");
            match p.parts.iter().find(|(k, _)| k == name) {
                Some((_, part)) => note_all(&part.origins),
                // A field the record lacks: the null is computed
                // from the record and keeps its origins, the union
                // of its parts ("What is computed from a value that
                // has origins keeps them"), as a property a node
                // lacks notes its node. (The first cut of this arm
                // noted nothing there; lang's reading of
                // 2026-12-05.)
                None => note_all(&p.origins),
            }
            let topic = scope.topic.cloned().unwrap_or(Value::Null);
            vec![record_field(topic, name)]
        }
        Operand::Field { base, name, .. } => eval_operand(host, ext, base, trace, scope)
            .into_iter()
            .map(|v| match &v {
                // a core field read through the node a value names;
                // an unknown field is refused as it is on a path,
                // naming the core fields (finding 2026-11-05: glued to
                // a reference, `:Age` answered null where the path
                // form refused)
                Value::Node(_) | Value::List(_)
                    if !crate::graph::navigate::ref_nodes(&v).is_empty() =>
                {
                    through(host, &v, &Projection::CoreMeta(name.clone()))
                }
                _ => record_field(v, name),
            })
            .collect(),
        Operand::Through { base, projection } => eval_operand(host, ext, base, trace, scope)
            .into_iter()
            .map(|v| through(host, &v, projection))
            .collect(),
        // `t[[x]]`, `t[[x; y]]`, `t[[a..b]]`, `r[[k]]` — the lookup by
        // label (spec: Indexing a Value, draft 166)
        Operand::LabelIndex { base, labels } => {
            let specs: Vec<LabelSpec> = labels
                .iter()
                .flat_map(|l| match l {
                    Operand::Range {
                        from: Some(from),
                        to: Some(to),
                        step: None,
                    } => vec![LabelSpec::Range(
                        operand_value(host, ext, from, trace, scope),
                        operand_value(host, ext, to, trace, scope),
                    )],
                    other => match operand_value(host, ext, other, trace, scope) {
                        Value::List(items) => vec![LabelSpec::Many(items.to_vec())],
                        v => vec![LabelSpec::One(v)],
                    },
                })
                .collect();
            eval_operand(host, ext, base, trace, scope)
                .into_iter()
                .map(|v| match label_lookup(v, &specs, &|e| host.scale_of(e)) {
                    Ok(v) => v,
                    Err(why) => {
                        crate::pipeline::record_refusal(why);
                        Value::Null
                    }
                })
                .collect()
        }
        // `v:@(…)`, `v:%(…)`, `t:#(…)`, `v:(…)`, `v:$.proj` — the
        // projection operator (spec: The Projection Operator): the
        // shape read on each value (or node) of the base, every
        // projector in it replaced by its reading there.
        // `v&$.f`, `v&$.f!`, `v&$.f!!` — the glued recall: the pipe
        // form `v | &$.f` as one operand (spec: Quarqs, the held
        // quarq's recalls)
        Operand::Apply { base, reg, shot } => {
            let command = match shot {
                Some(shot) => Command::SpliceAs {
                    reg: reg.clone(),
                    shot: *shot,
                },
                None => Command::Splice(reg.clone()),
            };
            let piped = Operand::Piped {
                expr: base.clone(),
                commands: vec![command],
            };
            eval_operand(host, ext, &piped, trace, scope)
        }
        // The reads glued to what a path projects, where the path is
        // an operand: each node the path reaches is a thread of its
        // own, standing there, its topic what it projects, and the
        // reads are run on it as the same reads over a pipe (spec:
        // Indexing a Value). One answer a node, as the path alone.
        Operand::RelRead { rel, reads } => {
            let Operand::Rel {
                steps,
                projection,
                anchor,
            } = rel.as_ref()
            else {
                return eval_operand(host, ext, rel, trace, scope);
            };
            let reached = crate::pipeline::run::out_of_row_reach(|| {
                host.rel_threads(ext, steps, anchor, projection.as_ref(), trace, scope)
            });
            let read = Operand::Piped {
                expr: Box::new(Operand::Topic),
                commands: reads.clone(),
            };
            let mut out = Vec::new();
            for (at, topic, _) in &reached {
                let on_it = Scope {
                    topic: topic.as_ref(),
                    prov: None,
                    members: &[],
                    ..scope
                };
                out.extend(eval_operand(host, at, &read, trace, on_it));
            }
            out
        }
        Operand::Projected { base, shape } => {
            use crate::syntax::ast::ProjShape;
            // the probes: a path's nodes (each with its projection,
            // if any, as the topic), else each value of the base on
            // the standing node
            let probes: Vec<(H::Ext, Option<Value>)> = match base.as_ref() {
                Operand::Rel {
                    steps,
                    projection,
                    anchor,
                } => crate::pipeline::run::out_of_row_reach(|| {
                    host.rel_threads(ext, steps, anchor, projection.as_ref(), trace, scope)
                })
                .into_iter()
                .map(|(x, topic, _)| (x, topic))
                .collect(),
                other => {
                    // The pipe form on a thread that stands at a
                    // node and carries no value (`/books/* |
                    // %(:title)`): the node is the probe and the
                    // items read on it, so a key that is no core
                    // field is refused as `| :title` and `%(t =
                    // :title)` are (ruling 2026-11-21). The probe had
                    // carried the thread's missing value as a null
                    // topic, and a field read on a value that is no
                    // record answers null for an unknown key without
                    // a word.
                    let at_node = matches!(other, Operand::Topic) && scope.topic.is_none();
                    eval_operand(host, ext, other, trace, scope)
                        .into_iter()
                        .map(|v| match v {
                            Value::Null if at_node => (ext.clone(), None),
                            v => (ext.clone(), Some(v)),
                        })
                        .collect()
                }
            };
            // The tree of the base where it is one value the thread
            // holds (the topic, a regula, a field or an item of one):
            // a projector over it keeps each field's own part, where
            // every field answered the whole record's origins (lang's
            // finding P3 of 2026-12-07). A path's nodes have none,
            // and the items read on them note their own reads.
            let base_tree: Option<Prov> = (crate::thread::prov::tracking()
                && probes.len() == 1
                && !matches!(base.as_ref(), Operand::Rel { .. }))
            .then(|| held_prov(base, &scope))
            .flatten();
            let mut out = Vec::new();
            for (x, topic) in &probes {
                let pscope = Scope {
                    topic: topic.as_ref(),
                    prov: base_tree.as_ref(),
                    members: &[],
                    ..scope
                };
                let read =
                    |ladder: u8, key: &str| read_projection(host, x, ladder, key, trace, pscope);
                match shape {
                    // a key held after two or three colons: the
                    // property, or the adapter's metadata, of that
                    // name on the node (the user's ruling of
                    // 2026-11-29: "fill the gaps, including the
                    // computed key (e.g. :(1 + 1) becomes :2)")
                    ProjShape::Key { level, key } => {
                        for value in eval_operand(host, x, key, trace, pscope) {
                            out.push(match held_key(&value) {
                                Some(k) => read(*level, &k),
                                None => {
                                    crate::pipeline::record_refusal(format!(
                                        "what is held after '{}' is the key, a text or a number, \
                                         and this is {}",
                                        if *level == 2 { "::" } else { ":::" },
                                        crate::stdlib::kind_of(&value)
                                    ));
                                    Value::Null
                                }
                            });
                        }
                    }
                    ProjShape::Value(v) => {
                        // a record shape builds its fields on the
                        // probe itself (a node reads its core fields
                        // there), not in a thread of its own that would take
                        // the enclosing topic; on a list of records
                        // it reads each item (ruling 2026-11-01)
                        let values = match v.as_ref() {
                            Operand::Piped { expr, commands }
                                if matches!(**expr, Operand::Topic)
                                    && let [Command::Func(call)] = commands.as_slice()
                                    && matches!(call.name.as_str(), "rec" | "record") =>
                            {
                                let tracked = crate::thread::prov::tracking();
                                let build = |pscope: Scope<'_, H::Ext>| match record_build(
                                    &call.args, host, x, trace, pscope,
                                ) {
                                    Ok((r, provs)) => {
                                        let tree = tracked.then(|| {
                                            Prov::record(
                                                r.iter()
                                                    .map(|(k, _)| k.clone())
                                                    .zip(provs)
                                                    .collect(),
                                            )
                                        });
                                        (Value::Record(r), tree)
                                    }
                                    Err(why) => {
                                        crate::pipeline::record_refusal(why);
                                        (Value::Null, None)
                                    }
                                };
                                match topic {
                                    Some(Value::List(items))
                                        if !items.is_empty()
                                            && items
                                                .iter()
                                                .all(|i| matches!(i, Value::Record(_))) =>
                                    {
                                        // (each item under its own
                                        // part of the list's tree, and
                                        // the list of the records built
                                        // a part an item)
                                        let mut trees: Vec<Prov> = Vec::new();
                                        let built: Vec<Value> = items
                                            .iter()
                                            .enumerate()
                                            .map(|(i, item)| {
                                                let part = base_tree.as_ref().map(|t| t.item(i));
                                                let (value, tree) = build(Scope {
                                                    topic: Some(item),
                                                    prov: part.as_ref(),
                                                    ..pscope
                                                });
                                                if let Some(tree) = tree {
                                                    trees.push(tree);
                                                }
                                                value
                                            })
                                            .collect();
                                        if probes.len() == 1 && trees.len() == built.len() {
                                            hand_tree(operand, Prov::list(trees));
                                        }
                                        vec![Value::list(built)]
                                    }
                                    _ => {
                                        let (value, tree) = build(pscope);
                                        // A typed item of a shape
                                        // after the colon is a
                                        // projector in the record
                                        // until the walk reads it
                                        // (`$_:%(::title;
                                        // ::lines<float>)`: the
                                        // shape is folded): the
                                        // build read nothing for it
                                        // and its part was empty.
                                        // In a run that tracks it is
                                        // read here, under a frame
                                        // of its own, and the part
                                        // takes what it read.
                                        let (value, tree) = match tree {
                                            Some(tree) => {
                                                let (value, tree) =
                                                    walk_projections_tree(value, tree, &read);
                                                (value, Some(tree))
                                            }
                                            None => (value, None),
                                        };
                                        // The record built on the node
                                        // the thread stands on, which
                                        // holds no value, hands over a
                                        // part a field, as the
                                        // constructor with named items
                                        // does: for the one that asks
                                        // for the tree, the left of
                                        // `++` among them (`%(::title;
                                        // ::year) ++ %(::shelf)` gave
                                        // each of the left's fields
                                        // both cells).
                                        // A record the thread holds
                                        // hands its projection's tree
                                        // the same way.
                                        if probes.len() == 1
                                            && let Some(tree) = tree
                                        {
                                            hand_tree(operand, tree);
                                        }
                                        vec![value]
                                    }
                                }
                            }
                            // A list shape on the node the thread
                            // stands on keeps a part an item, as the
                            // list after a pipe does (spec:
                            // Provenance of a Value, "a list one per
                            // item"): the constructor hands its tree
                            // over under its own mark, and it is
                            // handed on here for the one that asks
                            // of this operand. A typed item is a
                            // projector until the walk, which reads
                            // it for its part. (`/row:@(::a; ::b)`
                            // printed the origins of both items in
                            // one line.)
                            other @ Operand::List(_)
                                if crate::thread::prov::tracking()
                                    && topic.is_none()
                                    && probes.len() == 1 =>
                            {
                                let before = with_run(|s| s.built.take());
                                let mut values = eval_operand(host, x, other, trace, pscope);
                                let built = with_run(|s| std::mem::replace(&mut s.built, before));
                                match built {
                                    Some((of, tree))
                                        if of == built_by(other) && values.len() == 1 =>
                                    {
                                        let value = values.pop().expect("one value");
                                        let (value, tree) =
                                            walk_projections_tree(value, tree, &read);
                                        hand_tree(operand, tree);
                                        vec![value]
                                    }
                                    _ => values,
                                }
                            }
                            other => eval_operand(host, x, other, trace, pscope),
                        };
                        // a held register projects and nothing else
                        // (spec: Projection by the Glued Colon): a
                        // quarq that is one projection or a projector
                        // structure, or a projector structure itself;
                        // anything else refuses pointing at the sigil
                        let held = matches!(v.as_ref(), Operand::Recall(_));
                        // What is held may be the key alone (the
                        // user's ruling of 2026-11-29: "fill the
                        // gaps, including the computed key (e.g.
                        // :(1 + 1) becomes :2)"): a text or a number
                        // is the key of the field the colon reads,
                        // in a regula or written out in parentheses.
                        // (A regula holding one was refused, and the
                        // parentheses answered the text itself.) A
                        // constructor keeps the texts in it, as it
                        // did: they stand below the top.
                        for value in values {
                            out.push(match value {
                                Value::Quarq(q) => match &q.projector {
                                    Some(p) => walk_projections((**p).clone(), &read),
                                    // the colon projects and never
                                    // runs, a quarq written out in
                                    // the parentheses as one held
                                    // (it ran there)
                                    None => {
                                        crate::pipeline::record_refusal(
                                            "the colon projects; to run the quarq write v | &$.f (or v&$.f)"
                                                .into(),
                                        );
                                        Value::Null
                                    }
                                },
                                v @ (Value::Str(_) | Value::Int(_) | Value::Float(_)) => {
                                    read(1, &held_key(&v).expect("a text or a number"))
                                }
                                v @ (Value::Bool(_) | Value::Null) if held => {
                                    crate::pipeline::record_refusal(format!(
                                        "the colon projects, and the regula holds {} with no projector \
                                         and no key in it; to run a quarq write v | &$.f",
                                        crate::stdlib::kind_of(&v)
                                    ));
                                    Value::Null
                                }
                                v => walk_projections(v, &read),
                            });
                        }
                    }
                    // `#(:A; :B)` — the table of the named columns:
                    // on a table the columns side by side, on a node
                    // or a record one row of the readings
                    ProjShape::Columns {
                        items,
                        index,
                        autoindex,
                        casts,
                    } => {
                        let mut header: Vec<(String, Option<crate::ColumnType>)> =
                            Vec::with_capacity(items.len());
                        let mut columns = Vec::with_capacity(items.len());
                        // Beside the columns, in a run that tracks,
                        // the tree of each, so that the table built
                        // keeps a part a cell (the user's ruling of
                        // 2026-11-28, "what is picked carries its own
                        // origins"; AS158). A column named is the
                        // base's own; an item evaluated a row at a
                        // time has what it read for the row. A base
                        // that keeps no tree of its own hands none.
                        let base_table = match topic {
                            Some(Value::Table(_)) => base_tree.as_ref(),
                            _ => None,
                        };
                        let keeps = crate::thread::prov::tracking()
                            && probes.len() == 1
                            && (base_table.is_some() || !matches!(topic, Some(Value::Table(_))));
                        let mut trees: Vec<Prov> = Vec::new();
                        let column_tree = |name: &str| -> Prov {
                            base_table.map_or_else(Prov::default, |whole| {
                                whole.column(name).unwrap_or_else(|| whole.flat())
                            })
                        };
                        let mut refused = false;
                        // a table projector on an indexed table KEEPS
                        // the index (the labels are the rows'
                        // identity), unless an item names its column
                        // or `-i` names another
                        let named = |items: &[(Option<String>, Operand)], k: &str| {
                            items.iter().any(|(n, o)| {
                                n.as_deref() == Some(k)
                                    || crate::syntax::ast::auto_field_name(o) == Some(k)
                            })
                        };
                        // `-i` read first: the base's index columns stay
                        // where no other index is named, or where the
                        // new index names them (`-i=(:second; :first)`
                        // re-nests the levels)
                        let new_index: Option<
                            Result<Vec<(String, Option<crate::ColumnType>)>, String>,
                        > = index.as_ref().map(|op| {
                            match operand_value(host, x, op, trace, pscope) {
                                v @ (Value::Projection { .. } | Value::List(_) | Value::Str(_)) => {
                                    Ok(crate::stdlib::index_levels(&v))
                                }
                                other => Err(format!(
                                    "--index names a column with a projector (-i=:col), not {}",
                                    crate::stdlib::kind_of(&other)
                                )),
                            }
                        });
                        if let Some(Value::Table(t)) = topic
                            && t.index > 0
                        {
                            for j in 0..t.index {
                                let k = t.column_name(j);
                                let wanted = match &new_index {
                                    None => true,
                                    Some(Ok(levels)) => levels.iter().any(|(n, _)| *n == k),
                                    Some(Err(_)) => false,
                                };
                                if wanted && !named(items, &k) {
                                    header.push((k.clone(), t.declaration(j)));
                                    columns.push(t.column(&k).unwrap_or(Value::Null));
                                    if keeps {
                                        trees.push(column_tree(&k));
                                    }
                                }
                            }
                        }
                        // what `:*` leaves out (ruling 2026-11-05): the
                        // columns the items produce (bare `:Age`, the key
                        // of `name = expr`) and the ones a rename takes
                        // whole (`new = :old`); a column only read inside
                        // an expression keeps its place under `:*`
                        let taken: Vec<String> = items
                            .iter()
                            .flat_map(|(n, o)| {
                                let o = match o {
                                    Operand::Typed { inner, .. } => inner.as_ref(),
                                    other => other,
                                };
                                let mut v = Vec::new();
                                if let Some(k) = n {
                                    v.push(k.clone());
                                }
                                if let Operand::Field { base, name, .. } = o
                                    && matches!(**base, Operand::Topic)
                                    && name != "*"
                                {
                                    v.push(name.clone());
                                }
                                // `-:Cabin` — the star leaves it out
                                // (ruling AS144)
                                if let Operand::MinusItem { name: k, .. } = o {
                                    v.push(k.clone());
                                }
                                v
                            })
                            .collect();
                        let is_rest = |o: &Operand| matches!(o, Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) && name == "*");
                        for (name, item) in items {
                            // `-:Cabin` — no place of its own; a name no
                            // column bears is refused as wherever a
                            // column is read (spec: Projection by the
                            // Glued Colon)
                            if let Operand::MinusItem { name: k, list } = item {
                                if let Some(Value::Table(t)) = topic
                                    && t.column(k).is_none()
                                {
                                    crate::pipeline::record_refusal(format!(
                                        "no column '{k}' (the columns: {})",
                                        (0..t.width())
                                            .map(|j| t.column_name(j))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    ));
                                    refused = true;
                                    break;
                                }
                                // The item names its column by the
                                // column's projector, and the two
                                // spellings are held to the column's
                                // kind as its reads are (spec: The
                                // Table, "List columns"; lang's
                                // reading of 2026-12-09, "one rule for
                                // every place a projector names a
                                // column").
                                if let Some(Value::Table(t)) = topic
                                    && let Some(j) = t.column_position(k)
                                    && let Some(why) = minus_item_kind(k, *list, t.list_column(j))
                                {
                                    crate::pipeline::record_refusal(why);
                                    refused = true;
                                    break;
                                }
                                // The star is the table's data columns
                                // and the projector keeps the index
                                // beside them, so an item that names
                                // an index column has nothing to leave
                                // out: refused (the user's ruling of
                                // 2026-12-08, AS154; spec: Projection
                                // by the Glued Colon). It passed as if
                                // it were not written.
                                if let Some(Value::Table(t)) = topic
                                    && (0..t.index).any(|j| t.column_name(j) == *k)
                                {
                                    let role = if t.index == 1 {
                                        "the table's index"
                                    } else {
                                        "a level of the table's index"
                                    };
                                    crate::pipeline::record_refusal(format!(
                                        "'-:{k}' leaves a column out of ':*', and '{k}' is {role}, \
                                         which ':*' does not hold and a projector keeps: drop the \
                                         role first ('| # | #(:*; -:{k})')"
                                    ));
                                    refused = true;
                                    break;
                                }
                                continue;
                            }
                            // `#($.h...)` — the spread: every projector
                            // the held list holds is a column, keyed
                            // and declared as it is (draft 166)
                            if let Operand::Spread(inner) = item {
                                let held = operand_value(host, x, inner, trace, pscope);
                                let projectors = match held {
                                    Value::List(l) => l.to_vec(),
                                    p @ Value::Projection { .. } => vec![p],
                                    other => {
                                        crate::pipeline::record_refusal(format!(
                                            "the spread in a table shape takes a list of projectors, not {}",
                                            crate::stdlib::kind_of(&other)
                                        ));
                                        refused = true;
                                        break;
                                    }
                                };
                                for p in projectors {
                                    let Value::Projection {
                                        ladder,
                                        key,
                                        typing,
                                    } = p
                                    else {
                                        crate::pipeline::record_refusal(format!(
                                            "the spread in a table shape takes projectors; {} is none",
                                            p.display_form()
                                        ));
                                        refused = true;
                                        break;
                                    };
                                    header.push((
                                        key.clone(),
                                        typing.as_ref().and_then(crate::Typing::declared),
                                    ));
                                    let (column, noted) = capture(|| {
                                        read(read_ladder(ladder, typing.as_ref()), &key)
                                    });
                                    note_all(&noted);
                                    if keeps {
                                        trees.push(match base_table {
                                            Some(_) => column_tree(&key),
                                            None => Prov::leaf(noted),
                                        });
                                    }
                                    columns.push(column);
                                }
                                if refused {
                                    break;
                                }
                                continue;
                            }
                            // `:*` — the rest: the base's data columns the
                            // items neither produce nor take, in the
                            // table's order, where it stands (ruling
                            // 2026-11-05)
                            if name.is_none() && is_rest(item) {
                                match topic {
                                    Some(Value::Table(t)) => {
                                        for j in t.index..t.width() {
                                            let k = t.column_name(j);
                                            if !taken.contains(&k) {
                                                header.push((k.clone(), t.declaration(j)));
                                                columns.push(t.column(&k).unwrap_or(Value::Null));
                                                if keeps {
                                                    trees.push(column_tree(&k));
                                                }
                                            }
                                        }
                                    }
                                    _ => {
                                        crate::pipeline::record_refusal(
                                            "':*' stands in a projector over a table (t:#(:*; …)) or a record (r:%(:*; …)): the rest of its columns or fields".into(),
                                        );
                                        refused = true;
                                        break;
                                    }
                                }
                                continue;
                            }
                            // a typed item declares its column
                            let (item, declared) = match item {
                                Operand::Typed { inner, typing } => {
                                    (inner.as_ref(), typing.declared())
                                }
                                other => (other, None),
                            };
                            let key = name.clone().or_else(|| {
                                crate::syntax::ast::auto_field_name(item).map(str::to_string)
                            });
                            let Some(key) = key else {
                                crate::pipeline::record_refusal(
                                    "the table shape names its columns: a bare projection (:A) or 'name = expr'".into(),
                                );
                                refused = true;
                                break;
                            };
                            header.push((key, declared));
                            // (what an item evaluated here read: a
                            // part a row, or the one value's)
                            let mut by_row: Vec<Prov> = Vec::new();
                            let mut whole_read: Option<Prov> = None;
                            // on a table a bare `:name` is the column
                            // as a list, whatever record the indexed
                            // table answers for it elsewhere; any other
                            // item is evaluated per row (ruling
                            // 2026-11-05), the row in reach of its bare
                            // `:name` reads, `$_` the table still
                            let column = match (topic, item) {
                                (Some(Value::Table(t)), Operand::Field { base, name, .. })
                                    if matches!(**base, Operand::Topic) =>
                                {
                                    // a column the table lacks is refused naming it
                                    // and the columns, as map refuses (lang's finding
                                    // 2026-11-06), never a fold of the table
                                    match t.column(name) {
                                        // a list column's projector takes the
                                        // list sigil, `:@tags` (spec: The
                                        // Table, "List columns")
                                        Some(_)
                                            if t.holds_structures()
                                                && t.column_position(name).is_some_and(|j| {
                                                    t.list_column(j) == Some(true)
                                                }) =>
                                        {
                                            crate::pipeline::record_refusal(
                                                crate::pipeline::run::list_column_read_plain(name),
                                            );
                                            refused = true;
                                            break;
                                        }
                                        Some(c) => c,
                                        None => {
                                            crate::pipeline::record_refusal(format!(
                                                "no column '{name}' (the columns: {})",
                                                (0..t.width())
                                                    .map(|j| t.column_name(j))
                                                    .collect::<Vec<_>>()
                                                    .join(", ")
                                            ));
                                            refused = true;
                                            break;
                                        }
                                    }
                                }
                                // a list column by its projector,
                                // `:@tags`, is the column as the bare
                                // name is: read whole, so on a
                                // headerless table too, by its ordinal
                                // (`:@2`; a row there has no names for
                                // a read in its reach to ask)
                                (Some(Value::Table(t)), Operand::ValueMeta { base, key })
                                    if matches!(**base, Operand::Topic)
                                        && crate::syntax::ast::list_read_key(key).is_some() =>
                                {
                                    let name = crate::syntax::ast::list_read_key(key)
                                        .expect("a list read");
                                    match (t.column(name), t.column_position(name)) {
                                        (Some(_), Some(j)) if t.list_column(j) == Some(false) => {
                                            crate::pipeline::record_refusal(
                                                crate::pipeline::run::single_column_read_as_list(
                                                    name,
                                                ),
                                            );
                                            refused = true;
                                            break;
                                        }
                                        (Some(c), _) => c,
                                        (None, _) => {
                                            crate::pipeline::record_refusal(format!(
                                                "no column '{name}' (the columns: {})",
                                                (0..t.width())
                                                    .map(|j| t.column_name(j))
                                                    .collect::<Vec<_>>()
                                                    .join(", ")
                                            ));
                                            refused = true;
                                            break;
                                        }
                                    }
                                }
                                (Some(Value::Table(t)), item) => {
                                    // (the rows a windowed read in
                                    // the item reads around)
                                    let window = crate::pipeline::run::RowWindow::over(t);
                                    // (and the kinds of its columns,
                                    // which hold a cell's read to the
                                    // right spelling)
                                    let at_row = |i: usize| {
                                        let row = t.row(i).unwrap_or(Value::Null);
                                        crate::pipeline::run::at_window_row(&window, i - 1, || {
                                            with_row_in_reach(row, || {
                                                walk_projections(
                                                    operand_value(host, x, item, trace, pscope),
                                                    &read,
                                                )
                                            })
                                        })
                                    };
                                    let held = base_table.filter(|_| keeps);
                                    crate::pipeline::run::with_table_prov(held, || {
                                        crate::pipeline::run::with_table_kinds(t, || {
                                            Value::list(
                                                (1..=t.n_rows())
                                                    .map(|i| {
                                                        if !keeps {
                                                            return at_row(i);
                                                        }
                                                        let (v, noted) = capture(|| at_row(i));
                                                        note_all(&noted);
                                                        by_row.push(Prov::leaf(noted));
                                                        v
                                                    })
                                                    .collect(),
                                            )
                                        })
                                    })
                                }
                                _ if keeps => {
                                    let (v, tree) = operand_tree(host, x, item, trace, pscope);
                                    note_all(&tree.origins);
                                    whole_read = Some(tree);
                                    walk_projections(v, &read)
                                }
                                _ => walk_projections(
                                    operand_value(host, x, item, trace, pscope),
                                    &read,
                                ),
                            };
                            if keeps {
                                trees.push(match (whole_read, by_row.is_empty(), item) {
                                    (Some(tree), _, _) => tree,
                                    (None, false, _) => Prov::list(by_row),
                                    (None, true, Operand::Field { name, .. }) => column_tree(name),
                                    (None, true, Operand::ValueMeta { key, .. }) => column_tree(
                                        crate::syntax::ast::list_read_key(key).unwrap_or(key),
                                    ),
                                    // (an item over a table of no rows)
                                    (None, true, _) => Prov::default(),
                                });
                            }
                            columns.push(column);
                        }
                        // a name twice in the header — an item beside what
                        // `:*` expanded, or two items — is a duplicate field
                        if !refused
                            && let Some((k, _)) = header
                                .iter()
                                .enumerate()
                                .find(|(i, (k, _))| header[..*i].iter().any(|(h, _)| h == k))
                                .map(|(_, h)| h)
                        {
                            crate::pipeline::record_refusal(format!(
                                "'{k}' is already a column of the projector; a name stands once in a header"
                            ));
                            refused = true;
                        }
                        if refused {
                            out.push(Value::Null);
                            continue;
                        }
                        let all_lists = !columns.is_empty()
                            && columns.iter().all(|c| matches!(c, Value::List(_)));
                        let rows: Vec<Vec<Value>> = if all_lists {
                            let lists: Vec<Vec<Value>> = columns
                                .iter()
                                .map(|c| c.clone().into_items().unwrap_or_default())
                                .collect();
                            let n = lists.iter().map(Vec::len).max().unwrap_or(0);
                            (0..n)
                                .map(|i| {
                                    lists
                                        .iter()
                                        .map(|l| l.get(i).cloned().unwrap_or(Value::Null))
                                        .collect()
                                })
                                .collect()
                        } else {
                            vec![columns]
                        };
                        // the tree of the table built: its rows, each a
                        // record of the columns' parts for the row (the
                        // ordinals `-a` prepends are read of nothing)
                        let tree = keeps.then(|| {
                            let row = |i: usize| {
                                let ordinal =
                                    autoindex.then(|| ("index".to_string(), Prov::default()));
                                let cells = header.iter().zip(&trees).map(|((k, _), tree)| {
                                    (
                                        k.clone(),
                                        match all_lists {
                                            true => tree.item(i),
                                            false => tree.clone(),
                                        },
                                    )
                                });
                                Prov::record(ordinal.into_iter().chain(cells).collect())
                            };
                            Prov::list((0..rows.len()).map(row).collect())
                        });
                        let kept = matches!(topic, Some(Value::Table(t)) if t.index > 0)
                            && index.is_none();
                        // the columns of a table whose names are paths of
                        // levels are still such paths
                        let levels = matches!(topic, Some(Value::Table(t)) if t.levels);
                        let built = crate::Table::declared(header, rows)
                            .map(|t| t.with_levels(levels))
                            .and_then(|t| match new_index {
                                // `-i=:A` names the index (declaring it when typed)
                                Some(Ok(levels)) => t.indexed_by_levels(&levels),
                                Some(Err(why)) => Err(why),
                                None => Ok(match topic {
                                    Some(Value::Table(base)) if kept => t.with_index(base.index),
                                    _ => t,
                                }),
                            });
                        // `-a` (ruling 2026-11-06): the rows' ordinals prepended
                        // as the index, never beside `-i`
                        let built = built.and_then(|t| {
                            if !*autoindex {
                                return Ok(t);
                            }
                            if index.is_some() {
                                return Err("#(…; -a -i=:col) names two indexes, and a table has one: -a prepends the rows' ordinals as the index, -i=:col makes a column the index".into());
                            }
                            crate::stdlib::autoindex_bare(&t)
                        });
                        // `-c=:col<type>` (ruling 2026-11-06): the columns cast
                        // after the build, as map(<type>; --to=:col) casts them
                        let built = built.and_then(|t| {
                            if casts.is_empty() {
                                return Ok(t);
                            }
                            let mut list: Vec<(String, crate::ColumnType)> = Vec::new();
                            for c in casts {
                                match operand_value(host, x, c, trace, pscope) {
                                    v @ (Value::Projection { .. } | Value::List(_)) => {
                                        for (name, ty) in crate::stdlib::index_levels(&v) {
                                            match ty {
                                                Some(ty) => {
                                                    // the option names a column that
                                                    // exists, by its projector: the
                                                    // spelling of the other kind is
                                                    // refused, as `--to=` refuses it
                                                    // (lang's reading of 2026-12-09;
                                                    // the sigil on single values made
                                                    // lists of one, by an accident of
                                                    // the cast)
                                                    if let Some(j) = t.column_position(&name)
                                                        && let Some(why) =
                                                            cast_option_kind(&name, &ty, t.list_column(j))
                                                    {
                                                        return Err(why);
                                                    }
                                                    list.push((name, ty))
                                                }
                                                None => return Err(format!("-c=:{name} names no type: -c=:{name}<int>")),
                                            }
                                        }
                                    }
                                    other => return Err(format!("--cast names a column with a typed projector (-c=:col<int>), not {}", crate::stdlib::kind_of(&other))),
                                }
                            }
                            t.cast_columns(&list)
                        });
                        out.push(match built {
                            Ok(t) => {
                                // (last, after every operand the shape
                                // evaluates: each may hand its own)
                                if let Some(tree) = tree {
                                    hand_tree(operand, tree);
                                }
                                Value::table(t)
                            }
                            Err(why) => {
                                crate::pipeline::record_refusal(why);
                                Value::Null
                            }
                        });
                    }
                }
            }
            out
        }
        // a spread outside a record item reads as what it spreads
        Operand::Spread(inner) => eval_operand(host, ext, inner, trace, scope),
        // `-:Cabin` narrows the star of the projector it stands in,
        // whose loop reads it; it is no value anywhere else, and
        // the parser puts it nowhere else
        Operand::MinusItem { .. } => Vec::new(),
        // `:Fare@{:Pclass}[-1]` — the windowed read: the column over
        // the rows around the row whose cell is being read. Where no
        // row's cell is read (a record's field, a value after a
        // pipe, a path's predicate) it is refused, naming its places.
        Operand::WindowedRead { column, keys, span } => {
            let Some((window, row)) = crate::pipeline::run::window_row() else {
                crate::pipeline::record_refusal(format!(
                    "{}: '{}' is read where no row of a table is",
                    crate::syntax::lexer::WINDOWED_READ_PLACES,
                    crate::syntax::unparse::operand_text(operand)
                ));
                return Vec::new();
            };
            match window.read(column, keys, span.as_ref(), row, &|e| host.scale_of(e)) {
                Ok(v) => vec![v],
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    Vec::new()
                }
            }
        }
        // `@(a; b)` — the list literal: every value of every item. A
        // typed projector among the items is a header's or a
        // structured projector's item (draft 166): it reads its
        // projection and casts the reading.
        Operand::List(items) => {
            // Each item under its own frame: the list keeps one part
            // per item (spec: Provenance of a Value). An item that
            // yields one value brings that value's tree; one that
            // yields several (a path's values, `@(/tags/*::)`) gives
            // each of them what the item read. What the items read is
            // noted for the frame above, in their order, as a read in
            // place noted it.
            let mut values = Vec::new();
            let mut parts = Vec::new();
            for item in items {
                let (inner, typing) = match item {
                    Operand::Typed { inner, typing } => (inner.as_ref(), Some(typing)),
                    other => (other, None),
                };
                let before = with_run(|s| s.built.take());
                let (yielded, read) = capture(|| eval_operand(host, ext, inner, trace, scope));
                let built = with_run(|s| std::mem::replace(&mut s.built, before));
                note_all(&read);
                let tree = match (yielded.len(), held_prov(inner, &scope), built) {
                    (1, Some(held), _) => held,
                    (1, None, Some((of, built))) if of == built_by(inner) => built,
                    _ => Prov::leaf(read),
                };
                for v in yielded {
                    values.push(match typing {
                        Some(typing) => {
                            let key = crate::syntax::ast::auto_field_name(inner)
                                .unwrap_or_default()
                                .to_string();
                            cast_value(v, &key, Some(typing.clone()))
                        }
                        None => v,
                    });
                    parts.push(tree.clone());
                }
            }
            hand_tree(operand, Prov::list(parts));
            vec![Value::list(values)]
        }
        // `a ?? b` — the null default: the left side once, the right
        // only where the left is null (false, 0 and "" stay). Over a
        // structure it
        // broadcasts one level deep, as arithmetic does (draft 166):
        // the null cells of a table, items of a list, fields of a
        // record take the default, the structure itself never being
        // null.
        Operand::Coalesce { left, right } => {
            // the left is read under the default the query gives it:
            // an absent property there is no evidence of a slip
            let v = crate::value::ambient::with_default(|| {
                operand_value(host, ext, left, trace, scope)
            });
            let fill = |v: &Value| -> Value {
                if matches!(v, Value::Null) {
                    operand_value(host, ext, right, trace, scope)
                } else {
                    v.clone()
                }
            };
            match v {
                Value::Null => eval_operand(host, ext, right, trace, scope),
                Value::Table(t)
                    if t.rows()
                        .flat_map(|r| r.iter())
                        .any(|c| matches!(c, Value::Null)) =>
                {
                    let rows = t
                        .rows()
                        .map(|r| r.iter().map(|v| fill(&v)).collect())
                        .collect();
                    vec![match t.rebuild(rows) {
                        Ok(t) => Value::table(t),
                        Err(why) => {
                            crate::pipeline::record_refusal(format!("??: {why}"));
                            Value::Null
                        }
                    }]
                }
                Value::List(items) if items.iter().any(|c| matches!(c, Value::Null)) => {
                    vec![Value::list(items.iter().map(fill).collect())]
                }
                Value::Record(fields) if fields.iter().any(|(_, c)| matches!(c, Value::Null)) => {
                    vec![Value::Record(
                        fields.iter().map(|(k, c)| (k.clone(), fill(c))).collect(),
                    )]
                }
                other => vec![other],
            }
        }
        // `value[i]` / `table[i; j]` — the index of a value (spec:
        // Indexing a Value); a refusal where the value has no such
        // index.
        Operand::Index { base, rows, cols } => {
            // One item of a list of the context, `@_[n]`, `@@_[n]`,
            // `#.:x[n]`, `#_:topic[n]`: its origins are the item's
            // own, those `$_`, `$$_` and `$.x` have on thread n
            // (spec: Provenance of a Value, "a record keeps one part
            // per field and a list one per item"). The item answered
            // with every peer's origins, the first eight and a count,
            // so `(@_[$THREAD]):%origin` was the first thread's on
            // every thread; and a column's item with none at all.
            // What is not one ordinal (the list whole, a slice, a
            // list of ordinals, a condition) notes the whole as it
            // did. The item's origins stand before those the
            // ordinal's own expression reads (`@_[$.k]`), as the
            // list's did.
            if cols.is_none()
                && let Some(peers) = scope.context()
                && let Some(of) = context_list(base)
            {
                let (one, of_the_ordinal) = capture(|| one_ordinal(host, ext, rows, trace, scope));
                // (the list, with what a read of the whole notes
                // left out)
                if let Some(n) = one
                    && let (list @ Value::List(_), _) =
                        capture(|| operand_value(host, ext, base, trace, scope))
                {
                    let len = match &list {
                        Value::List(items) => items.len(),
                        _ => 0,
                    };
                    if let Some(peer) =
                        crate::pipeline::resolve_pos(n, len).and_then(|i| peers.caps.get(i))
                    {
                        match &of {
                            ContextList::Whole(which) => host.note_peer(peer, *which),
                            ContextList::Column(part, name) => {
                                let regulae = recall_prov(&peer.register, part);
                                if let Some((_, own)) =
                                    regulae.parts.iter().find(|(k, _)| k == name)
                                {
                                    note_all(&own.origins);
                                }
                            }
                        }
                    }
                    note_all(&of_the_ordinal);
                    return vec![
                        match crate::stdlib::index_value(list, &IndexSpec::At(n), None) {
                            Ok(v) => v,
                            Err(why) => {
                                crate::pipeline::record_refusal(why);
                                Value::Null
                            }
                        },
                    ];
                }
            }
            let v = operand_value(host, ext, base, trace, scope);
            // `t[cond]` / `v[cond]` (draft 166): the rows of a table or
            // the items of a list that hold, each judged as the topic,
            // as `| [cond]` judges them; a bare variable holding no
            // position is a condition judged once
            // The ordinals a computed index spells, where its
            // expression was read to learn that it spells some: kept
            // for the brackets below, which read the expression once
            // more and so did its work twice and counted what it
            // raised twice (`v[$.a + "2"]` told TEXTS_ADDED "2
            // times" of one addition; the review of 2026-12-17,
            // evaluation W5).
            let mut spelled = None;
            let condition: Option<Result<bool, &PredExpr>> = match rows {
                IndexSpec::Cond(e) if cols.is_none() => Some(Err(e)),
                // (a range is its ordinals, whatever its bounds hold)
                IndexSpec::Expr(e) if cols.is_none() && matches!(**e, Operand::Range { .. }) => {
                    None
                }
                IndexSpec::Expr(e) if cols.is_none() => {
                    let read = operand_value(host, ext, e, trace, scope);
                    match crate::pipeline::positions_of(&read) {
                        Some(pick) => {
                            spelled = Some(pick);
                            None
                        }
                        // `v[&::n]` asks for an ordinal by its form: a
                        // value that is no number, a null among them,
                        // is refused, never judged for its truth
                        None if holds_deref(e) => {
                            crate::pipeline::record_refusal(format!(
                                "'[{}]': the dereferenced projection reads {}, and the brackets \
                                 take an ordinal from it, a number or a list of numbers",
                                crate::syntax::unparse::operand_text(e),
                                crate::value::held_text(&read)
                            ));
                            return vec![Value::Null];
                        }
                        None => Some(Ok(read.is_truthy())),
                    }
                }
                _ => None,
            };
            // `v[<_h>]` (ruling 2026-11-21): the items of a list
            // that are quantities of the unit's dimension, each as
            // it is written
            if let (IndexSpec::Unit(unit), None) = (rows, cols.as_ref()) {
                let Some((_, base, _, _)) =
                    crate::value::quantity::parse_unit_text(&format!("1 {unit}"))
                else {
                    crate::pipeline::record_refusal(format!("'[<_{unit}>]': '{unit}' is no unit"));
                    return vec![Value::Null];
                };
                return vec![match v {
                    Value::List(items) => Value::list(
                        items
                            .iter()
                            .filter(
                                |i| matches!(i, Value::Quantity { base: held, .. } if *held == base),
                            )
                            .cloned()
                            .collect(),
                    ),
                    // (a null answers null, as under every bracket
                    // form: a missing list is absent data)
                    Value::Null => Value::Null,
                    other => {
                        crate::pipeline::record_refusal(format!(
                            "'[<_{unit}>]' keeps the items of a list that measure {base}, and \
                             this is {}: a column converts under the trait (':col<_{unit}>'), \
                             a table's rows take a condition ('t[:col > 0]')",
                            crate::stdlib::kind_of(&other)
                        ));
                        Value::Null
                    }
                }];
            }
            if let Some(cond) = condition {
                // the condition's own ordinal (`$ord`, ruling
                // 2026-11-23): the number of the item or the row it is
                // asked of, as a number in these brackets counts
                // them; `$THREAD` stays the thread's
                let asked = std::cell::Cell::new(0usize);
                let holds = |topic: &Value| -> bool {
                    match cond {
                        Ok(constant) => constant,
                        Err(e) => {
                            asked.set(asked.get() + 1);
                            let mut s = scope;
                            s.topic = Some(topic);
                            s.local_ordinal = Some(asked.get());
                            eval_pred_expr(host, ext, e, trace, s)
                        }
                    }
                };
                return vec![match v {
                    // (the rows judged as the piped condition judged
                    // them until 0.73: a column the table lacks and a
                    // property read meant for a cell are refused)
                    Value::Table(t) => match cond {
                        Err(e) => {
                            match crate::pipeline::commands::rows_that_hold(&t, e, host, ext, holds)
                            {
                                Some((kept, places)) => {
                                    keep_items(
                                        rows,
                                        crate::pipeline::run::KeptItems::Several(places),
                                    );
                                    kept
                                }
                                None => Value::Null,
                            }
                        }
                        Ok(constant) => match constant {
                            true => Value::Table(t),
                            false => Value::table(t.keep_rows(Vec::new())),
                        },
                    },
                    Value::List(items) => {
                        let mut kept = Vec::new();
                        let out: Vec<Value> = items
                            .iter()
                            .enumerate()
                            .filter(|(_, i)| holds(i))
                            .map(|(at, i)| {
                                kept.push(at);
                                i.clone()
                            })
                            .collect();
                        keep_items(rows, crate::pipeline::run::KeptItems::Several(kept));
                        Value::list(out)
                    }
                    Value::Record(_) => {
                        crate::pipeline::record_refusal(
                            "a record takes no condition in its brackets (it has no rows): index a field by name, '[\"age\"]', or by ordinal".into(),
                        );
                        Value::Null
                    }
                    // A null answers null, as the map pipe leaves a
                    // null as it is (the user's ruling of 2026-11-26:
                    // "A null in brackets answers null, under an
                    // ordinal and under a condition alike"): a list
                    // that is not there is absent data and no mistake
                    // of kind, and one node without the property
                    // refused the whole run. A text and a number stay
                    // refused below.
                    Value::Null => Value::Null,
                    // (the pointer at the pipe form, ruling
                    // 2026-11-21: a condition on the value itself
                    // keeps or drops the thread)
                    other => {
                        let piped = match cond {
                            Err(e) => format!(
                                ": a condition on the value itself filters the thread, \
                                 '@| [{}]'",
                                crate::syntax::unparse::pred_expr(e)
                            ),
                            Ok(_) => String::new(),
                        };
                        crate::pipeline::record_refusal(format!(
                            "a condition in brackets reads the rows of a table or the items of a list, not {}{piped}",
                            crate::stdlib::kind_of(&other)
                        ));
                        Value::Null
                    }
                }];
            }
            // a computed index (`[@(2; 4)]`, `[$.pos]`) is read now
            let written = rows;
            let resolve = |s: &IndexSpec| resolve_index_spec(host, ext, s, trace, scope);
            let rows = match spelled {
                Some(pick) => spec_of_pick(Some(pick)),
                None => resolve(rows),
            };
            let (rows, cols) = match (rows, cols.as_ref().map(|c| resolve(c)).transpose()) {
                (Ok(r), Ok(c)) => (r, c),
                (Err(why), _) | (_, Err(why)) => {
                    crate::pipeline::record_refusal(why);
                    return vec![Value::Null];
                }
            };
            // An ordinal on a null answers null, as one past the end
            // of a list does (the user's ruling of 2026-11-26, "A null
            // in brackets answers null, under an ordinal and under a
            // condition alike"): `/books/* | %(::title; first =
            // ::tags[1])` over a book with no tags answers null for
            // that book. (It was refused, "null has no index" and
            // then "'::tags' is null here, and brackets take …", and
            // one node without the property refused the whole run.)
            // A property that NO node has is still told of, by
            // UNKNOWN_PROPERTY, when the run ends.
            if matches!(v, Value::Null) {
                return vec![Value::Null];
            }
            // which items of a list the ordinals keep: the same
            // index asked of the items' places
            // (a table's rows as a list's items, in a run that tracks:
            // a range of them answered the whole table's origins)
            let n_items = match &v {
                Value::List(items) => Some(items.len()),
                Value::Table(t) if crate::thread::prov::tracking() => Some(t.n_rows()),
                _ => None,
            };
            if cols.is_none()
                && let Some(n_items) = n_items
            {
                let places = Value::list((0..n_items as i64).map(Value::Int).collect());
                match crate::stdlib::index_value(places, &rows, None) {
                    Ok(Value::Int(at)) => {
                        keep_items(written, crate::pipeline::run::KeptItems::One(at as usize))
                    }
                    Ok(Value::List(kept)) => {
                        let kept: Option<Vec<usize>> = kept
                            .iter()
                            .map(|k| match k {
                                Value::Int(at) => Some(*at as usize),
                                _ => None,
                            })
                            .collect();
                        if let Some(kept) = kept {
                            keep_items(written, crate::pipeline::run::KeptItems::Several(kept));
                        }
                    }
                    _ => {}
                }
            }
            match crate::stdlib::index_value(v, &rows, cols.as_ref()) {
                Ok(v) => vec![v],
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    vec![Value::Null]
                }
            }
        }
        // `a..b`, `a..b..step` — the range: every integer from a to
        // b, one value at a time. A step strides and its sign is the
        // direction: a step that points away from the second bound
        // yields nothing (Python's range); without a step the
        // direction is toward the second bound; a zero step is
        // refused.
        Operand::Range { from, to, step } => {
            let int = |e: &Operand, what: &str| -> Result<i64, String> {
                crate::pipeline::range_bound(&operand_value(host, ext, e, trace, scope), what)
            };
            let bounds = (|| -> Result<Vec<Value>, String> {
                // (open on one side it names a side of what brackets
                // pick from, and lists no numbers of its own)
                let (Some(from), Some(to)) = (from, to) else {
                    return Err(crate::syntax::ast::OPEN_RANGE_AS_VALUE.into());
                };
                let a = int(from, "start")?;
                let b = int(to, "end")?;
                let s = match step {
                    Some(s) => int(s, "stride")?,
                    None => 1,
                };
                if s == 0 {
                    return Err("a range's stride is not zero".into());
                }
                let s = match step {
                    // the written step is the direction
                    Some(_) => s,
                    // no step: toward the second bound
                    None if b < a => -1,
                    None => 1,
                };
                // every value is a thread: a range sized by a number
                // in the query must not exhaust memory
                // (`= 1..9000000000 @| count` aborted the process)
                let count = ((b as i128 - a as i128) / s as i128).max(-1) + 1;
                if count > MAX_FORK as i128 {
                    return Err(format!(
                        "the range {a}..{b} holds {count} values, past the {MAX_FORK} one expression may fork"
                    ));
                }
                let mut out = Vec::new();
                let mut i = a;
                while if s > 0 { i <= b } else { i >= b } {
                    out.push(Value::Int(i));
                    i = match i.checked_add(s) {
                        Some(n) => n,
                        None => break,
                    };
                }
                Ok(out)
            })();
            match bounds {
                Ok(vs) => vs,
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    vec![Value::Null]
                }
            }
        }
        // `@%(…)` — the record array: a list of records in the
        // table literal's shape, the header extended by any name a
        // row adds, null where a record lacks a name.
        Operand::RecordArray { header, rows } => {
            let cell = |e: &Operand| operand_value(host, ext, e, trace, scope);
            match record_array(header, rows, cell) {
                Ok(v) => vec![v],
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    vec![Value::Null]
                }
            }
        }
        // `#(…)` — the table literal: the rows to the header's width
        // (a short row filled with holes, a long one refused), a
        // named item by its column, a header inferred from the first
        // full record where none is written.
        Operand::Table {
            header,
            declared,
            rows,
            levels,
            lists,
        } => {
            // a projector literal stays the projector, as a list item
            // or a record field does (a held projector table)
            let cell = |e: &Operand| match e {
                Operand::Lit(v @ Value::Projection { .. }) => v.clone(),
                _ => operand_value(host, ext, e, trace, scope),
            };
            // In a body fed its context the items of the one row read
            // the members' lists: they are the table's columns (ruling
            // 2026-11-22), as `%(…) | #` builds it from the same reads.
            // The rows are written out and built as written ones are.
            let by_columns = if scope.whole && rows.len() == 1 {
                match member_columns(&rows[0], cell) {
                    Ok(rows) => rows,
                    Err(why) => {
                        crate::pipeline::record_refusal(why);
                        return vec![Value::Null];
                    }
                }
            } else {
                None
            };
            let rows = by_columns.as_deref().unwrap_or(rows);
            match table_literal(header.clone(), declared, rows, cell)
                .and_then(|t| sigiled_columns_hold(t, header.as_deref(), declared, lists))
            {
                Ok(t) => vec![Value::table(t.with_levels(*levels))],
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    vec![Value::Null]
                }
            }
        }
        // `%+` — the named groups of the last match, as a record.
        Operand::NamedCaptures => {
            let record = |named: &[(String, String)]| {
                Value::Record(
                    named
                        .iter()
                        .map(|(k, v)| (k.clone(), Value::Str(v.clone())))
                        .collect(),
                )
            };
            // a predicate that made no capture reads the thread's
            // that navigates its path
            vec![if scope.captures().is_empty() && scope.named().is_empty() {
                let (read, from) = crate::pipeline::run::enclosing_captures(|c| {
                    (
                        record(c.map_or(&[][..], |(_, named, _)| named)),
                        c.and_then(|(_, _, from)| from.clone()),
                    )
                });
                if let Some(from) = from {
                    note_all(&from);
                }
                read
            } else {
                if let Some(from) = scope.captured_from() {
                    note_all(from);
                }
                record(scope.named())
            }]
        }
        // `$THREAD`: the thread's position in its context; in a
        // reducing command the group's ordinal, the place of the
        // group in a regula fold's order and 1 without a fold (spec:
        // the fold by a regula; ruling 2026-11-10). The scope carries
        // either: a reducing command builds its seed's scope at the
        // group's ordinal. (It fell back to a run-wide slot, which
        // answered by where `$THREAD` was written and reached a nested
        // pipeline's arguments.)
        Operand::ThreadOrdinal => vec![
            scope
                .thread_ordinal
                .map(|i| Value::Int(i as i64))
                .unwrap_or(Value::Null),
        ],
        // `$thread`: the thread's number among the threads the
        // parentheses around the read have in flight (ruling
        // 2026-11-23). The check after the parse leaves no read
        // without parentheses.
        Operand::GroupOrdinal => vec![
            scope
                .group_ordinal
                .map(|i| Value::Int(i as i64))
                .unwrap_or(Value::Null),
        ],
        // `$NTHREADS`: the number of values `$THREAD` takes where it
        // stands (the user's rulings of 2026-12-01, "$NTHREADS
        // (= count(@_))", and of 2026-12-02, "always pair $NTHREADS
        // with $THREAD"): the count of the context at the top of the
        // query, read off its snapshot; and where the ordinal numbers
        // something else, the count the scope at the top carries for
        // it, the threads taking a step, the groups of a fold, the
        // partitions of a push. `$nthreads`: the same of `$thread`,
        // on the nearest scope. Where no thread is numbered the read
        // is refused in so many words.
        Operand::ThreadCount => vec![thread_count(scope)],
        Operand::GroupCount => vec![group_count(scope)],
        // `$ord`: the ordinal within the nearest condition in
        // brackets or map pipe around the read (ruling
        // 2026-11-23). The check after the parse leaves no read
        // without one.
        Operand::LocalOrdinal => vec![
            scope
                .nearest_local_ordinal()
                .map(|i| Value::Int(i as i64))
                .unwrap_or(Value::Null),
        ],
        // `$STEPS`: the steps the thread has taken since the query
        // began. The standing attachment may be a state of a
        // navigation in progress or a thread made inside another's
        // evaluation, so the count is the greatest of its own, its
        // thread's and the threads' around it (a count only goes
        // on). After an aggregation there is none.
        Operand::StepsTaken => {
            let (Some(own), Some(thread)) = (ext.steps_taken(), scope.ext.steps_taken()) else {
                crate::pipeline::record_refusal(
                    "'$STEPS' after an aggregation: the thread stands for many paths and \
                     has no count of steps of its own"
                        .to_string(),
                );
                return vec![Value::Null];
            };
            let mut n = own.max(thread);
            let mut around = scope.outer;
            while let Some(s) = around {
                if let Some(k) = s.ext.steps_taken() {
                    n = n.max(k);
                }
                around = s.outer;
            }
            vec![Value::Int(n as i64)]
        }
        // `$iter`, `$steps`, `$total`, `@total`, and the numbered
        // forms: a fact of a quantifier around the read.
        Operand::WalkFact { fact, level } => vec![walk_fact(scope, *fact, *level)],
        // `(cond ? then : else)` — only the taken branch
        // evaluates (an untaken branch's paths never navigate).
        Operand::Cond { cond, then, other } => {
            let taken = if discard(|| eval_pred_expr(host, ext, cond, trace, scope)) {
                then
            } else {
                other
            };
            eval_operand(host, ext, taken, trace, scope)
        }
        // `X:.name` / `:.name` / `X:%.` — the node read (spec:
        // Attached Regulae): at each node `at` reaches (the current
        // node when there is no node side), what the previous
        // command left attached there — by the node's identity,
        // whoever attached it and whether anyone stands there now.
        // One value per node, in context order; a node with nothing
        // attached under the name yields none (null as a scalar,
        // nothing to an aggregate); `%.` yields the record, empty
        // where nothing is attached. The value's origins are the
        // attached regula's own (where it was read), not the node
        // it is read at: the navigation to `at` is not a read.
        Operand::PeerReg { at, reg } => {
            let keys = match at {
                Some(at) => discard(|| host.operand_keys(ext, at, trace, scope)),
                None => vec![ext.key()],
            };
            let mut out = Vec::new();
            for k in keys {
                match reg {
                    RegRef::Record => {
                        // a regula attached under a fresh name (a
                        // template's own, a private one) is out of
                        // the record, as it is out of `%.`; it showed
                        // under its raw name
                        let mut all = attached_all(&k);
                        all.retain(|r| !crate::syntax::ast::is_fresh_name(&r.name));
                        for r in &all {
                            note_all(&r.prov.origins);
                        }
                        out.push(Value::record(
                            all.into_iter().map(|r| (r.name, r.value)).collect(),
                        ));
                    }
                    RegRef::Named(name) => {
                        if let Some((v, prov)) = attached(&k, name) {
                            note_all(&prov.origins);
                            out.push(v);
                        }
                    }
                    _ => {}
                }
            }
            out
        }
        Operand::Topics => host.capsae(scope, None),
        Operand::Positions { projection } => host.positions(scope, projection.as_ref()),
        Operand::Matrix { node, full } => matrix(scope, *node, *full),
        Operand::CtxTable => ctx_table(host, scope),
        // A record constructor as a value (`%(y = %(n = (@@_ |
        // count)))`) builds its fields on this very scope — the
        // context's peers in reach, as the flat record has them —
        // not in a thread of its own, which would stand alone
        // (finding 2026-11-04).
        Operand::Piped { expr, commands }
            if matches!(**expr, Operand::Topic)
                && let [Command::Func(call)] = commands.as_slice()
                && matches!(call.name.as_str(), "rec" | "record") =>
        {
            match record_build(&call.args, host, ext, trace, scope) {
                Ok((r, provs)) => {
                    // (a part a field, for the one that asked for the
                    // tree: a record inside a record, a pushed record)
                    hand_tree(
                        operand,
                        Prov::record(r.iter().map(|(k, _)| k.clone()).zip(provs).collect()),
                    );
                    vec![Value::Record(r)]
                }
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    vec![Value::Null]
                }
            }
        }
        // A reduction of the whole context that reads nothing of the
        // thread: the snapshot's, evaluated once
        // ([`crate::pipeline::Peers::reduction`]). The arm below
        // evaluates it; the flag sends the evaluation there.
        Operand::Piped { expr, commands }
            if let Some(peers) = scope.context()
                && !KEEPING.get()
                && reduces_the_context_alone(expr, commands) =>
        {
            let key = crate::syntax::unparse::operand_text(operand);
            peers.reduction(&key, || {
                let _keeping = Keeping::now();
                eval_operand(host, ext, operand, trace, scope)
            })
        }
        Operand::Piped { expr, commands } => {
            // The call form of a reducer takes its first operand for
            // its input: `join("+")` is `("+" | join)`. A lone
            // literal there is no list (NOT_A_LIST; the user's "1.
            // ok." of 2026-11-26 to the warning reaching the call
            // form): the answer stays, and the warning names the
            // spelling with the input first, `join($_; "+")`.
            // (A null there is no lone value: the call answers
            // null and nothing is told, ruling AS233.)
            if let Operand::Gathered(inner) = expr.as_ref()
                && let Operand::Lit(first) = inner.as_ref()
                && !crate::pipeline::iterable(first)
                && !matches!(first, Value::Null)
                && let [Command::Func(call)] = commands.as_slice()
                && crate::pipeline::takes_a_list(&call.name)
            {
                let (written, input_first) =
                    crate::syntax::unparse::call_form_spellings(call, first);
                crate::value::ambient::record_not_a_list(
                    || written,
                    Some(input_first),
                    None,
                    || first.to_quarb(),
                );
                crate::value::ambient::call_form_told();
            }
            // Its first operand a path that navigates: the input is
            // what the path reached, and where it reached one node
            // that is a list of one by the reader's own writing, no
            // lone value put where a list goes. Nothing to tell.
            // (`n = count(/chapters/*)` on a book of one chapter
            // answered 1, rightly, and was told NOT_A_LIST, "one
            // lone value (true)": lang's finding of 2026-11-28. The
            // value handed on is what it was: one value as it is.)
            if let Operand::Gathered(inner) = expr.as_ref()
                && let Operand::Rel { steps, .. } = inner.as_ref()
                && !steps.is_empty()
                && let [Command::Func(call)] = commands.as_slice()
                && crate::pipeline::takes_a_list(&call.name)
            {
                crate::value::ambient::call_form_told();
            }
            // Its head a recall of a named regula, `($.c | last)`,
            // `last($.c)`: where the command then meets a lone
            // value, its warning names the list view at the push.
            if let Operand::Recall(RegRef::Named(name)) = match expr.as_ref() {
                Operand::Gathered(inner) => inner.as_ref(),
                other => other,
            } && let Some(Command::Func(call)) = commands.first()
                && crate::pipeline::takes_a_list(&call.name)
            {
                crate::value::ambient::lone_from_regula(name);
            }
            // the nested pipeline stands on lone values, or on the
            // cell `map` marked it with, whatever encloses it
            let _own_cells = crate::value::ambient::cells_ground();
            // a random draw inside it belongs to the thread the
            // expression is read on, where that thread's position
            // is known (spec: Random Values)
            let _position = scope.seat.map(|at| crate::pipeline::random_seat(at as u64));
            // A thread of the tail: this scope's register, captures,
            // marks, witness and arrivals, standing at `n` with
            // `topic` — or none, for a row that is a node, whose
            // value is existence but which a command meets as the
            // pipeline would: as a node (`@| unique` tells two nodes
            // apart whatever they read as).
            let capsa = |x: H::Ext, topic: Option<Value>, prov: Prov| Thread::<H::Ext> {
                prov,
                register: scope.register.to_vec(),
                topic,
                members: crate::thread::Members::None,
                captured: scope.captured.cloned(),
                ext: x,
            };
            // In a run that tracks its values' origins the tail is
            // read under a frame of its own: the origins of what it
            // yields are its threads' (noted below, and the tree of
            // one thread handed over), and what the head and the
            // commands read on the way is theirs alone. Until 0.78
            // the head's reads went to the enclosing frame as they
            // were made, so `(::year | max)` in a fold's record
            // named every member where the bare fold names the
            // winner (lang's finding P7 of 2026-12-07).
            let framed = crate::thread::prov::tracking();
            if framed {
                with_run(|s| s.reads.push(Origins::default()));
            }
            // (the commands the loop below runs: all of them, or
            // those after a head the seed's arm has answered itself)
            let mut tail: &[Command] = commands;
            let caps: Vec<Thread<H::Ext>> = match expr.as_ref() {
                // In a body fed its context as a whole, "after the
                // aggregation pipe a field's command is the command
                // that pipe takes, and the field holds its answer"
                // (spec: The Structured Command; a push's body, an
                // item and a parenthesis are bodies of the same
                // kind). The seed there is one thread, its topic the
                // list of the members' topics, and a command written
                // bare reads that list as the plain pipe reads a
                // list: which is the pipe's own command for all but
                // these. `jsonl` after that pipe writes a line a
                // thread, and on the list it wrote the one line of
                // the list (`%(j = jsonl)` held `"[5, 6]"`). A
                // command that takes a size there was given the
                // plain pipe's default, or another refusal's words:
                // `%(g = ngrams)` and `%(g = skipgrams)` answered
                // the pairs, where `@| ngrams` is refused for the
                // size it leaves out. A command that pipe does not
                // take (`upper`, `shift`) reads the list as before.
                // (The review of 2026-12-17, commands-stdlib W4,
                // read by lang on 2026-12-18.)
                Operand::Seed
                    if scope.whole
                        && let Some(Command::Func(call)) = commands.first()
                        && let Some(alone) = alone_in_a_whole_body(call) =>
                {
                    let answer = match alone {
                        Ok(()) => {
                            let topics: Vec<Value> = scope
                                .members
                                .iter()
                                .map(|m| crate::pipeline::effective_topic(m, host))
                                .collect();
                            crate::stdlib::apply(call, topics, &|e| host.scale_of(e))
                                .pop()
                                .unwrap_or(Value::Null)
                        }
                        Err(why) => {
                            crate::pipeline::record_refusal(why);
                            Value::Null
                        }
                    };
                    tail = &commands[1..];
                    vec![capsa(
                        host.restate(&scope, ext),
                        Some(answer),
                        scope.prov.cloned().unwrap_or_else(|| host.prov_at(ext)),
                    )]
                }
                // A path head keeps its nodes: `(<-link | ::rank @| sum)`
                // reads each reached node, not the node the operand sits
                // on. Its values are what the path operand yields (the
                // projection, else existence), one per node, in order.
                Operand::Rel {
                    steps,
                    projection,
                    anchor,
                } => {
                    // A bare projection with one node reference as
                    // the topic reads the node the reference names,
                    // as it does with no tail after it (the arm of
                    // the lone operand, below): the tail's thread
                    // stands there. (It read the node the thread
                    // stood at, so `(::lemma)` and `(::lemma | upper)`
                    // read two nodes; in an aggregate body after
                    // `@@_ | ...` every thread read the first's.)
                    let named = match (anchor, projection, scope.topic) {
                        (
                            Anchor::Current,
                            Some(Projection::Property(_) | Projection::CoreMeta(_)),
                            Some(Value::Node(n)),
                        ) if steps.is_empty() => Some(host.ext_at(crate::NodeId(n.id))),
                        _ => None,
                    };
                    let from = named.as_ref().unwrap_or(ext);
                    // What a pattern comparison among the path's
                    // predicates captured is the thread's that is
                    // made of the node, as after a step of the
                    // query's own path (the user's "agreed" of
                    // 2026-11-29 that this is a defect: `( /rack[::name
                    // == (/^r(\d)$/)] | $1)` read null, the tail's
                    // threads holding the enclosing thread's captures).
                    crate::pipeline::run::out_of_row_reach(|| {
                        host.rel_threads_captured(
                            from,
                            steps,
                            anchor,
                            projection.as_ref(),
                            trace,
                            scope,
                        )
                    })
                    .into_iter()
                    .map(|(x, topic, prov, captured)| {
                        let mut thread = capsa(x, topic, prov);
                        if let Some(captured) = captured {
                            thread.captured = Some(std::sync::Arc::new(captured));
                        }
                        thread
                    })
                    .collect()
                }
                // The seed of a headless body: the enclosing thread
                // as the pipeline hands it to a command — its topic
                // on its node, or the node itself when there is no
                // topic (`| cc` meets a node as the pipeline does).
                // (in a body fed its context as a whole the seed is
                // that same one thread, its topic the list of the
                // members' topics, unless its first command reads each
                // member: the arm below)
                Operand::Seed
                    if scope.members.is_empty()
                        || (scope.whole && !reads_each_member(commands.first())) =>
                {
                    // A reducer of values that heads such a body
                    // reduces the members' topics, and a member that
                    // stands on a node with nothing projected is read
                    // as null there, as it is at the pipe: told the
                    // same way (NOT_A_VALUE). `/books/* @| sum` was
                    // told and `/books/* @| %(n = sum)` answered
                    // `%(n = null)` with no word.
                    if scope.whole {
                        crate::pipeline::commands::tell_reduced_members(
                            commands.first(),
                            scope.members,
                            host,
                        );
                    }
                    // (the carried topic is a predicate's, whose scope
                    // has no thread: see the topic's own arm)
                    let topic = scope.topic.cloned().or_else(|| {
                        scope
                            .prov
                            .is_none()
                            .then(|| with_run(|s| s.enclosing_topic.last().cloned()))
                            .flatten()
                    });
                    vec![capsa(
                        host.restate(&scope, ext),
                        topic,
                        scope.prov.cloned().unwrap_or_else(|| host.prov_at(ext)),
                    )]
                }
                // A reducing command over a group's seed takes the
                // members together, as `| count` after the group does:
                // `%(n = count)`, `($_ | sum(--of=:x))` reduce the
                // group, never each member.
                // In a body fed its context as a whole the thread
                // takes the members with it only where its first
                // command reads each of them (`sum(--of=::n)`, a key,
                // a pair of columns): the read is then each member's
                // own node, where it was the first member's for all
                // (ruling 2026-11-20). Any other command meets the
                // list alone, and no member is copied for it.
                Operand::Topic | Operand::Seed
                    if !scope.members.is_empty()
                        && if scope.whole {
                            reads_each_member(commands.first())
                        } else {
                            matches!(commands.first(), Some(Command::Func(c)) if crate::syntax::registry::takes_of(&c.name))
                        } =>
                {
                    let topics: Vec<Value> = scope
                        .members
                        .iter()
                        .map(|m| crate::pipeline::effective_topic(m, host))
                        .collect();
                    // The thread stands for the scope's members. A
                    // command of the plain pipe reads them where
                    // they stand, in this scope, which is the one
                    // the tail's commands are read in
                    // (`Members::OfScope`): a reducer under `--of=`
                    // copies none, a keyed command or an association
                    // takes its copy. A command of the aggregation
                    // pipe is handed the thread as its context, and
                    // gets the members in hand as it always did.
                    let members = match commands.first() {
                        Some(Command::Func(_)) => crate::thread::Members::OfScope,
                        _ => crate::thread::Members::own(scope.members.to_vec()),
                    };
                    vec![Thread::<H::Ext> {
                        prov: scope.prov.cloned().unwrap_or_else(|| host.prov_at(ext)),
                        register: scope.register.to_vec(),
                        topic: Some(Value::list(topics)),
                        members,
                        captured: scope.captured.cloned(),
                        ext: host.restate(&scope, ext),
                    }]
                }
                // The topic of a group is its members:
                // `($_ | ::lower @| join)` runs the commands over the
                // rows, each on its own node.
                Operand::Topic | Operand::Seed if !scope.members.is_empty() && !scope.whole => {
                    scope
                        .members
                        .iter()
                        .map(|m| match &m.topic {
                            Some(t) => capsa(
                                host.restate(&scope, &m.ext),
                                Some(t.clone()),
                                m.prov.clone(),
                            ),
                            None => capsa(
                                host.restate(&scope, &m.ext),
                                Some(crate::pipeline::effective_topic(m, host)),
                                host.prov_at(&m.ext),
                            ),
                        })
                        .collect()
                }
                _ => {
                    // (one value brings its tree, where the run
                    // tracks: a list read of a regula or of the
                    // members keeps a part an item for the tail)
                    let before = framed.then(|| with_run(|s| s.built.take()));
                    let (values, o) = capture(|| eval_operand(host, ext, expr, trace, scope));
                    let prov = match (before, values.len()) {
                        (Some(before), 1) => {
                            let built = with_run(|s| std::mem::replace(&mut s.built, before));
                            tree_of(expr, &scope, built, o)
                        }
                        (Some(before), _) => {
                            with_run(|s| s.built = before);
                            Prov::leaf(o)
                        }
                        (None, _) => Prov::leaf(o),
                    };
                    values
                        .into_iter()
                        .map(|v| capsa(host.restate(&scope, ext), Some(v), prov.clone()))
                        .collect()
                }
            };
            // the one command loop, standing in an expression's tail
            let mode = crate::pipeline::commands::start_mode(&caps);
            let caps = crate::pipeline::commands::run_commands(
                tail,
                mode,
                caps,
                host,
                trace,
                None,
                crate::pipeline::commands::Stand::Tail {
                    scope,
                    ext,
                    // (the seed read by the tail's own first command:
                    // a whole body's first command is run above, and
                    // the tail then opens with its second)
                    seeded: matches!(**expr, Operand::Seed) && tail.len() == commands.len(),
                },
            );
            // (a tail that ended before its first command leaves the
            // call form's word behind: taken back here)
            crate::value::ambient::take_call_form_told();
            crate::value::ambient::take_lone_from();
            if framed {
                // (the mark of a withheld property goes on up)
                if with_run(|s| s.reads.pop()).is_some_and(|inner| inner.omitted) {
                    note_omitted();
                }
                if let [one] = caps.as_slice() {
                    hand_tree(operand, one.prov.clone());
                }
            }
            // What the tail finally yields is noted into the
            // enclosing frame; a row still a node reads as existence.
            for c in &caps {
                note_all(&c.prov.origins);
            }
            caps.into_iter()
                .map(|c| c.topic.unwrap_or(Value::Bool(true)))
                .collect()
        }
        // `@-` — all final-step crossings: labels bare, each edge's
        // property projected. Empty list where none.
        Operand::Edges { projection } => host.edges(scope, projection.as_ref()),
        // The edge is read as the node evaluated crossed it: in a
        // step's own predicate that is the candidate, where the scope
        // stands at the node the step leaves (the review of
        // 2026-11-26, A2: a potential's weight had the opposite sign
        // in `--trail[$-:weights[1] > 0_m]`).
        Operand::Edge { projection } => host.edge(Scope { ext, ..scope }, projection.as_ref()),
        Operand::Param(_) => vec![Value::Null],
        // `$$…` — the same operand, one scope out: the invoking
        // thread of the enclosing subcontext. Node operands
        // (`_::prop`) re-anchor on the invoking thread's node. Null
        // at the top level, where no subcontext encloses it, and
        // told there (`NO_INVOKER`): on a step's predicate and in a
        // correlation's condition alike, whose driver is `$$0`.
        Operand::Invoking(inner) => match scope.outer {
            Some(o) if bare_cursor(inner) => host.node_ref(o.ext).into_iter().collect(),
            Some(o) => read_at_position(
                host,
                if H::Ext::standing(&o.view) {
                    o.ext
                } else {
                    ext
                },
                inner,
                trace,
                *o,
            ),
            None => {
                no_invoker(inner, scope.driver.is_some());
                vec![Value::Null]
            }
        },
        // `$$_` — the position: bare, a reference to the thread's
        // node; navigated or projected, read from it like `.`.
        Operand::Position(inner) if bare_cursor(inner) => host.node_ref(ext).into_iter().collect(),
        // `_` — the cursor record: the topic and the position, each
        // as its sigil reads it (null where it has none).
        Operand::Cursor => {
            let topic = operand_value(host, ext, &Operand::Topic, trace, scope);
            let position = host.node_ref(ext).unwrap_or(Value::Null);
            vec![Value::record(vec![
                ("topic".to_string(), topic),
                ("position".to_string(), position),
            ])]
        }
        // navigated or projected from a thread with no position
        // (after a reduction): nothing, by construction
        Operand::Position(inner) if !host.placed(ext) => Vec::new(),
        Operand::Position(inner) => read_at_position(host, ext, inner, trace, scope),
        // `$$0` — the driver of the correlation whose join
        // condition this is (the parser refuses it elsewhere).
        Operand::Driver(inner) => match scope.driver {
            Some(d) if bare_cursor(inner) => host.node_ref(d.ext).into_iter().collect(),
            Some(d) => read_at_position(
                host,
                if H::Ext::standing(&d.view) {
                    d.ext
                } else {
                    ext
                },
                inner,
                trace,
                *d,
            ),
            // `$$0` in the driver's own pipeline after a join is the
            // driver's own node, what `$$_` is there (ruling
            // 2026-11-06); never a silent null
            None if bare_cursor(inner) => host.node_ref(ext).into_iter().collect(),
            None => eval_operand(host, ext, inner, trace, scope),
        },
        // A name written with its dollar inside an expansion's
        // braces answers as it did, and is told once for each
        // spelling, in a string and in a quarq alike.
        Operand::Doubled {
            written,
            remedy,
            inner,
        } => {
            // (once for the spelling, found by its hash: the place
            // was the operand's address, which a copy of the query
            // does not keep and another operand may take)
            let spelled = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                written.hash(&mut h);
                // (past the numbers the comparisons' places take)
                (h.finish() as usize) | (1 << (usize::BITS - 1))
            };
            if crate::value::ambient::first_look(spelled) {
                crate::value::ambient::record_warning_once(
                    crate::diagnostic::INTERPOLATION_DEPRECATED,
                    written,
                    format!("'{written}' is deprecated: {remedy}"),
                );
            }
            eval_operand(host, ext, inner, trace, scope)
        }
        Operand::Interp(segs) => {
            let mut out = String::new();
            // A value is spelled into the text as it prints, but for
            // a bytes value, which has no text (spec: Bytes): the
            // interpolation then answers null under NOT_TEXT. Its
            // placeholder is what a tool prints of a value, never
            // part of a text a query holds.
            let no_text = std::cell::Cell::new(false);
            let spell = |out: &mut String, v: &Value| {
                if matches!(v, Value::Bytes(_)) {
                    crate::value::ambient::record_no_text("'${…}'", "", false, v);
                    no_text.set(true);
                } else {
                    out.push_str(&v.to_string());
                }
            };
            for seg in segs {
                match seg {
                    InterpSeg::Text(t) => out.push_str(t),
                    InterpSeg::Expr(e) => {
                        // a forking expression is refused (ruling
                        // 2026-11-06): one string wants `@| join`, the
                        // per-thread form its own interpolation
                        let vs = eval_operand(host, ext, e, trace, scope);
                        if vs.len() > 1 {
                            record_refusal(format!(
                                "'${{…}}' takes one value, and the expression forks into {}: write \
                                 '${{… @| join(\", \")}}' for one string, or interpolate per thread",
                                vs.len()
                            ));
                            return vec![Value::Null];
                        }
                        let v = vs.into_iter().next().unwrap_or(Value::Null);
                        spell(&mut out, &v);
                    }
                    // Ruling #34: the strict expansion refuses instead of
                    // splicing nothing (the ruling-#24 refusal cell,
                    // so the runner reports it as a refusal).
                    InterpSeg::Strict(e, msg) => {
                        let v = operand_scalar(host, ext, e, trace, scope);
                        if matches!(v, Value::Null) {
                            record_refusal(match msg {
                                Some(m) => m.clone(),
                                None => format!(
                                    "the strict expansion '${{{}:?}}' is null",
                                    crate::syntax::unparse::operand_text(e)
                                ),
                            });
                        } else {
                            spell(&mut out, &v);
                        }
                    }
                    // Ruling #34: `:-` is `default(expr, fallback)`,
                    // bash-faithfully spelled.
                    InterpSeg::Default(e, f) => {
                        // (read under its default, as the left of
                        // `??` is)
                        let v = crate::value::ambient::with_default(|| {
                            operand_scalar(host, ext, e, trace, scope)
                        });
                        let v = if matches!(v, Value::Null) {
                            operand_scalar(host, ext, f, trace, scope)
                        } else {
                            v
                        };
                        spell(&mut out, &v);
                    }
                }
            }
            if no_text.get() {
                return vec![Value::Null];
            }
            vec![Value::Str(out)]
        }
        Operand::Capture(n) => {
            let own = |captures: &[String]| {
                captures
                    .get(n - 1)
                    .map(|s| Value::Str(s.clone()))
                    .unwrap_or(Value::Null)
            };
            // a predicate that made no capture reads the thread's
            // that navigates its path (ruling 2026-11-10)
            vec![if scope.captures().is_empty() && scope.named().is_empty() {
                let (read, held, from) = crate::pipeline::run::enclosing_captures(|c| {
                    (
                        own(c.map_or(&[][..], |(numbered, _, _)| numbered)),
                        c.is_some_and(|(numbered, named, _)| {
                            !numbered.is_empty() || !named.is_empty()
                        }),
                        c.and_then(|(_, _, from)| from.clone()),
                    )
                });
                // read where no match has bound a group: null, and
                // told when the run ends (UNBOUND_CAPTURE)
                if !held {
                    crate::value::ambient::unbound_capture(&format!("${n}"));
                }
                // (a capture is a piece of the text its match was
                // made in, and keeps what that text was read from)
                if let Some(from) = from {
                    note_all(&from);
                }
                read
            } else {
                if let Some(from) = scope.captured_from() {
                    note_all(from);
                }
                own(scope.captures())
            }]
        }
        // The descriptors (spec: Field Projections): on a record, a
        // table or a list of records, `:::key` reads a descriptor of
        // the value — fields, keys, header, type, dim, nrows, ncols,
        // what the commands of those names answer — any other key
        // null. `::key` stays the position's property whatever the
        // topic (the double colon picks up from navigation), and a
        // record's field has the single colon alone.
        // a bare projection with one node reference as the topic reads
        // the node the reference names (`map(::code)` over a route, a
        // cell's reference in a subcontext); a list as the topic keeps
        // the thread's own node, so `.:r | [::code = "PPT"]` after an
        // attach still filters by the node the thread stands at
        Operand::Rel {
            steps,
            projection: Some(projection @ (Projection::Property(_) | Projection::CoreMeta(_))),
            anchor: Anchor::Current,
        } if steps.is_empty() && scope.topic.is_some_and(|t| matches!(t, Value::Node(_))) => {
            let topic = scope.topic.cloned().unwrap_or(Value::Null);
            vec![through(host, &topic, projection)]
        }
        Operand::Rel {
            steps,
            projection: Some(Projection::AdapterMeta(key)),
            anchor: Anchor::Current,
        } if steps.is_empty()
            && (matches!(
                scope.topic,
                Some(Value::Record(_) | Value::Table(_) | Value::Projection { .. })
            ) || matches!(scope.topic, Some(Value::List(l)) if !l.is_empty() && l.iter().all(|x| matches!(x, Value::Record(_))))) =>
        {
            let topic = scope.topic.cloned().unwrap_or(Value::Null);
            if let Some(prov) = scope.prov {
                note_all(&prov.origins);
            }
            use crate::stdlib as sl;
            // on a projector, `:::type` is its declared type (draft
            // 166), null where it carries none; no other descriptor
            if let Value::Projection { .. } = &topic {
                return vec![match key.as_str() {
                    "type" => topic
                        .declared_type()
                        .map_or(Value::Null, |t| Value::Str(t.word().to_string())),
                    _ => Value::Null,
                }];
            }
            vec![match key.as_str() {
                "fields" => sl::fields_reading(topic).unwrap_or(Value::Null),
                "keys" => sl::keys_reading(topic).unwrap_or(Value::Null),
                "header" => sl::table_meta(topic, "header").unwrap_or(Value::Null),
                // the labels of an indexed table (draft 166), null
                // on a table with no index and on a record
                "index" => match &topic {
                    Value::Table(t) => t.labels().map_or(Value::Null, Value::list),
                    _ => Value::Null,
                },
                // the header's name (draft 166), null where none
                "name" => match &topic {
                    Value::Table(t) => t.name.clone().map_or(Value::Null, Value::Str),
                    _ => Value::Null,
                },
                "type" => sl::type_of(&topic),
                "dim" => sl::table_meta(topic, "dim").unwrap_or(Value::Null),
                "nrows" | "ncols" => match sl::table_meta(topic, "dim") {
                    Ok(Value::List(d)) => d
                        .get(usize::from(key == "ncols"))
                        .cloned()
                        .unwrap_or(Value::Null),
                    _ => Value::Null,
                },
                // No descriptor of the value: null, and told of when
                // the run ends (UNKNOWN_DESCRIPTOR, the user's ruling
                // of 2026-11-26). The node's own metadata is the
                // position's, `$$_:::key`.
                _ => {
                    crate::value::ambient::descriptor_missed(
                        key,
                        match &topic {
                            Value::Table(_) => "a table",
                            Value::List(_) => "a list of records",
                            _ => "a record",
                        },
                    );
                    Value::Null
                }
            }]
        }
        // A property read on a row (`t | #(::title)`, `t |
        // sort_by(::price)`, `map`'s body over a table): the double
        // colon asks the thread's node whatever the topic, never the
        // row. Where the row has a column of that name and the node
        // no such property, the cell was meant, and the read is
        // refused naming the one-colon read, wherever the row
        // stands (ruling 2026-11-21: the projection answered a
        // column of nulls and the sort key left the table as it
        // was, in silence, where the row predicate had refused since
        // 2026-11-11). A node that has the property answers it.
        Operand::Rel {
            steps,
            projection: projection @ Some(Projection::Property(Some(name))),
            anchor: anchor @ Anchor::Current,
        } if steps.is_empty() && crate::pipeline::run::row_column(scope.topic, name) => {
            let read = crate::pipeline::run::out_of_row_reach(|| {
                host.rel(ext, steps, anchor, projection.as_ref(), trace, scope)
            });
            if read.iter().all(|v| matches!(v, Value::Null)) {
                crate::pipeline::record_refusal(crate::pipeline::run::property_read_on_a_row(name));
            }
            read
        }
        Operand::Rel {
            steps,
            projection,
            anchor,
        } => {
            let read = crate::pipeline::run::out_of_row_reach(|| {
                host.rel(ext, steps, anchor, projection.as_ref(), trace, scope)
            });
            // In a body fed its context as a whole a bare projection
            // is the list of the members' properties: its tree has a
            // part a member, the member's own read, as the head of a
            // tail gives it (`whole_projection`). Handed over only in
            // a run that tracks its values' origins.
            if scope.whole
                && steps.is_empty()
                && projection.is_some()
                && matches!(anchor, crate::syntax::ast::Anchor::Current)
                && crate::thread::prov::tracking()
                && let [Value::List(items)] = read.as_slice()
                && items.len() == scope.members.len()
            {
                let field = field_read(projection.as_ref());
                let now = command_now();
                hand_tree(
                    operand,
                    Prov::list(
                        scope
                            .members
                            .iter()
                            .map(|m| Prov::read(host.origin_at(&m.ext).position, now, field))
                            .collect(),
                    ),
                );
            }
            // An arrow step walks from the node the thread stands on:
            // where it stands on none the step matches nothing, and
            // the run says so when it ends (NOT_A_NODE), naming the
            // negation where the incoming arrow was written by its
            // alias, the glued `-:name`. A thread stands on no node
            // after a reduction and at the expression head, before
            // the query navigates.
            if read.is_empty()
                && let Some(crate::syntax::ast::PathElem::Step(step)) = steps.first()
                && matches!(
                    step.axis,
                    crate::syntax::ast::Axis::OutLink
                        | crate::syntax::ast::Axis::InLink
                        | crate::syntax::ast::Axis::BothLink
                )
                && matches!(anchor, crate::syntax::ast::Anchor::Current)
                && !host.placed(ext)
            {
                let negated = match &step.matcher {
                    crate::syntax::ast::Matcher::Name(name)
                        if step.rounded
                            && steps.len() == 1
                            && projection.is_none()
                            && step.labels.is_empty()
                            && step.traits.is_empty()
                            && step.predicates.is_empty() =>
                    {
                        Some(name.clone())
                    }
                    _ => None,
                };
                let written = match &negated {
                    Some(name) => format!("-:{}", crate::syntax::unparse::name_text(name)),
                    None => crate::syntax::unparse::step(step),
                };
                crate::value::ambient::step_off_node(written, negated);
            }
            read
        }
        // An operand that reaches several values forks the
        // expression (spec: Value Expressions, draft 164): one result
        // per value, each its own row; two forking operands give the
        // direct product, the left changing slowest; an operand that
        // reaches nothing is null. Over a list, a record or a table
        // the operator broadcasts (spec: Arithmetic over structures);
        // a shape mismatch is a refusal, not a null.
        Operand::Arith { op, left, right } => {
            let scale = |e: &str| host.scale_of(e);
            let ls = forking(eval_operand(host, ext, left, trace, scope));
            let rs = forking(eval_operand(host, ext, right, trace, scope));
            if let Some(refusal) = product_past_bound(ls.len(), rs.len()) {
                crate::pipeline::record_refusal(refusal);
                return vec![Value::Null];
            }
            // A literal the query wrote that is a number glued to
            // letters which name no unit the run knows (`3U`) is a
            // text, and the operator reads nothing from it: the
            // answer is null, and the run says so with the literal
            // and its letters (UNKNOWN_UNIT, a warning; the user's
            // rulings of 2026-12-01: it was silent, `= 3U + 2in`
            // answered null with no word). The query's own literal
            // alone: a text a read brings is the data's matter.
            for side in [left.as_ref(), right.as_ref()] {
                if let Operand::Lit(Value::Str(text)) = side
                    && let Some(letters) = crate::stdlib::arith::unknown_unit_of(text, &scale)
                {
                    crate::value::ambient::record_warning_once(
                        crate::diagnostic::UNKNOWN_UNIT,
                        &crate::syntax::unparse::operand(operand),
                        unknown_unit_said(
                            text,
                            letters,
                            crate::stdlib::arith::power_meant(text, &scale).as_deref(),
                        ),
                    );
                }
            }
            let mut out = Vec::with_capacity(ls.len() * rs.len());
            // (A text beside the operator is read as what it writes
            // by the arithmetic itself, a literal and a read alike:
            // [`crate::stdlib::arith::arith`]. A literal alone was
            // retyped here, before the operator saw it.)
            for l in &ls {
                for r in &rs {
                    // A `+` between two texts adds what they write;
                    // where a joining may have been meant the run
                    // says so, naming `++` (TEXTS_ADDED): one of the
                    // two is a text literal of the query's, or one
                    // writes nothing arithmetic reads and the answer
                    // is null. Two cells that both read are a sum.
                    if matches!(op, crate::syntax::ast::ArithOp::Add)
                        && let (Value::Str(_), Value::Str(_)) = (l, r)
                    {
                        let written = |o: &Operand| matches!(o, Operand::Lit(Value::Str(_)));
                        let reads =
                            |v: &Value| crate::stdlib::arith::reads_as_an_operand(v, &scale);
                        if written(left) || written(right) || !reads(l) || !reads(r) {
                            crate::value::ambient::record_texts_added(
                                || crate::syntax::unparse::operand(operand),
                                || (l.to_quarb(), r.to_quarb()),
                            );
                        }
                    }
                    // A scalar over a structure leaves a cell of another
                    // dimension as it is, and the run is told of the
                    // operation as written (UNLIKE_DIMENSIONS; ruling
                    // 2026-11-29). Two lone values listen for nothing.
                    let structure = |v: &Value| {
                        matches!(v, Value::List(_) | Value::Record(_) | Value::Table(_))
                    };
                    let result = if structure(l) || structure(r) {
                        let (result, carried) = crate::stdlib::arith::listening_to_carried(|| {
                            crate::stdlib::arith::broadcast(*op, l, r, &scale)
                        });
                        if let Some((count, first)) = carried.met() {
                            crate::value::ambient::record_carried(
                                &crate::syntax::unparse::operand(operand),
                                count,
                                first,
                            );
                        }
                        result
                    } else {
                        crate::stdlib::arith::broadcast(*op, l, r, &scale)
                    };
                    out.push(match result {
                        Ok(v) => v,
                        Err(why) => {
                            crate::pipeline::record_refusal(why);
                            Value::Null
                        }
                    });
                }
            }
            out
        }
        // The concatenation (spec: Concatenation): the left side
        // gives the shape; a forking operand forks the expression as
        // for every binary operator; a row on the right is laid under
        // the left's header, its items gathered as a constructor's
        // are. A refusal nulls the result.
        Operand::Concat { mode, left, right } => {
            // A record made of two keeps the part of each field, from
            // the side the field came from (spec: Provenance of a
            // Value, "a record keeps the origins of each field";
            // lang's finding P3 of 2026-12-07: `a ++ b` answered both
            // sides' origins for every field). The trees of the two
            // sides are read only in a run that tracks its values'
            // origins, and what the sides read is noted for the frame
            // above as a read in place notes it.
            let tracked = crate::thread::prov::tracking();
            let read_tree = |expr: &Operand| -> (Vec<Value>, Option<Prov>) {
                if !tracked {
                    return (eval_operand(host, ext, expr, trace, scope), None);
                }
                let before = with_run(|s| s.built.take());
                let (values, read) = capture(|| eval_operand(host, ext, expr, trace, scope));
                let built = with_run(|s| std::mem::replace(&mut s.built, before));
                note_all(&read);
                (values, Some(tree_of(expr, &scope, built, read)))
            };
            // (the trees of a row's items, one for each cell of the
            // row, in a tracked run)
            let row_trees: std::cell::RefCell<Vec<Prov>> = std::cell::RefCell::new(Vec::new());
            let row_of = |items: &[RowItem]| -> Result<Vec<(Option<RowKey>, Value)>, String> {
                let mut row: Vec<(Option<RowKey>, Value)> = Vec::with_capacity(items.len());
                let mut node_items = false;
                let item = |e: &Operand| -> Vec<Value> {
                    let (values, tree) = read_tree(e);
                    if let Some(tree) = tree {
                        row_trees.borrow_mut().push(tree);
                    }
                    values
                };
                for (name, e) in items {
                    match e {
                        // a declared field casts its value
                        Operand::Typed { inner, typing } => {
                            let v = gathered(item(inner));
                            let key = name.as_ref().map(|k| k.text.as_str()).unwrap_or_default();
                            row.push((name.clone(), cast_value(v, key, Some(typing.clone()))));
                        }
                        // A node as an item of the row (ruling
                        // 2026-11-18: "any record on the right of
                        // ++/++?/++! should provide its properties to
                        // what's on the left"): its properties, each a
                        // named item, whatever stands on the left: a
                        // record takes the fields, a list the record,
                        // a table the named cells. The names are text
                        // as the node has them (a quoted key). An
                        // item with no name that is no node stays a
                        // positional cell.
                        e if name.is_none() && crate::syntax::ast::node_item(e) => {
                            let (fields, read) = capture(|| {
                                node_item_exts(host, ext, e, trace, scope)
                                    .map(|exts| node_item_fields(host, &exts))
                            });
                            note_all(&read);
                            for (k, v) in fields? {
                                row.push((
                                    Some(RowKey {
                                        text: k,
                                        quoted: true,
                                    }),
                                    v,
                                ));
                                if tracked {
                                    row_trees.borrow_mut().push(Prov::leaf(read.clone()));
                                }
                            }
                            node_items = true;
                        }
                        e => row.push((name.clone(), gathered(item(e)))),
                    }
                }
                // A positional item beside a node (0.71): the node
                // brings named cells, and a positional one would be
                // laid from the header's first column over whatever
                // the node put there (`t ++ %($$.T; "x")` wrote "x"
                // over the node's first cell). The items beside a
                // node take names.
                if node_items && row.iter().any(|(name, _)| name.is_none()) {
                    return Err(
                        "a positional item beside a node in the row: the node brings its \
                         properties as named cells, so an item beside it takes a name too, \
                         %(node; name = value)"
                            .to_string(),
                    );
                }
                // the node's names are known only here: one met twice
                // in the row is refused, as in a record constructor
                if node_items {
                    let key = |n: &Option<RowKey>| n.as_ref().map(|k| k.text.clone());
                    for (i, (name, _)) in row.iter().enumerate() {
                        if let Some(k) = key(name)
                            && row[..i]
                                .iter()
                                .any(|(m, _)| key(m).as_deref() == Some(k.as_str()))
                        {
                            return Err(format!(
                                "'{k}' is named twice in the row, and the node brings a property \
                                 of that name: give one of the two another key"
                            ));
                        }
                    }
                }
                Ok(row)
            };
            // `$_ ++! %(axis = "//")` on a reflected node: the node
            // copied with the named properties replaced (`++` added),
            // its children kept, answered as a quarq (design paper:
            // the node overwrite — the constructor applied to the
            // node itself)
            if matches!(left.as_ref(), Operand::Cursor | Operand::Topic)
                && let Operand::Row(items) = right.as_ref()
                && let Some(form) = host.node_form(ext)
            {
                let row = match row_of(items) {
                    Ok(row) => row,
                    Err(why) => {
                        crate::pipeline::record_refusal(format!("{}: {why}", mode.symbol()));
                        return vec![Value::Null];
                    }
                };
                // (a property is named by the key's text, quoted or
                // bare: a quoted one was handed over with its marker
                // and named no property)
                let row: Vec<(Option<String>, Value)> = row
                    .into_iter()
                    .map(|(name, v)| (name.map(|k| k.text), v))
                    .collect();
                return vec![match form.rewrite(*mode, &row) {
                    Ok(f) => Value::quarq_form(f),
                    Err(why) => {
                        crate::pipeline::record_refusal(format!("{}: {why}", mode.symbol()));
                        Value::Null
                    }
                }];
            }
            let side = |expr: &Operand| -> (Vec<Value>, Option<Prov>) {
                let (values, tree) = read_tree(expr);
                (forking(values), tree)
            };
            let has = |rec: &crate::value::Record, k: &str| rec.iter().any(|(name, _)| name == k);
            let (ls, left_tree) = side(left);
            let rs: Vec<Result<Value, String>> = match right.as_ref() {
                Operand::Row(items) => {
                    row_trees.borrow_mut().clear();
                    let row = match row_of(items) {
                        Ok(row) => row,
                        Err(why) => {
                            crate::pipeline::record_refusal(format!("{}: {why}", mode.symbol()));
                            return vec![Value::Null];
                        }
                    };
                    let out: Vec<Result<Value, String>> = ls
                        .iter()
                        .map(|l| crate::stdlib::concat_row(*mode, l.clone(), row.clone()))
                        .collect();
                    // one record with a row of named items: each
                    // field's part from the side it came from, the
                    // left's where both name it and the left's stays
                    // (`++?`)
                    let trees = row_trees.borrow();
                    if let Some(lt) = &left_tree
                        && let [Value::Record(l)] = ls.as_slice()
                        && let [Ok(Value::Record(made))] = out.as_slice()
                        && trees.len() == row.len()
                        && row.iter().all(|(name, _)| name.is_some())
                    {
                        let parts = made
                            .iter()
                            .map(|(k, _)| {
                                let at = row.iter().position(|(name, _)| {
                                    name.as_ref().is_some_and(|n| n.text == *k)
                                });
                                let keeps_left = has(l, k)
                                    && matches!(mode, crate::syntax::ast::ConcatMode::Keep);
                                // (a field kept of a row read whole
                                // is the node's property of that
                                // name, [`Prov::field`]: the part
                                // was the row's whole origin, and
                                // the layer printed `/books/1` for
                                // it where `| %` alone prints
                                // `/books/1::title`. The review of
                                // 2026-12-17, graph W7.)
                                let part = match at {
                                    Some(i) if !keeps_left => trees[i].clone(),
                                    _ => lt.field(k),
                                };
                                (k.clone(), part)
                            })
                            .collect();
                        hand_tree(operand, Prov::record(parts));
                    }
                    out
                }
                _ => {
                    let (rs, right_tree) = side(right);
                    if let Some(refusal) = product_past_bound(ls.len(), rs.len()) {
                        crate::pipeline::record_refusal(refusal);
                        return vec![Value::Null];
                    }
                    let mut out = Vec::with_capacity(ls.len() * rs.len());
                    for l in &ls {
                        for r in &rs {
                            out.push(crate::stdlib::concat(*mode, l.clone(), r.clone()));
                        }
                    }
                    // one record of two: each field's part from the
                    // side it came from, the left's where both name
                    // it and the left's stays (`++?`)
                    if let (Some(lt), Some(rt)) = (left_tree, right_tree)
                        && let ([Value::Record(l)], [Value::Record(r)]) =
                            (ls.as_slice(), rs.as_slice())
                        && let [Ok(Value::Record(made))] = out.as_slice()
                    {
                        let parts = made
                            .iter()
                            .map(|(k, _)| {
                                let from_left = has(l, k)
                                    && (!has(r, k)
                                        || matches!(mode, crate::syntax::ast::ConcatMode::Keep));
                                let part = if from_left { lt.field(k) } else { rt.field(k) };
                                (k.clone(), part)
                            })
                            .collect();
                        hand_tree(operand, Prov::record(parts));
                    }
                    out
                }
            };
            rs.into_iter()
                .map(|out| match out {
                    Ok(v) => v,
                    Err(why) => {
                        crate::pipeline::record_refusal(format!("{}: {why}", mode.symbol()));
                        Value::Null
                    }
                })
                .collect()
        }
        // A row stands only on a concatenation's right, where the
        // arm above reads it.
        Operand::Row(_) => vec![Value::Null],
        // A typed projector stands where a field is declared — a
        // header item, a record key, a structured projector's item,
        // `map`'s body — never as a value (spec: Projectors, draft
        // 166): a trait describes a field, not a value. The unit
        // trait is the exception (ruling 2026-11-08): `::time<_h>`
        // as a value is the reading under the unit, null where it
        // does not read. And it is split by position (ruling
        // 2026-11-21): where data is read (a projection, a field,
        // an edge's property) the trait declares, so a bare number
        // or numeric text is read in the unit and a quantity
        // converted; on a value the query holds (a recall, a walk's
        // fact, an attached regula, a held value's meta) it only
        // converts, a quantity of the unit's dimension written in
        // the unit and anything else null, a bare number among it
        // (`| unit(h)` applies a unit there). Until 0.73 a held
        // number was minted too: `$.d<_km>` over 7 read 7_km. The
        // trait right of `=` (`%(a = $.d<_km>)`, [`Operand::InUnit`])
        // is the same trait on the same value and takes the same
        // split; the trait on the key (`%(a<_km> = $.d)`) declares
        // the field, whatever stands right of `=`.
        Operand::Typed {
            inner,
            typing: crate::Typing::Declared(crate::ColumnType::Unit(unit)),
        } => under_unit(
            inner,
            unit,
            forking(eval_operand(host, ext, inner, trace, scope)),
        ),
        Operand::InUnit { inner, unit } => under_unit(
            inner,
            unit,
            forking(eval_operand(host, ext, inner, trace, scope)),
        ),
        Operand::InOffset { inner, minutes } => {
            forking(eval_operand(host, ext, inner, trace, scope))
                .into_iter()
                .map(|v| crate::value::offset_reading_at(v, *minutes))
                .collect()
        }
        // The offset trait likewise (ruling 2026-11-10): `::at<+02:00>`
        // as a value is the instant declared or displayed at the
        // offset, null on what is no instant.
        Operand::Typed {
            inner,
            typing: crate::Typing::Declared(crate::ColumnType::Offset(minutes)),
        } => forking(eval_operand(host, ext, inner, trace, scope))
            .into_iter()
            .map(|v| crate::value::offset_reading_at(v, *minutes))
            .collect(),
        // A type on a read (spec: Projection values, "A type stands
        // on a read in the same way"; the user's ruling of
        // 2026-11-29, relayed by lang: "A property should be
        // interpreted as an instant just like units are:
        // ::length<_km> or ::date<instant>"): a value of the type
        // stands as it is, a text is read through the type's
        // coercion, a list item by item, and what does not read is
        // null and told when the run ends (NOT_OF_TYPE). It was
        // refused, "a trait describes a field, never a value".
        Operand::InType { inner, ty: t, .. }
        | Operand::Typed {
            inner,
            typing: crate::Typing::Declared(t),
        } => {
            let read = |v: Value| -> Value {
                if matches!(v, Value::Null) {
                    return v;
                }
                crate::value::cast_cell(&v, t).unwrap_or_else(|| {
                    // (under the read as it was written: a trait on a
                    // union branch's own projection is held as a read
                    // of the topic)
                    let site = match operand {
                        Operand::InType { site: Some(s), .. } => s.clone(),
                        _ => crate::syntax::unparse::operand(operand),
                    };
                    crate::value::ambient::record_uncast(&site, &t.trait_word(), || {
                        crate::value::held_text(&v)
                    });
                    Value::Null
                })
            };
            // A tuple and a list type read a list as ONE value. In a
            // body fed its context as a whole a bare projection is the
            // list of the members' values, one a member, and the type
            // reads each member's: `/books/* @| #(::title;
            // ::tags<@(text)>)`. (A tuple there took the whole stream
            // for one tuple, and every row answered null with
            // NOT_OF_TYPE.)
            let one_value = matches!(t, crate::ColumnType::Tuple(_) | crate::ColumnType::List(_));
            let each_member = scope.whole
                && match inner.as_ref() {
                    Operand::Rel {
                        steps,
                        projection: Some(_),
                        anchor: crate::syntax::ast::Anchor::Current,
                    } => steps.is_empty(),
                    // (`:marks` on the members' records)
                    Operand::Field {
                        base, bare: true, ..
                    } => matches!(base.as_ref(), Operand::Topic | Operand::Seed),
                    _ => false,
                };
            forking(eval_operand(host, ext, inner, trace, scope))
                .into_iter()
                .map(|v| match v {
                    Value::List(items)
                        if !one_value || (each_member && items.len() == scope.members.len()) =>
                    {
                        Value::list(items.iter().cloned().map(&read).collect())
                    }
                    v => read(v),
                })
                .collect()
        }
        // (a star or a level declares a column, and stands on no
        // value)
        // (The reason given was "a trait describes a field, never a
        // value", which a type on a read made untrue: a type and a
        // unit read a value. What is left here declares and reads
        // nothing; lang's remark of 2026-11-29.)
        Operand::Typed { inner, typing } => {
            let spelled = crate::syntax::unparse::operand(operand);
            let key = crate::syntax::ast::auto_field_name(inner)
                .map_or_else(|| "name".to_string(), crate::syntax::ast::display_name);
            crate::pipeline::record_refusal(format!(
                "'{spelled}' declares a column and reads nothing: a read has no column to \
                 declare; write it on the key, '%({key}{} = {})', or read the value under a \
                 type or a unit, '<int>', '<_km>'",
                typing.spelling(),
                crate::syntax::unparse::operand(inner)
            ));
            vec![Value::Null]
        }
        Operand::Neg(inner) | Operand::Desc(inner) => {
            forking(eval_operand(host, ext, inner, trace, scope))
                .into_iter()
                .map(crate::stdlib::functions::negated)
                .collect()
        }
        // The bare negation before an operator: the atom's truth
        // value, negated, as the condition `[!atom]` judges it.
        Operand::Not(inner, _) => {
            vec![Value::Bool(!operand_truth(host, ext, inner, trace, scope))]
        }
        // A reducing callee's first argument: the values it reaches
        // as one list, as the command's input would be; one value as
        // it is (draft 164).
        Operand::Gathered(inner) => vec![gathered(eval_operand(host, ext, inner, trace, scope))],
        // `v[&::n]`: the brackets of a value are resolved on the
        // thread that holds it, before any item is looked at, so the
        // projection reads that thread's node
        Operand::Deref(inner) => eval_operand(host, ext, inner, trace, scope),
        // A boolean group in operand position is its truth value —
        // and a comparison whose sides are one value each distributes
        // over a list on either side (ruling 2026-11-05: `@(22; 38) >
        // 35` → `@(false; true)`); several values on a side keep the
        // existential reading a predicate has.
        Operand::Group(e) => {
            if let PredExpr::Compare(l, op, r, site) = e.as_ref()
                && !matches!(r, Operand::Pattern(_))
            {
                // (in value position the truth value is computed
                // from what its sides read and keeps their origins:
                // spec, Provenance of a Value, "a comparison of a
                // property with a literal carries the property's
                // origins". A predicate's test runs under `tested`
                // and keeps none. Until 0.78 both sides were
                // discarded here too; lang's finding S10.)
                let lhs = eval_operand(host, ext, l, trace, scope);
                let rhs = eval_operand(host, ext, r, trace, scope);
                if lhs.len() == 1
                    && rhs.len() == 1
                    && (matches!(lhs[0], Value::List(_)) || matches!(rhs[0], Value::List(_)))
                {
                    let unlike = crate::stdlib::compare::Unlike::at(*site);
                    let compared = crate::stdlib::compare::compare_value(
                        &lhs[0],
                        *op,
                        &rhs[0],
                        &|e| host.scale_of(e),
                        Some(&unlike),
                    );
                    unlike.told(|| comparison_written(l, *op, r), || read_written(l));
                    return vec![match compared {
                        Ok(v) => v,
                        Err(why) => {
                            record_refusal(why);
                            Value::Null
                        }
                    }];
                }
                // the two sides are in hand: the comparison is judged
                // on them, as the predicate judges it. (It was handed
                // back to the predicate, which evaluated both sides a
                // second time: twice the work, and whatever a side
                // raised was counted twice.)
                ordinal_below_one(l, &lhs, *op, r, &rhs);
                // (and the negation that binds to the left side alone
                // is told here as the predicate tells it: "the run
                // says so in a warning (NEGATED_OPERAND)", spec,
                // which limits it to no bracket. The value position
                // took the first of the predicate's two tellings and
                // not this one, so `= 5 | (!$_ > 1)` answered false
                // with no word where `= 5 @| [!$_ > 1]` is told. The
                // review of 2026-12-17, evaluation W4.)
                negated_operand(e);
                return vec![Value::Bool(holds(l, &lhs, *op, r, &rhs, *site, &|e| {
                    host.scale_of(e)
                }))];
            }
            vec![Value::Bool(eval_pred_expr(host, ext, e, trace, scope))]
        }
        Operand::Ctx {
            index,
            steps,
            projection,
        } => host.ctx(ext, *index, steps, projection.as_ref(), trace, scope),
    }
}

/// Note which items of a list the index written as `spec` kept
/// ([`crate::pipeline::run::RunState::kept_items`]).
fn keep_items(spec: &IndexSpec, kept: crate::pipeline::run::KeptItems) {
    let by = spec as *const IndexSpec as usize;
    with_run(|s| s.kept_items = Some((by, kept)));
}

/// Whether a cursor operand's tail is bare — no path, no
/// projection — so the operand denotes the node itself: a reference
/// in value position.
pub(crate) fn bare_cursor(inner: &Operand) -> bool {
    matches!(
        inner,
        Operand::Rel {
            steps,
            projection: None,
            anchor: Anchor::Current,
        } if steps.is_empty()
    )
}

/// The `values` of `inner` under the unit trait glued to it, split
/// by position (ruling 2026-11-21): where data is read the trait
/// declares ([`crate::value::unit_reading`]); on a value the query
/// holds it only converts, and what is no quantity there answers
/// null and is told of when the run ends (NOT_A_QUANTITY).
fn under_unit(inner: &Operand, unit: &str, values: Vec<Value>) -> Vec<Value> {
    let held = matches!(
        inner,
        Operand::Recall(_)
            | Operand::WalkFact { .. }
            | Operand::PeerReg { .. }
            | Operand::ValueMeta { .. }
    );
    values
        .into_iter()
        .map(|v| match held {
            true => crate::value::unit_conversion(&v, unit, &mut |other, listed| {
                not_a_quantity(inner, unit, other, listed)
            }),
            // where data is read the trait declares, and what does
            // not read under it is null and told (NOT_OF_TYPE), under
            // the read as written; a trait on a union branch's own
            // projection is held as a read of the topic, and is told
            // of under the trait alone
            false => crate::value::unit_reading(v, unit, &mut |other| {
                let read = match inner {
                    Operand::Topic => String::new(),
                    inner => crate::syntax::unparse::operand(inner),
                };
                crate::value::ambient::record_uncast(
                    &format!("{read}<_{unit}>"),
                    &format!("_{unit}"),
                    || crate::value::held_text(other),
                );
            }),
        })
        .collect()
}

/// Tally a value that is no quantity under the unit trait on the
/// held value `inner` (NOT_A_QUANTITY, ruling 2026-11-21): the null
/// it answers is told when the run ends, with the spellings that
/// read it: the unit where the value is pushed or read, or `unit`
/// applied to what is held (it reads a list item by item, so the
/// same spelling serves a value that stood in one).
///
/// A walk's facts under the trait (the same day's last rulings): the
/// number a count brace puts among the totals is no slip of the
/// query's, so `@total<_u>` answers null for it in silence, as
/// `$total<_u>` does under a brace of another dimension; `$steps`
/// and `$iter` are counts, which carry no unit: the warning says so
/// and names no spelling (`| unit(h)` would turn two legs into two
/// hours).
fn not_a_quantity(inner: &Operand, unit: &str, other: &Value, _listed: bool) {
    use crate::syntax::ast::WalkFact;
    let counter = match inner {
        Operand::WalkFact {
            fact: WalkFact::Total | WalkFact::Totals,
            ..
        } => return,
        Operand::WalkFact { .. } => true,
        _ => false,
    };
    let held = crate::syntax::unparse::operand(inner);
    crate::value::ambient::record_unconverted(
        &format!("{held}<_{unit}>"),
        unit,
        || {
            if counter {
                return None;
            }
            let read = match inner {
                Operand::Recall(RegRef::Named(name)) => {
                    format!("write the unit where the value is pushed ('.{name}(::prop<_{unit}>)')")
                }
                _ => "write the unit where the value is read".to_string(),
            };
            Some(format!(
                "{read} or apply it to the held value ('{held} | unit({unit})')"
            ))
        },
        || crate::stdlib::functions::shown(other),
    );
}

/// A binary operand's values: an operand that reaches nothing is
/// null, one value (draft 164).
fn forking(values: Vec<Value>) -> Vec<Value> {
    if values.is_empty() {
        vec![Value::Null]
    } else {
        values
    }
}

/// Several values gathered into one list, as a constructor's item
/// and a reducing callee's input take them; one value as it is.
fn gathered(mut values: Vec<Value>) -> Value {
    if values.len() == 1 {
        values.pop().expect("one")
    } else {
        Value::list(values)
    }
}

/// A projector read on the standing node or topic: `:key`
/// the field read (a record's field, a table's column, a node's
/// core field), `::key` and `:::key` the node's ladders.
pub(crate) fn read_projection<H: Host>(
    host: &H,
    ext: &H::Ext,
    ladder: u8,
    key: &str,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    use crate::syntax::ast::{Anchor, Projection};
    let op = match ladder {
        // a list column's projector, `:@marks`: the list read
        l if l & LIST_READ != 0 => Operand::ValueMeta {
            base: Box::new(Operand::Topic),
            key: format!("@{key}"),
        },
        1 => Operand::Field {
            base: Box::new(Operand::Topic),
            name: key.to_string(),
            bare: true,
        },
        _ => Operand::Rel {
            steps: Vec::new(),
            projection: Some(match ladder {
                2 => Projection::Property(Some(key.to_string())),
                _ => Projection::AdapterMeta(key.to_string()),
            }),
            anchor: Anchor::Current,
        },
    };
    group_value(host, ext, &op, trace, scope)
}

/// The key a held value is after the reading colons (spec:
/// Projection by the Glued Colon, the key held): a text, or a
/// number by its text. A number so held is a key and never an
/// ordinal.
fn held_key(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.clone()),
        Value::Int(_) | Value::Float(_) => Some(v.to_string()),
        _ => None,
    }
}

/// The refusal of a cast option, `-c=:col<type>`, written in the
/// spelling of the other kind of column (spec: The Table, "List
/// columns": "Wherever a projector names the column the sigil goes
/// with it"): `-c=:tags<float>` on a list column, `-c=:@year<float>`
/// on a column of single values. `ty` is what the option declares,
/// a list type where it wrote the sigil.
fn cast_option_kind(name: &str, ty: &crate::ColumnType, kind: Option<bool>) -> Option<String> {
    let n = crate::syntax::unparse::name_text(name);
    let l = crate::syntax::unparse::list_name_text(name);
    match (kind, ty) {
        (Some(false), crate::ColumnType::List(item)) => {
            let w = item.trait_word();
            Some(format!(
                "'-c=:@{l}<{w}>' names a list column, and '{name}' holds single values: it is \
                 written '-c=:{n}<{w}>'"
            ))
        }
        (Some(true), ty) if !matches!(ty, crate::ColumnType::List(_)) => {
            let w = ty.trait_word();
            Some(format!(
                "'-c=:{n}<{w}>' names a column of single values, and '{name}' is a list column: \
                 it is written with the list sigil, '-c=:@{l}<{w}>'"
            ))
        }
        _ => None,
    }
}

/// The refusal of a star's exclusion written in the spelling of the
/// other kind of column (spec: The Table, "List columns"): `-:tags`
/// on a list column, `-:@year` on a column of single values. `kind`
/// is the column's ([`crate::Table::list_column`]); a column with no
/// value in any row is left out under either.
fn minus_item_kind(name: &str, list: bool, kind: Option<bool>) -> Option<String> {
    let n = crate::syntax::unparse::name_text(name);
    let l = crate::syntax::unparse::list_name_text(name);
    match (kind, list) {
        (Some(true), false) => Some(format!(
            "'-:{n}' leaves out a column of single values, and '{name}' is a list column: it is \
             written with the list sigil, '-:@{l}'"
        )),
        (Some(false), true) => Some(format!(
            "'-:@{l}' leaves out a list column, and '{name}' holds single values: it is written \
             '-:{n}'"
        )),
        _ => None,
    }
}

/// The mark on the ladder a projector's read is asked by, for a list
/// column's projector (`:@marks`, [`crate::Typing::List`]): the read
/// is the LIST read of the key, where the same key under one colon
/// is the plain read. (A held projector for a list column, what
/// `header` and `fields` answer, read its column by the plain read
/// and was refused on the very table that answered it.)
pub(crate) const LIST_READ: u8 = 0x40;

/// The ladder a projector's read is asked by: its colons, marked
/// for a list column's projector.
fn read_ladder(ladder: u8, typing: Option<&crate::Typing>) -> u8 {
    match typing.is_some_and(crate::Typing::is_list) {
        true => ladder | LIST_READ,
        false => ladder,
    }
}

/// Every projector in `v`, at any depth of lists, records
/// and tables, replaced by `read`'s reading of it; every other
/// value kept (spec: The Projection Operator).
pub(crate) fn walk_projections(v: Value, read: &dyn Fn(u8, &str) -> Value) -> Value {
    match v {
        // a projector that holds a level (`:bar:@(:A; :B)`, a
        // header's nested reading): the name read, and the level
        // below read on that reading, as the glued colon applies a
        // list to a value
        Value::Projection {
            ladder,
            key,
            typing: Some(crate::Typing::Levels(below)),
        } => {
            let base = read(ladder, &key);
            let under = |l: u8, k: &str| match l {
                1 => crate::pipeline::commands::record_field(base.clone(), k),
                // (a list column under the level, `:bar:@(:@A)`)
                l if l == 1 | LIST_READ => crate::pipeline::commands::list_field(base.clone(), k),
                _ => Value::Null,
            };
            Value::list(
                below
                    .into_iter()
                    .map(|x| walk_projections(x, &under))
                    .collect(),
            )
        }
        // a typed projector casts what it reads (draft 166): the
        // column's cells, or the one value, into its declaration
        Value::Projection {
            ladder,
            key,
            typing,
        } => cast_reading(
            read(read_ladder(ladder, typing.as_ref()), &key),
            &key,
            typing,
        ),
        Value::List(items) => Value::list(
            items
                .iter()
                .cloned()
                .map(|x| walk_projections(x, read))
                .collect(),
        ),
        Value::Record(fields) => Value::Record(
            fields
                .into_iter()
                .map(|(k, x)| (k, walk_projections(x, read)))
                .collect(),
        ),
        Value::Table(t) => {
            let rows = t
                .rows()
                .map(|r| r.iter().map(|x| walk_projections(x, read)).collect())
                .collect();
            Value::table(t.with_rows(rows))
        }
        other => other,
    }
}

/// [`walk_projections`] over a value that was built with its
/// provenance tree, in a run that tracks: what a projector in a
/// field or an item reads is caught under a frame of its own and
/// becomes that part's origins, where the walk alone lets it fall
/// into the whole's. A record on the explicit topic with a typed
/// item, `$_:%(::title; ::lines<float>)`, holds the item as a
/// projector until this walk, and its part was empty (found on the
/// candidates of 0.78: the record after the pipe and the record
/// glued to a path print the field's origin). The value is the one
/// [`walk_projections`] answers, each level rebuilt as there. A
/// level whose tree has no parts is read as one value, and keeps
/// none.
fn walk_projections_tree(v: Value, tree: Prov, read: &dyn Fn(u8, &str) -> Value) -> (Value, Prov) {
    fn holds(v: &Value) -> bool {
        match v {
            Value::Projection { .. } => true,
            Value::List(items) => items.iter().any(holds),
            Value::Record(fields) => fields.iter().any(|(_, x)| holds(x)),
            Value::Table(t) => t.rows().any(|r| r.iter().any(|c| holds(&c))),
            _ => false,
        }
    }
    if !holds(&v) {
        return (v, tree);
    }
    match v {
        Value::Record(fields) if !tree.parts.is_empty() => {
            let mut parts = Vec::with_capacity(tree.parts.len());
            let fields = fields
                .into_iter()
                .map(|(k, x)| {
                    let (x, part) = walk_projections_tree(x, tree.part(&k), read);
                    parts.push((k.clone(), part));
                    (k, x)
                })
                .collect();
            (Value::Record(fields), Prov::record(parts))
        }
        Value::List(items) if !tree.parts.is_empty() => {
            let mut parts = Vec::with_capacity(items.len());
            let items = items
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, x)| {
                    let (x, part) = walk_projections_tree(x, tree.item(i), read);
                    parts.push(part);
                    x
                })
                .collect();
            (Value::list(items), Prov::list(parts))
        }
        other => {
            let (value, read_now) = capture(|| walk_projections(other, read));
            note_all(&read_now);
            let mut origins = tree.origins.clone();
            origins.union(&read_now);
            (value, Prov::leaf(origins))
        }
    }
}

/// One label of a double-bracket lookup: a value, or a range with
/// both ends in.
pub(crate) enum LabelSpec {
    One(Value),
    /// `[[@(x; y)]]` — several labels from a list
    Many(Vec<Value>),
    Range(Value, Value),
}

/// `v[[…]]` (spec: Indexing a Value, draft 166): on a record the
/// field under the key, compared as a value (one label the value,
/// several a record of the fields found); on an indexed table the
/// rows carrying the label, compared against the index's type (one
/// label on one row the row record, else the rows as a table under
/// the same index); a table with no index, a list and any other value
/// refuse, each with its pointer.
pub(crate) fn label_lookup(
    v: Value,
    specs: &[LabelSpec],
    scale: crate::stdlib::arith::UnitScale,
) -> Result<Value, String> {
    use crate::stdlib::compare::value_cmp;
    use std::cmp::Ordering;
    let within = |x: &Value, a: &Value, b: &Value| {
        matches!(
            value_cmp(a, x, scale),
            Some(Ordering::Less | Ordering::Equal)
        ) && matches!(
            value_cmp(x, b, scale),
            Some(Ordering::Less | Ordering::Equal)
        )
    };
    match v {
        Value::Record(r) => {
            // a label meets a key as a value, and nothing coerces
            // them (a record is free-form where a table is typed): a
            // text finds a text key only, the literal `2013-01-02`
            // the instant key
            let find = |k: &Value| r.find_key(k);
            let mut hits: Vec<usize> = Vec::new();
            for s in specs {
                match s {
                    LabelSpec::One(k) => {
                        let hit = find(k);
                        // one label alone is a read of that field,
                        // tallied as `:name` is (UNKNOWN_FIELD)
                        if specs.len() == 1 {
                            crate::value::ambient::field_read(
                                &r,
                                &crate::value::Record::key_text(k),
                                hit.is_some(),
                            );
                        }
                        if let Some(i) = hit {
                            hits.push(i);
                        } else if specs.len() == 1 {
                            return Ok(Value::Null);
                        }
                    }
                    LabelSpec::Many(ks) => hits.extend(ks.iter().filter_map(find)),
                    LabelSpec::Range(a, b) => {
                        hits.extend((0..r.len()).filter(|&i| within(&r.key(i), a, b)));
                    }
                }
            }
            if let [LabelSpec::One(_)] = specs {
                return Ok(hits.first().map(|&i| r[i].1.clone()).unwrap_or(Value::Null));
            }
            Ok(Value::Record(r.filter_fields(|i, _| hits.contains(&i))))
        }
        Value::Table(t) if t.index > 1 => {
            // a composite index: the labels given are the levels,
            // outer first (`t[["bar"; "one"]]` one row, `t[["bar"]]`
            // the sub-table under the outer label indexed by what
            // remains); a list of labels (`t[[@(x; y)]]`) several
            // outer labels, as a table
            if let [LabelSpec::Many(many)] = specs {
                let rows: Vec<usize> = many.iter().flat_map(|l| t.rows_at_levels(std::slice::from_ref(l))).collect();
                return Ok(Value::table(t.take_rows(&rows)));
            }
            let levels: Vec<Value> = specs
                .iter()
                .map(|s| match s {
                    LabelSpec::One(v) => Ok(v.clone()),
                    LabelSpec::Many(_) => Err("a list of labels stands alone in the double bracket: t[[@(x; y)]]".to_string()),
                    LabelSpec::Range(_, _) => Err("a range reads one level of a composite index at a time: t[[a..b]] on the outer level alone is not yet a form".to_string()),
                })
                .collect::<Result<_, _>>()?;
            if levels.len() > t.index {
                return Err(format!(
                    "the index has {} levels ({}), and {} labels were given",
                    t.index,
                    t.level_names().join(", "),
                    levels.len()
                ));
            }
            let rows = t.rows_at_levels(&levels);
            if levels.len() == t.index {
                return Ok(if rows.len() == 1 {
                    t.row(rows[0] + 1).unwrap_or(Value::Null)
                } else if rows.is_empty() {
                    Value::Null
                } else {
                    Value::table(t.take_rows(&rows))
                });
            }
            Ok(Value::table(t.sub_table(&rows, levels.len())))
        }
        Value::Table(t) => {
            if t.index == 0 {
                return Err(
                    "the table has no index to look a label up in: name one with #(-i=:col), or read a row by ordinal, t[n]"
                        .into(),
                );
            }
            let labels = t.labels().unwrap_or_default();
            let ty = t.types().first().cloned();
            let cast = |x: &Value| match &ty {
                Some(ty) => crate::value::cast_cell(x, ty).unwrap_or_else(|| x.clone()),
                None => x.clone(),
            };
            // on a tuple index a list written in the brackets is ONE
            // label, the tuple itself
            let tuple_index = matches!(ty, Some(crate::ColumnType::Tuple(_)));
            let specs: Vec<LabelSpec> = specs
                .iter()
                .map(|s| match s {
                    LabelSpec::Many(ks) if tuple_index => LabelSpec::One(Value::list(ks.clone())),
                    LabelSpec::One(v) => LabelSpec::One(v.clone()),
                    LabelSpec::Many(ks) => LabelSpec::Many(ks.clone()),
                    LabelSpec::Range(a, b) => LabelSpec::Range(a.clone(), b.clone()),
                })
                .collect();
            let specs = specs.as_slice();
            let mut rows: Vec<usize> = Vec::new();
            for s in specs {
                match s {
                    LabelSpec::One(k) => {
                        let k = cast(k);
                        rows.extend(labels.iter().enumerate().filter(|(_, l)| l.same_key(&k)).map(|(i, _)| i));
                    }
                    LabelSpec::Many(ks) => {
                        for k in ks {
                            let k = cast(k);
                            rows.extend(labels.iter().enumerate().filter(|(_, l)| l.same_key(&k)).map(|(i, _)| i));
                        }
                    }
                    LabelSpec::Range(a, b) => {
                        let (a, b) = (cast(a), cast(b));
                        rows.extend(labels.iter().enumerate().filter(|(_, l)| within(l, &a, &b)).map(|(i, _)| i));
                    }
                }
            }
            if let [LabelSpec::One(_)] = specs
                && rows.len() <= 1
            {
                return Ok(rows.first().and_then(|&i| t.row(i + 1)).unwrap_or(Value::Null));
            }
            Ok(Value::table(t.take_rows(&rows)))
        }
        Value::List(_) => Err(
            "a list is indexed by ordinal, [n]; the double bracket looks a label up on an indexed table, or a key on a record"
                .into(),
        ),
        other => Err(format!(
            "the double bracket looks a label up on an indexed table or a key on a record, not {}",
            crate::stdlib::kind_of(&other)
        )),
    }
}

/// A projector's reading cast into its declared type (spec:
/// Projectors, draft 166): a list cell by cell, a scalar as one; a
/// value that does not cast refuses naming the field, and the
/// reading is null. A bare projector or the star casts nothing.
pub(crate) fn cast_reading(v: Value, key: &str, typing: Option<crate::Typing>) -> Value {
    let Some(ty) = typing.as_ref().and_then(crate::Typing::declared) else {
        return v;
    };
    let cast_one = |c: &Value| crate::value::cast_cell(c, &ty);
    match &v {
        Value::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, c) in items.iter().enumerate() {
                match cast_one(c) {
                    Some(x) => out.push(x),
                    None => {
                        crate::pipeline::record_refusal(format!(
                            "'{key}' is declared {}, and item {} holds {}, which does not cast to it",
                            ty.word(),
                            i + 1,
                            crate::value::held_text(c)
                        ));
                        return Value::Null;
                    }
                }
            }
            Value::list(out)
        }
        Value::Record(_) | Value::Table(_) | Value::Foreign(_) => v,
        c => match cast_one(c) {
            Some(x) => x,
            None => {
                crate::pipeline::record_refusal(format!(
                    "'{key}' is declared {}, and holds {}, which does not cast to it",
                    ty.word(),
                    crate::value::held_text(c)
                ));
                Value::Null
            }
        },
    }
}

/// [`cast_reading`] of ONE value, as a record's item or a declared
/// field holds it: under a tuple or a list type the value is read
/// whole, where [`cast_reading`] reads a list as a column's cells.
/// (A typed item of a record went through the column's reading: a
/// list-valued property under a tuple type was refused, "item 1
/// holds 3", and under a list type each of its items became a list
/// of one.) A scalar type reads a list item by item either way.
pub(crate) fn cast_value(v: Value, key: &str, typing: Option<crate::Typing>) -> Value {
    let Some(ty) = typing.as_ref().and_then(crate::Typing::declared) else {
        return v;
    };
    if matches!(v, Value::Null)
        || !matches!(ty, crate::ColumnType::Tuple(_) | crate::ColumnType::List(_))
    {
        return cast_reading(v, key, typing);
    }
    crate::value::cast_cell(&v, &ty).unwrap_or_else(|| {
        crate::pipeline::record_refusal(format!(
            "'{key}' is declared {}, and holds {}, which does not cast to it",
            ty.word(),
            crate::value::held_text(&v)
        ));
        Value::Null
    })
}

/// A quarq run on the thread (spec: Quarqs): its body as the tail of
/// a pipe on the scope's topic — or its node, when there is no topic
/// — late bound, the registers and the cursor read here.
pub(crate) fn run_quarq<H: Host>(
    host: &H,
    ext: &H::Ext,
    q: &crate::value::Quarq,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    let piped = Operand::Piped {
        expr: Box::new(Operand::Seed),
        commands: (*q.body).clone(),
    };
    operand_scalar(host, ext, &piped, trace, scope)
}

/// A value a command takes a command through — a key of a keyed
/// aggregate, the body of `map` — resolved where it is a held quarq
/// or projector (spec: Quarqs): the quarq runs on the thread, a
/// structure of projectors is read on it, anything else is itself.
pub(crate) fn apply_held<H: Host>(
    host: &H,
    ext: &H::Ext,
    v: Value,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    match v {
        Value::Quarq(q) => run_quarq(host, ext, &q, trace, scope),
        v if v.holds_projector() => {
            let read =
                |ladder: u8, key: &str| read_projection(host, ext, ladder, key, trace, scope);
            walk_projections(v, &read)
        }
        v => v,
    }
}

/// Whether an expression holds a dereferenced projection, `&::n`.
pub(crate) fn holds_deref(op: &Operand) -> bool {
    struct Seen(bool);
    impl crate::syntax::ast::visit::Visitor for Seen {
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Deref(_) => self.0 = true,
                _ => crate::syntax::ast::visit::walk_operand(self, o),
            }
        }
    }
    let mut seen = Seen(false);
    crate::syntax::ast::visit::Visitor::operand(&mut seen, op);
    seen.0
}

/// A value index's spec with its expression read (`[@(2; 4)]`,
/// `[$.pos]`): an integer the ordinal, a list of integers the
/// ordinal list; any other spec as written.
pub(crate) fn resolve_index_spec<H: Host>(
    host: &H,
    ext: &H::Ext,
    spec: &IndexSpec,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Result<IndexSpec, String> {
    match spec {
        IndexSpec::Expr(e) => {
            let read = |o: &Operand| operand_value(host, ext, o, trace, scope);
            spec_of_pick(crate::pipeline::computed_pick(e, &read)?)
        }
        other => Ok(other.clone()),
    }
}

/// The index a computed bracket's value spells
/// ([`computed_pick`](crate::pipeline::computed_pick)): an ordinal,
/// a range, or a list of ordinals.
fn spec_of_pick(pick: Option<crate::syntax::ast::Predicate>) -> Result<IndexSpec, String> {
    match pick {
        Some(crate::syntax::ast::Predicate::Index(n)) => Ok(IndexSpec::At(n)),
        // a range read by its bounds (`v[1..($.n)]`,
        // `v[..($.n)]`): the range it would be written
        Some(crate::syntax::ast::Predicate::Range(a, b, s)) => Ok(IndexSpec::Range(a, b, s)),
        // (every part of the positions `computed_pick`
        // answers is an ordinal: a part that were none
        // answered the item at ordinal 0, which is no item,
        // with no word. It takes the refusal below. The
        // review of 2026-12-17, evaluation D2.)
        Some(crate::syntax::ast::Predicate::Positions(parts)) => parts
            .iter()
            .map(|p| match p {
                crate::syntax::ast::Predicate::Index(n) => Ok(IndexSpec::At(*n)),
                _ => Err(
                    "an index read from an expression is a number or a list of numbers".to_string(),
                ),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(IndexSpec::List),
        _ => Err("an index read from an expression is a number or a list of numbers".into()),
    }
}

/// A fact of the `level`-th quantifier around the read, counted
/// from the nearest (rulings 2026-11-21). The quantifiers are the
/// walks in scope (a group's guard, a push inside the group, the one
/// command after it: [`Scope::walks`]) and those at work that no
/// scope carries (a quantified push in its round, a step of a group
/// being tried: [`crate::pipeline::run::QFrame`]), in the order of
/// their nesting. A quantified push has an iteration and nothing
/// else; a walk has all four. A level that no quantifier stands at
/// is refused: the parser refuses it where the text shows it, and
/// this is the refusal of a quarq run where none encloses it.
///
/// No fact takes a unit of its own (rulings 2026-11-21): the total
/// is the last brace's, `@total` every brace's; `$total<_h>`
/// converts as the trait does on any held value, and the total of
/// one dimension is the list's item, `@total[<_h>]`.
fn walk_fact<X: Attachment>(
    scope: Scope<'_, X>,
    fact: crate::syntax::ast::WalkFact,
    level: usize,
) -> Value {
    use crate::pipeline::run::QFrame;
    use crate::syntax::ast::WalkFact;
    use crate::thread::WalkLevels;
    enum Level<'a, W> {
        Push(usize),
        /// A step being tried: the round at this level, the steps
        /// with the step.
        Step(usize, usize),
        /// A walk in scope and the level of its nest (an index into
        /// its rounds).
        Walk(&'a W, usize),
    }
    let mut in_scope: Vec<Level<'_, X::Walk>> = Vec::new();
    for w in scope.walks() {
        for i in (0..w.rounds().len()).rev() {
            in_scope.push(Level::Walk(w, i));
        }
    }
    let n = in_scope.len();
    let mut in_scope = in_scope.into_iter();
    let mut taken = 0usize;
    let mut levels: Vec<Level<'_, X::Walk>> = Vec::new();
    for frame in crate::pipeline::run::quantifiers() {
        let enclosing = match &frame {
            QFrame::Push { enclosing, .. } | QFrame::Step { enclosing, .. } => *enclosing,
        };
        // the walks that began inside the frame stand before it
        for _ in 0..n.saturating_sub(enclosing).saturating_sub(taken) {
            if let Some(l) = in_scope.next() {
                levels.push(l);
                taken += 1;
            }
        }
        match frame {
            QFrame::Push { round, .. } => levels.push(Level::Push(round)),
            QFrame::Step { rounds, steps, .. } => {
                levels.extend(
                    rounds
                        .iter()
                        .zip(steps.iter())
                        .rev()
                        .map(|(r, s)| Level::Step(*r, *s)),
                );
            }
        }
    }
    levels.extend(in_scope);
    let name = fact.spelling(level);
    let refuse = |why: String| {
        crate::pipeline::record_refusal(why);
        Value::Null
    };
    match levels.get(level.saturating_sub(1)) {
        None => refuse(match levels.len() {
            0 => format!("'{name}' reads a quantifier around it, and none encloses it here"),
            1 => format!(
                "'{name}' counts {level} quantifiers outward, and one encloses it here: '{}'",
                fact.spelling(1)
            ),
            k => format!(
                "'{name}' counts {level} quantifiers outward, and {k} enclose it here: the \
                 outermost is '{}'",
                fact.spelling(k)
            ),
        }),
        Some(Level::Push(round)) => match fact {
            WalkFact::Iter => Value::Int(*round as i64),
            _ => refuse(format!(
                "'{name}' reads a walk, and the quantifier it names here is a quantified \
                 push, which takes no steps: its rounds are '{}'",
                WalkFact::Iter.spelling(level)
            )),
        },
        Some(Level::Step(round, steps)) => match fact {
            WalkFact::Iter => Value::Int(*round as i64),
            WalkFact::Steps => Value::Int(*steps as i64),
            _ => refuse(format!(
                "'{name}' in a step's own predicate: the weight of the edge being tried is \
                 not folded yet; test it in the group's guard, after the braces"
            )),
        },
        Some(Level::Walk(w, i)) => match fact {
            WalkFact::Iter => Value::Int(w.rounds()[*i] as i64),
            // each level of a nest counts from its own start
            WalkFact::Steps => Value::Int(w.steps_at(*i) as i64),
            // (a group around the walk keeps its own total and costs
            // since 0.75: `$total2` is the weight under its braces)
            _ => match w.fact_at(*i, fact) {
                Some(v) => v,
                None => refuse(format!(
                    "'{name}' reads a group that holds another quantified group: its \
                     weight is not kept apart from the inner walk's, which '{}' reads",
                    fact.spelling(1)
                )),
            },
        },
    }
}

/// Evaluate a value expression against `node`, reduced to its first
/// value (null when it selects nothing).
pub(crate) fn operand_scalar<H: Host>(
    host: &H,
    ext: &H::Ext,
    expr: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    eval_operand(host, ext, expr, trace, scope)
        .into_iter()
        .next()
        .unwrap_or(Value::Null)
}

/// Record-convention arguments with each field's provenance: every
/// field expression is evaluated under its own read frame.
/// A field's value is what its operand yields (as for
/// a computed push): one value itself, several as a list, none as
/// null — so `%(where = (//token->place::lemma @| unique))` holds
/// the list and an aggregate is not needed to keep it.
pub(crate) fn record_fields_prov<H: Host>(
    args: &[Arg],
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Result<Vec<(String, Value, Prov)>, String> {
    let (record, provs) = record_build(args, host, ext, trace, scope)?;
    Ok(record
        .into_fields()
        .into_iter()
        .zip(provs)
        .map(|((k, v), p)| (k, v, p))
        .collect())
}

/// The nodes an item of a record constructor reaches where it
/// carries no name of its own ([`crate::syntax::ast::node_item`];
/// ruling 2026-11-18): a path's own threads (in value position a
/// bare path is the test that it reaches something), any other form
/// by its value, which must be a node or a list of nodes.
fn node_item_exts<H: Host>(
    host: &H,
    ext: &H::Ext,
    e: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Result<Vec<H::Ext>, String> {
    if let Operand::Rel {
        steps,
        projection: None,
        anchor,
    } = e
    {
        return Ok(crate::pipeline::run::out_of_row_reach(|| {
            host.rel_threads(ext, steps, anchor, None, trace, scope)
        })
        .into_iter()
        .map(|(x, _, _)| x)
        .collect());
    }
    let mut exts = Vec::new();
    for v in eval_operand(host, ext, e, trace, scope)
        .iter()
        .flat_map(|v| match v {
            Value::List(items) => items.to_vec(),
            one => vec![one.clone()],
        })
    {
        match v {
            Value::Node(n) => exts.push(host.ext_at(crate::NodeId(n.id))),
            other => {
                return Err(format!(
                    "a record field needs a name: the item answers {}, which is no node; give \
                     it a key, %(name = …)",
                    crate::stdlib::kind_of(&other)
                ));
            }
        }
    }
    Ok(exts)
}

/// The fields a node item brings: every property of the nodes, each
/// under its own name, in the order first met. One node gives its
/// values; several give lists aligned by node, null where a node
/// lacks the property, as written projections gather.
fn node_item_fields<H: Host>(host: &H, exts: &[H::Ext]) -> Vec<(String, Value)> {
    let mut names: Vec<String> = Vec::new();
    for x in exts {
        for n in host.property_names_of(x) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
        .into_iter()
        .map(|name| {
            let read = |x: &H::Ext| host.property_of(x, &name).unwrap_or(Value::Null);
            let value = match exts {
                [one] => read(one),
                many => Value::list(many.iter().map(read).collect()),
            };
            (name, value)
        })
        .collect()
}

/// The record constructor's build (spec: Record, draft 166): the
/// record with its typed keys and its declarations, and one
/// provenance per field. `record_fields_prov` is the text-keyed view
/// for the callers that read the fields as a key.
pub(crate) fn record_build<H: Host>(
    args: &[Arg],
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Result<(crate::value::Record, Vec<Prov>), String> {
    use crate::value::{ColumnType, Record};
    let mut fields: Vec<(String, Value, Prov)> = Vec::new();
    // the typed key and the declaration per field, in step
    let mut keys: Vec<Option<Value>> = Vec::new();
    let mut declared: Vec<Option<ColumnType>> = Vec::new();
    let mut keys_type: Option<ColumnType> = None;
    let mut values_type: Option<ColumnType> = None;
    // whether a node stood as an item: its names are known only
    // here, so a field written after it under one of them is
    // refused at the build
    let mut node_items = false;
    // what `:*` leaves out (ruling 2026-11-05): the fields the items
    // produce (a bare `:k`, the key of `name = expr`) and the ones a
    // rename takes whole (`new = :old`)
    let taken: Vec<String> = {
        let mut v = Vec::new();
        let mut it = args.iter().peekable();
        while let Some(a) = it.next() {
            let produced = match a {
                Arg::Lit(Value::Str(name)) => Some(name.clone()),
                Arg::Key(k) => Some(Record::key_text(k)),
                _ => None,
            };
            if let Some(name) = produced {
                v.push(name);
                if let Some(Arg::Expr(Operand::Field {
                    base, name: old, ..
                })) = it.peek()
                    && matches!(**base, Operand::Topic)
                    && old != "*"
                {
                    v.push(old.clone());
                }
                continue;
            }
            match a {
                Arg::Expr(Operand::Field { base, name, .. })
                    if matches!(**base, Operand::Topic) && name != "*" =>
                {
                    v.push(name.clone());
                }
                Arg::Expr(Operand::Typed { inner, .. }) => {
                    if let Some(k) = crate::syntax::ast::auto_field_name(inner) {
                        v.push(k.to_string());
                    }
                }
                // `-:b` — the star leaves it out (ruling AS144)
                Arg::Expr(Operand::MinusItem { name, .. }) => v.push(name.clone()),
                _ => {}
            }
        }
        v
    };
    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        match arg {
            // a template hole never reaches a record build: the fill
            // replaces it before anything runs
            Arg::Hole(_) => {}
            Arg::Lit(Value::Str(_)) | Arg::Key(_) => {
                let (name, key) = match arg {
                    Arg::Lit(Value::Str(name)) => (name.clone(), None),
                    Arg::Key(k) => (Record::key_text(k), Some(k.clone())),
                    _ => unreachable!(),
                };
                let mut decl = None;
                let (value, prov) = match args.next() {
                    // `price<float> = …` — the declared field: its
                    // value cast into the key's type (draft 166)
                    Some(Arg::Expr(Operand::Typed { inner, typing })) => {
                        let (v, o) = capture(|| operand_value(host, ext, inner, trace, scope));
                        decl = typing.declared();
                        (cast_value(v, &name, Some(typing.clone())), Prov::leaf(o))
                    }
                    Some(Arg::Expr(e)) => operand_tree(host, ext, e, trace, scope),
                    Some(Arg::Lit(v)) => (v.clone(), Prov::default()),
                    Some(Arg::Range(_, _))
                    | Some(Arg::Key(_))
                    | Some(Arg::Named { .. })
                    | Some(Arg::Opt { .. })
                    | Some(Arg::Pairs { .. })
                    | Some(Arg::Hole(_))
                    | None => (Value::Null, Prov::default()),
                };
                fields.push((name, value, prov));
                keys.push(key);
                declared.push(decl);
            }
            // `%(--keys=instant; --values=int)`: every key, every
            // value declared (either alone)
            Arg::Opt {
                name,
                value: Some(Operand::Lit(Value::Str(word))),
            } if matches!(name.as_str(), "--keys" | "--values") => {
                let ty = ColumnType::from_word(word);
                if name == "--keys" {
                    keys_type = ty;
                } else {
                    values_type = ty;
                }
            }
            // `%(:props...)` — the spread: the projections the item
            // reads spread into fields keyed by their bare keys,
            // each read on the cursor; two with one key refuse
            Arg::Expr(Operand::Spread(inner)) => {
                let (v, o) = capture(|| operand_value(host, ext, inner, trace, scope));
                let items = match v {
                    Value::List(items) => items.to_vec(),
                    one @ Value::Projection { .. } => vec![one],
                    other => {
                        return Err(format!(
                            "the spread takes a list of projections, not {}",
                            crate::stdlib::kind_of(&other)
                        ));
                    }
                };
                for item in items {
                    let Value::Projection {
                        ladder,
                        key,
                        typing,
                    } = item
                    else {
                        return Err(format!(
                            "the spread takes projections; {} is none",
                            item.display_form()
                        ));
                    };
                    if fields.iter().any(|(f, _, _)| *f == key) {
                        return Err(format!(
                            "two projections share the bare key '{key}' ({}); the record keys by it",
                            Value::projection_spelling(ladder, &key)
                        ));
                    }
                    let value = read_projection(
                        host,
                        ext,
                        read_ladder(ladder, typing.as_ref()),
                        &key,
                        trace,
                        scope,
                    );
                    let value = cast_value(value, &key, typing);
                    fields.push((key, value, Prov::leaf(o.clone())));
                }
            }
            // `%(::price<float>)` — the bare typed projector keys its
            // own field and declares it: `%(price<float> = ::price)`
            Arg::Expr(Operand::Typed { inner, typing }) => {
                let name = crate::syntax::ast::auto_field_name(inner)
                    .unwrap_or_default()
                    .to_string();
                let (v, o) = capture(|| operand_value(host, ext, inner, trace, scope));
                let held = match crate::thread::prov::tracking() {
                    true => held_prov(inner, &scope),
                    false => None,
                };
                fields.push((
                    name.clone(),
                    cast_reading(v, &name, Some(typing.clone())),
                    held.unwrap_or_else(|| Prov::leaf(o)),
                ));
                keys.push(None);
                declared.push(typing.declared());
            }
            // `%(:*; -:b)` — the field the star leaves out (ruling
            // AS144): no field of its own. One the record lacks
            // leaves the record as it is and is told as a missing
            // field is (UNKNOWN_FIELD). Until 0.78 the item was read
            // as the reverse arrow, which gave no node on a record,
            // and the record came back whole with nothing said.
            Arg::Expr(Operand::MinusItem { name, list }) => {
                if let Some(Value::Record(r)) = scope.topic {
                    crate::value::ambient::field_read(r, name, r.get(name).is_some());
                    // (a field that holds a list is left out under
                    // either spelling, as it is read; its single
                    // value under the sigil is refused, as its read)
                    if *list && !matches!(r.get(name), None | Some(Value::List(_) | Value::Null)) {
                        let n = crate::syntax::unparse::name_text(name);
                        let l = crate::syntax::unparse::list_name_text(name);
                        return Err(format!(
                            "'-:@{l}' leaves out a list, and the field '{name}' holds a single \
                             value: it is written '-:{n}'"
                        ));
                    }
                }
            }
            // `%(:*; …)` — the rest: the topic record's fields the
            // items neither produce nor take, in its order, where it
            // stands (ruling 2026-11-05)
            Arg::Expr(Operand::Field { base, name, .. })
                if matches!(**base, Operand::Topic) && name == "*" =>
            {
                let Some(Value::Record(r)) = scope.topic else {
                    return Err(
                        "':*' stands in a projector over a record (r:%(:*; …)) or a table (t:#(:*; …)): the rest of its fields or columns".into(),
                    );
                };
                for (k, v) in r.iter() {
                    if !taken.iter().any(|t| t == k) {
                        if fields.iter().any(|(f, _, _)| f == k) {
                            return Err(format!("'{k}' is already a field of the record"));
                        }
                        // (the field's own part of the record's
                        // tree: every rest field took the whole's)
                        fields.push((
                            k.clone(),
                            v.clone(),
                            scope.prov.map(|p| p.field(k)).unwrap_or_default(),
                        ));
                    }
                }
            }
            // A node as an item (ruling 2026-11-18): the constructor
            // takes it as it takes a projection, and reads it as all
            // of the node's property projections, each naming itself
            // (`::` properties only; a core field or adapter
            // metadata is written out). One node gives its values;
            // several give one record of lists aligned by node, null
            // where a node lacks the property, as written
            // projections gather. The names are the nodes', so a
            // name met twice is refused here, where the record is
            // built.
            Arg::Expr(e)
                if crate::syntax::ast::auto_field_name(e).is_none()
                    && crate::syntax::ast::node_item(e) =>
            {
                let (exts, o) = capture(|| node_item_exts(host, ext, e, trace, scope));
                for (name, value) in node_item_fields(host, &exts?) {
                    if fields.iter().any(|(f, _, _)| *f == name) {
                        return Err(format!(
                            "'{name}' is already a field of the record, and the node brings a \
                             property of that name: give one of the two a key"
                        ));
                    }
                    fields.push((name, value, Prov::leaf(o.clone())));
                }
                node_items = true;
            }
            Arg::Expr(e) => {
                let name = crate::syntax::ast::auto_field_name(e)
                    .unwrap_or_default()
                    .to_string();
                let (v, o) = capture(|| operand_value(host, ext, e, trace, scope));
                // (a read of a value the thread holds keeps that
                // value's own part, `r:%(:title)`, as the keyed field
                // does through `operand_tree`)
                let held = match crate::thread::prov::tracking() {
                    true => held_prov(e, &scope),
                    false => None,
                };
                fields.push((name, v, held.unwrap_or_else(|| Prov::leaf(o))));
            }
            Arg::Lit(v) => fields.push((String::new(), v.clone(), Prov::default())),
            // The pairwise fields: the names, then the values, in
            // order; the counts must agree and no name may repeat.
            Arg::Pairs {
                keys: key_list,
                values,
            } => {
                let k = operand_value(host, ext, key_list, trace, scope);
                let (v, o) = capture(|| operand_value(host, ext, values, trace, scope));
                let names: Vec<String> = match &k {
                    Value::List(l) => l
                        .iter()
                        .map(|n| match n {
                            Value::Str(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .collect(),
                    other => {
                        return Err(format!(
                            "the pairwise field takes a list of names on the left of '=', not {}",
                            crate::stdlib::kind_of(other)
                        ));
                    }
                };
                let items: Vec<Value> = match &v {
                    Value::List(l) => l.to_vec(),
                    other => {
                        return Err(format!(
                            "the pairwise field takes a list of values on the right of '=', not {}",
                            crate::stdlib::kind_of(other)
                        ));
                    }
                };
                if names.len() != items.len() {
                    return Err(format!(
                        "the pairwise field's names and values differ in number, {} and {}",
                        names.len(),
                        items.len()
                    ));
                }
                let typed_keys: Vec<Option<Value>> = match &k {
                    Value::List(l) => l
                        .iter()
                        .map(|n| (!matches!(n, Value::Str(_))).then(|| n.clone()))
                        .collect(),
                    _ => Vec::new(),
                };
                for ((name, value), key) in names.into_iter().zip(items).zip(typed_keys) {
                    if fields.iter().any(|(n, _, _)| *n == name) {
                        return Err(format!("'{name}' is already a field of the record"));
                    }
                    fields.push((name, value, Prov::leaf(o.clone())));
                    keys.push(key);
                    declared.push(None);
                }
            }
            Arg::Range(_, _) | Arg::Named { .. } | Arg::Opt { .. } => {}
        }
        keys.resize(fields.len(), None);
        declared.resize(fields.len(), None);
    }
    if node_items {
        for (i, (name, _, _)) in fields.iter().enumerate() {
            if fields[..i].iter().any(|(f, _, _)| f == name) {
                return Err(format!(
                    "'{name}' is already a field of the record, and the node brings a property \
                     of that name: give one of the two a key"
                ));
            }
        }
    }
    // `--keys=T`: every key cast into T; `--values=T`: every value
    // cast and every field declared T
    if let Some(ty) = keys_type {
        for (i, (name, _, _)) in fields.iter().enumerate() {
            let k = keys[i].clone().unwrap_or_else(|| Value::Str(name.clone()));
            match crate::value::cast_cell(&k, &ty) {
                Some(cast) => keys[i] = Some(cast),
                None => {
                    return Err(format!(
                        "--keys={}: the key {} does not cast to it",
                        ty.word(),
                        crate::value::held_text(&k)
                    ));
                }
            }
        }
    }
    if let Some(ty) = values_type {
        for (i, (name, v, _)) in fields.iter_mut().enumerate() {
            match crate::value::cast_cell(v, &ty) {
                Some(cast) => *v = cast,
                None => {
                    return Err(format!(
                        "--values={}: field '{name}' holds {}, which does not cast to it",
                        ty.word(),
                        crate::value::held_text(v)
                    ));
                }
            }
            declared[i] = Some(ty.clone());
        }
    }
    let provs: Vec<Prov> = fields.iter().map(|(_, _, p)| p.clone()).collect();
    // The record is computed from what its fields read: whoever
    // takes it as one value (a push body, an operand, a projector
    // in an expression) has those origins, where each field's was
    // caught above and went no further. Until 0.78 only a caller
    // that kept the parts kept any: `.r(%(a = ::title)) | $.r:a`
    // had none (found 2026-12-04, when the export stopped lending a
    // value the node of its thread).
    for p in &provs {
        note_all(&p.origins);
    }
    let mut record = if keys.iter().any(Option::is_some) {
        Record::keyed(
            fields
                .iter()
                .zip(&keys)
                .map(|((name, v, _), k)| {
                    (
                        k.clone().unwrap_or_else(|| Value::Str(name.clone())),
                        v.clone(),
                    )
                })
                .collect(),
        )
    } else {
        Record::new(fields.into_iter().map(|(k, v, _)| (k, v)).collect())
    };
    for (i, d) in declared.into_iter().enumerate() {
        if d.is_some() {
            record.declare(i, d);
        }
    }
    Ok((record, provs))
}

/// The origins of a match's subject as its groups keep them
/// ([`CapturedFrom`](crate::pipeline::CapturedFrom)): none in a run
/// that tracks no origins, and none for a subject read from nowhere.
fn captured_from(read: &Origins) -> crate::pipeline::CapturedFrom {
    (crate::thread::prov::tracking() && !read.is_empty()).then(|| std::sync::Arc::new(read.clone()))
}

thread_local! {
    /// The subject of the last pattern comparison that held, with
    /// the comparison's place in the query: handed from the filter
    /// that judged it to the read of its groups, which follows at
    /// once on the same thread ([`extract_captures`]).
    static MATCH_SUBJECT: std::cell::RefCell<Option<(usize, Vec<Value>)>> =
        const { std::cell::RefCell::new(None) };
}

/// The place of an operand in the query, by its address: it names
/// the operand between a filter's judging and the read of its
/// groups, while nothing is copied.
fn site_of(o: &Operand) -> usize {
    o as *const Operand as usize
}

/// The subject a filter kept is no longer the one to read: the
/// condition was judged another way than by its own thread's read
/// (under each binding of a correlation).
pub(crate) fn forget_match_subject() {
    MATCH_SUBJECT.with(|m| *m.borrow_mut() = None);
}

/// Walk a filter condition for pattern comparisons and return the
/// groups of the *last* successful match (Perl's rule) — the
/// numbered groups, and the named ones as `(name, text)` pairs — or
/// `None` when none matched. Non-participating groups capture as
/// empty text.
pub(crate) fn extract_captures<H: Host>(
    e: &PredExpr,
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Option<Captured> {
    match e {
        PredExpr::Or(a, b) | PredExpr::And(a, b) => {
            let first = extract_captures(a, host, ext, trace, scope);
            extract_captures(b, host, ext, trace, scope).or(first)
        }
        PredExpr::Not(a) => extract_captures(a, host, ext, trace, scope),
        PredExpr::Compare(l, CmpOp::Match, r, _) => {
            let pattern = operand_scalar(host, ext, r, trace, scope);
            let re = compiled_regex(&pattern.to_string())?;
            if re.captures_len() <= 1 {
                return None;
            }
            // (what the subject was read from, kept in a run that
            // tracks its values' origins: the groups are pieces of
            // that text)
            //
            // The subject is the one the filter read when it judged
            // this comparison, where it has just done so. It was
            // read again here, so what the read raised was counted
            // twice: `[($.a + "2") == (/(3)/)]` told of `+` between
            // two texts "2 times" on one thread. (The review of
            // 2026-12-17, evaluation W5.) A run that tracks origins
            // reads it again, for what it was read from.
            let (subject, read) = match crate::thread::prov::tracking() {
                true => capture(|| eval_operand(host, ext, l, trace, scope)),
                false => {
                    let kept = MATCH_SUBJECT
                        .with(|m| m.borrow_mut().take_if(|(site, _)| *site == site_of(l)));
                    let subject = match kept {
                        Some((_, subject)) => subject,
                        None => eval_operand(host, ext, l, trace, scope),
                    };
                    (subject, Origins::default())
                }
            };
            subject.iter().find_map(|v| {
                let text = v.to_string();
                re.captures(&text).map(|caps| {
                    let numbered = caps
                        .iter()
                        .skip(1)
                        .map(|g| g.map_or(String::new(), |m| m.as_str().to_string()))
                        .collect();
                    let named = re
                        .capture_names()
                        .enumerate()
                        .filter_map(|(i, n)| {
                            n.map(|n| {
                                let text = caps
                                    .get(i)
                                    .map_or(String::new(), |m| m.as_str().to_string());
                                (n.to_string(), text)
                            })
                        })
                        .collect();
                    (numbered, named, captured_from(&read))
                })
            })
        }
        PredExpr::Compare(..) | PredExpr::Chain(..) | PredExpr::Truthy(_) => None,
    }
}

/// Evaluate a predicate expression under a fixed correlation binding
/// (`bound[k-1]` is the node that `$*k` resolves to). `trace` is still
/// threaded so that a nested navigation operand can carry it into its
/// own predicates.
pub(crate) fn eval_pred_expr<H: Host>(
    host: &H,
    ext: &H::Ext,
    e: &PredExpr,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> bool {
    // a long `a || b || …` is a tree as deep as it is long: the
    // stack grows where it runs short (see `eval_operand`)
    stacker::maybe_grow(512 * 1024, 8 * 1024 * 1024, || {
        eval_pred_expr_in(host, ext, e, trace, scope)
    })
}

fn eval_pred_expr_in<H: Host>(
    host: &H,
    ext: &H::Ext,
    e: &PredExpr,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> bool {
    match e {
        PredExpr::Or(a, b) => {
            eval_pred_expr(host, ext, a, trace, scope) || eval_pred_expr(host, ext, b, trace, scope)
        }
        PredExpr::And(a, b) => {
            eval_pred_expr(host, ext, a, trace, scope) && eval_pred_expr(host, ext, b, trace, scope)
        }
        PredExpr::Not(a) => !eval_pred_expr(host, ext, a, trace, scope),
        PredExpr::Compare(l, op, r, site) => {
            // Ruling #33: a pattern literal on `=` / `!=` glob-tests
            // the left values. The stars are syntax — no Value ever
            // carries them, so data can never glob. Null does not
            // participate (like `*=`), which for `!=` keeps the
            // holes-included reading.
            if let Operand::Pattern(segs) = r {
                let lhs = eval_operand(host, ext, l, trace, scope);
                return match op {
                    CmpOp::Ne => lhs.iter().any(|a| !pattern_test(segs, a)),
                    _ => lhs.iter().any(|a| pattern_test(segs, a)),
                };
            }
            let lhs = eval_operand(host, ext, l, trace, scope);
            let rhs = eval_operand(host, ext, r, trace, scope);
            ordinal_below_one(l, &lhs, *op, r, &rhs);
            negated_operand(e);
            let held = holds(l, &lhs, *op, r, &rhs, *site, &|e| host.scale_of(e));
            // the subject of a match that held, kept for its groups
            // ([`extract_captures`])
            if held && *op == CmpOp::Match {
                MATCH_SUBJECT.with(|m| *m.borrow_mut() = Some((site_of(l), lhs)));
            }
            held
        }
        // Every operand once, then the adjacent pairs.
        PredExpr::Chain(operands, ops, site) => {
            negated_operand(e);
            let values: Vec<Vec<Value>> = operands
                .iter()
                .map(|o| eval_operand(host, ext, o, trace, scope))
                .collect();
            ops.iter().enumerate().all(|(i, op)| {
                holds(
                    &operands[i],
                    &values[i],
                    *op,
                    &operands[i + 1],
                    &values[i + 1],
                    site.link(i),
                    &|e| host.scale_of(e),
                )
            })
        }
        PredExpr::Truthy(o) => operand_truth(host, ext, o, trace, scope),
    }
}

/// The truth of one operand standing as a condition (`[::ok]`,
/// `[/child]`), and of the atom a bare negation takes
/// (`!::ok > 1`).
fn operand_truth<H: Host>(
    host: &H,
    ext: &H::Ext,
    o: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> bool {
    // A bare path is an existence test: nodes alone are read
    if let Operand::Rel {
        steps,
        projection,
        anchor,
    } = o
        && !steps.is_empty()
    {
        return host.rel_exists(ext, steps, anchor, projection.as_ref(), trace, scope);
    }
    // a property alone is a flag predicate: the name is
    // the question, and a surface that lacks it is asked
    // nothing (the read is the same, the warning is not)
    let read = || eval_operand(host, ext, o, trace, scope);
    let values = match o {
        Operand::Rel {
            projection: Some(Projection::Property(Some(name))),
            ..
        } => {
            let values = crate::value::ambient::with_presence(read);
            if values.iter().any(|v| !matches!(v, Value::Null)) {
                crate::value::ambient::presence_found(name);
            }
            values
        }
        _ => read(),
    };
    // a list of booleans — a comparison that distributed over a
    // list — holds when any element does (ruling 2026-11-05)
    values.iter().any(|v| match v {
        Value::List(l)
            if !l.is_empty() && l.iter().all(|x| matches!(x, Value::Bool(_) | Value::Null)) =>
        {
            l.iter().any(|x| matches!(x, Value::Bool(true)))
        }
        v => v.is_truthy(),
    })
}

/// The warning of a negation written bare before a comparison
/// (`NEGATED_OPERAND`; the user's rulings of 2026-11-29: "Users will
/// expect tight binding, and it's more intuitive to require the
/// parenthesis [!(...)]", and of the bare form "I would not refuse
/// it but give a warning"). `[!::age > 18]` negates `::age` alone,
/// and the comparison stands between a boolean and a number: the
/// run says so once for each comparison as it is written, naming the
/// two ways to negate the comparison with the query's own operands,
/// the parenthesized form and the negative operator. The answer is
/// the one the query asked for.
fn negated_operand(e: &PredExpr) {
    // the negation stands first on the left: alone, or opening the
    // arithmetic there (`!::n + 1 > 3`)
    fn opens(o: &Operand) -> bool {
        match o {
            Operand::Not(..) => true,
            Operand::Arith { left, .. } | Operand::Concat { left, .. } => opens(left),
            _ => false,
        }
    }
    let (first, site) = match e {
        PredExpr::Compare(l, _, _, site) => (l, *site),
        PredExpr::Chain(operands, _, site) => match operands.first() {
            Some(first) => (first, *site),
            None => return,
        },
        _ => return,
    };
    // (told once for the comparison's place, which a copy of it
    // keeps: a comparison built with no place is looked at each time)
    if !opens(first) || (site.key() != 0 && !crate::value::ambient::first_look(site.key())) {
        return;
    }
    // the same side without its negation
    fn bare(o: &Operand) -> Operand {
        match o {
            Operand::Not(inner, _) => (**inner).clone(),
            Operand::Arith { op, left, right } => Operand::Arith {
                op: *op,
                left: Box::new(bare(left)),
                right: right.clone(),
            },
            Operand::Concat { mode, left, right } => Operand::Concat {
                mode: *mode,
                left: Box::new(bare(left)),
                right: right.clone(),
            },
            other => other.clone(),
        }
    }
    fn atom(o: &Operand) -> &Operand {
        match o {
            Operand::Not(inner, _) => inner,
            Operand::Arith { left, .. } | Operand::Concat { left, .. } => atom(left),
            other => other,
        }
    }
    // the negation as the query wrote it: the sign, or its word
    // (`.not.`), which canonical text writes as the sign. (The line
    // quoted '!::year > 1900' of a query that wrote '.not. ::year >
    // 1900': a spelling its author never used.)
    fn word(o: &Operand) -> Option<&str> {
        match o {
            Operand::Not(_, word) => word.as_deref(),
            Operand::Arith { left, .. } | Operand::Concat { left, .. } => word(left),
            _ => None,
        }
    }
    use crate::syntax::unparse::{operand as written_operand, pred_expr as written};
    let whole = written(e);
    // the sign glues to what it takes, a word stands apart from it
    let (not, quoted) = match word(first) {
        Some(w) => (
            format!("{w} "),
            match whole.strip_prefix('!') {
                Some(rest) => format!("{w} {rest}"),
                None => whole.clone(),
            },
        ),
        None => ("!".to_string(), whole.clone()),
    };
    let (positive, negative) = match e {
        PredExpr::Compare(l, op, r, _) => (
            PredExpr::Compare(bare(l), *op, r.clone(), crate::syntax::ast::Site::default()),
            Some(PredExpr::Compare(
                bare(l),
                op.negative(),
                r.clone(),
                crate::syntax::ast::Site::default(),
            )),
        ),
        PredExpr::Chain(operands, ops, _) => {
            let mut operands = operands.clone();
            operands[0] = bare(&operands[0]);
            (
                PredExpr::Chain(operands, ops.clone(), crate::syntax::ast::Site::default()),
                None,
            )
        }
        _ => return,
    };
    let remedy = match negative {
        Some(negative) => format!(
            "'{not}({})' or '{}'",
            written(&positive),
            written(&negative)
        ),
        None => format!("'{not}({})'", written(&positive)),
    };
    crate::value::ambient::record_warning_once(
        crate::diagnostic::NEGATED_OPERAND,
        &quoted,
        format!(
            "'{quoted}' negates '{}' alone, '{}' taking what stands right after it, and the \
             comparison is made on that truth value: the comparison negated is written {remedy}",
            written_operand(atom(first)),
            not.trim_end(),
        ),
    );
}

/// The warning of an ordinal word set equal to a number below one
/// that the author wrote (ORDINAL_BELOW_ONE, rulings 2026-11-24:
/// "ok, sounds good (literal only)"): `[$ord = -1]`, `[$THREAD = 0]`.
/// An ordinal counts from one, so the comparison holds for nothing,
/// and the warning says so once per comparison as written; for a
/// negative number it names the bracket that counts from the end,
/// `[-1]`. A number that is computed or read from the data is not
/// told of: `[$ord = ::n]` holds for the nodes whose `n` is their
/// ordinal, and one node's zero made the warning say the comparison
/// holds for nothing.
fn ordinal_below_one(l: &Operand, lhs: &[Value], op: CmpOp, r: &Operand, rhs: &[Value]) {
    if op != CmpOp::Eq {
        return;
    }
    let word = |o: &Operand| {
        matches!(
            o,
            Operand::ThreadOrdinal | Operand::GroupOrdinal | Operand::LocalOrdinal
        )
    };
    // a number literal, with or without its minus sign
    let written = |o: &Operand| match o {
        Operand::Lit(Value::Int(_) | Value::Float(_)) => true,
        Operand::Neg(inner) => {
            matches!(**inner, Operand::Lit(Value::Int(_) | Value::Float(_)))
        }
        _ => false,
    };
    let number = match (word(l), word(r)) {
        (true, false) if written(r) => rhs,
        (false, true) if written(l) => lhs,
        _ => return,
    };
    let below = match number {
        [Value::Int(n)] if *n < 1 => *n as f64,
        [Value::Float(f)] if *f < 1.0 && f.fract() == 0.0 => *f,
        _ => return,
    };
    let written = format!(
        "{} = {}",
        crate::syntax::unparse::operand_text(l),
        crate::syntax::unparse::operand_text(r)
    );
    let message = if below < 0.0 {
        format!(
            "an ordinal counts from one, so '{written}' holds for nothing; '[{}]' counts from \
             the end",
            below as i64
        )
    } else {
        format!("an ordinal counts from one, so '{written}' holds for nothing; the first is 1")
    };
    crate::value::ambient::record_warning_once(
        crate::diagnostic::ORDINAL_BELOW_ONE,
        &written,
        message,
    );
}

/// `$$__` read where no subcontext encloses it (`NO_INVOKER`; the
/// user's ruling of 2026-11-28, relayed by lang, of the fifth silent
/// answer of his sitting: "Agreed, proceed as recommended"). The
/// read is null, as it was: `/en/*[!^/fr/*[::ch = $$__::ch]]` held
/// for every row, the inner test matching nothing. It is told once
/// for the read as written, judged where it runs: the same text in
/// a `def` or a quarq is told at the top level and has its thread
/// inside a subcontext.
///
/// `joined` says the read stands in a correlation's condition, which
/// is no subcontext either: the thread it meant there is the
/// driver, and the line names `$$0` (lang's wording, 2026-11-28).
pub(crate) fn no_invoker(inner: &Operand, joined: bool) {
    let written = crate::syntax::unparse::operand(&Operand::Invoking(Box::new(inner.clone())));
    let instead = if joined {
        "In a correlation's condition the driving thread is '$$0'"
    } else {
        "A condition written on a step reads its thread after the pipe, '@| [cond]'"
    };
    crate::value::ambient::record_warning_once(
        crate::diagnostic::NO_INVOKER,
        &written,
        format!(
            "'{written}' reads the thread a subcontext was entered from, and no subcontext \
             encloses it here: it is null. {instead}"
        ),
    );
}

/// The literal `null` as an operand: `x = null`, `null != x`.
fn is_null_literal(o: &Operand) -> bool {
    matches!(o, Operand::Lit(Value::Null))
}

/// What the reading of a join condition is told, and tells, of a
/// `!=` on a null key (spec: Null keys; the user's ruling of
/// 2026-11-28, relayed by lang, to keep the rule and end its
/// silence: "ok, proceed as recommended."). The rule stands: such a
/// comparison is unknown, and the pair is left out as an equality
/// leaves it. A reading notes the first one it met; the join then
/// judges the pair once more with `ordinary` set, every such `!=`
/// read as it is outside a join's condition. A pair that reading
/// admits is one the missing value alone left out, and the entry's
/// warning counts it (`NULL_KEY`).
#[derive(Default)]
pub(crate) struct NullKeys<'a> {
    /// The second reading: a `!=` with no value on a side compares
    /// as it does anywhere else (a value differs from none, and none
    /// does not differ from none).
    pub ordinary: bool,
    /// The first `!=` this reading met with no value on a side.
    pub met: std::cell::Cell<Option<&'a PredExpr>>,
}

/// A join condition (spec: Correlation; ruling 2026-11-10): the ON
/// clause read in three-valued logic. A comparison one of whose
/// operands reads the other side of the join — the driver or an
/// earlier joined node — is a key comparison, and a null on either
/// side of it is unknown whatever the operator: `=` does not pair
/// two absent keys, and `!=` does not pair an absent key with every
/// node. Unknown passes through `!`, yields to a true under `||` and
/// to a false under `&&`; only a condition that is true admits the
/// candidate. Every other part of the clause reads as a predicate
/// does anywhere (`[::status = null]` holds for a null).
///
/// `nulls` is what the reading is told, and tells, of a `!=` on a
/// null key ([`NullKeys`]).
pub(crate) fn eval_join_condition<'a, H: Host>(
    host: &H,
    ext: &H::Ext,
    e: &'a PredExpr,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
    nulls: &NullKeys<'a>,
) -> Option<bool> {
    join_condition(host, ext, e, trace, scope, nulls, None)
}

/// [`eval_join_condition`], with the negation the expression stands
/// directly under, a parenthesis apart: `!(a = b)` is told of a null
/// key as `a != b` is (the user's ruling of 2026-11-28, relayed by
/// lang: "Agreed on both"), and `!(a != b)`, an equality, is not.
fn join_condition<'a, H: Host>(
    host: &H,
    ext: &H::Ext,
    e: &'a PredExpr,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
    nulls: &NullKeys<'a>,
    negated: Option<&'a PredExpr>,
) -> Option<bool> {
    use crate::syntax::parser::operand_is_correlated as keyed;
    let known = |o: &Operand| -> Vec<Value> {
        eval_operand(host, ext, o, trace, scope)
            .into_iter()
            .filter(|v| !matches!(v, Value::Null))
            .collect()
    };
    match e {
        // (a negation reaches the tests under a connective: in
        // `!(a < b || c)` the ordering is negated as in `!(a < b)`,
        // and is told as written, the whole negation)
        PredExpr::Or(a, b) => match join_condition(host, ext, a, trace, scope, nulls, negated) {
            Some(true) => Some(true),
            left => match (
                left,
                join_condition(host, ext, b, trace, scope, nulls, negated),
            ) {
                (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
        },
        PredExpr::And(a, b) => match join_condition(host, ext, a, trace, scope, nulls, negated) {
            Some(false) => Some(false),
            left => match (
                left,
                join_condition(host, ext, b, trace, scope, nulls, negated),
            ) {
                (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            },
        },
        // (a negation of a negation negates nothing)
        PredExpr::Not(a) => {
            let under = if negated.is_some() { None } else { Some(e) };
            join_condition(host, ext, a, trace, scope, nulls, under).map(|b| !b)
        }
        // a parenthesized condition is the condition: `!(a = b)`
        PredExpr::Truthy(Operand::Group(inner)) => {
            join_condition(host, ext, inner, trace, scope, nulls, negated)
        }
        // A comparison with the literal null is no key comparison
        // (ruling 2026-11-18): it is the presence test, true or
        // false as everywhere else. `$$0::born != null` admits the
        // candidates of a driver that has the value, `= null` of one
        // that has none. (Both were unknown, and admitted nothing.)
        // Two values compared stay three-valued: a null key still
        // meets no null key.
        PredExpr::Compare(l, _, r, _) if is_null_literal(l) || is_null_literal(r) => {
            Some(eval_pred_expr(host, ext, e, trace, scope))
        }
        PredExpr::Compare(l, op, r, site) if keyed(l) || keyed(r) => {
            negated_operand(e);
            // No value on a side: unknown, whatever the operator. A
            // negative comparison, or an equality that is negated, is
            // noted as it was written, and the second reading takes
            // the comparison as it is anywhere else (`NULL_KEY`; the
            // user's word of 2026-11-28 of `!==` and `!*=`: "Yes,
            // cover !== and !*= over a null key"; his ruling of
            // 2026-11-29, relayed by lang, takes in every negative
            // operator: the four negated orderings, `!<<=` and
            // `!>>=`, which left their pairs out untold; and, the
            // same day, a negated test of any kind, `!(a < b)`,
            // `!(a == b)`, `!(a *= b)`, `!(a <<= b)`, as the negated
            // equality: "ok, have impl build it").
            let told = match op {
                CmpOp::Ne
                | CmpOp::NotMatch
                | CmpOp::NotContains
                | CmpOp::NotLt
                | CmpOp::NotLe
                | CmpOp::NotGt
                | CmpOp::NotGe
                | CmpOp::NotWithin
                | CmpOp::NotEncloses
                | CmpOp::NotMeets => negated.is_none(),
                // a positive test is told where it is negated
                _ => negated.is_some(),
            };
            let null_key = || -> Option<bool> {
                if !told {
                    return None;
                }
                if nulls.met.get().is_none() {
                    nulls.met.set(Some(negated.unwrap_or(e)));
                }
                nulls
                    .ordinary
                    .then(|| eval_pred_expr(host, ext, e, trace, scope))
            };
            let lhs = known(l);
            if lhs.is_empty() {
                return null_key();
            }
            if let Operand::Pattern(segs) = r {
                return Some(match op {
                    CmpOp::Ne => lhs.iter().any(|a| !pattern_test(segs, a)),
                    _ => lhs.iter().any(|a| pattern_test(segs, a)),
                });
            }
            let rhs = known(r);
            if rhs.is_empty() {
                return null_key();
            }
            Some(holds(l, &lhs, *op, r, &rhs, *site, &|e| host.scale_of(e)))
        }
        PredExpr::Chain(operands, ops, site) if operands.iter().any(keyed) => {
            negated_operand(e);
            let values: Vec<Vec<Value>> = operands.iter().map(known).collect();
            if values.iter().any(Vec::is_empty) {
                return None;
            }
            Some(ops.iter().enumerate().all(|(i, op)| {
                holds(
                    &operands[i],
                    &values[i],
                    *op,
                    &operands[i + 1],
                    &values[i + 1],
                    site.link(i),
                    &|e| host.scale_of(e),
                )
            }))
        }
        other => Some(eval_pred_expr(host, ext, other, trace, scope)),
    }
}

/// The record array `@%(…)` as the list of records it stands for
/// (spec: List Construction): positional items take the header's
/// names in order, named items their own; a name the header lacks
/// joins the names after it, and every record carries every name,
/// null where its row said nothing.
pub(crate) fn record_array(
    header: &[String],
    rows: &[Vec<RowItem>],
    mut cell: impl FnMut(&Operand) -> Value,
) -> Result<Value, String> {
    crate::stdlib::one_name_each("the record array's header", header)?;
    let mut names: Vec<String> = header.to_vec();
    let mut records: Vec<Vec<(String, Value)>> = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let n = i + 1;
        let mut fields: Vec<(String, Value)> = Vec::with_capacity(row.len());
        let mut next = 0;
        for (name, e) in row {
            let v = cell(e);
            let name = match name {
                Some(name) => {
                    // the field's name is the key's text, quoted or
                    // bare. (A quoted key's marker once stayed here:
                    // the field was named by the byte and the text, a
                    // read by the name missed it, and a header column
                    // of the name stood beside it as a second field.)
                    let name = name.text.clone();
                    if !names.contains(&name) {
                        names.push(name.clone());
                    }
                    name
                }
                None => {
                    // A value written without a name takes the next
                    // header name that no item of the row has taken,
                    // as the table literal lays its row (spec: the
                    // record array "constructs the list of records
                    // as the table literal constructs a table, rows
                    // positional by the header or named and laid
                    // under it by name"). (It took the next position
                    // whatever stood there: `%(name = "X"; 30)` under
                    // `@(name; age)` answered `%(name = 30; age =
                    // null)`, the defect mended in the table literal
                    // on 2026-11-22. The review of 2026-12-17,
                    // evaluation W2.)
                    while next < header.len() && fields.iter().any(|(k, _)| *k == header[next]) {
                        next += 1;
                    }
                    if next >= header.len() {
                        return Err(format!(
                            "row {n} has more positional values than the header has names ({}); name the rest",
                            header.len()
                        ));
                    }
                    next += 1;
                    header[next - 1].clone()
                }
            };
            match fields.iter_mut().find(|(k, _)| *k == name) {
                Some((_, slot)) => *slot = v,
                None => fields.push((name, v)),
            }
        }
        records.push(fields);
    }
    Ok(Value::list(
        records
            .into_iter()
            .map(|fields| {
                Value::Record(
                    names
                        .iter()
                        .map(|k| {
                            (
                                k.clone(),
                                fields
                                    .iter()
                                    .find(|(n, _)| n == k)
                                    .map(|(_, v)| v.clone())
                                    .unwrap_or(Value::Null),
                            )
                        })
                        .collect(),
                )
            })
            .collect(),
    ))
}

/// The one row of a table constructor in a body fed its context,
/// read by columns (ruling 2026-11-22): an item that reads a list
/// (the members' values) is a column, a single value beside lists is
/// repeated down its column (a fold's key, `#(genre = $.g; ::title)`),
/// and lists of different lengths are refused. `None` where no item
/// reads a list: the row is one row, as written. The rows answered
/// hold the values read, so nothing is read twice.
fn member_columns(
    row: &crate::syntax::ast::TableRow,
    mut cell: impl FnMut(&Operand) -> Value,
) -> Result<Option<Vec<crate::syntax::ast::TableRow>>, String> {
    use crate::syntax::ast::TableRow;
    let items: Vec<(Option<RowKey>, Value)> = match row {
        TableRow::List(items) => items.iter().map(|e| (None, cell(e))).collect(),
        TableRow::Record(items) => items.iter().map(|(n, e)| (n.clone(), cell(e))).collect(),
    };
    let mut height: Option<(usize, usize)> = None;
    for (j, (_, v)) in items.iter().enumerate() {
        let Value::List(l) = v else { continue };
        match height {
            None => height = Some((j, l.len())),
            Some((first, n)) if n != l.len() => {
                return Err(format!(
                    "#: the columns differ in length: item {} reads {} values, item {} reads \
                     {}; the items of a table built from a context are its columns",
                    first + 1,
                    n,
                    j + 1,
                    l.len()
                ));
            }
            Some(_) => {}
        }
    }
    let lit = |v: &Value| Operand::Lit(v.clone());
    let height = match height {
        Some((_, n)) => n,
        // no list among the items: the one row, of the values read
        None => {
            return Ok(Some(vec![match row {
                TableRow::List(_) => TableRow::List(items.iter().map(|(_, v)| lit(v)).collect()),
                TableRow::Record(_) => {
                    TableRow::Record(items.iter().map(|(n, v)| (n.clone(), lit(v))).collect())
                }
            }]));
        }
    };
    let at = |v: &Value, i: usize| match v {
        Value::List(l) => lit(&l[i]),
        one => lit(one),
    };
    Ok(Some(
        (0..height)
            .map(|i| match row {
                TableRow::List(_) => TableRow::List(items.iter().map(|(_, v)| at(v, i)).collect()),
                TableRow::Record(_) => {
                    TableRow::Record(items.iter().map(|(n, v)| (n.clone(), at(v, i))).collect())
                }
            })
            .collect(),
    ))
}

/// Build the table a literal describes (spec: The Table Kind, the
/// laws of the literal), `cell` evaluating one item.
pub(crate) fn table_literal(
    mut header: Option<Vec<String>>,
    declared: &[Option<crate::ColumnType>],
    rows: &[crate::syntax::ast::TableRow],
    mut cell: impl FnMut(&Operand) -> Value,
) -> Result<crate::Table, String> {
    use crate::syntax::ast::TableRow;
    if let Some(names) = &header {
        crate::stdlib::one_name_each("the table's header", names)?;
    }
    let mut out: Vec<Vec<Value>> = Vec::with_capacity(rows.len());
    let mut width: Option<usize> = header.as_ref().map(Vec::len);
    for (i, row) in rows.iter().enumerate() {
        let n = i + 1;
        // (a row's names are column names: a key's text, quoted or
        // bare)
        let mut values: Vec<Value> = match row {
            TableRow::List(items) => items.iter().map(&mut cell).collect(),
            TableRow::Record(items) => {
                // Without a header: named rows infer it from the
                // first row's names; positional rows are the array
                // face, the ordinals naming the columns.
                if header.is_none()
                    && out.is_empty()
                    && items.iter().any(|(name, _)| name.is_some())
                {
                    let names: Vec<String> = items
                        .iter()
                        .enumerate()
                        .map(|(j, (name, _))| {
                            name.as_ref().map(|k| k.text.clone()).ok_or_else(|| {
                                format!("row {n}: item {} has no name while the others name their columns", j + 1)
                            })
                        })
                        .collect::<Result<_, _>>()?;
                    width = Some(names.len());
                    header = Some(names);
                }
                let Some(h) = header.as_ref() else {
                    if let Some((name, _)) = items.iter().find(|(name, _)| name.is_some()) {
                        return Err(format!(
                            "row {n}: '{}' names no column of a headerless table (its columns go by ordinal); write the header first",
                            name.as_ref().map_or("", |k| k.text.as_str())
                        ));
                    }
                    let values: Vec<Value> = items.iter().map(|(_, e)| cell(e)).collect();
                    let w = *width.get_or_insert(values.len());
                    if values.len() > w {
                        return Err(format!(
                            "row {n} has {} values, the table {w} columns",
                            values.len()
                        ));
                    }
                    let mut values = values;
                    values.resize(w, Value::Null);
                    out.push(values);
                    continue;
                };
                let mut values = vec![Value::Null; h.len()];
                // the columns the row's names have taken: a value
                // written without a name takes the next column none
                // of them has. It took the next position whatever
                // stood there, so a named item before it was written
                // over: `%(name = "X"; 30)` under `@(name; age)`
                // answered `%(30; null)`, and `#(t = ::title; ::year)`
                // lost the title (0.72.0 too).
                let mut taken = vec![false; h.len()];
                let mut next = 0;
                for (name, e) in items {
                    let v = cell(e);
                    match name {
                        Some(name) => match h.iter().position(|c| *c == name.text) {
                            Some(p) => {
                                values[p] = v;
                                taken[p] = true;
                            }
                            None => {
                                return Err(format!(
                                    "row {n}: '{}' is not a column of the table (the header: {})",
                                    name.text,
                                    h.join(", ")
                                ));
                            }
                        },
                        None => {
                            while next < h.len() && taken[next] {
                                next += 1;
                            }
                            if next >= h.len() {
                                return Err(format!(
                                    "row {n} has {} values, the header {} columns",
                                    items.len(),
                                    h.len()
                                ));
                            }
                            values[next] = v;
                            taken[next] = true;
                            next += 1;
                        }
                    }
                }
                values
            }
        };
        let w = *width.get_or_insert(values.len());
        if values.len() > w {
            return Err(format!(
                "row {n} has {} values, the table {w} columns",
                values.len()
            ));
        }
        values.resize(w, Value::Null);
        // The table is flat: a cell holds a scalar or null, or the
        // list of scalars that is a list column's cell (spec: "List
        // columns"). A list under a column the header declares as a
        // tuple, `key<(int; text)>`, or as a list, `:@marks<int>`,
        // is the declaration's to hold: its cast holds the cell to
        // the tuple's arity and types, or the items to their type.
        // (The literal refused a tuple's cell, 0.77.0 too, where the
        // shape and the reshape took the same declaration.) Which
        // of the two an undeclared column holds, lists or single
        // values, the builder settles over all its rows.
        let declared_structure = |j: usize| {
            matches!(
                declared.get(j),
                Some(Some(
                    crate::ColumnType::Tuple(_) | crate::ColumnType::List(_)
                ))
            )
        };
        if let Some((j, v)) = values.iter().enumerate().find(|(j, v)| {
            !crate::stdlib::may_be_cell(v)
                && !(matches!(v, Value::List(_)) && declared_structure(*j))
        }) {
            return Err(format!(
                "row {n}, column {}: a table is flat, its cell a scalar, a list of scalars or null, not {}",
                j + 1,
                crate::stdlib::refused_cell_kind(v)
            ));
        }
        out.push(values);
    }
    Ok(crate::Table::typed(header, out, declared.to_vec())?)
}

/// A table literal as built, held to its header's list sigils (spec:
/// The Table, "List columns"): a column the header writes as a list
/// column with no declared type, `#(@(t; :@marks); …)`, is of lists,
/// and refused over single values. `lists` marks the sigiled columns
/// by ordinal, `declared` those that declare their items' type
/// (which take a single value for a list of one).
pub(crate) fn sigiled_columns_hold(
    t: crate::Table,
    header: Option<&[String]>,
    declared: &[Option<crate::ColumnType>],
    lists: &[bool],
) -> Result<crate::Table, String> {
    let sigiled: Vec<String> = header
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .filter(|(j, _)| {
            lists.get(*j).copied().unwrap_or(false) && !matches!(declared.get(*j), Some(Some(_)))
        })
        .map(|(_, name)| name.clone())
        .collect();
    match crate::stdlib::sigiled_over_single_values(&t, &sigiled, "") {
        Some(why) => Err(why),
        None => Ok(t),
    }
}

/// An expression's value for a push (the computed push lands a
/// list when the expression yields several values, the spec's
/// `.r(@-::prop)` rule): null, the one value, or the list.
pub(crate) fn operand_value<H: Host>(
    host: &H,
    ext: &H::Ext,
    expr: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    let values = eval_operand(host, ext, expr, trace, scope);
    match values.len() {
        0 => Value::Null,
        1 => values.into_iter().next().unwrap(),
        _ => Value::list(values),
    }
}

/// A command the aggregation pipe takes, written bare at the head of
/// a body fed its context as a whole, where the gathered list read by
/// the plain pipe's form is another answer than that pipe's own:
/// `Ok` for `jsonl`, which writes a line a thread, and the refusal,
/// in the words of the command after that pipe, for one whose shape
/// there has an operand it may not leave out (`ngrams`, `skipgrams`,
/// `combinations`). `None` for every other command, which reads the
/// list: the pipe's own reducers, to the same answer, and a value
/// command of the plain pipe, which that pipe does not take.
fn alone_in_a_whole_body(call: &crate::syntax::ast::FnCall) -> Option<Result<(), String>> {
    use crate::syntax::registry::{Check, spec};
    if !call.args.is_empty() {
        return None;
    }
    if call.name == "jsonl" {
        return Some(Ok(()));
    }
    let s = spec(&call.name)?;
    (s.agg.is_some() && s.check == Check::Command)
        .then(|| crate::syntax::parser::resolved_shape(call, true).err())
        .flatten()
        .map(Err)
}

/// Whether a command heading a body reads each member of the thread
/// it is given: a reducer under `--of=expr`, a keyed command
/// (`sort_by(::n)`), an association (`corr(::x; ::y)`). In a body fed
/// its context as a whole such a command takes the members with the
/// list, so its expression is read on each member's own node.
/// After either pipe (ruling 2026-11-22: a property read inside the
/// body's parentheses reads every member, as the read in the body
/// itself does): the aggregation pipe meets one thread there, and its
/// read is the members' list, which a numeric reducer refuses
/// (`($_ @| sum(--of=::pages))`) where it answered from the first
/// member's node alone.
fn reads_each_member(first: Option<&Command>) -> bool {
    matches!(first, Some(Command::Func(c) | Command::Agg(c))
        if (crate::syntax::registry::takes_of(&c.name) && c.of_expr().is_some())
            || crate::stdlib::known_keyed(&c.name)
            || crate::stdlib::association(&c.name))
}

/// An expression's value on a thread: its first value, or on a
/// group every member's value as a list — one row's
/// worth per member, so `| ::lower` after a group is the members'
/// forms.
pub(crate) fn group_value<H: Host>(
    host: &H,
    ext: &H::Ext,
    expr: &Operand,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Value {
    if scope.members.is_empty() {
        return operand_scalar(host, ext, expr, trace, scope);
    }
    let values = eval_operand(host, ext, expr, trace, scope);
    match values.len() {
        0 => Value::Null,
        1 => values.into_iter().next().unwrap(),
        _ => Value::list(values),
    }
}

/// One comparison over two operands' values: existential over each
/// side's values (a node's own multi-valued projections; each `$*k`
/// operand is a single bound node), except that a range on the
/// container side of a containment is the one list it spreads to
/// (spec: Containment).
fn holds(
    l: &Operand,
    lhs: &[Value],
    op: CmpOp,
    r: &Operand,
    rhs: &[Value],
    site: crate::syntax::ast::Site,
    scale: crate::stdlib::arith::UnitScale,
) -> bool {
    let spread = |o: &Operand, vs: &[Value]| -> Vec<Value> {
        if matches!(o, Operand::Range { .. }) {
            vec![Value::list(vs.to_vec())]
        } else {
            vs.to_vec()
        }
    };
    match op {
        // (a range on either side is the one list it spreads to:
        // on the item side too since the containment is general,
        // so `20..25 <<= 1..21` asks every number of the range,
        // where it asked whether some one of them lay within)
        CmpOp::Within | CmpOp::Encloses | CmpOp::Meets => {
            let (ls, rs) = (spread(l, lhs), spread(r, rhs));
            ls.iter()
                .any(|a| rs.iter().any(|b| compare(a, op, b, scale)))
        }
        // the negation of the containment as a whole (ruling
        // 2026-11-21), never "some value lies outside"
        CmpOp::NotWithin => !holds(l, lhs, CmpOp::Within, r, rhs, site, scale),
        CmpOp::NotEncloses => !holds(l, lhs, CmpOp::Encloses, r, rhs, site, scale),
        CmpOp::NotMeets => !holds(l, lhs, CmpOp::Meets, r, rhs, site, scale),
        // and of the substring test (ruling 2026-11-23): `a !*= b`
        // is `!(a *= b)`, never "some value does not contain"
        CmpOp::NotContains => !holds(l, lhs, CmpOp::Contains, r, rhs, site, scale),
        _ => {
            // a negated ordering (the user's ruling of 2026-11-29:
            // `a !op b` is `!(a op b)`) is the negation of the
            // ordering as a whole, never "some value is not less":
            // the ordering is asked of the values, and its answer
            // negated
            let asked = op.negated_ordering().unwrap_or(op);
            // a pair the rule of dimensions decides whatever the
            // magnitudes is noted, and the run told of the
            // comparison as it was written (`UNLIKE_DIMENSIONS`)
            let unlike = crate::stdlib::compare::Unlike::at(site);
            let held = lhs.iter().any(|a| {
                rhs.iter().any(|b| {
                    crate::stdlib::compare::compare_noting(a, asked, b, scale, Some(&unlike))
                })
            });
            unlike.told(|| comparison_written(l, op, r), || read_written(l));
            held != (asked != op)
        }
    }
}

/// A comparison's side as written, where it reads data (a projection
/// of any spelling, a field, a recall): what a type or a unit glues
/// to. `None` for a literal or a computed value, which take none.
fn read_written(side: &Operand) -> Option<String> {
    matches!(
        side,
        Operand::Rel {
            projection: Some(_),
            ..
        } | Operand::Field { .. }
            | Operand::Recall(_)
            | Operand::Edge {
                projection: Some(_)
            }
            | Operand::Ctx {
                projection: Some(_),
                ..
            }
            | Operand::Driver(_)
            | Operand::Position(_)
            | Operand::Invoking(_)
    )
    .then(|| crate::syntax::unparse::operand(side))
}

/// One comparison as the canonical text prints it: the site of what
/// is told of it.
fn comparison_written(l: &Operand, op: CmpOp, r: &Operand) -> String {
    crate::syntax::unparse::pred_expr(&PredExpr::Compare(
        l.clone(),
        op,
        r.clone(),
        crate::syntax::ast::Site::default(),
    ))
}

thread_local! {
    /// Set while a reduction the snapshot keeps is being evaluated,
    /// so that its own arm is passed over for the evaluating one.
    static KEEPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The span of one such evaluation: the flag is put back as it was.
struct Keeping(bool);

impl Keeping {
    fn now() -> Keeping {
        Keeping(KEEPING.replace(true))
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        KEEPING.set(self.0);
    }
}

/// Whether a piped operand reduces the whole context and reads
/// nothing of the thread it is written on, so that it is one value
/// for the command: its head is a list of the context (`@_`, `@@_`
/// with a projection or without, a column `#.:x`), in the call form
/// or the piped one, and its tail is reducing commands of the value
/// layer whose operands and options are literals. A draw (`sample`,
/// `shuffle`) is the thread's, by its seat, and an operand or an
/// option that is an expression (`--of=$.x`) may read the thread.
fn reduces_the_context_alone(expr: &Operand, commands: &[Command]) -> bool {
    use crate::syntax::registry::{self, Kind, Layer};
    let head = match expr {
        Operand::Gathered(inner) => inner.as_ref(),
        other => other,
    };
    let whole = match head {
        Operand::Topics | Operand::Positions { .. } => true,
        Operand::Field { base, .. } => matches!(**base, Operand::Matrix { .. }),
        _ => false,
    };
    let literal = |v: &Value| !matches!(v, Value::Quarq(_));
    whole
        && !commands.is_empty()
        && commands.iter().all(|c| match c {
            Command::Func(call) => {
                registry::spec(&call.name).is_some_and(|s| {
                    matches!(s.kind, Kind::Reducing | Kind::Both) && s.layer == Layer::Value
                }) && !matches!(registry::canonical(&call.name), "sample" | "shuffle")
                    && call.args.iter().all(|a| match a {
                        Arg::Lit(v) => literal(v),
                        Arg::Range(..) | Arg::Opt { value: None, .. } => true,
                        Arg::Opt {
                            value: Some(Operand::Lit(v)),
                            ..
                        } => literal(v),
                        _ => false,
                    })
            }
            _ => false,
        })
}

/// A list of the context whose items are the threads', one a thread
/// in context order: the topics, the nodes, a column of regulae.
enum ContextList<'a> {
    Whole(crate::pipeline::Whole),
    /// A column of `#.` and its kin: the record of regulae the table
    /// is read from, and the column's name.
    Column(RegRef, &'a str),
}

/// The list of the context an operand names whole, where it names
/// one: `@_`, `@@_`, `#.:name` (`#.*`, `##.`, `##.*`), and the two
/// columns of `#_`.
fn context_list(base: &Operand) -> Option<ContextList<'_>> {
    use crate::pipeline::Whole;
    match base {
        Operand::Topics => Some(ContextList::Whole(Whole::Topics)),
        Operand::Positions { projection: None } => Some(ContextList::Whole(Whole::Positions)),
        Operand::Field { base, name, .. } => match **base {
            Operand::Matrix { node, full } => {
                Some(ContextList::Column(matrix_part(node, full), name))
            }
            Operand::CtxTable if name == "topic" => Some(ContextList::Whole(Whole::Topics)),
            Operand::CtxTable if name == "position" => Some(ContextList::Whole(Whole::Positions)),
            _ => None,
        },
        _ => None,
    }
}

/// The one ordinal a value's brackets name, where they name one: a
/// written number, or an expression that reads as a number
/// (`[$THREAD - 1]`, `[$.k + 1]`). A range, a list of ordinals, a
/// condition and a unit name none.
fn one_ordinal<H: Host>(
    host: &H,
    ext: &H::Ext,
    rows: &IndexSpec,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Option<i64> {
    match rows {
        IndexSpec::At(n) => Some(*n),
        IndexSpec::Expr(e) if !matches!(**e, Operand::Range { .. }) => {
            match resolve_index_spec(host, ext, rows, trace, scope) {
                Ok(IndexSpec::At(n)) => Some(n),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The record of regulae a context table is read from.
fn matrix_part(node: bool, full: bool) -> RegRef {
    match (node, full) {
        (false, false) => RegRef::Record,
        (false, true) => RegRef::FullRecord,
        (true, false) => RegRef::NodeRecord,
        (true, true) => RegRef::NodeFullRecord,
    }
}

/// `#_` — the context table: one row per thread in context order,
/// the columns `topic` and `position` (spec: The Cursor); null
/// where no context is at hand, as `#.*` is.
pub(crate) fn ctx_table<H: Host>(host: &H, scope: Scope<'_, H::Ext>) -> Vec<Value> {
    if scope.context().is_none() {
        return vec![Value::Null];
    }
    let items = |vs: Vec<Value>| match vs.into_iter().next() {
        Some(v @ Value::List(_)) => v.into_items().unwrap_or_default(),
        _ => Vec::new(),
    };
    let topics = items(host.capsae(scope, None));
    let positions = items(host.positions(scope, None));
    let rows: Vec<Vec<Value>> = topics
        .into_iter()
        .zip(positions)
        .map(|(t, p)| vec![t, p])
        .collect();
    vec![Value::table(crate::value::Table::new(
        Some(vec!["topic".to_string(), "position".to_string()]),
        rows,
    ))]
}

/// `#.*` / `##.*` — the context as a table (spec: Context Accessors):
/// one row per thread in context order, one column per value (or
/// node) regula named as `%..` (`%%..`) names them, a named push by
/// its name at its first-push position, an anonymous one `.N`;
/// cells absent on a thread are null; the columns are typed by the
/// table rule as the literal's are. A view built when read: `$.n`
/// keeps a pushed value's own type. Null where no context exists.
pub(crate) fn matrix<X: crate::thread::Attachment>(
    scope: Scope<'_, X>,
    node: bool,
    full: bool,
) -> Vec<Value> {
    let Some(peers) = scope.context() else {
        return vec![Value::Null];
    };
    // the snapshot's table, built once (a table that is refused is
    // not kept: every read of it is told)
    let slot = crate::pipeline::matrix_slot(node, full);
    if let Some(kept) = peers.table(slot) {
        return vec![kept];
    }
    let part = matrix_part(node, full);
    let spelled = match (node, full) {
        (false, false) => "#.",
        (false, true) => "#.*",
        (true, false) => "##.",
        (true, true) => "##.*",
    };
    let mut header: Vec<String> = Vec::new();
    let mut records: Vec<Vec<(String, Value)>> = Vec::new();
    for p in &peers.caps {
        let fields = match recall(&p.register, &part) {
            Value::Record(f) => f,
            _ => Vec::new().into(),
        };
        for (k, _) in &fields {
            if !header.iter().any(|h| h == k) {
                header.push(k.clone());
            }
        }
        records.push(fields.to_vec());
    }
    let mut rows = Vec::with_capacity(records.len());
    for fields in records {
        let mut row = Vec::with_capacity(header.len());
        for h in &header {
            let v = fields
                .iter()
                .find(|(k, _)| k == h)
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Null);
            if matches!(
                v,
                Value::List(_) | Value::Record(_) | Value::Table(_) | Value::Foreign(_)
            ) {
                record_refusal(format!(
                    "'{spelled}' holds {} under '{h}': a table cell is flat (read the regula with '$.{h}' instead)",
                    crate::stdlib::kind_of(&v)
                ));
                return vec![Value::Null];
            }
            row.push(v);
        }
        rows.push(row);
    }
    let table = Value::table(crate::value::Table::new(Some(header), rows));
    peers.keep_table(slot, &table);
    vec![table]
}

/// A projection read through the node a value names: on a node
/// reference the node's reading, on a list each item's, null for
/// anything else (spec: reading through a reference).
pub(crate) fn through<H: Host>(host: &H, v: &Value, projection: &Projection) -> Value {
    match v {
        Value::Node(n) => host.project(&host.ext_at(crate::NodeId(n.id)), projection),
        Value::List(items) => {
            Value::list(items.iter().map(|x| through(host, x, projection)).collect())
        }
        // a quarq's own core field (`:unq`)
        Value::Quarq(q) => match projection {
            Projection::CoreMeta(key) => q.core_field(key).unwrap_or(Value::Null),
            _ => {
                crate::value::ambient::property_of_no_node(projection, v);
                Value::Null
            }
        },
        // A value that names no node has no property to read: null,
        // and told when the run ends, with the count of such values
        // and the first (NOT_A_NODE; spec: A value where a step is
        // taken; the user's ruling of 2026-12-08, IM15). It answered
        // null without a word, where the read of a field on a value
        // that is no record is told (NOT_A_RECORD). A null asks
        // nothing here either.
        other => {
            crate::value::ambient::property_of_no_node(projection, other);
            Value::Null
        }
    }
}

/// A core field of the node the thread stands on, `:path`, `:name`:
/// the host's reading, and where the thread stands on no node, null
/// and told when the run ends: after an expression head (NOT_A_NODE;
/// spec: Expression Head; the user's ruling of 2026-12-08, IM13:
/// `= 1 | :path` answered the root's path) and after a reduction
/// (the user's ruling of 2026-12-23, IM16: "agreed, warn"; it was
/// null with no word until 0.80). The question is asked only of a
/// read that answered null.
fn core_field_here<H: Host>(host: &H, ext: &H::Ext, name: &str) -> Value {
    let field = Projection::CoreMeta(name.to_string());
    let v = host.project(ext, &field);
    if matches!(v, Value::Null)
        && let Some(after) = host.off_node(ext)
    {
        crate::value::ambient::read_off_node(crate::syntax::unparse::projection(&field), after);
    }
    v
}

/// What UNKNOWN_UNIT says of a literal: it is a text, its letters
/// name no unit the run knows, and what read it answers null. Where
/// the letters end in the digits of a power, `km2`, the literal with
/// its caret is named (`power`).
pub(crate) fn unknown_unit_said(text: &str, letters: &str, power: Option<&str>) -> String {
    let caret = match power {
        Some(written) => format!(" (a power takes a caret, '{written}')"),
        None => String::new(),
    };
    format!(
        "'{text}' is the text \"{text}\": '{letters}' is no unit this run knows{caret}, and \
         what reads it answers null; write a unit the run knows, or declare this one in a \
         model ('unit {letters} = …;')"
    )
}

/// The count a context word reads (`$NTHREADS`, `$nthreads`), or the
/// refusal: `absent` where no context stands, and where the peers
/// are one thread handed out of a context (a held quarq applied
/// thread by thread, a command a thread computes) a sentence that
/// names the way round. Never a number of something else: the
/// items of a list, the one thread of a run.
/// `$NTHREADS` in `scope`. Apart from the evaluator's own function,
/// which every operand of every row passes through: the refusals'
/// sentences made it larger for all of them.
#[inline(never)]
fn thread_count<X: crate::thread::Attachment>(scope: Scope<'_, X>) -> Value {
    let top = scope.outermost();
    match top.thread_count.get() {
        Some(count) => kept_count(count, "$NTHREADS"),
        None => context_count(
            top.peers,
            "$NTHREADS",
            "'$NTHREADS' is the number of threads '$THREAD' numbers, and none is numbered \
             here: the test stands on no thread (a trait's declaration, an edge of the graph \
             library)",
        ),
    }
}

/// `$nthreads` in `scope` ([`thread_count`]).
#[inline(never)]
fn group_count<X: crate::thread::Attachment>(scope: Scope<'_, X>) -> Value {
    match scope.group_count.get() {
        Some(count) => kept_count(count, "$nthreads"),
        None => context_count(
            scope.context(),
            "$nthreads",
            "'$nthreads' is the number of threads '$thread' numbers, and none is numbered \
             here: the test stands on no thread",
        ),
    }
}

/// A count kept beside its number (`Scope::thread_count`,
/// `Scope::group_count`): the number, or where it is not at hand the
/// refusal that says why and names the way round.
fn kept_count(count: crate::pipeline::Count, word: &str) -> Value {
    use crate::pipeline::Count;
    let why = match count {
        Count::Of(n) => return Value::Int(n as i64),
        Count::AcrossWalks => format!(
            "'{word}' is the number of threads taking the step, and a path resumed after a \
             pipe is walked one thread at a time: past its first step the threads of the \
             walks still to come are not counted. Write the path with no pipe before it, or \
             read the count after the path ('… @| [$NTHREADS]')"
        ),
        Count::GroupWalks => format!(
            "'{word}' is read in a repeated group of a path, where '$thread' numbers the \
             walks of a repetition as they are taken: the count of the walks is not at hand \
             until the repetition is whole"
        ),
        Count::Handed => format!(
            "'{word}' is read where a command runs on one thread at a time (a held quarq \
             applied to each thread, a command a thread computes), and the count of the \
             context does not reach it; push it before that command, '| .n({word})', and \
             read '$.n'"
        ),
    };
    record_refusal(why);
    Value::Null
}

fn context_count<X: crate::thread::Attachment>(
    peers: Option<&crate::pipeline::Peers<X>>,
    word: &str,
    absent: &str,
) -> Value {
    let Some(peers) = peers else {
        record_refusal(absent.to_string());
        return Value::Null;
    };
    match peers.counted() {
        Some(n) => Value::Int(n as i64),
        None => {
            record_refusal(format!(
                "'{word}' is read where a command runs on one thread at a time (a held quarq \
                 applied to each thread, a command a thread computes), and the count of the \
                 context does not reach it; push it before that command, '| .n({word})', and \
                 read '$.n'"
            ));
            Value::Null
        }
    }
}
