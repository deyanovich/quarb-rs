//! Part of the executor: see `pipeline/mod.rs`.

use crate::pipeline::*;

/// Whether a regula is a node reference (the node side of the
/// capsa) or a value (the value side).
pub(crate) fn is_reference(r: &Reg) -> bool {
    matches!(r.value, Value::Node(_))
}

/// Whether the regula bears a fresh name (a template-born binder
/// renamed at the graft): absent from `%.`, `#.` and the positions.
pub(crate) fn is_hidden(r: &Reg) -> bool {
    r.name
        .as_deref()
        .is_some_and(crate::syntax::ast::is_fresh_name)
}

/// What a register reference recalls, read through `part` (the
/// regula's value, or its provenance): the latest regula, one by
/// ordinal or name, the whole side as a list, the named view as a
/// record, or the full view — the named regulae as `%.` lays them
/// out plus each anonymous one keyed `.N` by its ordinal
/// on its side (`.` cannot head a push name; names MAY be numeric).
/// Every read but the named one sees one side of the register:
/// the values (`$.`, `@.`, `%.`, `%..`) or the references (`@@.`,
/// `%%.`, `%%..`); ordinals count on that side. A name reads the
/// latest regula pushed under it, of either kind. `none` stands for
/// a miss.
pub(crate) fn recall_part<T: Clone>(
    register: &[Reg],
    r: &RegRef,
    part: impl Fn(&Reg) -> &T,
    none: T,
    list: impl Fn(Vec<T>) -> T,
    record: impl Fn(Vec<(String, T)>) -> T,
) -> T {
    // a fresh name — a macro template's own binder, renamed at the
    // graft (design paper: Hygiene) — stands apart from the
    // positions and the named view; the full views show it
    let side = |refs: bool| {
        register
            .iter()
            .filter(move |r| is_reference(r) == refs && !is_hidden(r))
    };
    let full = |refs: bool| {
        let mut fields: Vec<(String, T)> = Vec::new();
        // an anonymous regula is keyed by its ordinal among the
        // side's regulae, the ordinals `$.N` count — a hidden one
        // is shown by its name and takes no ordinal
        let mut position = 0;
        for reg in register.iter().filter(|r| is_reference(r) == refs) {
            if !is_hidden(reg) {
                position += 1;
            }
            match &reg.name {
                Some(name) => {
                    let shown = crate::syntax::ast::display_name(name);
                    match fields.iter_mut().find(|(n, _)| *n == shown) {
                        Some((_, v)) => *v = part(reg).clone(),
                        None => fields.push((shown, part(reg).clone())),
                    }
                }
                None => fields.push((format!(".{position}"), part(reg).clone())),
            }
        }
        record(fields)
    };
    match r {
        // the session memory is read by `recall`, before the walk
        RegRef::Session(_) | RegRef::SessionRecord => none,
        RegRef::Top => side(false).last().map(|r| part(r).clone()).unwrap_or(none),
        RegRef::Index(n) => side(false)
            .nth(n.saturating_sub(1))
            .map(|r| part(r).clone())
            .unwrap_or(none),
        RegRef::Back(n) => side(false)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .nth(n.saturating_sub(1))
            .map(|r| part(r).clone())
            .unwrap_or(none),
        RegRef::Named(name) => register
            .iter()
            .rev()
            .find(|r| r.name.as_deref() == Some(name.as_str()))
            .map(|r| part(r).clone())
            .unwrap_or(none),
        RegRef::Whole => list(side(false).map(|r| part(r).clone()).collect()),
        RegRef::NodeWhole => list(side(true).map(|r| part(r).clone()).collect()),
        RegRef::Record => record(named_side(register, false, part)),
        RegRef::NodeRecord => record(named_side(register, true, part)),
        RegRef::FullRecord => full(false),
        RegRef::NodeFullRecord => full(true),
    }
}

/// The named view of one side of the register: the latest regula
/// per name, in first-push order.
fn named_side<T: Clone>(
    register: &[Reg],
    refs: bool,
    part: impl Fn(&Reg) -> &T,
) -> Vec<(String, T)> {
    let mut fields: Vec<(String, T)> = Vec::new();
    for reg in register
        .iter()
        .filter(|r| is_reference(r) == refs && !is_hidden(r))
    {
        if let Some(name) = &reg.name {
            match fields.iter_mut().find(|(n, _)| n == name) {
                Some((_, v)) => *v = part(reg).clone(),
                None => fields.push((name.clone(), part(reg).clone())),
            }
        }
    }
    fields
}

/// The provenance tree a read of the session memory recalls: the
/// tree the value under the name was filed with, `%,` a record of
/// them, in a run that tracks its values' origins and under the
/// reading the value was taken from; none otherwise (a name the host
/// answers, a value filed by a run that tracked none, the session's
/// sources mounted or read again since).
pub(crate) fn session_prov(r: &RegRef) -> Prov {
    if !crate::thread::prov::tracking() {
        return Prov::default();
    }
    let Some(memory) = crate::pipeline::run_option(|o| o.session.clone()) else {
        return Prov::default();
    };
    let arbor = crate::pipeline::run_option(|o| o.arbor);
    let run = crate::pipeline::run::run_serial();
    let store = memory.borrow();
    let of = |name: &str| store.prov(name, arbor, run).cloned().unwrap_or_default();
    match r {
        RegRef::Session(name) => of(name),
        _ => Prov::record(store.memory.keys().map(|k| (k.clone(), of(k))).collect()),
    }
}

/// `$,name` / `%,` — the session memory read (spec: Capsa Operations,
/// "Session memory", draft 166): the value pushed under the name, or
/// the whole memory as a record; a name the memory lacks refuses
/// saying which memory it looked in, and a run with no session
/// memory refuses naming the hosts that keep one.
pub(crate) fn session_recall(r: &RegRef) -> Value {
    let Some(memory) = crate::pipeline::run_option(|o| o.session.clone()) else {
        crate::value::ambient::record_refusal(
            "the session memory is not open in this run: '$,name' and '| ,name' live in a session (quai, the qua REPL, a .quai file); the capsa's regula is '$.name'".into(),
        );
        return Value::Null;
    };
    let arbor = crate::pipeline::run_option(|o| o.arbor);
    let RegRef::Session(name) = r else {
        let store = memory.borrow();
        // the whole memory holds every name: one that holds a node
        // of another arbor refuses the read, by its name
        if let Some(why) = store.memory.keys().find_map(|k| store.stale(k, arbor)) {
            crate::value::ambient::record_refusal(why);
            return Value::Null;
        }
        return Value::record(
            store
                .memory
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
    };
    // The memory first: a pushed name wins over the host's. Its
    // borrow ends before the host is asked: reading a host's value
    // may run the host's code (a notebook's generator), which may
    // run a query of its own on this session.
    let held: Vec<String> = {
        let store = memory.borrow();
        if let Some(v) = store.memory.get(name) {
            if let Some(why) = store.stale(name, arbor) {
                crate::value::ambient::record_refusal(why);
                return Value::Null;
            }
            return v.clone();
        }
        store.memory.keys().cloned().collect()
    };
    let host = crate::pipeline::run_option(|o| o.host_names.clone());
    let place = match &host {
        Some(host) => match host.read(name) {
            Some(Ok(v)) => return v,
            Some(Err(why)) => {
                crate::value::ambient::record_refusal(why);
                return Value::Null;
            }
            None => format!(", and {} has no '{name}'", host.place()),
        },
        None => String::new(),
    };
    crate::value::ambient::record_refusal(format!(
        "no value ',{name}' in the session memory (it holds: {}){place}; the capsa's regula is '$.{name}'",
        if held.is_empty() {
            "nothing".to_string()
        } else {
            held.join(", ")
        }
    ));
    Value::Null
}

/// The index of the one regula a reference names — the latest by
/// name, one by ordinal on the value side — or none for a view
/// (`$.`, `%.`, …) or a miss. What the suffixed appliers window the
/// capsa before (spec: Quarqs, the held quarq's appliers).
pub(crate) fn recall_index(register: &[Reg], r: &RegRef) -> Option<usize> {
    let side: Vec<usize> = register
        .iter()
        .enumerate()
        .filter(|(_, r)| !is_reference(r) && !is_hidden(r))
        .map(|(i, _)| i)
        .collect();
    match r {
        RegRef::Top => side.last().copied(),
        RegRef::Index(n) => side.get(n.saturating_sub(1)).copied(),
        RegRef::Back(n) => side.iter().rev().nth(n.saturating_sub(1)).copied(),
        RegRef::Named(name) => register
            .iter()
            .rposition(|r| r.name.as_deref() == Some(name.as_str())),
        _ => None,
    }
}

/// The regula a fold selector names (spec: The Pipeline, the fold by a
/// regula), as the capsa reference finds it: a name as the recall does,
/// `.` the last value regula, the ordinals counting the value side
/// alone, as `$.N` does — never a mark; a fold by a mark names it.
pub(crate) fn fold_index(register: &[Reg], r: &RegRef) -> Option<usize> {
    recall_index(register, r)
}

/// The value a register reference recalls. A recall of one regula
/// the thread does not hold is the run's error ([`unbound`]).
pub(crate) fn recall(register: &[Reg], r: &RegRef) -> Value {
    recall_in(register, r, false)
}

/// [`recall`], told whether the read stands in a body that is fed
/// its context as a whole (an aggregate push's, a field of `@|
/// %(…)`): the refusal of a regula the threads did not share names
/// the body as the reader, where after a reducer it names the one
/// thread the reduction left.
pub(crate) fn recall_in(register: &[Reg], r: &RegRef, body: bool) -> Value {
    if matches!(r, RegRef::Session(_) | RegRef::SessionRecord) {
        return session_recall(r);
    }
    unbound(register, r, body);
    recall_part(
        register,
        r,
        |r| &r.value,
        Value::Null,
        Value::list,
        Value::record,
    )
}

/// A recall of one regula, by its name or by its ordinal, that the
/// thread does not hold when the read is made: the run's error,
/// UNBOUND_REGULA (the user's ruling of 2026-11-25). It answered
/// null in silence: `= 5 | $.k | .k(3)`, a name filed only after the
/// read; `= 5 | .f(q($_ * $.k)) | 7 | &$.f`, a quarq run where its
/// name never was; an ordinal past the regulae where the parser
/// could not count them. One rule at the read, wherever it stands:
/// a quarq's body runs as its commands would run written in its
/// place, and is not checked where it is written, since a quarq
/// written before a push may be applied after it.
///
/// A read whose absence the query answers for is not refused: the
/// left of `??`, an interpolation's defaulted hole
/// ([`with_default`](crate::value::ambient::with_default)); the
/// accumulator's first round is `$.acc ?? 0`. The views (`@.`,
/// `%.`) name no one regula and are never unbound, and a mark a
/// thread lacks answers nothing, as before.
fn unbound(register: &[Reg], r: &RegRef, body: bool) {
    if !matches!(
        r,
        RegRef::Named(_) | RegRef::Top | RegRef::Index(_) | RegRef::Back(_)
    ) || recall_index(register, r).is_some()
        || crate::value::ambient::under_default()
    {
        return;
    }
    // a private binder is told of as it is written, `.&t`, and the
    // fresh names a thread holds (a template's, a quarq's locals)
    // are no regulae a reader can name
    let written = |name: &str| {
        if crate::syntax::ast::is_private_name(name) {
            format!("&{}", crate::syntax::ast::written_private(name))
        } else {
            crate::syntax::ast::display_name(name)
        }
    };
    let spelled = match r {
        RegRef::Named(name) if crate::syntax::ast::is_private_name(name) => {
            format!("$.{}", written(name))
        }
        _ => crate::syntax::unparse::reg(r),
    };
    let values = register
        .iter()
        .filter(|r| !is_reference(r) && !is_hidden(r))
        .count();
    let told = match r {
        RegRef::Named(name) => {
            let mut held: Vec<String> = Vec::new();
            for reg in register.iter().filter(|r| !is_hidden(r)) {
                if let Some(n) = reg.name.as_deref() {
                    let shown = written(n);
                    if !held.contains(&shown) {
                        held.push(shown);
                    }
                }
            }
            let shown = written(name);
            if crate::value::ambient::regula_unshared(name) && body {
                // a body fed its context as a whole is read once for
                // all its threads, on the regulae they share: no
                // reduction has left a thread yet
                // (`| .s@($.w)`, where `.s@(sum(--of=$.w))` reads
                // each thread's own)
                // (what to write, with the refusal: the review of
                // 2026-11-26, B1)
                format!(
                    "the threads did not share '.{shown}', so the body, read once for all of \
                     them, does not hold it where '{spelled}' is read; every member's value \
                     is in the list '#.:{shown}', and a reducer reads each member's by \
                     '--of={spelled}'"
                )
            } else if crate::value::ambient::regula_unshared(name) {
                // the one thread after a reduction: the reason with
                // the refusal (the recipe on reducing to one thread)
                format!(
                    "the threads did not share '.{shown}', so the one thread after the \
                     reduction does not hold it where '{spelled}' is read"
                )
            } else {
                format!(
                    "the thread holds no regula '.{shown}' where '{spelled}' is read; {}",
                    if held.is_empty() {
                        "it holds none".to_string()
                    } else {
                        format!("it holds .{}", held.join(", ."))
                    }
                )
            }
        }
        _ => format!(
            "the thread holds no regula at '{spelled}' where it is read; it holds {values} \
             value{}",
            if values == 1 { "" } else { "s" }
        ),
    };
    crate::value::ambient::record_refusal_coded(crate::diagnostic::UNBOUND_REGULA, spelled, told);
}

/// The origins a register reference recalls — what a read of it
/// notes — without cloning the regula's provenance tree: a list
/// pushed from a sub-pipeline carries a part per item, and `[$_ =
/// $.set]` reads the register once per value of the stream.
pub(crate) fn recall_origins(register: &[Reg], r: &RegRef) -> Origins {
    if matches!(r, RegRef::Session(_) | RegRef::SessionRecord) {
        return session_prov(r).origins;
    }
    let union = |items: Vec<Origins>| {
        let mut o = Origins::default();
        for i in &items {
            o.union(i);
        }
        o
    };
    recall_part(
        register,
        r,
        |r| &r.prov.origins,
        Origins::default(),
        union,
        |fields| union(fields.into_iter().map(|(_, o)| o).collect()),
    )
}

/// The origins of one field of a recalled record (`$.r:name`): that
/// part's own, the rest of the tree untouched.
pub(crate) fn recall_field_origins(register: &[Reg], r: &RegRef, name: &str) -> Origins {
    // the regula the recall reads, by the recall's own count: the
    // ordinals on the value side, a mark and a hidden regula out
    // (the review of 2026-11-10, pipeline F10: the raw register was
    // indexed, so with a mark pushed first `$.1:a` answered the
    // record's field under the mark's origin)
    let reg = recall_index(register, r).map(|i| &register[i]);
    match reg {
        Some(reg) => reg.prov.part(name).origins,
        None => recall_prov(register, r).part(name).origins,
    }
}

/// The provenance a register reference recalls: the regula's own,
/// or, for the views, a record/list of the regulae's.
pub(crate) fn recall_prov(register: &[Reg], r: &RegRef) -> Prov {
    if matches!(r, RegRef::Session(_) | RegRef::SessionRecord) {
        return session_prov(r);
    }
    recall_part(
        register,
        r,
        |r| &r.prov,
        Prov::default(),
        Prov::list,
        Prov::record,
    )
}

/// The `%.` layout, read through `part`: one entry per named
/// regula, in first-push order, carrying the latest push under that
/// name — so a repointed column keeps its place in the row. Unnamed
/// regulae are not part of the record.
pub(crate) fn named_register<T: Clone>(
    register: &[Reg],
    part: impl Fn(&Reg) -> &T,
) -> Vec<(String, T)> {
    let mut fields: Vec<(String, T)> = Vec::new();
    for reg in register {
        if let Some(name) = &reg.name {
            match fields.iter_mut().find(|(n, _)| n == name) {
                Some((_, v)) => *v = part(reg).clone(),
                None => fields.push((name.clone(), part(reg).clone())),
            }
        }
    }
    fields
}

/// The `%.` layout's provenance: the value side, as `%.` answers it.
pub(crate) fn named_register_parts(register: &[Reg]) -> Vec<(String, Prov)> {
    named_side(register, false, |r| &r.prov)
}

/// The `%.` layout's fields: the value side, as `%.` answers it, the
/// marks and the hidden regulae out. The enriched record `%%(…)` is
/// `%.` with the given fields (spec: the named capsa record
/// "extended with the given fields"); it read both sides, so a mark
/// stood in it as a field (the review of 2026-11-10, pipeline F12).
pub(crate) fn named_register_fields(register: &[Reg]) -> Vec<(String, Value)> {
    named_side(register, false, |r| &r.value)
}

/// Every named regula of the register, the marks among them: what a
/// round of a quantified push may change (the loop's signature).
pub(crate) fn named_register_all(register: &[Reg]) -> Vec<(String, Value)> {
    named_register(register, |r| &r.value)
}

/// A register's identity: its regulae's names and value texts.
pub(crate) type RegKey = Vec<(Option<String>, String)>;

/// What a round of a quantified push may change on a thread: its
/// node, its topic, the named view of its register, the latest
/// value pushed under no name, and the regulae attached to its node.
pub(crate) type RoundState<K> = (
    K,
    Option<Value>,
    Vec<(String, Value)>,
    Option<Value>,
    Vec<(String, Value)>,
);

/// The latest regula pushed under no name: to the loop of an unnamed
/// push what the named view's entry is to a named one's. (The loop's
/// signature held the named view alone, so an unnamed push changed
/// nothing it saw and a ranged quantifier stopped one round past its
/// minimum: `.($. * 2){1;5}` ran twice. The review of 2026-11-26,
/// A3.)
pub(crate) fn latest_unnamed(register: &[Reg]) -> Option<Value> {
    register
        .iter()
        .rev()
        .find(|r| r.name.is_none())
        .map(|r| r.value.clone())
}

/// A register rendered as a hashable dedup key: names plus value
/// text (Value carries floats, so it cannot be a key itself).
pub(crate) fn reg_key(register: &[Reg]) -> RegKey {
    register
        .iter()
        .map(|r| (r.name.clone(), value_key(&r.value)))
        .collect()
}

/// A value's text for the key — except a large list, whose text
/// would be rendered once per thread per command: a list pushed from
/// a sub-pipeline is shared by every thread of the context, so its
/// key is a digest of its items computed once per list (equal lists
/// digest equal, so the dedup is unchanged).
fn value_key(v: &Value) -> String {
    match v {
        Value::List(items) if items.len() >= 16 => {
            format!("@list:{}:{:016x}", items.len(), list_digest(items))
        }
        // A reference keys by coordinate, as it compares.
        Value::Node(n) => format!("@node:{}", n.id),
        _ => v.to_string(),
    }
}

fn list_digest(items: &std::sync::Arc<Vec<Value>>) -> u64 {
    use std::cell::RefCell;
    use std::hash::{Hash, Hasher};
    thread_local! {
        static DIGEST: RefCell<Option<(std::sync::Weak<Vec<Value>>, u64)>> =
            const { RefCell::new(None) };
    }
    DIGEST.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some((w, d)) = slot.as_ref()
            && w.upgrade()
                .is_some_and(|a| std::sync::Arc::ptr_eq(&a, items))
        {
            return *d;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for item in items.iter() {
            item.to_string().hash(&mut h);
        }
        let d = h.finish();
        *slot = Some((std::sync::Arc::downgrade(items), d));
        d
    })
}
